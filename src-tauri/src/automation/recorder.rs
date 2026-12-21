//! Records what the user does in one tab as flow steps.
//! A script in the page posts each click, field value, choice and key press with a token.

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter};

use crate::{ai, settings, tabs};

use super::agent::memory::{self, MemoryItem};
use super::flows::{self, Flow, FlowStep, FlowTarget};
use super::{clip, driver, extract, now_ms, scrub};

const SCRIPT: &str = include_str!("recorder.js");
const LOCATORS: &str = include_str!("locators.js");
const MAX_STEPS: usize = 500;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowRecording {
    pub tab_id: u32,
    pub steps: Vec<FlowStep>,
    pub started: u64,
    /// Flow the steps are added to when saved. Empty saves a new flow.
    pub flow_id: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AgentDemoState {
    pub tab_id: u32,
    pub goal: String,
    pub site: String,
    pub steps: Vec<FlowStep>,
    pub started: u64,
    /// `tab`, `tabs`, `browser`, or `desktop`.
    pub scope: String,
    /// Pages this demonstration is watching. Empty for a desktop demonstration.
    pub tab_ids: Vec<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DemoDistillOptions {
    pub save_skill: bool,
    pub save_gold_trajectory: bool,
    pub save_flow: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DistilledDemo {
    pub skill: Option<MemoryItem>,
    pub trajectory_id: Option<String>,
    pub flow: Option<Flow>,
    pub summary: String,
    pub step_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum RecordMode {
    Flow,
    Demonstration { goal: String, site: String },
}

struct WatchedTab {
    tab: u32,
    script: Option<String>,
}

struct Recording {
    tab: u32,
    token: String,
    start_url: String,
    script: Option<String>,
    steps: Vec<FlowStep>,
    started: u64,
    flow_id: String,
    mode: RecordMode,
    /// The page script posted that it is listening.
    attached: bool,
    /// `tab`, `tabs`, `browser`, `desktop`, or empty for a flow recording.
    scope: String,
    /// Extra pages besides `tab`. A browser demonstration grows this as tabs open.
    watch: Vec<WatchedTab>,
}

fn state() -> &'static Mutex<Option<Recording>> {
    static STATE: OnceLock<Mutex<Option<Recording>>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(None))
}

fn demo_state_of(recording: &Recording) -> Option<AgentDemoState> {
    match &recording.mode {
        RecordMode::Demonstration { goal, site } => Some(AgentDemoState {
            tab_id: recording.tab,
            goal: goal.clone(),
            site: site.clone(),
            steps: recording.steps.clone(),
            started: recording.started,
            scope: recording.scope.clone(),
            tab_ids: watched_ids(recording),
        }),
        RecordMode::Flow => None,
    }
}

pub fn current() -> Option<FlowRecording> {
    state()
        .lock()
        .expect("recorder lock")
        .as_ref()
        .and_then(|recording| match recording.mode {
            RecordMode::Flow => Some(FlowRecording {
                tab_id: recording.tab,
                steps: recording.steps.clone(),
                started: recording.started,
                flow_id: recording.flow_id.clone(),
            }),
            RecordMode::Demonstration { .. } => None,
        })
}

pub fn current_demonstration() -> Option<AgentDemoState> {
    state()
        .lock()
        .expect("recorder lock")
        .as_ref()
        .and_then(demo_state_of)
}

fn emit_demo(app: &AppHandle) {
    let _ = app.emit("agent-demo-changed", current_demonstration());
}

pub fn recording_tab() -> Option<u32> {
    state()
        .lock()
        .expect("recorder lock")
        .as_ref()
        .map(|recording| recording.tab)
}

fn script(token: &str) -> String {
    format!(
        "(function () {{\n{LOCATORS}\n{}\n}})();",
        SCRIPT.replace("__CE_RECORD_TOKEN__", token)
    )
}

fn new_token() -> String {
    let mut raw = [0u8; 16];
    rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut raw);
    raw.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Starts recording in `tab`. A recording in another tab is saved first. With `flow_id`, saving
/// adds the steps to the end of that flow instead of making a new one.
pub fn start(app: &AppHandle, tab: u32, flow_id: Option<&str>) -> Result<(), String> {
    let info = tabs::tab_info(app, tab).ok_or("That tab is closed.")?;
    let flow_id = flow_id.map(str::trim).unwrap_or_default().to_string();
    if !flow_id.is_empty() && flows::flow(app, &flow_id).is_none() {
        return Err("That flow no longer exists.".into());
    }
    if !info.url.starts_with("http://")
        && !info.url.starts_with("https://")
        && !info.url.starts_with("file:")
    {
        return Err("Open a web page to record a flow.".into());
    }
    if recording_tab().is_some() {
        if current_demonstration().is_some() {
            return Err("Stop the active demonstration before recording a flow.".into());
        }
        stop(app, true)?;
    }
    let token = new_token();
    let source = script(&token);
    let identifier = driver::cdp(
        app,
        tab,
        "Page.addScriptToEvaluateOnNewDocument",
        json!({ "source": source }),
    )
    .ok()
    .and_then(|value| {
        value
            .get("identifier")
            .and_then(Value::as_str)
            .map(String::from)
    });
    *state().lock().expect("recorder lock") = Some(Recording {
        tab,
        token: token.clone(),
        start_url: info.url.clone(),
        script: identifier,
        steps: Vec::new(),
        started: now_ms(),
        flow_id,
        mode: RecordMode::Flow,
        attached: false,
        scope: String::new(),
        watch: Vec::new(),
    });
    driver::evaluate_main(app, tab, &source).map_err(|error| {
        *state().lock().expect("recorder lock") = None;
        error
    })?;
    flows::emit(app);
    if let Err(error) = super::panel::show_automations(app, &info.window) {
        eprintln!("automations panel: {error}");
    }
    watch_attach(token);
    Ok(())
}

/// The page has a couple of seconds to say the recorder is listening. Remote pages hide
/// `chrome.webview`, so a script that misses `__ceHost` would otherwise record nothing.
fn watch_attach(token: String) {
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(5));
        let missing = state().lock().ok().is_some_and(|guard| {
            guard
                .as_ref()
                .is_some_and(|recording| recording.token == token && !recording.attached)
        });
        if missing {
            crate::system::toast("Recording", "Recording could not attach to this page.", "");
        }
    });
}

/// Ends the recording. With `save` and at least one step, stores the steps and returns the id of
/// the flow that holds them.
pub fn stop(app: &AppHandle, save: bool) -> Result<Option<String>, String> {
    let Some((tab, token, script, is_demo)) =
        state()
            .lock()
            .expect("recorder lock")
            .as_ref()
            .map(|recording| {
                (
                    recording.tab,
                    recording.token.clone(),
                    recording.script.clone(),
                    matches!(recording.mode, RecordMode::Demonstration { .. }),
                )
            })
    else {
        return Ok(None);
    };
    if is_demo {
        return Ok(None);
    }
    detach_page_recorder(app, tab, &token, script.as_deref());
    let Some(recording) = state().lock().expect("recorder lock").take() else {
        return Ok(None);
    };
    let steps = recording.steps;
    flows::emit(app);
    if !save || steps.is_empty() {
        return Ok(None);
    }
    let existing = if recording.flow_id.is_empty() {
        None
    } else {
        flows::flow(app, &recording.flow_id)
    };
    if let Some(mut flow) = existing {
        if flow.start_url.trim().is_empty() {
            flow.start_url = recording.start_url;
        }
        flow.steps.extend(steps);
        let saved = flows::save(app, flow)?;
        return Ok(Some(saved.id));
    }
    let host = url::Url::parse(&recording.start_url)
        .ok()
        .and_then(|url| {
            url.host_str()
                .map(|host| host.trim_start_matches("www.").to_string())
        })
        .unwrap_or_else(|| "page".into());
    let flow = Flow {
        name: format!("Recorded on {host}"),
        start_url: recording.start_url,
        steps,
        ..Flow::default()
    };
    let saved = flows::save(app, flow)?;
    Ok(Some(saved.id))
}

fn detach_page_recorder(app: &AppHandle, tab: u32, token: &str, script: Option<&str>) {
    if tabs::tab_info(app, tab).is_some() {
        if let Some(identifier) = script {
            let _ = driver::cdp(
                app,
                tab,
                "Page.removeScriptToEvaluateOnNewDocument",
                json!({ "identifier": identifier }),
            );
        }
        let _ = driver::evaluate_main(
            app,
            tab,
            &format!("window.dispatchEvent(new Event('ce-record-stop-{token}'))"),
        );
        thread::sleep(Duration::from_millis(200));
    }
}

pub fn start_demonstration(
    app: &AppHandle,
    tab: u32,
    goal: &str,
    scope: &str,
    tab_ids: &[u32],
) -> Result<AgentDemoState, String> {
    let scope = match scope {
        "tabs" | "browser" | "desktop" => scope.to_string(),
        _ => "tab".into(),
    };
    let goal = clip(goal.trim(), 400);
    if goal.is_empty() {
        return Err("Enter a goal for this demonstration.".into());
    }
    if recording_tab().is_some() {
        if current_demonstration().is_some() {
            return Err("A demonstration is already being recorded.".into());
        }
        stop(app, true)?;
    }

    let pages = demonstration_tabs(app, &scope, tab, tab_ids)?;
    let primary = pages.first().copied().unwrap_or(0);
    let info = if primary == 0 {
        None
    } else {
        Some(tabs::tab_info(app, primary).ok_or("That tab is closed.")?)
    };
    let site = if scope == "desktop" {
        "desktop".into()
    } else if scope == "browser" || pages.len() > 1 {
        "browser".into()
    } else {
        info.as_ref()
            .map(|info| settings::sleep_site_key(&info.url))
            .unwrap_or_default()
    };
    let token = new_token();
    let source = script(&token);
    let started = now_ms();
    *state().lock().expect("recorder lock") = Some(Recording {
        tab: primary,
        token: token.clone(),
        start_url: info
            .as_ref()
            .map(|info| info.url.clone())
            .unwrap_or_default(),
        script: None,
        steps: Vec::new(),
        started,
        flow_id: String::new(),
        mode: RecordMode::Demonstration {
            goal: goal.clone(),
            site: site.clone(),
        },
        attached: scope == "desktop",
        scope: scope.clone(),
        watch: Vec::new(),
    });
    let mut primary_error = None;
    for page in &pages {
        match attach_page(app, *page, &source) {
            Ok(identifier) => {
                let mut guard = state().lock().expect("recorder lock");
                let Some(recording) = guard.as_mut() else {
                    break;
                };
                if *page == primary {
                    recording.script = identifier.clone();
                }
                recording.watch.push(WatchedTab {
                    tab: *page,
                    script: identifier,
                });
            }
            Err(error) if *page == primary && scope != "desktop" => {
                primary_error = Some(error);
                break;
            }
            Err(_) => {}
        }
    }
    let attached = state()
        .lock()
        .expect("recorder lock")
        .as_ref()
        .is_some_and(|recording| !recording.watch.is_empty());
    if primary_error.is_some() || (scope != "desktop" && !attached) {
        let watch = state()
            .lock()
            .expect("recorder lock")
            .take()
            .map(|recording| recording.watch);
        if let Some(watch) = watch {
            for item in watch {
                detach_page_recorder(app, item.tab, &token, item.script.as_deref());
            }
        }
        return Err(
            primary_error.unwrap_or_else(|| "Open a web page to record a demonstration.".into())
        );
    }
    if scope == "desktop" {
        if let Err(error) = super::desktop_teach::start(app.clone()) {
            *state().lock().expect("recorder lock") = None;
            return Err(error);
        }
    }
    let demo_state = current_demonstration().ok_or("The demonstration did not start.")?;
    let _ = app.emit("agent-demo-changed", Some(&demo_state));
    if scope != "desktop" {
        watch_attach(token);
    }
    Ok(demo_state)
}

fn demonstration_tabs(
    app: &AppHandle,
    scope: &str,
    tab: u32,
    tab_ids: &[u32],
) -> Result<Vec<u32>, String> {
    if scope == "desktop" {
        return Ok(Vec::new());
    }
    let anchor =
        tabs::tab_info(app, tab).or_else(|| tab_ids.iter().find_map(|id| tabs::tab_info(app, *id)));
    let Some(anchor) = anchor else {
        return Err("Open a web page to record a demonstration.".into());
    };
    let wanted: Vec<u32> = if scope == "browser" {
        tabs::snapshot(app)
            .tabs
            .into_iter()
            .filter(|info| info.window == anchor.window)
            .map(|info| info.id)
            .collect()
    } else if scope == "tabs" {
        let mut ids = tab_ids.to_vec();
        if ids.is_empty() {
            ids.push(tab);
        }
        ids
    } else {
        vec![tab]
    };
    let mut pages = Vec::new();
    for id in wanted {
        let Some(info) = tabs::tab_info(app, id) else {
            continue;
        };
        if !teachable_page(app, &info) {
            continue;
        }
        if !pages.contains(&id) {
            pages.push(id);
        }
    }
    if pages.is_empty() {
        Err("Open a web page to record a demonstration.".into())
    } else {
        Ok(pages)
    }
}

fn teachable_page(app: &AppHandle, info: &tabs::TabInfo) -> bool {
    if info.ephemeral || settings::get(app).ai_blocked(&info.url) {
        return false;
    }
    info.url.starts_with("http://")
        || info.url.starts_with("https://")
        || info.url.starts_with("file:")
}

fn attach_page(app: &AppHandle, tab: u32, source: &str) -> Result<Option<String>, String> {
    let identifier = driver::cdp(
        app,
        tab,
        "Page.addScriptToEvaluateOnNewDocument",
        json!({ "source": source }),
    )
    .ok()
    .and_then(|value| {
        value
            .get("identifier")
            .and_then(Value::as_str)
            .map(String::from)
    });
    driver::evaluate_main(app, tab, source)?;
    Ok(identifier)
}

fn watched_ids(recording: &Recording) -> Vec<u32> {
    let mut ids = Vec::new();
    if recording.tab != 0 {
        ids.push(recording.tab);
    }
    for item in &recording.watch {
        if !ids.contains(&item.tab) {
            ids.push(item.tab);
        }
    }
    ids
}

fn watches_tab(recording: &Recording, tab: u32) -> bool {
    recording.tab == tab || recording.watch.iter().any(|item| item.tab == tab)
}

/// A page finished loading. A whole-browser demonstration starts watching new web tabs.
pub fn on_page_ready(app: &AppHandle, tab: u32) {
    let Some(info) = tabs::tab_info(app, tab) else {
        return;
    };
    let token = {
        let guard = state().lock().expect("recorder lock");
        let Some(recording) = guard.as_ref() else {
            return;
        };
        if recording.scope != "browser"
            || watches_tab(recording, tab)
            || !teachable_page(app, &info)
        {
            return;
        }
        recording.token.clone()
    };
    let source = script(&token);
    let Ok(identifier) = attach_page(app, tab, &source) else {
        return;
    };
    {
        let mut guard = state().lock().expect("recorder lock");
        let Some(recording) = guard.as_mut() else {
            return;
        };
        if recording.scope == "browser" && recording.token == token && !watches_tab(recording, tab)
        {
            if recording.tab == 0 {
                recording.tab = tab;
                recording.start_url = info.url;
            }
            recording.watch.push(WatchedTab {
                tab,
                script: identifier,
            });
        }
    }
    emit_demo(app);
}

/// A click or key from the desktop watcher.
pub fn note_desktop(app: &AppHandle, step: FlowStep) {
    if step.kind.is_empty() {
        return;
    }
    let changed = {
        let mut guard = state().lock().expect("recorder lock");
        let Some(recording) = guard.as_mut() else {
            return;
        };
        if recording.scope != "desktop" {
            return;
        }
        push(&mut recording.steps, step)
    };
    if changed {
        emit_demo(app);
    }
}

fn scrub_target(app: &AppHandle, target: &mut FlowTarget) {
    target.name = scrub::scrub_with_app(app, &target.name).0;
    target.text = scrub::scrub_with_app(app, &target.text).0;
    target.description = scrub::scrub_with_app(app, &target.description).0;
}

fn scrub_flow_step(app: &AppHandle, step: &mut FlowStep) {
    step.url = scrub::scrub_with_app(app, &step.url).0;
    step.text = scrub::scrub_with_app(app, &step.text).0;
    step.note = scrub::scrub_with_app(app, &step.note).0;
    step.prompt = scrub::scrub_with_app(app, &step.prompt).0;
    step.keys = scrub::scrub_with_app(app, &step.keys).0;
    for value in &mut step.values {
        *value = scrub::scrub_with_app(app, value).0;
    }
    if let Some(target) = step.target.as_mut() {
        scrub_target(app, target);
    }
    if let Some(to) = step.to.as_mut() {
        scrub_target(app, to);
    }
}

fn is_password_step(step: &FlowStep) -> bool {
    if matches!(step.kind.as_str(), "autofillPassword" | "autofill_password") {
        return true;
    }
    let lower_text = step.text.to_ascii_lowercase();
    let lower_note = step.note.to_ascii_lowercase();
    lower_text.contains("{{secret:")
        || (lower_note.contains("password") && lower_note.contains("secret"))
}

pub fn distill_steps_deterministic(goal: &str, site: &str, steps: &[FlowStep]) -> String {
    let (clean_goal, _) = scrub::scrub_text(goal.trim(), &[]);
    let (clean_site, _) = scrub::scrub_text(site.trim(), &[]);
    let mut lines = Vec::new();
    if !clean_goal.is_empty() {
        if clean_site.is_empty() {
            lines.push(format!("Goal: {clean_goal}"));
        } else {
            lines.push(format!("Goal: {clean_goal} ({clean_site})"));
        }
    }
    let empty_vars = BTreeMap::new();
    let mut num = 1usize;
    for step in steps {
        if step.disabled {
            continue;
        }
        let raw_line = if is_password_step(step) {
            let target = step
                .target
                .as_ref()
                .map(|t| {
                    if !t.description.trim().is_empty() {
                        t.description.trim().to_string()
                    } else if !t.name.trim().is_empty() {
                        t.name.trim().to_string()
                    } else {
                        "password field".to_string()
                    }
                })
                .unwrap_or_else(|| "password field".to_string());
            format!("Fill password into {target} [REDACTED_PASSWORD]")
        } else {
            flows::step_label(step, &empty_vars)
        };
        let (clean_line, _) = scrub::scrub_text(&raw_line, &[]);
        lines.push(format!("{num}. {clean_line}"));
        num += 1;
    }
    clip(&lines.join("\n"), 950)
}

pub fn stop_demonstration(
    app: &AppHandle,
    options: DemoDistillOptions,
) -> Result<Option<DistilledDemo>, String> {
    let Some((tab, token, script, is_demo)) =
        state()
            .lock()
            .expect("recorder lock")
            .as_ref()
            .map(|recording| {
                (
                    recording.tab,
                    recording.token.clone(),
                    recording.script.clone(),
                    matches!(recording.mode, RecordMode::Demonstration { .. }),
                )
            })
    else {
        return Ok(None);
    };
    if !is_demo {
        return Ok(None);
    }
    super::desktop_teach::stop();
    detach_page_recorder(app, tab, &token, script.as_deref());
    let extra: Vec<(u32, Option<String>)> = state()
        .lock()
        .expect("recorder lock")
        .as_ref()
        .map(|recording| {
            recording
                .watch
                .iter()
                .filter(|item| item.tab != tab)
                .map(|item| (item.tab, item.script.clone()))
                .collect()
        })
        .unwrap_or_default();
    for (extra_tab, extra_script) in extra {
        detach_page_recorder(app, extra_tab, &token, extra_script.as_deref());
    }
    let Some(recording) = state().lock().expect("recorder lock").take() else {
        return Ok(None);
    };
    let _ = app.emit("agent-demo-changed", None::<AgentDemoState>);

    let RecordMode::Demonstration { goal, site } = recording.mode else {
        return Ok(None);
    };
    let mut steps = recording.steps;
    if steps.is_empty()
        || (!options.save_skill && !options.save_gold_trajectory && !options.save_flow)
    {
        return Ok(None);
    }

    let (clean_goal, _) = scrub::scrub_with_app(app, &goal);
    let (clean_start_url, _) = scrub::scrub_with_app(app, &recording.start_url);
    for step in &mut steps {
        scrub_flow_step(app, step);
    }
    let step_count = steps.len();

    let fallback_summary = distill_steps_deterministic(&clean_goal, &site, &steps);
    let mut summary = fallback_summary.clone();

    let current_settings = settings::get(app);
    if !current_settings.ai_blocked(&clean_start_url) && ai::available(app, &current_settings) {
        let system = "You distill a user's recorded browser demonstration into a concise reusable skill procedure. Never include passwords, tokens, or secrets. Reply with JSON: {\"summary\": \"...\"}.";
        let prompt = format!(
            "Distill these recorded steps into a concise, actionable skill procedure (max 800 chars):\n{fallback_summary}"
        );
        if let Ok(reply) = ai::complete(
            app,
            &current_settings,
            &current_settings.automation.agent_model,
            system,
            &prompt,
            true,
            Duration::from_secs(20),
        ) && let Ok(parsed) = serde_json::from_str::<Value>(extract::json_block(&reply))
            && let Some(ai_summary) = parsed
                .get("summary")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|text| !text.is_empty())
        {
            let (clean_ai, _) = scrub::scrub_with_app(app, ai_summary);
            if !clean_ai.trim().is_empty() {
                summary = clip(clean_ai.trim(), 950);
            }
        }
    }

    let skill = if options.save_skill {
        Some(memory::save(
            app,
            MemoryItem {
                category: "skill".into(),
                source: "demo".into(),
                trigger: clean_goal.clone(),
                site: site.clone(),
                source_url: clean_start_url.clone(),
                text: summary.clone(),
                ..MemoryItem::default()
            },
        )?)
    } else {
        None
    };

    let trajectory_id = if options.save_gold_trajectory {
        Some(super::agent::training::save_demo_trajectory(
            app,
            &clean_goal,
            &clean_start_url,
            &steps,
        )?)
    } else {
        None
    };

    let flow = if options.save_flow {
        let saved = flows::save(
            app,
            Flow {
                name: format!("Demo: {}", clip(&clean_goal, 60)),
                description: clip(&summary, 300),
                start_url: clean_start_url,
                steps,
                ..Flow::default()
            },
        )?;
        Some(saved)
    } else {
        None
    };

    Ok(Some(DistilledDemo {
        skill,
        trajectory_id,
        flow,
        summary,
        step_count,
    }))
}

/// Starts or stops recording from a shortcut. Stopping saves and opens the flow.
pub fn toggle(app: &AppHandle, tab: u32) -> Result<(), String> {
    let handle = app.clone();
    thread::spawn(move || {
        let result = if recording_tab().is_some() {
            stop(&handle, true).and_then(|saved| match saved {
                Some(id) => flows::open_page(
                    &handle,
                    &tabs::focused_window(&handle),
                    Some(&format!("flow={id}")),
                ),
                None => Ok(()),
            })
        } else {
            start(&handle, tab, None)
        };
        if let Err(error) = result {
            crate::system::toast("Recording", &error, "");
        }
    });
    Ok(())
}

/// A step posted by the page script. Messages without the recording's token are ignored.
pub fn on_message(app: &AppHandle, tab: u32, message: &Value) {
    let token = message.get("token").and_then(Value::as_str).unwrap_or("");
    if message.get("ready").and_then(Value::as_bool) == Some(true) {
        let mut guard = state().lock().expect("recorder lock");
        if let Some(recording) = guard.as_mut() {
            if watches_tab(recording, tab) && recording.token == token {
                recording.attached = true;
            }
        }
        return;
    }
    let Some(raw) = message.get("step") else {
        return;
    };
    let step = parse_step(raw);
    let changed = {
        let mut guard = state().lock().expect("recorder lock");
        let Some(recording) = guard.as_mut() else {
            return;
        };
        if !watches_tab(recording, tab) || recording.token != token || step.kind.is_empty() {
            return;
        }
        if push(&mut recording.steps, step) {
            Some(matches!(recording.mode, RecordMode::Demonstration { .. }))
        } else {
            None
        }
    };
    match changed {
        Some(true) => emit_demo(app),
        Some(false) => flows::emit(app),
        None => {}
    }
}

/// Drops a recorded step before the recording is saved.
pub fn remove_step(app: &AppHandle, index: usize) -> Result<(), String> {
    let is_demo = {
        let mut guard = state().lock().expect("recorder lock");
        let recording = guard.as_mut().ok_or("Nothing is being recorded.")?;
        if index >= recording.steps.len() {
            return Err("That step is no longer in the recording.".into());
        }
        recording.steps.remove(index);
        matches!(recording.mode, RecordMode::Demonstration { .. })
    };
    if is_demo {
        emit_demo(app);
    } else {
        flows::emit(app);
    }
    Ok(())
}

/// The user loaded an address from the address bar in the recording tab.
pub fn note_navigate(app: &AppHandle, tab: u32, url: &str) {
    let changed = {
        let mut guard = state().lock().expect("recorder lock");
        let Some(recording) = guard
            .as_mut()
            .filter(|recording| watches_tab(recording, tab))
        else {
            return;
        };
        let step = FlowStep {
            kind: "navigate".into(),
            url: url.to_string(),
            ..flows::new_step()
        };
        if push(&mut recording.steps, step) {
            Some(matches!(recording.mode, RecordMode::Demonstration { .. }))
        } else {
            None
        }
    };
    match changed {
        Some(true) => emit_demo(app),
        Some(false) => flows::emit(app),
        None => {}
    }
}

pub fn tab_closed(app: &AppHandle, tab: u32) {
    let end_demo = {
        let mut guard = state().lock().expect("recorder lock");
        let Some(recording) = guard.as_mut() else {
            return;
        };
        if !watches_tab(recording, tab) {
            return;
        }
        let demo = matches!(recording.mode, RecordMode::Demonstration { .. });
        if !demo {
            drop(guard);
            let handle = app.clone();
            thread::spawn(move || {
                let _ = stop(&handle, true);
            });
            return;
        }
        recording.watch.retain(|item| item.tab != tab);
        if recording.tab == tab {
            recording.tab = recording.watch.first().map(|item| item.tab).unwrap_or(0);
        }
        recording.scope != "desktop" && recording.tab == 0 && recording.watch.is_empty()
    };
    if end_demo {
        super::desktop_teach::stop();
        let _ = state().lock().expect("recorder lock").take();
        let _ = app.emit("agent-demo-changed", None::<AgentDemoState>);
    } else {
        emit_demo(app);
    }
}

fn parse_step(raw: &Value) -> FlowStep {
    let text = |key: &str| {
        raw.get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let target = raw.get("target").and_then(target_of);
    let to = raw.get("to").and_then(target_of);
    let kind = match text("kind").as_str() {
        kind @ ("click" | "type" | "press" | "select" | "upload" | "drag") => kind.to_string(),
        _ => String::new(),
    };
    let number = |key: &str| {
        raw.get(key).and_then(|value| {
            value
                .as_f64()
                .or_else(|| value.as_i64().map(|item| item as f64))
        })
    };
    FlowStep {
        kind,
        target,
        text: clip(&text("text"), 4000),
        keys: clip(&text("keys"), 60),
        values: raw
            .get("values")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|item| clip(item, 400))
                    .take(50)
                    .collect()
            })
            .unwrap_or_default(),
        note: clip(&text("note"), 300),
        clicks: raw.get("clicks").and_then(Value::as_u64).unwrap_or(0) as u8,
        x: number("x"),
        y: number("y"),
        to,
        to_x: number("toX"),
        to_y: number("toY"),
        ..flows::new_step()
    }
}

fn target_of(value: &Value) -> Option<FlowTarget> {
    if !value.is_object() {
        return None;
    }
    let field = |key: &str| clip(value.get(key).and_then(Value::as_str).unwrap_or(""), 400);
    Some(FlowTarget {
        role: field("role"),
        name: field("name"),
        text: field("text"),
        test_id: field("testId"),
        css: field("css"),
        xpath: field("xpath"),
        tag: field("tag"),
        description: field("description"),
        frame: field("frame"),
    })
}

fn same_target(a: &Option<FlowTarget>, b: &Option<FlowTarget>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.css == b.css && a.xpath == b.xpath,
        _ => false,
    }
}

/// Adds a step, folding repeats: later typing into the same field replaces the earlier value.
fn push(steps: &mut Vec<FlowStep>, step: FlowStep) -> bool {
    if let Some(last) = steps.last_mut() {
        if step.kind == "type" && last.kind == "type" && same_target(&last.target, &step.target) {
            last.text = step.text;
            return true;
        }
        if step.kind == "navigate" && last.kind == "navigate" {
            last.url = step.url;
            return true;
        }
        if step.clicks >= 2 && last.kind == "click" && same_target(&last.target, &step.target) {
            last.clicks = 2;
            return true;
        }
    }
    if steps.len() >= MAX_STEPS {
        return false;
    }
    steps.push(step);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_folds_into_one_step() {
        let target = Some(FlowTarget {
            css: "#q".into(),
            ..FlowTarget::default()
        });
        let mut steps = Vec::new();
        push(
            &mut steps,
            FlowStep {
                kind: "type".into(),
                target: target.clone(),
                text: "a".into(),
                ..flows::new_step()
            },
        );
        push(
            &mut steps,
            FlowStep {
                kind: "type".into(),
                target,
                text: "abc".into(),
                ..flows::new_step()
            },
        );
        push(
            &mut steps,
            FlowStep {
                kind: "press".into(),
                keys: "Enter".into(),
                ..flows::new_step()
            },
        );
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[0].text, "abc");
    }

    #[test]
    fn script_is_scoped() {
        let source = script("abc");
        assert!(source.starts_with("(function () {"));
        assert!(source.contains("\"abc\""));
        assert!(source.contains("__ceHost"));
        assert!(!source.contains("__CE_RECORD_TOKEN__"));
    }

    #[test]
    fn distill_steps_deterministic_numbers_steps_and_redacts_secrets() {
        let steps = vec![
            FlowStep {
                kind: "navigate".into(),
                url: "https://example.com/login?token=secret_tok_99".into(),
                ..flows::new_step()
            },
            FlowStep {
                kind: "type".into(),
                target: Some(FlowTarget {
                    name: "Email".into(),
                    role: "textbox".into(),
                    ..FlowTarget::default()
                }),
                text: "alice@example.com".into(),
                ..flows::new_step()
            },
            FlowStep {
                kind: "type".into(),
                target: Some(FlowTarget {
                    name: "Password".into(),
                    role: "textbox".into(),
                    ..FlowTarget::default()
                }),
                text: "{{secret:example.com-password}}".into(),
                ..flows::new_step()
            },
            FlowStep {
                kind: "autofillPassword".into(),
                target: Some(FlowTarget {
                    name: "Password".into(),
                    role: "textbox".into(),
                    ..FlowTarget::default()
                }),
                ..flows::new_step()
            },
            FlowStep {
                kind: "click".into(),
                target: Some(FlowTarget {
                    name: "Sign in".into(),
                    role: "button".into(),
                    ..FlowTarget::default()
                }),
                clicks: 1,
                ..flows::new_step()
            },
        ];

        let summary = distill_steps_deterministic("Sign in to account", "example.com", &steps);
        assert!(summary.contains("Goal: Sign in to account (example.com)"));
        assert!(summary.contains("1. Go to https://example.com/login?token=[REDACTED]"));
        assert!(summary.contains("2. Type \"alice@example.com\" into"));
        assert!(summary.contains("3. Fill password into"));
        assert!(summary.contains("[REDACTED_PASSWORD]"));
        assert!(summary.contains("4. Fill password into"));
        assert!(summary.contains("5. Click the \"Sign in\" button"));
        assert!(!summary.contains("secret_tok_99"));
        assert!(!summary.contains("example.com-password"));
    }
}
