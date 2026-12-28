//! The tools the agent may call. Each one is registered with what it touches and a handler.

pub(crate) mod browser;
pub mod data;
mod download;
pub mod recipes;
mod desktop;
mod meta;
mod tabs;

use serde_json::{Value, json};
use tauri::AppHandle;

use crate::ai::{ToolCall, ToolSpec};
use crate::automation::driver;
use crate::automation::flows::{FlowStep, FlowTarget};
use crate::automation::policy::{self, Verdict};
use crate::automation::{audit_with_image, clip};
use crate::settings::AutomationSettings;

use super::runs::{
    self, AgentAccess, AgentArtifact, AgentNotice, current_tab, halted, push_step_meta, with_run,
};

/// What a tool does, which decides how many may run in one turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Only reads. Several may run in one turn.
    Read,
    /// Acts on a page. The turn ends after it, since the page may change.
    Page,
    /// Changes the run or browser data without touching the page.
    Meta,
}

pub struct Tool {
    pub spec: ToolSpec,
    pub kind: Kind,
    /// Refused on pages automation may not act on, such as the browser's own.
    pub on_page: bool,
    pub run: Box<dyn Fn(&mut Ctx, &Value) -> Result<Done, String> + Send + Sync>,
}

pub struct Ctx<'a> {
    pub app: &'a AppHandle,
    pub id: u32,
    pub auto: &'a AutomationSettings,
    pub window: &'a str,
    pub tab: u32,
    pub scale: f64,
    /// A screenshot to send with the result, in base64.
    pub image: Option<String>,
    /// Flow steps that repeat what the tool did.
    pub flow: Vec<FlowStep>,
    /// Pointer fractions for the live marker. Set by the tool, drawn after the step is stored.
    pub marker: Option<Marker>,
    pub download: Option<AgentNotice>,
    pub opened: Option<AgentNotice>,
    pub artifact: Option<AgentArtifact>,
    pub password_autofill: bool,
}

pub struct Marker {
    pub px: f64,
    pub py: f64,
    pub px2: Option<f64>,
    pub py2: Option<f64>,
}

pub enum Done {
    /// The label shows in the panel; a blank label adds no step. The detail goes to the model.
    Step {
        label: String,
        detail: String,
    },
    Finish(&'static str, String),
}

pub fn step(label: impl Into<String>, detail: impl Into<String>) -> Result<Done, String> {
    Ok(Done::Step {
        label: label.into(),
        detail: detail.into(),
    })
}

pub enum Outcome {
    Continue {
        result: String,
        image: Option<String>,
        page: bool,
    },
    Finish(&'static str, String),
}

fn object(properties: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": properties, "required": required })
}

fn reference() -> Value {
    json!({ "type": "integer", "description": "Element ref from the newest page state." })
}

fn tool(
    name: &'static str,
    description: &'static str,
    parameters: Value,
    kind: Kind,
    on_page: bool,
    run: fn(&mut Ctx, &Value) -> Result<Done, String>,
) -> Tool {
    Tool {
        spec: ToolSpec {
            name: name.into(),
            description: description.into(),
            parameters,
        },
        kind,
        on_page,
        run: Box::new(run),
    }
}

/// The tools a run may use with these settings and access. Helpers can't start helpers of
/// their own.
pub fn all(auto: &AutomationSettings, helper: bool, access: &AgentAccess) -> Vec<Tool> {
    let mut tools = browser::tools(auto);
    tools.extend(tabs::tools());
    tools.extend(data::tools(auto));
    tools.extend(meta::tools(auto, helper));
    if auto.desktop_control && !helper {
        tools.extend(desktop::tools());
    }
    tools.retain(|tool| permitted(&tool.spec.name, access));
    tools
}

/// Whether `access` lets a run use the tool called `name`.
fn permitted(name: &str, access: &AgentAccess) -> bool {
    if access.view_only
        && !matches!(
            name,
            "read_text"
                | "read_markdown"
                | "ocr"
                | "look"
                | "scroll"
                | "wait"
                | "update_plan"
                | "ask_user"
                | "done"
                | "fail"
        )
    {
        return false;
    }
    if access.read_only
        && !matches!(
            name,
            "read_text"
                | "read_markdown"
                | "ocr"
                | "look"
                | "scroll"
                | "back"
                | "wait"
                | "navigate"
                | "list_tabs"
                | "read_tab"
                | "switch_tab"
                | "open_tab"
                | "extract"
                | "crawl"
                | "read_console_network"
                | "search_history"
                | "bookmark_find"
                | "list_downloads"
                | "list_flows"
                | "recall"
                | "update_plan"
                | "ask_user"
                | "done"
                | "fail"
                | "delegate"
                | "wait_agents"
                | "list_windows"
                | "look_screen"
                | "read_screen"
        )
    {
        return false;
    }
    match name {
        "open_tab" | "switch_tab" | "list_tabs" | "read_tab" | "close_tab" => access.tabs,
        "search_history" | "bookmark_find" | "bookmark_add" | "list_downloads"
        | "list_flows" | "run_flow" => access.browser_data,
        "download_file" | "save_file" | "upload" => access.files,
        "copy_to_clipboard" => access.clipboard,
        "remember" | "recall" | "forget" => access.memory,
        "delegate" | "wait_agents" => access.helpers && access.tabs,
        "run_script" => access.scripts,
        "autofill_password" => access.password_autofill,
        "notify" => access.notifications,
        "navigate" => access.page_navigation,
        "crawl" => access.page_navigation && access.sites != "site",
        "look_screen" | "click_screen" | "drag_screen" | "type_screen" | "list_windows"
        | "read_screen" | "click_control" | "type_control" | "scroll_screen" | "key_screen"
        | "focus_window" => access.desktop,
        "open_program" => access.desktop && !access.allowed_programs.is_empty(),
        _ => true,
    }
}

/// Tools that read the current page without acting on it. A `site` run may only use them,
/// and the tools that act on pages, while its tab shows its own site.
const PAGE_READERS: &[&str] = &["read_text", "read_markdown", "ocr", "look", "wait"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_names_are_unique_and_gated() {
        let everything = AutomationSettings {
            agent_allow_script: true,
            ..AutomationSettings::default()
        };
        let open = AgentAccess {
            scripts: true,
            ..AgentAccess::default()
        };
        let tools = all(&everything, false, &open);
        let mut names: Vec<&str> = tools.iter().map(|tool| tool.spec.name.as_str()).collect();
        let count = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), count);
        assert!(names.contains(&"run_script"));
        assert!(names.contains(&"download_file"));
        assert!(names.contains(&"delegate"));
        let helper = all(&AutomationSettings::default(), true, &open);
        assert!(!helper.iter().any(|tool| tool.spec.name == "delegate"));
        assert!(!helper.iter().any(|tool| tool.spec.name == "run_script"));
        let forgetful = AutomationSettings {
            agent_memory: false,
            ..AutomationSettings::default()
        };
        assert!(
            !all(&forgetful, false, &open)
                .iter()
                .any(|tool| tool.spec.name == "remember")
        );
        let narrow = AgentAccess {
            sites: "site".into(),
            tabs: false,
            files: false,
            ..AgentAccess::default()
        };
        let narrow = all(&everything, false, &narrow);
        for name in [
            "open_tab",
            "download_file",
            "save_file",
            "upload",
            "crawl",
            "delegate",
            "run_script",
        ] {
            assert!(!narrow.iter().any(|tool| tool.spec.name == name), "{name}");
        }
        assert!(names.contains(&"drag"));
        assert!(!names.iter().any(|name| *name == "look_screen"));
        let desktop = AutomationSettings {
            desktop_control: true,
            ..everything
        };
        let with_screen = AgentAccess {
            desktop: true,
            ..open.clone()
        };
        let screen_tools = all(&desktop, false, &with_screen);
        assert!(
            screen_tools
                .iter()
                .any(|tool| tool.spec.name == "look_screen")
        );
        assert!(
            !screen_tools
                .iter()
                .any(|tool| tool.spec.name == "open_program")
        );
        let with_program = AgentAccess {
            desktop: true,
            allowed_programs: vec![crate::automation::desktop_programs::DesktopProgramRef {
                name: "Notepad".into(),
                exe: "notepad.exe".into(),
                path: r"C:\Windows\System32\notepad.exe".into(),
                ..Default::default()
            }],
            ..AgentAccess::default()
        };
        assert!(
            all(&desktop, false, &with_program)
                .iter()
                .any(|tool| tool.spec.name == "open_program")
        );
        assert!(screen_tools.iter().any(|tool| tool.spec.name == "drag"));
        let no_access = all(&desktop, false, &open);
        assert!(
            !no_access
                .iter()
                .any(|tool| tool.spec.name == "click_screen")
        );
        let stuck = AgentAccess {
            page_navigation: false,
            ..AgentAccess::default()
        };
        let stuck_tools = all(&desktop, false, &stuck);
        assert!(stuck_tools.iter().any(|tool| tool.spec.name == "click"));
        assert!(stuck_tools.iter().any(|tool| tool.spec.name == "back"));
        assert!(!stuck_tools.iter().any(|tool| tool.spec.name == "navigate"));
        assert!(!stuck_tools.iter().any(|tool| tool.spec.name == "crawl"));
        let helper = all(&desktop, true, &with_screen);
        assert!(!helper.iter().any(|tool| tool.spec.name == "look_screen"));
        assert!(
            !tools
                .iter()
                .any(|tool| tool.spec.name == "autofill_password")
        );
        let with_autofill = AgentAccess {
            password_autofill: true,
            ..open
        };
        let autofill_tools = all(&desktop, false, &with_autofill);
        assert!(
            autofill_tools
                .iter()
                .any(|tool| tool.spec.name == "autofill_password")
        );

        let ro_access = AgentAccess {
            read_only: true,
            scripts: true,
            desktop: true,
            password_autofill: true,
            ..AgentAccess::default()
        };
        let ro_tools = all(&desktop, false, &ro_access);
        let ro_names: Vec<&str> = ro_tools.iter().map(|tool| tool.spec.name.as_str()).collect();
        for allowed in [
            "read_text",
            "read_markdown",
            "ocr",
            "look",
            "scroll",
            "back",
            "wait",
            "navigate",
            "list_tabs",
            "read_tab",
            "switch_tab",
            "open_tab",
            "extract",
            "crawl",
            "read_console_network",
            "search_history",
            "bookmark_find",
            "list_downloads",
            "list_flows",
            "recall",
            "update_plan",
            "ask_user",
            "done",
            "fail",
            "delegate",
            "wait_agents",
            "list_windows",
            "look_screen",
            "read_screen",
        ] {
            assert!(
                ro_names.contains(&allowed),
                "expected read-only tool {allowed}"
            );
        }
        for blocked in [
            "click",
            "click_xy",
            "drag",
            "answer_dialog",
            "type",
            "press",
            "select",
            "hover",
            "upload",
            "autofill_password",
            "run_script",
            "close_tab",
            "run_flow",
            "bookmark_add",
            "download_file",
            "save_file",
            "copy_to_clipboard",
            "notify",
            "remember",
            "forget",
            "click_screen",
            "drag_screen",
            "type_screen",
            "click_control",
            "type_control",
            "scroll_screen",
            "key_screen",
            "focus_window",
            "open_program",
        ] {
            assert!(
                !ro_names.contains(&blocked),
                "expected mutating tool {blocked} to be blocked"
            );
        }

        let ro_no_nav = AgentAccess {
            read_only: true,
            page_navigation: false,
            tabs: false,
            ..AgentAccess::default()
        };
        let ro_no_nav_tools = all(&desktop, false, &ro_no_nav);
        let ro_no_nav_names: Vec<&str> = ro_no_nav_tools
            .iter()
            .map(|tool| tool.spec.name.as_str())
            .collect();
        assert!(!ro_no_nav_names.contains(&"navigate"));
        assert!(!ro_no_nav_names.contains(&"crawl"));
        assert!(!ro_no_nav_names.contains(&"open_tab"));
        assert!(!ro_no_nav_names.contains(&"delegate"));
        assert!(ro_no_nav_names.contains(&"read_text"));
        assert!(ro_no_nav_names.contains(&"scroll"));
    }
}

pub fn arg_u32(args: &Value, key: &str) -> Result<u32, String> {
    args.get(key)
        .and_then(|value| {
            value
                .as_u64()
                .or_else(|| value.as_f64().map(|n| n as u64))
                .or_else(|| {
                    value
                        .as_str()
                        .and_then(|s| s.trim().trim_matches(['[', ']']).parse().ok())
                })
        })
        .map(|value| value as u32)
        .ok_or_else(|| format!("Missing \"{key}\"."))
}

pub fn arg_str(args: &Value, key: &str) -> String {
    args.get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

pub fn arg_bool(args: &Value, key: &str, fallback: bool) -> bool {
    args.get(key).and_then(Value::as_bool).unwrap_or(fallback)
}

pub fn arg_f64(args: &Value, key: &str) -> Option<f64> {
    args.get(key).and_then(|value| {
        value
            .as_f64()
            .or_else(|| value.as_str().and_then(|s| s.parse().ok()))
    })
}

pub fn arg_list(args: &Value, key: &str) -> Vec<String> {
    match args.get(key) {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| item.as_str().map(String::from))
            .collect(),
        Some(Value::String(one)) => vec![one.clone()],
        _ => Vec::new(),
    }
}

pub fn element_label(info: &driver::ElementInfo, element: u32) -> String {
    if info.name.trim().is_empty() {
        format!("{} [{element}]", info.role)
    } else {
        format!("\"{}\"", clip(info.name.trim(), 60))
    }
}

/// How a flow finds this element again, described for AI healing.
pub fn flow_target(ctx: &Ctx, element: u32, label: &str) -> Option<FlowTarget> {
    let value = driver::locators_of(ctx.app, ctx.tab, element).ok()?;
    let mut target: FlowTarget = serde_json::from_value(value).ok()?;
    if target.description.trim().is_empty() {
        target.description = format!("the {} element", label.trim_matches('"'));
    }
    Some(target)
}

/// Runs one tool call and records it in the panel.
pub fn execute(
    app: &AppHandle,
    id: u32,
    auto: &AutomationSettings,
    window: &str,
    scale: f64,
    tools: &[Tool],
    call: &ToolCall,
) -> Outcome {
    if halted(id) {
        return Outcome::Finish("stopped", "Stopped.".into());
    }
    let name = call.name.as_str();
    let Some(tool) = tools.iter().find(|tool| tool.spec.name == name) else {
        let error = format!("There is no tool named \"{name}\".");
        push_step_meta(
            app,
            id,
            "error",
            &format!("{name} failed"),
            &error,
            "",
            name,
            None,
            None,
        );
        return Outcome::Continue {
            result: format!("Error: {error}"),
            image: None,
            page: false,
        };
    };
    let page = tool.kind == Kind::Page;
    let tab = current_tab(id).unwrap_or(0);
    let url = crate::tabs::tab_info(app, tab)
        .map(|info| info.url)
        .unwrap_or_default();
    let refusal = if crate::settings::get(app).ai_blocked(&url)
        && (tool.on_page || PAGE_READERS.contains(&name))
    {
        Some(crate::settings::AI_SITE_BLOCKED.into())
    } else if tool.on_page
        && let Verdict::Block(reason) = policy::page(auto, &url)
    {
        Some(reason)
    } else if tool.on_page || PAGE_READERS.contains(&name) {
        runs::site_allowed(id, &url)
            .err()
            .or_else(|| runs::hold_page(id, &url, false).err())
    } else {
        None
    };
    if let Some(reason) = refusal {
        push_step_meta(
            app,
            id,
            "blocked",
            &format!("{name} refused"),
            &reason,
            &url,
            name,
            None,
            None,
        );
        return Outcome::Continue {
            result: reason,
            image: None,
            page: false,
        };
    }
    let access = runs::access(id);
    let mut ctx = Ctx {
        app,
        id,
        auto,
        window,
        tab,
        scale,
        image: None,
        flow: Vec::new(),
        marker: None,
        download: None,
        opened: None,
        artifact: None,
        password_autofill: access.password_autofill,
    };
    match (tool.run)(&mut ctx, &call.arguments) {
        Ok(Done::Finish(status, text)) => Outcome::Finish(status, text),
        Ok(Done::Step { label, detail }) => {
            let flow_range = if !ctx.flow.is_empty() {
                with_run(id, |state| {
                    let flow_start = state.flow_steps.len() as u32;
                    for step in ctx.flow.drain(..) {
                        if state.flow_steps.len() < 500 {
                            state.flow_steps.push(step);
                        }
                    }
                    let flow_end = state.flow_steps.len() as u32;
                    (flow_end > flow_start).then_some((flow_start, flow_end))
                })
                .flatten()
            } else {
                None
            };
            if !label.is_empty() {
                let shown = if name == "read_screen" {
                    clip(&detail, 4_000)
                } else {
                    clip(&detail, 300)
                };
                push_step_meta(
                    app,
                    id,
                    if page { "action" } else { "tool" },
                    &label,
                    &shown,
                    &url,
                    name,
                    flow_range,
                    None,
                );
                if let Some(marker) = ctx.marker.take() {
                    runs::set_last_point(id, marker.px, marker.py, marker.px2, marker.py2);
                }
                if let Some(artifact) = ctx.artifact.take() {
                    runs::set_last_artifact(id, artifact);
                    runs::emit(app);
                }
                let image = ctx.image.as_deref().filter(|_| {
                    matches!(name, "look" | "look_screen")
                        && with_run(id, |state| !state.ephemeral_tab).unwrap_or(false)
                });
                audit_with_image(app, "agent", tab, name, &label, image);
            }
            if page {
                runs::set_page_result(app, id, ctx.download.take(), ctx.opened.take());
            }
            if halted(id) {
                Outcome::Finish("stopped", "Stopped.".into())
            } else {
                Outcome::Continue {
                    result: detail,
                    image: ctx.image,
                    page,
                }
            }
        }
        Err(error) => {
            if halted(id) || error == "Stopped." {
                return Outcome::Finish("stopped", "Stopped.".into());
            }
            push_step_meta(
                app,
                id,
                "error",
                &format!("{name} failed"),
                &error,
                &url,
                name,
                None,
                None,
            );
            Outcome::Continue {
                result: format!("Error: {error}"),
                image: None,
                page,
            }
        }
    }
}

/// Gate for the tool handlers.
pub fn gate(ctx: &Ctx, verdict: Verdict) -> Result<(), String> {
    runs::gate(ctx.app, ctx.id, verdict)
}

/// Refuses an address outside the site a `site` run is held to.
pub fn site_gate(ctx: &Ctx, url: &str) -> Result<(), String> {
    runs::site_allowed(ctx.id, url)
}

/// Refuses a different website while page navigation is off. Clicks on the current domain stay allowed.
pub fn page_gate(ctx: &Ctx, url: &str) -> Result<(), String> {
    runs::destination_allowed(ctx.id, url)
}

pub fn halt(ctx: &Ctx) -> Result<(), String> {
    runs::halt(ctx.id)
}
