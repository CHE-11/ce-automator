//! User-configured agent tools. Recipes select fixed operations, never executable code.
use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::AppHandle;
use url::Url;

use super::{AgentAccess, Ctx, Done, Kind, Tool, ToolSpec, data, driver, permitted, runs, step};
use crate::automation::{clip, flows};
use crate::{files, paths, tabs};

const FILE: &str = "agent-tools.json";
const LIMIT: usize = 32_000;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Recipe {
    pub name: String,
    pub description: String,
    pub enabled: bool,
    pub kind: String,
    pub operation: String,
    pub site: String,
    pub selector: String,
    pub exclude: String,
    pub include_links: bool,
    pub include_images: bool,
    pub include_tables: bool,
    pub flow_id: String,
    pub filter: String,
}

#[derive(Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Store {
    tools: Vec<Recipe>,
}

impl Default for Store {
    fn default() -> Self {
        Self {
            tools: vec![
                Recipe {
                    name: "extract_clean_markdown".into(),
                    description: "Extract the main article or documentation as clean Markdown, preserving links, code and tables while skipping site navigation.".into(),
                    enabled: true,
                    kind: "page".into(),
                    operation: "markdown".into(),
                    exclude: "nav, aside, footer, [role=navigation], [role=banner], .ads".into(),
                    include_links: true,
                    include_tables: true,
                    ..Recipe::default()
                },
                Recipe {
                    name: "unique_lines".into(),
                    description: "Trim and deduplicate nonempty lines of input in their original order.".into(),
                    enabled: true,
                    kind: "transform".into(),
                    operation: "unique".into(),
                    ..Recipe::default()
                },
            ],
        }
    }
}

impl Recipe {
    pub fn validate(&self) -> Result<(), String> {
        if self.name.is_empty() || self.name.len() > 56
            || !self.name.starts_with(|c: char| c.is_ascii_lowercase())
            || !self.name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        {
            return Err("Use a lowercase name starting with a letter, with only letters, digits and underscores (up to 56 characters).".into());
        }
        if self.description.trim().is_empty() || self.description.chars().count() > 500 {
            return Err("Describe when to use the tool in 1–500 characters.".into());
        }
        if self.site.len() > 253 || (!self.site.is_empty()
            && (!self.site.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
                || self.site.split('.').any(|part| part.is_empty() || part.len() > 63)))
        {
            return Err("Enter a hostname such as docs.example.com, or leave it blank.".into());
        }
        if [&self.selector, &self.exclude, &self.filter, &self.flow_id].iter().any(|s| s.len() > 512) {
            return Err("Selectors, filters and flow IDs must each fit in 512 bytes.".into());
        }
        match (self.kind.as_str(), self.operation.as_str()) {
            ("page", "markdown" | "text" | "links" | "table") => Ok(()),
            ("transform", "unique" | "sort" | "pretty_json" | "compact_json") => Ok(()),
            ("transform", "filter") if !self.filter.trim().is_empty() => Ok(()),
            ("transform", "filter") => Err("Enter text to match.".into()),
            ("flow", "run") if !self.flow_id.is_empty() => Ok(()),
            ("flow", _) => Err("Choose a saved flow.".into()),
            _ => Err("Unknown recipe type or operation.".into()),
        }
    }

    pub fn matches(&self, url: &str) -> bool {
        if self.kind == "transform" && self.site.is_empty() {
            return true;
        }
        Url::parse(url).is_ok_and(|u| {
            matches!(u.scheme(), "https" | "http")
                && u.host_str().is_some_and(|h| self.site.is_empty() || h.eq_ignore_ascii_case(&self.site))
        })
    }

    fn allowed(&self, access: &AgentAccess, url: &str) -> bool {
        self.enabled && self.matches(url)
            && permitted(if self.kind == "flow" { "run_flow" } else { "read_markdown" }, access)
    }

    pub fn tool_name(&self) -> String {
        format!("custom_{}", self.name)
    }

    fn into_tool(self) -> Tool {
        let parameters = match self.kind.as_str() {
            "transform" => super::object(json!({"input":{"type":"string","maxLength":64000}}), &["input"]),
            "flow" => super::object(json!({"vars":{"type":"object","additionalProperties":{"type":"string"}}}), &[]),
            _ => super::object(json!({"offset":{"type":"integer","minimum":0,"description":"Character offset for continuing a truncated extraction."}}), &[]),
        };
        Tool {
            spec: ToolSpec {
                name: self.tool_name(),
                description: self.description.clone(),
                parameters,
            },
            kind: if self.kind == "flow" { Kind::Page } else { Kind::Read },
            on_page: self.kind != "transform",
            run: Box::new(move |ctx, args| self.execute(ctx, args)),
        }
    }

    fn execute(&self, ctx: &mut Ctx, args: &Value) -> Result<Done, String> {
        let url = tabs::tab_info(ctx.app, ctx.tab).map(|t| t.url).unwrap_or_default();
        if !self.allowed(&runs::access(ctx.id), &url) || !list(ctx.app)?.contains(self) {
            return Err("This tool changed or is no longer allowed here.".into());
        }
        if self.kind == "flow" {
            let vars = variables(args)?;
            return data::run_flow(ctx, &json!({"flowId":self.flow_id,"vars":vars}));
        }
        let result = self.read(ctx.app, ctx.tab, &url, args)?;
        if self.kind == "page" {
            runs::note_source(ctx.app, ctx.id, &url);
        }
        step(format!("Run {}", self.name), result)
    }

    pub fn read(&self, app: &AppHandle, tab: u32, url: &str, args: &Value) -> Result<String, String> {
        if self.kind == "transform" {
            return self.transform(args["input"].as_str().ok_or("Provide text in input.")?);
        }
        let offset = match args.get("offset") {
            Some(value) => value.as_u64().filter(|v| *v <= 2_000_000).ok_or("Invalid offset.")?,
            None => 0,
        };
        let options = json!({"recipe":self,"url":url,"offset":offset,"limit":LIMIT});
        let expression = format!("({})({options})", include_str!("recipes.js"));
        let result = driver::evaluate_world(app, tab, &expression, Duration::from_secs(8))?;
        if tabs::tab_info(app, tab).is_none_or(|t| t.url != url) {
            return Err("The tab navigated during extraction. Try again.".into());
        }
        result.as_str().map(|s| clip(s, LIMIT + 100)).ok_or("No extraction result.".into())
    }

    fn transform(&self, input: &str) -> Result<String, String> {
        if input.chars().count() > 64_000 {
            return Err("Input exceeds 64,000 characters.".into());
        }
        let lines = input.lines().map(str::trim).filter(|s| !s.is_empty());
        let output = match self.operation.as_str() {
            "pretty_json" | "compact_json" => {
                let value: Value = serde_json::from_str(input).map_err(|e| format!("Invalid JSON: {e}"))?;
                if self.operation == "pretty_json" {
                    serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?
                } else {
                    value.to_string()
                }
            }
            "sort" => {
                let mut rows: Vec<_> = lines.collect();
                rows.sort();
                rows.join("\n")
            }
            "filter" => lines.filter(|s| s.contains(&self.filter)).collect::<Vec<_>>().join("\n"),
            "unique" => {
                let mut seen = HashSet::new();
                lines.filter(|s| seen.insert(*s)).collect::<Vec<_>>().join("\n")
            }
            _ => return Err("Unknown transform.".into()),
        };
        if output.chars().count() > LIMIT {
            return Err("Result exceeds 32,000 characters. Split the input into smaller parts.".into());
        }
        Ok(output)
    }
}

pub fn variables(args: &Value) -> Result<BTreeMap<String, String>, String> {
    let vars = args.get("vars").cloned().unwrap_or_else(|| json!({}));
    if vars.to_string().len() > 32_000 {
        return Err("Flow variables are too large.".into());
    }
    serde_json::from_value(vars).map_err(|_| "Use a JSON object with string values for flow variables.".into())
}

fn validate(tools: &[Recipe]) -> Result<(), String> {
    if tools.len() > 32 {
        return Err("Save up to 32 custom tools.".into());
    }
    let mut names = HashSet::new();
    for tool in tools {
        tool.validate()?;
        if !names.insert(&tool.name) {
            return Err(format!("Duplicate tool name: {}", tool.name));
        }
    }
    Ok(())
}

pub fn list(app: &AppHandle) -> Result<Vec<Recipe>, String> {
    let store: Store = files::read_json_checked(&paths::data_file(app, FILE))?.unwrap_or_default();
    Ok(store.tools)
}

pub fn save(app: &AppHandle, previous: Vec<Recipe>, tools: Vec<Recipe>) -> Result<Vec<Recipe>, String> {
    validate(&tools)?;
    for tool in &tools {
        if tool.enabled && tool.kind == "flow" && !previous.contains(tool)
            && flows::flow(app, &tool.flow_id).is_none()
        {
            return Err("Select an existing flow before enabling this tool.".into());
        }
    }
    files::update_json(&paths::data_file(app, FILE), |store: &mut Store| {
        if store.tools != previous {
            return Err("Tools changed in another window. Reload before saving.".to_string());
        }
        store.tools = tools;
        Ok(store.tools.clone())
    })?
}

pub fn available(app: &AppHandle, access: &AgentAccess, url: &str) -> Vec<Tool> {
    let tools = list(app).unwrap_or_default();
    if validate(&tools).is_err() {
        return Vec::new();
    }
    tools.into_iter()
        .filter(|r| r.allowed(access, url))
        .filter(|r| r.kind != "flow" || flows::flow(app, &r.flow_id).is_some())
        .map(Recipe::into_tool)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recipe_library_round_trip_and_validation() {
        let tools = Store::default().tools;
        validate(&tools).unwrap();
        let saved = serde_json::to_string(&tools).unwrap();
        assert!(saved.contains("includeLinks"));
        assert_eq!(serde_json::from_str::<Vec<Recipe>>(&saved).unwrap(), tools);
        assert!(validate(&[tools[0].clone(), tools[0].clone()]).is_err());
        let mut item = tools[0].clone();
        assert_eq!(item.tool_name(), "custom_extract_clean_markdown");
        item.operation = "run_script".into();
        assert!(item.validate().is_err());
        item.operation = "text".into();
        item.name = "../invalid".into();
        assert!(item.validate().is_err());
    }

    #[test]
    fn recipes_enforce_scope_and_flow_access() {
        let mut item = Store::default().tools.remove(0);
        let mut access = AgentAccess { browser_data: true, ..AgentAccess::default() };
        item.site = "docs.example.org".into();
        let url = "https://docs.example.org/guide";
        assert!(item.allowed(&access, url));
        assert!(!item.allowed(&access, "https://docs.example.org.invalid/"));
        assert!(!item.allowed(&access, "ce://settings"));
        item.enabled = false;
        assert!(!item.allowed(&access, url));
        item.enabled = true;
        item.kind = "flow".into();
        item.operation = "run".into();
        item.flow_id = "saved".into();
        assert!(item.allowed(&access, url));
        access.read_only = true;
        assert!(!item.allowed(&access, url));
        access.read_only = false;
        access.browser_data = false;
        assert!(!item.allowed(&access, url));
        assert!(variables(&json!({"vars":{"a":false}})).is_err());
        assert_eq!(variables(&json!({"vars":{"a":"b"}})).unwrap()["a"], "b");
    }

    #[test]
    fn recipe_transforms_preserve_order_and_reject_invalid_input() {
        let mut item = Store::default().tools.remove(1);
        let lines = " z \na\nz\n\n";
        assert_eq!(item.transform(lines).unwrap(), "z\na");
        item.operation = "sort".into();
        assert_eq!(item.transform(lines).unwrap(), "a\nz\nz");
        item.operation = "filter".into();
        item.filter = "a".into();
        assert_eq!(item.transform(lines).unwrap(), "a");
        item.operation = "compact_json".into();
        assert_eq!(item.transform("[ 1, 2 ]").unwrap(), "[1,2]");
        item.operation = "pretty_json".into();
        assert!(item.transform("[1]").unwrap().contains('\n'));
        assert!(item.transform("bad").is_err());
        assert!(item.transform(&"a".repeat(64001)).is_err());
    }
}
