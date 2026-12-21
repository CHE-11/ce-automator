//! Converts recorded/agent flow steps into reusable, parameterized playbooks.

use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::AppHandle;

use crate::{ai, settings};

use super::assert::AssertionSpec;
use super::flows::{self, Flow, FlowStep, FlowTarget};
use super::{clip, extract, scrub};

const QUERY_PARAM_KEYS: &[&str] = &["q", "query", "search", "page", "filter"];

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct VariableSpec {
    pub name: String,
    pub label: String,
    pub kind: String,
    pub default_value: String,
    pub required: bool,
    pub description: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PlaybookDraft {
    pub run_id: u32,
    pub name: String,
    pub description: String,
    pub start_url: String,
    pub steps: Vec<FlowStep>,
    pub variable_specs: Vec<VariableSpec>,
    pub variables: BTreeMap<String, String>,
    pub assertions: Vec<AssertionSpec>,
    pub allow_password_autofill: bool,
}

fn same_target(a: &Option<FlowTarget>, b: &Option<FlowTarget>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => {
            if a == b {
                return true;
            }
            a.frame == b.frame
                && ((!a.test_id.is_empty() && a.test_id == b.test_id)
                    || (!a.css.is_empty() && a.css == b.css)
                    || (!a.xpath.is_empty() && a.xpath == b.xpath))
        }
        (None, None) => true,
        _ => false,
    }
}

fn is_single_placeholder(text: &str) -> bool {
    let trimmed = text.trim();
    trimmed.starts_with("{{")
        && trimmed.ends_with("}}")
        && trimmed.matches("{{").count() == 1
        && trimmed.matches("}}").count() == 1
}

fn sanitize_var_name(raw: &str, fallback: &str) -> String {
    let mut out = String::new();
    let mut last_underscore = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_underscore = false;
        } else if !last_underscore && !out.is_empty() {
            out.push('_');
            last_underscore = true;
        }
        if out.len() >= 32 {
            break;
        }
    }
    let trimmed = out.trim_matches('_').to_string();
    if trimmed.is_empty() {
        fallback.to_string()
    } else if trimmed.starts_with(|c: char| c.is_ascii_digit()) {
        format!("v_{trimmed}")
    } else {
        trimmed
    }
}

fn human_label(raw: &str, fallback: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        clip(trimmed, 48)
    }
}

fn target_hint(target: Option<&FlowTarget>, fallback: &str) -> (String, String) {
    let Some(target) = target else {
        return (fallback.to_string(), fallback.to_string());
    };
    let raw_label = [
        target.name.trim(),
        target.description.trim(),
        target.role.trim(),
        target.tag.trim(),
    ]
    .into_iter()
    .find(|s| !s.is_empty())
    .unwrap_or(fallback);
    let name = sanitize_var_name(raw_label, fallback);
    let label = human_label(raw_label, fallback);
    (name, label)
}

fn infer_text_kind(value: &str, target: Option<&FlowTarget>) -> String {
    let trimmed = value.trim();
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return "url".into();
    }
    if trimmed.len() == 10
        && trimmed.as_bytes()[4] == b'-'
        && trimmed.as_bytes()[7] == b'-'
        && trimmed[0..4].bytes().all(|b| b.is_ascii_digit())
        && trimmed[5..7].bytes().all(|b| b.is_ascii_digit())
        && trimmed[8..10].bytes().all(|b| b.is_ascii_digit())
    {
        return "date".into();
    }
    if target.is_some_and(|t| t.role == "spinbutton") {
        return "number".into();
    }
    "text".into()
}

struct VarCollector {
    specs: Vec<VariableSpec>,
    values: BTreeMap<String, String>,
    used_names: HashSet<String>,
    file_counter: usize,
}

impl VarCollector {
    fn new() -> Self {
        Self {
            specs: Vec::new(),
            values: BTreeMap::new(),
            used_names: HashSet::new(),
            file_counter: 0,
        }
    }

    fn alloc_name(&mut self, base: &str) -> String {
        let clean = sanitize_var_name(base, "var");
        if self.used_names.insert(clean.clone()) {
            return clean;
        }
        let mut idx = 2usize;
        loop {
            let candidate = format!("{clean}_{idx}");
            if self.used_names.insert(candidate.clone()) {
                return candidate;
            }
            idx += 1;
        }
    }

    fn add_var(
        &mut self,
        base_name: &str,
        label: String,
        kind: String,
        default_value: String,
        description: String,
    ) -> String {
        let name = self.alloc_name(base_name);
        self.values.insert(name.clone(), default_value.clone());
        self.specs.push(VariableSpec {
            name: name.clone(),
            label,
            kind,
            default_value,
            required: true,
            description,
        });
        name
    }

    fn add_file_var(&mut self, default_value: String, description: String) -> String {
        self.file_counter += 1;
        let base = format!("file_{}", self.file_counter);
        let name = self.alloc_name(&base);
        let file_name = std::path::Path::new(&default_value)
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .map(|s| format!("File ({s})"))
            .unwrap_or_else(|| format!("File {}", self.file_counter));
        self.values.insert(name.clone(), default_value.clone());
        self.specs.push(VariableSpec {
            name: name.clone(),
            label: file_name,
            kind: "file".into(),
            default_value,
            required: true,
            description,
        });
        name
    }
}

fn parameterize_url(raw_url: &str, collector: &mut VarCollector) -> String {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() || trimmed.contains("{{secret:") {
        return raw_url.to_string();
    }
    let (before_frag, frag) = match trimmed.split_once('#') {
        Some((head, tail)) => (head, Some(tail)),
        None => (trimmed, None),
    };
    let Some((base, query)) = before_frag.split_once('?') else {
        return raw_url.to_string();
    };
    if query.is_empty() {
        return raw_url.to_string();
    }

    let mut changed = false;
    let mut parts: Vec<String> = Vec::new();
    for segment in query.split('&') {
        if let Some((raw_key, raw_val)) = segment.split_once('=') {
            let decoded_key = url::form_urlencoded::parse(raw_key.as_bytes())
                .next()
                .map(|(k, _)| k.into_owned())
                .unwrap_or_else(|| raw_key.to_string());
            let lower_key = decoded_key.to_ascii_lowercase();
            if QUERY_PARAM_KEYS.contains(&lower_key.as_str())
                && !raw_val.is_empty()
                && !raw_val.contains("{{")
            {
                let decoded_val = url::form_urlencoded::parse(raw_val.as_bytes())
                    .next()
                    .map(|(v, _)| v.into_owned())
                    .unwrap_or_else(|| raw_val.to_string());
                let kind = if lower_key == "page" && decoded_val.chars().all(|c| c.is_ascii_digit())
                {
                    "number".to_string()
                } else {
                    "text".to_string()
                };
                let var_name = collector.add_var(
                    &lower_key,
                    format!("URL parameter `{decoded_key}`"),
                    kind,
                    decoded_val,
                    format!("Query parameter `{decoded_key}`"),
                );
                parts.push(format!("{raw_key}={{{{{var_name}}}}}"));
                changed = true;
                continue;
            }
        }
        parts.push(segment.to_string());
    }

    if !changed {
        return raw_url.to_string();
    }

    let mut out = format!("{base}?{}", parts.join("&"));
    if let Some(frag) = frag {
        out.push('#');
        out.push_str(frag);
    }
    out
}

fn clean_and_fold_steps(raw_steps: &[FlowStep]) -> Vec<FlowStep> {
    let mut without_detours: Vec<FlowStep> = Vec::with_capacity(raw_steps.len());
    let mut i = 0;
    while i < raw_steps.len() {
        if raw_steps[i].kind == "navigate"
            && raw_steps.get(i + 1).is_some_and(|next| next.kind == "back")
        {
            i += 2;
            continue;
        }
        without_detours.push(raw_steps[i].clone());
        i += 1;
    }

    let mut folded: Vec<FlowStep> = Vec::with_capacity(without_detours.len());
    for step in without_detours {
        if let Some(last) = folded.last_mut()
            && !step.disabled
            && !last.disabled
            && step.kind == "type"
            && last.kind == "type"
            && same_target(&last.target, &step.target)
        {
            last.text = step.text;
            if !step.note.is_empty() {
                last.note = step.note;
            }
            continue;
        }
        folded.push(step);
    }
    folded
}

fn default_name(run_id: u32, goal: &str) -> String {
    let first_line = goal
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    if first_line.is_empty() {
        if run_id > 0 {
            format!("Playbook #{run_id}")
        } else {
            "New Playbook".into()
        }
    } else {
        clip(first_line, 80)
    }
}

/// Deterministically cleans, folds, and parameterizes `raw_steps` into a `PlaybookDraft`.
pub fn build_draft(
    run_id: u32,
    goal: &str,
    start_url: &str,
    raw_steps: &[FlowStep],
    assertions: &[AssertionSpec],
) -> PlaybookDraft {
    let mut steps = clean_and_fold_steps(raw_steps);
    let mut collector = VarCollector::new();
    let parameterized_start = parameterize_url(start_url, &mut collector);
    let mut allow_password_autofill = false;

    for step in &mut steps {
        if step.kind == "autofillPassword" {
            allow_password_autofill = true;
        }
        if step.disabled {
            continue;
        }
        match step.kind.as_str() {
            "navigate" => {
                step.url = parameterize_url(&step.url, &mut collector);
            }
            "type" => {
                if !step.text.trim().is_empty()
                    && !step.text.contains("{{secret:")
                    && !is_single_placeholder(&step.text)
                {
                    let (base_name, label) = target_hint(step.target.as_ref(), "input");
                    let kind = infer_text_kind(&step.text, step.target.as_ref());
                    let desc = format!("Text typed into {label}");
                    let var_name =
                        collector.add_var(&base_name, label, kind, step.text.clone(), desc);
                    step.text = format!("{{{{{var_name}}}}}");
                }
            }
            "select" => {
                let (base_name, label) = target_hint(step.target.as_ref(), "option");
                for val in &mut step.values {
                    if !val.trim().is_empty()
                        && !val.contains("{{secret:")
                        && !is_single_placeholder(val)
                    {
                        let desc = format!("Option selected in {label}");
                        let var_name = collector.add_var(
                            &base_name,
                            label.clone(),
                            "text".into(),
                            val.clone(),
                            desc,
                        );
                        *val = format!("{{{{{var_name}}}}}");
                    }
                }
            }
            "upload" => {
                let (_, label) = target_hint(step.target.as_ref(), "upload");
                for val in &mut step.values {
                    if !val.trim().is_empty()
                        && !val.contains("{{secret:")
                        && !is_single_placeholder(val)
                    {
                        let desc = format!("File uploaded to {label}");
                        let var_name = collector.add_file_var(val.clone(), desc);
                        *val = format!("{{{{{var_name}}}}}");
                    }
                }
            }
            _ => {}
        }
    }

    PlaybookDraft {
        run_id,
        name: default_name(run_id, goal),
        description: clip(goal.trim(), 500),
        start_url: parameterized_start,
        steps,
        variable_specs: collector.specs,
        variables: collector.values,
        assertions: assertions.to_vec(),
        allow_password_autofill,
    }
}

/// Builds a `PlaybookDraft`, optionally asking AI to polish the name, description, and variable labels.
/// Falls back cleanly to `build_draft` if AI is disabled, unavailable, or fails.
pub fn build_draft_with_ai(
    app: &AppHandle,
    run_id: u32,
    goal: &str,
    start_url: &str,
    raw_steps: Vec<FlowStep>,
    assertions: Vec<AssertionSpec>,
    use_ai: bool,
) -> PlaybookDraft {
    let mut draft = build_draft(run_id, goal, start_url, &raw_steps, &assertions);
    if !use_ai {
        return draft;
    }
    let current = settings::get(app);
    if !ai::available(app, &current) {
        return draft;
    }

    let step_summary: Vec<String> = draft
        .steps
        .iter()
        .enumerate()
        .map(|(i, step)| format!("{}. {}", i + 1, flows::step_label(step, &draft.variables)))
        .collect();
    let vars_json = serde_json::to_string(&draft.variable_specs).unwrap_or_else(|_| "[]".into());
    let raw_prompt = format!(
        "Goal: {}\nStart URL: {}\nSteps:\n{}\n\nVariables:\n{}\n\nReturn JSON with improved human-readable metadata:\n{{\"name\": \"short title\", \"description\": \"1-2 sentence description\", \"variableSpecs\": [{{\"name\": \"exact_existing_name\", \"label\": \"Human Label\", \"description\": \"What this parameter controls\", \"kind\": \"text|url|number|date|secret|file\"}}]}}",
        clip(goal, 600),
        clip(&draft.start_url, 200),
        clip(&step_summary.join("\n"), 2000),
        clip(&vars_json, 1500),
    );
    let (prompt, _) = scrub::scrub_with_app(app, &raw_prompt);
    let system = "You polish browser automation playbook titles and parameter descriptions. Keep every variable `name` exact and never invent new secrets. Reply with JSON only.";

    let Ok(reply) = ai::complete(
        app,
        &current,
        &current.automation.agent_model,
        system,
        &prompt,
        true,
        Duration::from_secs(20),
    ) else {
        return draft;
    };

    let Ok(parsed) = serde_json::from_str::<Value>(extract::json_block(&reply)) else {
        return draft;
    };

    if let Some(name) = parsed
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        draft.name = clip(name, 120);
    }
    if let Some(desc) = parsed
        .get("description")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        draft.description = clip(desc, 2000);
    }
    if let Some(specs) = parsed.get("variableSpecs").and_then(Value::as_array) {
        for item in specs {
            let Some(name) = item.get("name").and_then(Value::as_str) else {
                continue;
            };
            let Some(existing) = draft.variable_specs.iter_mut().find(|v| v.name == name) else {
                continue;
            };
            if let Some(label) = item
                .get("label")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                existing.label = clip(label, 60);
            }
            if let Some(desc) = item
                .get("description")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                existing.description = clip(desc, 240);
            }
            if let Some(kind) = item.get("kind").and_then(Value::as_str).map(str::trim)
                && matches!(kind, "text" | "url" | "number" | "date" | "secret" | "file")
                && existing.kind != "file"
            {
                existing.kind = kind.to_string();
            }
        }
    }

    draft
}

/// Promotes a `PlaybookDraft` into a saved `Flow` via `flows::save`.
pub fn promote_draft(app: &AppHandle, draft: PlaybookDraft) -> Result<Flow, String> {
    let flow = Flow {
        id: String::new(),
        name: draft.name,
        description: draft.description,
        start_url: draft.start_url,
        steps: draft.steps,
        variables: draft.variables,
        variable_specs: draft.variable_specs,
        assertions: draft.assertions,
        allow_password_autofill: draft.allow_password_autofill,
        ..Flow::default()
    };
    flows::save(app, flow)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(name: &str, css: &str) -> Option<FlowTarget> {
        Some(FlowTarget {
            name: name.into(),
            css: css.into(),
            ..FlowTarget::default()
        })
    }

    #[test]
    fn folds_consecutive_type_and_drops_navigate_back() {
        let steps = vec![
            FlowStep {
                kind: "navigate".into(),
                url: "https://example.com/wrong".into(),
                ..FlowStep::default()
            },
            FlowStep {
                kind: "back".into(),
                ..FlowStep::default()
            },
            FlowStep {
                kind: "type".into(),
                target: target("Search", "#q"),
                text: "ru".into(),
                ..FlowStep::default()
            },
            FlowStep {
                kind: "type".into(),
                target: target("Search", "#q"),
                text: "rust lang".into(),
                ..FlowStep::default()
            },
            FlowStep {
                kind: "click".into(),
                target: target("Go", "#go"),
                ..FlowStep::default()
            },
        ];

        let draft = build_draft(7, "Search Rust", "https://example.com", &steps, &[]);
        assert_eq!(draft.steps.len(), 2);
        assert_eq!(draft.steps[0].kind, "type");
        assert_eq!(draft.steps[0].text, "{{search}}");
        assert_eq!(
            draft.variables.get("search").map(String::as_str),
            Some("rust lang")
        );
        assert_eq!(draft.steps[1].kind, "click");
    }

    #[test]
    fn skips_secrets_and_extracts_upload_and_query_vars() {
        let steps = vec![
            FlowStep {
                kind: "navigate".into(),
                url: "https://example.com/items?q=laptops&page=2&sort=asc".into(),
                ..FlowStep::default()
            },
            FlowStep {
                kind: "type".into(),
                target: target("Password", "#pw"),
                text: "{{secret:site-password}}".into(),
                ..FlowStep::default()
            },
            FlowStep {
                kind: "select".into(),
                target: target("Region", "#region"),
                values: vec!["US".into()],
                ..FlowStep::default()
            },
            FlowStep {
                kind: "upload".into(),
                target: target("Receipt", "#file"),
                values: vec![r"C:\Users\alice\receipt.pdf".into()],
                ..FlowStep::default()
            },
            FlowStep {
                kind: "autofillPassword".into(),
                target: target("Password", "#pw"),
                ..FlowStep::default()
            },
        ];

        let draft = build_draft(
            12,
            "Upload receipt",
            "https://example.com/?filter=recent",
            &steps,
            &[],
        );

        assert!(draft.allow_password_autofill);
        assert_eq!(draft.start_url, "https://example.com/?filter={{filter}}");
        assert_eq!(
            draft.variables.get("filter").map(String::as_str),
            Some("recent")
        );
        assert_eq!(
            draft.steps[0].url,
            "https://example.com/items?q={{q}}&page={{page}}&sort=asc"
        );
        assert_eq!(
            draft.variables.get("q").map(String::as_str),
            Some("laptops")
        );
        assert_eq!(draft.variables.get("page").map(String::as_str), Some("2"));

        // Secret placeholder is preserved verbatim and NOT put in variables/specs.
        assert_eq!(draft.steps[1].text, "{{secret:site-password}}");
        assert!(!draft.variables.values().any(|v| v.contains("secret:")));
        assert!(
            !draft
                .variable_specs
                .iter()
                .any(|s| s.name.contains("password"))
        );

        // Select parameterized.
        assert_eq!(draft.steps[2].values, vec!["{{region}}"]);
        assert_eq!(
            draft.variables.get("region").map(String::as_str),
            Some("US")
        );

        // Upload parameterized as kind: "file".
        assert_eq!(draft.steps[3].values, vec!["{{file_1}}"]);
        assert_eq!(
            draft.variables.get("file_1").map(String::as_str),
            Some(r"C:\Users\alice\receipt.pdf")
        );
        let file_spec = draft
            .variable_specs
            .iter()
            .find(|spec| spec.name == "file_1")
            .unwrap();
        assert_eq!(file_spec.kind, "file");
    }
}
