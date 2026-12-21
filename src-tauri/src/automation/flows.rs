//! Saved flows: recorded or written steps that replay in a tab by hand or on a trigger.
//! Flows, run history, dataset metadata and trigger state live in `automations.json`.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tauri::{AppHandle, Emitter};

use crate::settings::{self, AutomationSettings};
use crate::{ai, files, paths, system, tabs};

use super::driver::{self, WaitQuery};
use super::extract::{self, DatasetInfo, ExtractSpec};
use super::policy::{self, Verdict};
use super::recorder::{self, FlowRecording};
use super::scheduler;
use super::{agent, audit, clip, fill_secrets, mask_secrets, now_ms, today};

pub const FILE: &str = "automations.json";
const MAX_RUNS: usize = 300;
const MAX_FLOW_RUNS: usize = 25;
const MAX_FLOWS: usize = 500;
const MAX_STEPS: usize = 500;
const FIND_TIMEOUT: Duration = Duration::from_secs(10);
const AI_STEP_TIMEOUT: Duration = Duration::from_secs(900);

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct FlowTarget {
    pub role: String,
    pub name: String,
    pub text: String,
    pub test_id: String,
    pub css: String,
    pub xpath: String,
    pub tag: String,
    pub description: String,
    /// Origin of the frame that holds the element, such as `https://ads.example`. Empty is the top page.
    pub frame: String,
}

impl FlowTarget {
    fn describe(&self) -> String {
        if !self.description.trim().is_empty() {
            return self.description.trim().to_string();
        }
        if !self.name.trim().is_empty() {
            return format!(
                "the \"{}\" {}",
                clip(self.name.trim(), 60),
                if self.role.is_empty() {
                    &self.tag
                } else {
                    &self.role
                }
            );
        }
        if !self.text.trim().is_empty() {
            return format!("the element with text \"{}\"", clip(self.text.trim(), 60));
        }
        format!("the element at {}", clip(&self.css, 80))
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct FlowStep {
    pub id: String,
    pub kind: String,
    pub target: Option<FlowTarget>,
    pub url: String,
    pub text: String,
    pub keys: String,
    pub values: Vec<String>,
    pub seconds: f64,
    pub prompt: String,
    pub spec: Option<ExtractSpec>,
    /// Pages an `extract` step follows through the list's Next link.
    pub pages: u32,
    pub optional: bool,
    /// Skipped by runs and left out of exports, without deleting the step.
    pub disabled: bool,
    pub note: String,
    /// How much an `ai` step's agent may do without asking: `ask`, `auto` or `full`.
    /// Blank uses the default from Settings.
    pub autonomy: String,
    /// 2 is a double-click. 0 and 1 are one click, so older steps stay single clicks.
    pub clicks: u8,
    /// CSS pixels for a click or drag that has no element.
    pub x: Option<f64>,
    pub y: Option<f64>,
    /// Where a drag ends, when it ends on an element.
    pub to: Option<FlowTarget>,
    pub to_x: Option<f64>,
    pub to_y: Option<f64>,
    /// After this click, continue the flow in the tab it opened.
    pub follow: bool,
    /// `"" | "auto" | "strict" | "ask"`. `"strict"` disables AI healing.
    #[serde(default)]
    pub heal_mode: String,
    #[serde(default)]
    pub assertion: Option<crate::automation::assert::AssertionSpec>,
    /// Model an `ai` step's agent uses. Blank uses the default from Settings.
    #[serde(default)]
    pub model: String,
    /// Token budget for an `ai` step's agent. 0 uses the default.
    #[serde(default)]
    pub budget: u64,
    /// What an `ai` step's agent may reach. `None` uses the default access.
    #[serde(default)]
    pub access: Option<crate::automation::agent::AgentAccess>,
    /// Fields from newer builds, written back unchanged.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct FlowTrigger {
    pub kind: String,
    pub enabled: bool,
    pub minutes: u32,
    pub time: String,
    pub days: Vec<u8>,
    pub pattern: String,
    pub slot: u8,
    /// Five-field cron expression for `cron` triggers: `minute hour day-of-month month day-of-week`.
    #[serde(default)]
    pub cron: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for FlowTrigger {
    fn default() -> Self {
        Self {
            kind: "daily".into(),
            enabled: true,
            minutes: 60,
            time: "09:00".into(),
            days: Vec::new(),
            pattern: String::new(),
            slot: 1,
            cron: String::new(),
            extra: Map::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Flow {
    pub id: String,
    pub name: String,
    pub description: String,
    pub start_url: String,
    pub steps: Vec<FlowStep>,
    pub triggers: Vec<FlowTrigger>,
    pub variables: BTreeMap<String, String>,
    pub background: bool,
    pub notify: bool,
    /// When a finished run notifies: `""`/`"always"`, `"onChange"` or `"onFail"`.
    #[serde(default)]
    pub notify_mode: String,
    #[serde(default)]
    pub allow_password_autofill: bool,
    #[serde(default)]
    pub variable_specs: Vec<crate::automation::playbook::VariableSpec>,
    #[serde(default)]
    pub assertions: Vec<crate::automation::assert::AssertionSpec>,
    pub monitor_prompt: String,
    /// Triggers don't fire while paused. Starting it by hand still works.
    pub paused: bool,
    pub last_run: u64,
    pub last_status: String,
    pub created: u64,
    pub updated: u64,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct FlowRunStep {
    pub index: usize,
    pub kind: String,
    pub label: String,
    /// `ok`, `healed`, `failed` or `skipped`.
    pub status: String,
    pub detail: String,
    /// A screenshot of the page was saved when this step failed. Read it with `run_shot`.
    pub shot: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct FlowBreakpoint {
    pub index: usize,
    pub kind: String,
    pub label: String,
    pub reason: String,
    pub risk: String,
    pub locator_by: String,
    pub dry_ok: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct FlowRun {
    pub id: u32,
    pub flow_id: String,
    pub flow_name: String,
    pub trigger: String,
    /// `running`, `paused`, `done`, `failed` or `stopped`.
    pub status: String,
    pub started: u64,
    pub finished: u64,
    pub steps: Vec<FlowRunStep>,
    pub output: String,
    pub dataset_id: String,
    /// Index of the step that is running now.
    pub current: Option<usize>,
    pub current_label: String,
    /// First step the run started at. 0 is the whole flow.
    pub from_step: usize,
    /// Last step the run stops after. `None` runs to the end.
    pub to_step: Option<usize>,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub pending_breakpoint: Option<FlowBreakpoint>,
    #[serde(default)]
    pub verifications: Vec<crate::automation::assert::AssertionResult>,
    /// The output or extracted rows differ from this flow's previous run.
    #[serde(default)]
    pub changed: bool,
    /// A short description of what changed since the previous run.
    #[serde(default)]
    pub diff_summary: String,
}

/// Which part of a flow a run covers, and where.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RunOptions {
    pub from_step: usize,
    pub to_step: Option<usize>,
    /// Stay on the page already open in the run's tab instead of loading the start address.
    pub here: bool,
    #[serde(default)]
    pub vars: BTreeMap<String, String>,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub breakpoints: Vec<usize>,
    #[serde(default)]
    pub break_on_risk: bool,
}

/// Trigger bookkeeping per flow, so restarts neither repeat nor miss runs.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct ScheduleState {
    /// Last time each trigger fired, keyed by `kind:index`.
    pub fired: BTreeMap<String, u64>,
    /// Hash of the watched page's text for `pageChange`.
    pub page_hash: String,
    pub page_text: String,
    /// Hash of the last run's normalized output, to tell whether the next run changed.
    #[serde(default)]
    pub last_output_hash: String,
    #[serde(default)]
    pub last_output: String,
    /// Hash of the last run's extracted rows.
    #[serde(default)]
    pub last_dataset_hash: String,
    #[serde(default)]
    pub last_dataset_preview: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Store {
    pub flows: Vec<Flow>,
    pub runs: Vec<FlowRun>,
    pub datasets: Vec<DatasetInfo>,
    pub schedule: BTreeMap<String, ScheduleState>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationsSnapshot {
    pub flows: Vec<Flow>,
    pub runs: Vec<FlowRun>,
    pub recording: Option<FlowRecording>,
    pub datasets: Vec<DatasetInfo>,
    /// When each flow's triggers next fire, by flow id. Missing for paused and unscheduled flows.
    pub next_runs: BTreeMap<String, u64>,
    /// Why no trigger fires right now. Empty while the scheduler runs.
    pub scheduler_paused: String,
}

struct Loaded {
    path: PathBuf,
    store: Store,
}

fn cache() -> &'static Mutex<Option<Loaded>> {
    static CACHE: OnceLock<Mutex<Option<Loaded>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

fn load(app: &AppHandle) -> MutexGuard<'static, Option<Loaded>> {
    let path = paths::data_file(app, FILE);
    let mut guard = cache().lock().expect("flows lock");
    if guard.as_ref().is_none_or(|loaded| loaded.path != path) {
        let mut store: Store = files::read_json(&path);
        for run in &mut store.runs {
            if run.status == "running" || run.status == "paused" {
                run.status = "stopped".into();
            }
            run.current = None;
            run.current_label.clear();
            run.pending_breakpoint = None;
        }
        *guard = Some(Loaded { path, store });
    }
    guard
}

/// Reads or changes the store. Call `persist` after a change that should survive a restart.
pub fn with_store<T>(app: &AppHandle, change: impl FnOnce(&mut Store) -> T) -> T {
    let mut guard = load(app);
    change(&mut guard.as_mut().expect("loaded store").store)
}

pub fn persist(app: &AppHandle) {
    let guard = load(app);
    if let Some(loaded) = guard.as_ref()
        && let Err(error) = files::write_json(&loaded.path, &loaded.store)
    {
        eprintln!("automations: {error}");
    }
}

pub fn snapshot(app: &AppHandle) -> AutomationsSnapshot {
    let (flows, mut runs, mut datasets) = with_store(app, |store| {
        (
            store.flows.clone(),
            store.runs.clone(),
            store.datasets.clone(),
        )
    });
    runs.reverse();
    datasets.sort_by(|a, b| b.updated.cmp(&a.updated));
    AutomationsSnapshot {
        next_runs: scheduler::next_runs(app, &flows),
        scheduler_paused: scheduler::pause_reason(app).unwrap_or_default().to_string(),
        flows,
        runs,
        recording: recorder::current(),
        datasets,
    }
}

pub fn emit(app: &AppHandle) {
    let _ = app.emit("automations-changed", snapshot(app));
}

pub fn new_id() -> String {
    format!("{:x}{:04x}", now_ms(), rand::random::<u16>())
}

pub fn new_step() -> FlowStep {
    FlowStep {
        id: new_id(),
        ..FlowStep::default()
    }
}

pub fn flows(app: &AppHandle) -> Vec<Flow> {
    with_store(app, |store| store.flows.clone())
}

pub fn flow(app: &AppHandle, id: &str) -> Option<Flow> {
    with_store(app, |store| {
        store.flows.iter().find(|flow| flow.id == id).cloned()
    })
}

fn clean_time(raw: &str) -> String {
    let mut parts = raw.trim().split(':');
    let hour = parts
        .next()
        .and_then(|part| part.trim().parse::<u32>().ok());
    let minute = parts
        .next()
        .and_then(|part| part.trim().parse::<u32>().ok())
        .unwrap_or(0);
    match hour {
        Some(hour) if hour < 24 && minute < 60 => format!("{hour:02}:{minute:02}"),
        _ => "09:00".into(),
    }
}

fn normalize(mut flow: Flow) -> Flow {
    let now = now_ms();
    if flow.id.trim().is_empty() {
        flow.id = new_id();
    }
    if flow.created == 0 {
        flow.created = now;
    }
    flow.updated = now;
    flow.name = clip(flow.name.trim(), 120);
    if flow.name.is_empty() {
        flow.name = "Untitled flow".into();
    }
    flow.description = clip(&flow.description, 2000);
    flow.start_url = flow.start_url.trim().to_string();
    flow.steps.truncate(MAX_STEPS);
    for step in &mut flow.steps {
        if step.id.trim().is_empty() {
            step.id = new_id();
        }
        if !step.seconds.is_finite() || step.seconds < 0.0 {
            step.seconds = 0.0;
        }
        step.pages = step.pages.min(100);
        step.model = clip(step.model.trim(), 120);
    }
    for trigger in &mut flow.triggers {
        trigger.minutes = trigger.minutes.clamp(1, 10_080);
        trigger.time = clean_time(&trigger.time);
        trigger.days.retain(|day| *day < 7);
        trigger.days.sort_unstable();
        trigger.days.dedup();
        trigger.slot = trigger.slot.clamp(1, 9);
        trigger.pattern = trigger.pattern.trim().to_string();
        trigger.cron = trigger
            .cron
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
    }
    flow
}

pub fn save(app: &AppHandle, flow: Flow) -> Result<Flow, String> {
    let flow = normalize(flow);
    for trigger in flow
        .triggers
        .iter()
        .filter(|trigger| trigger.enabled && trigger.kind == "cron")
    {
        scheduler::CronSchedule::parse(&trigger.cron)?;
    }
    let saved = with_store(app, |store| {
        if let Some(existing) = store.flows.iter_mut().find(|item| item.id == flow.id) {
            let mut next = flow.clone();
            next.created = existing.created.max(1);
            next.last_run = existing.last_run;
            next.last_status = existing.last_status.clone();
            *existing = next.clone();
            return Ok(next);
        }
        if store.flows.len() >= MAX_FLOWS {
            return Err("You have too many flows. Delete some first.".to_string());
        }
        store.flows.push(flow.clone());
        Ok(flow)
    })?;
    persist(app);
    emit(app);
    Ok(saved)
}

pub fn delete(app: &AppHandle, id: &str) -> Result<(), String> {
    let shots = with_store(app, |store| {
        store.flows.retain(|flow| flow.id != id);
        store.schedule.remove(id);
        let mut shots = Vec::new();
        for run in store.runs.iter_mut().filter(|run| run.flow_id == id) {
            shots.push(run.clone());
            for step in &mut run.steps {
                step.shot = false;
            }
        }
        shots
    });
    remove_shots(app, &shots);
    persist(app);
    emit(app);
    Ok(())
}

pub fn set_paused(app: &AppHandle, id: &str, paused: bool) -> Result<(), String> {
    with_store(app, |store| {
        let flow = store
            .flows
            .iter_mut()
            .find(|flow| flow.id == id)
            .ok_or("That flow no longer exists.")?;
        flow.paused = paused;
        Ok::<(), String>(())
    })?;
    persist(app);
    emit(app);
    Ok(())
}

/// A flow with fresh ids and no run state, ready to save as a new flow. A copy with enabled
/// triggers starts paused, so it can't run alongside its original or start by itself after an import.
fn as_new(mut flow: Flow) -> Flow {
    flow.id = String::new();
    flow.created = 0;
    flow.last_run = 0;
    flow.last_status = String::new();
    for step in &mut flow.steps {
        step.id = String::new();
    }
    if flow.triggers.iter().any(|trigger| trigger.enabled) {
        flow.paused = true;
    }
    flow
}

pub fn duplicate(app: &AppHandle, id: &str) -> Result<Flow, String> {
    let source = flow(app, id).ok_or("That flow no longer exists.")?;
    let mut copy = as_new(source);
    copy.name = clip(&format!("Copy of {}", copy.name), 120);
    save(app, copy)
}

const EXPORT_VERSION: u64 = 1;

fn export_value(flow: &Flow) -> Value {
    let mut flow = flow.clone();
    flow.last_run = 0;
    flow.last_status = String::new();
    json!({ "ceFlow": EXPORT_VERSION, "flow": flow })
}

pub fn export(app: &AppHandle, id: &str, path: &str) -> Result<(), String> {
    let flow = flow(app, id).ok_or("That flow no longer exists.")?;
    let text =
        serde_json::to_string_pretty(&export_value(&flow)).map_err(|error| error.to_string())?;
    files::write_text_file(std::path::Path::new(path), &text)
}

/// Reads an exported flow, or a bare flow object, as a new flow that is not saved yet.
fn parse_export(text: &str) -> Result<Flow, String> {
    let value: Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|_| "That file isn't a ce-automator flow.".to_string())?;
    let raw = match value.get("flow") {
        Some(inner) if value.get("ceFlow").is_some() => inner.clone(),
        _ => value,
    };
    if !raw.is_object() || raw.get("steps").is_none_or(|steps| !steps.is_array()) {
        return Err("That file isn't a ce-automator flow.".into());
    }
    let flow: Flow = serde_json::from_value(raw)
        .map_err(|_| "That file isn't a ce-automator flow.".to_string())?;
    Ok(as_new(flow))
}

pub fn import(app: &AppHandle, path: &str) -> Result<Flow, String> {
    let text =
        std::fs::read_to_string(path).map_err(|error| format!("Couldn't read {path}: {error}"))?;
    save(app, parse_export(&text)?)
}

/// What `test_target` found on the page.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetTest {
    pub found: bool,
    /// The locator that matched: `testId`, `role`, `css`, `text` or `xpath`.
    pub by: String,
}

/// Lets the user click the element a step should use, in `tab`. Shows the tab first.
pub fn pick_target(app: &AppHandle, tab: u32) -> Result<Option<FlowTarget>, String> {
    tabs::activate(app, tab)?;
    let Some(value) = driver::pick_element(app, tab)? else {
        return Ok(None);
    };
    let Some(target) = value.get("target") else {
        return Ok(None);
    };
    serde_json::from_value(target.clone())
        .map(Some)
        .map_err(|error| error.to_string())
}

/// Looks for a step's element in `tab` with its saved locators and outlines it when found.
pub fn test_target(app: &AppHandle, tab: u32, target: &FlowTarget) -> Result<TargetTest, String> {
    tabs::activate(app, tab)?;
    let value = serde_json::to_value(target).map_err(|error| error.to_string())?;
    match driver::locate(app, tab, &value)? {
        Some((element, by)) => {
            let _ = driver::flash(app, tab, element);
            Ok(TargetTest { found: true, by })
        }
        None => Ok(TargetTest {
            found: false,
            by: String::new(),
        }),
    }
}

/// A short list for MCP clients.
pub fn summaries(app: &AppHandle) -> Vec<Value> {
    flows(app)
        .into_iter()
        .map(|flow| {
            json!({
                "id": flow.id,
                "name": flow.name,
                "description": flow.description,
                "startUrl": flow.start_url,
                "steps": flow.steps.len(),
                "triggers": flow.triggers.iter().filter(|trigger| trigger.enabled).map(|trigger| trigger.kind.clone()).collect::<Vec<_>>(),
                "lastRun": flow.last_run,
                "lastStatus": flow.last_status,
            })
        })
        .collect()
}

/// Opens `ce://automations`, or moves an open one to `section`.
pub fn open_page(app: &AppHandle, window: &str, section: Option<&str>) -> Result<(), String> {
    let address = match section.map(str::trim).filter(|section| !section.is_empty()) {
        Some(section) => format!("{}automations?{section}", paths::INTERNAL_SCHEME),
        None => format!("{}automations", paths::INTERNAL_SCHEME),
    };
    let existing = tabs::snapshot(app).tabs.into_iter().find(|tab| {
        tab.window == window
            && tab
                .url
                .starts_with(&format!("{}automations", paths::INTERNAL_SCHEME))
    });
    match existing {
        Some(tab) => {
            if section.is_some() {
                tabs::navigate(app, tab.id, &address)?;
            }
            tabs::activate(app, tab.id)
        }
        None => tabs::create_tab_on(app, window, Some(address), false, None).map(|_| ()),
    }
}

// Runs.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowStepCommand {
    Next,
    Continue,
    Skip,
    Abort,
}

#[derive(Default)]
struct Runtime {
    stops: HashSet<u32>,
    /// Tab each running flow drives.
    tabs: BTreeMap<u32, u32>,
    controls: BTreeMap<u32, FlowStepCommand>,
    breakpoints: BTreeMap<u32, HashSet<usize>>,
    next: u32,
}

fn runtime() -> &'static (Mutex<Runtime>, Condvar) {
    static RUNTIME: OnceLock<(Mutex<Runtime>, Condvar)> = OnceLock::new();
    RUNTIME.get_or_init(|| (Mutex::new(Runtime::default()), Condvar::new()))
}

fn runtime_lock() -> MutexGuard<'static, Runtime> {
    runtime().0.lock().expect("runtime lock")
}

fn stopped(run: u32) -> bool {
    runtime_lock().stops.contains(&run)
}

pub fn parse_step_command(action: &str) -> Result<FlowStepCommand, String> {
    match action.trim() {
        "next" => Ok(FlowStepCommand::Next),
        "continue" => Ok(FlowStepCommand::Continue),
        "skip" => Ok(FlowStepCommand::Skip),
        "abort" => Ok(FlowStepCommand::Abort),
        other => Err(format!("Unknown step control action \"{other}\".")),
    }
}

pub fn set_breakpoints(run_id: u32, indices: Vec<usize>) {
    runtime_lock()
        .breakpoints
        .insert(run_id, indices.into_iter().collect());
}

pub fn step_control(app: &AppHandle, run_id: u32, action: &str) -> Result<(), String> {
    let cmd = parse_step_command(action)?;
    let status = with_store(app, |store| {
        store
            .runs
            .iter()
            .find(|run| run.id == run_id)
            .map(|run| run.status.clone())
    });
    match status.as_deref() {
        None => return Err("That flow run no longer exists.".into()),
        Some(s) if s != "running" && s != "paused" => {
            return Err("That flow run has already finished.".into());
        }
        _ => {}
    }
    {
        let mut runtime = runtime_lock();
        if cmd == FlowStepCommand::Abort {
            runtime.stops.insert(run_id);
        }
        runtime.controls.insert(run_id, cmd);
    }
    runtime().1.notify_all();
    Ok(())
}

pub fn running_flow(app: &AppHandle, flow_id: &str) -> bool {
    with_store(app, |store| {
        store.runs.iter().any(|run| {
            run.flow_id == flow_id && (run.status == "running" || run.status == "paused")
        })
    })
}

/// Starts a run of a saved flow. `tab` runs it in that tab instead of the flow's own.
pub fn run(app: &AppHandle, flow_id: &str, tab: Option<u32>, trigger: &str) -> Result<u32, String> {
    run_with(app, flow_id, tab, trigger, BTreeMap::new())
}

/// Like `run`, covering only the steps `options` names.
pub fn run_part(
    app: &AppHandle,
    flow_id: &str,
    tab: Option<u32>,
    trigger: &str,
    options: RunOptions,
) -> Result<u32, String> {
    launch(app, flow_id, tab, trigger, BTreeMap::new(), options)
}

/// Like `run`, with extra `{{name}}` values from the trigger, such as a downloaded file's path.
pub fn run_with(
    app: &AppHandle,
    flow_id: &str,
    tab: Option<u32>,
    trigger: &str,
    vars: BTreeMap<String, String>,
) -> Result<u32, String> {
    launch(app, flow_id, tab, trigger, vars, RunOptions::default())
}

/// Runs a flow on the page already open in `tab`, without loading its start address.
pub fn run_here(
    app: &AppHandle,
    flow_id: &str,
    tab: u32,
    trigger: &str,
    vars: BTreeMap<String, String>,
) -> Result<u32, String> {
    let options = RunOptions {
        here: true,
        ..RunOptions::default()
    };
    launch(app, flow_id, Some(tab), trigger, vars, options)
}

fn launch(
    app: &AppHandle,
    flow_id: &str,
    tab: Option<u32>,
    trigger: &str,
    vars: BTreeMap<String, String>,
    mut options: RunOptions,
) -> Result<u32, String> {
    if !settings::get(app).automation.enabled {
        return Err("Automation is turned off in Settings.".into());
    }
    let flow = flow(app, flow_id).ok_or("That flow no longer exists.")?;
    if running_flow(app, flow_id) {
        return Err("This flow is already running.".into());
    }
    if flow.steps.is_empty() && flow.start_url.is_empty() {
        return Err("Add a step to this flow first.".into());
    }
    if options.from_step > 0 && options.from_step >= flow.steps.len() {
        return Err("That step is no longer in the flow.".into());
    }
    options.to_step = options.to_step.map(|to| {
        to.max(options.from_step)
            .min(flow.steps.len().saturating_sub(1))
    });
    if tab.is_none() {
        options.here = false;
    }
    let id = push_run(app, &flow, trigger, "running", "", &options);
    set_breakpoints(id, options.breakpoints.clone());
    let handle = app.clone();
    let trigger = trigger.to_string();
    thread::spawn(move || execute(&handle, id, flow, tab, options, &trigger, vars));
    Ok(id)
}

fn next_run_id(app: &AppHandle) -> u32 {
    let mut runtime = runtime_lock();
    if runtime.next == 0 {
        runtime.next = with_store(app, |store| {
            store.runs.iter().map(|run| run.id).max().unwrap_or(0)
        });
    }
    runtime.next += 1;
    runtime.next
}

fn push_run(
    app: &AppHandle,
    flow: &Flow,
    trigger: &str,
    status: &str,
    output: &str,
    options: &RunOptions,
) -> u32 {
    let id = next_run_id(app);
    let now = now_ms();
    let removed = with_store(app, |store| {
        store.runs.push(FlowRun {
            id,
            flow_id: flow.id.clone(),
            flow_name: flow.name.clone(),
            trigger: trigger.to_string(),
            status: status.into(),
            started: now,
            finished: if status == "running" { 0 } else { now },
            output: clip(output, 8000),
            from_step: options.from_step,
            to_step: options.to_step,
            mode: if options.mode.is_empty() {
                "run".into()
            } else {
                options.mode.clone()
            },
            ..FlowRun::default()
        });
        let removed = trim_runs(&mut store.runs);
        if status != "running"
            && let Some(saved) = store.flows.iter_mut().find(|item| item.id == flow.id)
        {
            saved.last_run = now;
            saved.last_status = status.into();
        }
        removed
    });
    remove_shots(app, &removed);
    if status != "running" {
        persist(app);
    }
    emit(app);
    id
}

/// Drops the oldest finished runs past the per-flow and overall limits. Returns what it dropped.
fn trim_runs(runs: &mut Vec<FlowRun>) -> Vec<FlowRun> {
    let mut removed = Vec::new();
    let mut kept: BTreeMap<String, usize> = BTreeMap::new();
    let mut keep = vec![true; runs.len()];
    for (index, run) in runs.iter().enumerate().rev() {
        if run.status == "running" || run.status == "paused" {
            continue;
        }
        let count = kept.entry(run.flow_id.clone()).or_default();
        *count += 1;
        if *count > MAX_FLOW_RUNS {
            keep[index] = false;
        }
    }
    let mut index = 0;
    runs.retain(|run| {
        let stay = keep[index];
        index += 1;
        if !stay {
            removed.push(run.clone());
        }
        stay
    });
    while runs.len() > MAX_RUNS {
        match runs
            .iter()
            .position(|run| run.status != "running" && run.status != "paused")
        {
            Some(index) => removed.push(runs.remove(index)),
            None => break,
        }
    }
    removed
}

fn shots_dir(app: &AppHandle) -> PathBuf {
    paths::root_local_dir(app)
        .join("automation-shots")
        .join(files::sanitize_file_name(&crate::profiles::active_id()))
}

fn shot_path(app: &AppHandle, run: u32, index: usize) -> PathBuf {
    shots_dir(app).join(format!("{run}-{index}.jpg"))
}

/// Saves what the run's tab shows, for a failed step. Returns whether it worked.
fn save_shot(app: &AppHandle, run: u32, index: usize, tab: u32) -> bool {
    let Ok(shot) = driver::screenshot(app, tab, false, 1280) else {
        return false;
    };
    let path = shot_path(app, run, index);
    if let Some(parent) = path.parent()
        && std::fs::create_dir_all(parent).is_err()
    {
        return false;
    }
    std::fs::write(&path, &shot.bytes).is_ok()
}

fn remove_shots(app: &AppHandle, runs: &[FlowRun]) {
    for run in runs {
        for step in run.steps.iter().filter(|step| step.shot) {
            let _ = std::fs::remove_file(shot_path(app, run.id, step.index));
        }
    }
}

/// The screenshot saved when step `index` of run `run` failed, as a `data:` URL.
pub fn run_shot(app: &AppHandle, run: u32, index: usize) -> Option<String> {
    let bytes = std::fs::read(shot_path(app, run, index)).ok()?;
    Some(super::jpeg_data_url(&bytes))
}

/// Adds a finished entry to the run history, for monitor checks that don't run steps.
pub fn log_run(app: &AppHandle, flow: &Flow, trigger: &str, status: &str, output: &str) {
    push_run(app, flow, trigger, status, output, &RunOptions::default());
}

pub fn stop_run(app: &AppHandle, run: u32) {
    let tab = {
        let mut runtime = runtime_lock();
        runtime.stops.insert(run);
        runtime.tabs.get(&run).copied()
    };
    if let Some(tab) = tab
        && let Some(agent_run) = agent::run_for_tab(tab)
    {
        agent::stop(app, agent_run);
    }
    runtime().1.notify_all();
}

pub fn clear_runs(app: &AppHandle) {
    let removed = with_store(app, |store| {
        let (running, finished) = std::mem::take(&mut store.runs)
            .into_iter()
            .partition(|run| run.status == "running" || run.status == "paused");
        store.runs = running;
        finished
    });
    remove_shots(app, &removed);
    persist(app);
    emit(app);
}

/// Stops runs whose tab closed.
pub fn tab_closed(app: &AppHandle, tab: u32) {
    let runs: Vec<u32> = runtime_lock()
        .tabs
        .iter()
        .filter(|(_, used)| **used == tab)
        .map(|(run, _)| *run)
        .collect();
    for run in runs {
        stop_run(app, run);
    }
}

/// Waits until a run finishes. `None` when it is still running after `limit`.
pub fn wait_run(run: u32, limit: Duration) -> Option<FlowRun> {
    let start = Instant::now();
    let (mutex, condvar) = runtime();
    let mut runtime = mutex.lock().expect("runtime lock");
    loop {
        let finished = cache()
            .lock()
            .expect("flows lock")
            .as_ref()
            .and_then(|loaded| {
                loaded
                    .store
                    .runs
                    .iter()
                    .find(|item| item.id == run)
                    .cloned()
            })
            .filter(|item| item.status != "running" && item.status != "paused");
        if finished.is_some() {
            return finished;
        }
        if start.elapsed() >= limit {
            return None;
        }
        runtime = condvar
            .wait_timeout(runtime, Duration::from_millis(500))
            .expect("runtime lock")
            .0;
    }
}

fn record(app: &AppHandle, run: u32, step: FlowRunStep) {
    with_store(app, |store| {
        if let Some(item) = store.runs.iter_mut().find(|item| item.id == run) {
            item.steps.push(step);
        }
    });
    emit(app);
}

struct Driving {
    tabs: Vec<u32>,
}

impl Driving {
    fn watch(&mut self, tab: u32) {
        if tab != 0 && !self.tabs.contains(&tab) {
            self.tabs.push(tab);
            driving_tabs().lock().expect("driving").insert(tab);
        }
    }
}

impl Drop for Driving {
    fn drop(&mut self) {
        let mut tabs = driving_tabs().lock().expect("driving");
        for tab in &self.tabs {
            tabs.remove(tab);
        }
    }
}

fn driving_tabs() -> &'static Mutex<HashSet<u32>> {
    static TABS: OnceLock<Mutex<HashSet<u32>>> = OnceLock::new();
    TABS.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Whether a flow run is currently driving this tab.
pub fn is_driving(tab: u32) -> bool {
    driving_tabs().lock().expect("driving").contains(&tab)
}

struct Context<'a> {
    app: &'a AppHandle,
    run: u32,
    flow: &'a Flow,
    tab: u32,
    from: usize,
    to: Option<usize>,
    mode: String,
    break_on_risk: bool,
    auto: AutomationSettings,
    vars: BTreeMap<String, String>,
    rows: Vec<Map<String, Value>>,
    output: Vec<String>,
    /// Steps whose element was found another way, with fresh locators to save.
    healed: Vec<(String, FlowTarget)>,
    driving: &'a mut Driving,
}

/// `{{name}}` from the flow's variables. Secrets are filled in later, right before typing.
pub fn fill_vars(text: &str, vars: &BTreeMap<String, String>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            out.push_str(&rest[start..]);
            rest = "";
            break;
        };
        let key = after[..end].trim();
        match vars.get(key) {
            Some(value) if !key.starts_with("secret:") => out.push_str(value),
            _ => out.push_str(&rest[start..start + 2 + end + 2]),
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}

fn sleep_checked(run: u32, duration: Duration) -> Result<(), String> {
    let start = Instant::now();
    while start.elapsed() < duration {
        if stopped(run) {
            return Err("Stopped.".into());
        }
        thread::sleep(Duration::from_millis(200).min(duration.saturating_sub(start.elapsed())));
    }
    Ok(())
}

/// Picks or opens the tab a run drives. The flag is true for a hidden tab the run should close.
fn run_tab(
    app: &AppHandle,
    flow: &Flow,
    tab: Option<u32>,
    here: bool,
) -> Result<(u32, bool), String> {
    if let Some(tab) = tab.filter(|tab| tabs::tab_info(app, *tab).is_some()) {
        if !here && !flow.start_url.is_empty() {
            let url = tabs::resolve(app, &flow.start_url);
            let current = tabs::tab_info(app, tab)
                .map(|info| info.url)
                .unwrap_or_default();
            if current != url.as_str() {
                driver::navigate(app, tab, url.as_str())?;
            }
        }
        return Ok((tab, false));
    }
    let address = if flow.start_url.is_empty() {
        "about:blank".to_string()
    } else {
        flow.start_url.clone()
    };
    let url = tabs::resolve(app, &address);
    if flow.background {
        let opened = tabs::open(
            app,
            tabs::OpenTab {
                shelf: true,
                background: true,
                window: tabs::focused_window(app),
                ..tabs::OpenTab::new(url)
            },
        )?;
        driver::view(app, opened)?;
        driver::wait_load(app, opened, Duration::from_secs(30));
        return Ok((opened, true));
    }
    if flow.start_url.is_empty()
        && let Some(active) = tabs::active_id(app)
    {
        return Ok((active, false));
    }
    let opened = tabs::open(
        app,
        tabs::OpenTab {
            window: tabs::focused_window(app),
            ..tabs::OpenTab::new(url)
        },
    )?;
    driver::wait_load(app, opened, Duration::from_secs(30));
    Ok((opened, false))
}

fn fill_assertion_vars(
    spec: &crate::automation::assert::AssertionSpec,
    vars: &BTreeMap<String, String>,
) -> crate::automation::assert::AssertionSpec {
    let mut out = spec.clone();
    out.pattern = fill_vars(&out.pattern, vars);
    out.text = fill_vars(&out.text, vars);
    out.expected = fill_vars(&out.expected, vars);
    out.selector = fill_vars(&out.selector, vars);
    out.condition = fill_vars(&out.condition, vars);
    out
}

/// Replays `steps` sequentially on `tab` without creating a saved flow or run history entry.
/// Returns the number of executed (non-disabled) steps.
pub fn run_ephemeral_steps(
    app: &AppHandle,
    tab: u32,
    start_url: &str,
    steps: &[FlowStep],
    allow_password_autofill: bool,
) -> Result<usize, String> {
    if !settings::get(app).automation.enabled {
        return Err("Automation is turned off in Settings.".into());
    }
    if tabs::tab_info(app, tab).is_none() {
        return Err("That tab is closed.".into());
    }
    let auto = settings::get(app).automation_with_blocks();
    let first_is_navigate = steps
        .iter()
        .find(|step| !step.disabled)
        .is_some_and(|step| step.kind == "navigate");
    if !start_url.trim().is_empty() && !first_is_navigate {
        let resolved = tabs::resolve(app, start_url.trim());
        if let Verdict::Block(reason) = policy::open(&auto, resolved.as_str()) {
            return Err(reason);
        }
        let current = tabs::tab_info(app, tab)
            .map(|info| info.url)
            .unwrap_or_default();
        if current != resolved.as_str() {
            driver::navigate(app, tab, resolved.as_str())?;
            driver::wait_load(app, tab, Duration::from_secs(10));
        }
    }

    let current_url = tabs::tab_info(app, tab)
        .map(|info| info.url)
        .unwrap_or_default();
    if !first_is_navigate && let Verdict::Block(reason) = policy::page(&auto, &current_url) {
        return Err(reason);
    }

    let flow = Flow {
        id: String::new(),
        name: "Replay prefix".into(),
        start_url: start_url.to_string(),
        steps: steps.to_vec(),
        allow_password_autofill,
        ..Flow::default()
    };
    let mut driving = Driving { tabs: Vec::new() };
    driving.watch(tab);
    tabs::set_automated(app, tab, true);

    let mut context = Context {
        app,
        run: 0,
        flow: &flow,
        tab,
        from: 0,
        to: None,
        mode: "run".into(),
        break_on_risk: false,
        auto,
        vars: BTreeMap::new(),
        rows: Vec::new(),
        output: Vec::new(),
        healed: Vec::new(),
        driving: &mut driving,
    };
    context.vars.insert("date".into(), today());

    let mut replayed = 0usize;
    let res = (|| -> Result<usize, String> {
        for step in steps {
            if step.disabled {
                continue;
            }
            let Some(info) = tabs::tab_info(app, context.tab) else {
                return Err("The tab was closed.".into());
            };
            let page_free = matches!(
                step.kind.as_str(),
                "navigate"
                    | "wait"
                    | "notify"
                    | "back"
                    | "desktopClick"
                    | "desktopDrag"
                    | "desktopType"
            );
            if !page_free && let Verdict::Block(reason) = policy::page(&context.auto, &info.url) {
                return Err(reason);
            }
            match run_step(&mut context, step) {
                Ok(_) => {}
                Err(error) => {
                    if error.starts_with("A dialog opened")
                        && let Some(pending) = super::dialog::current()
                    {
                        let _ = super::dialog::answer(app, pending.tab, false, "");
                    }
                    if !step.optional {
                        return Err(error);
                    }
                }
            }
            replayed += 1;
            if !matches!(step.kind.as_str(), "wait" | "notify" | "assert") {
                driver::wait_load(app, context.tab, Duration::from_secs(10));
                thread::sleep(Duration::from_millis(250));
            }
        }
        Ok(replayed)
    })();

    for watched in &context.driving.tabs {
        tabs::set_automated(app, *watched, false);
    }
    res
}

fn execute(
    app: &AppHandle,
    run: u32,
    flow: Flow,
    tab: Option<u32>,
    options: RunOptions,
    trigger: &str,
    extra: BTreeMap<String, String>,
) {
    let mode = if options.mode.trim().is_empty() {
        "run".to_string()
    } else {
        options.mode.trim().to_string()
    };
    let dry_run = mode == "dryRun";
    let (status, output, dataset, verifications, digest) =
        match run_tab(app, &flow, tab, options.here) {
            Ok((tab, hidden)) => {
                runtime_lock().tabs.insert(run, tab);
                tabs::set_automated(app, tab, true);
                let mut driving = Driving { tabs: Vec::new() };
                driving.watch(tab);
                let mut context = Context {
                    app,
                    run,
                    flow: &flow,
                    tab,
                    from: options.from_step,
                    to: options.to_step,
                    mode: mode.clone(),
                    break_on_risk: options.break_on_risk,
                    auto: settings::get(app).automation_with_blocks(),
                    vars: flow.variables.clone(),
                    rows: Vec::new(),
                    output: Vec::new(),
                    healed: Vec::new(),
                    driving: &mut driving,
                };
                context.vars.insert("date".into(), today());
                context.vars.extend(extra);
                context.vars.extend(options.vars);
                let mut status = drive(&mut context);
                let mut verifications = Vec::new();
                if !dry_run && status == "done" && !flow.assertions.is_empty() {
                    let joined_output = context.output.join("\n");
                    let eval_ctx = super::assert::EvalContext {
                        app,
                        tab,
                        output: &joined_output,
                        rows: &context.rows,
                    };
                    let filled_specs: Vec<super::assert::AssertionSpec> = flow
                        .assertions
                        .iter()
                        .map(|spec| fill_assertion_vars(spec, &context.vars))
                        .collect();
                    verifications = super::assert::evaluate_all(&eval_ctx, &filled_specs);
                    if !super::assert::all_hard_passed(&verifications) {
                        status = "failed";
                        let failed_msgs: Vec<String> = verifications
                            .iter()
                            .filter(|result| !result.passed && !result.soft)
                            .map(|result| format!("{}: {}", result.label, result.detail))
                            .collect();
                        context
                            .output
                            .push(format!("Assertions failed: {}", failed_msgs.join("; ")));
                    }
                }
                let digest = if dry_run {
                    (String::new(), String::new())
                } else {
                    rows_digest(&context.rows)
                };
                let dataset = if dry_run || context.rows.is_empty() {
                    String::new()
                } else {
                    let source = tabs::tab_info(app, tab)
                        .map(|info| info.url)
                        .unwrap_or_default();
                    match extract::save_rows(
                        app,
                        &format!("{} {}", flow.name, today()),
                        &source,
                        std::mem::take(&mut context.rows),
                    ) {
                        Ok(info) => info.id,
                        Err(error) => {
                            context
                                .output
                                .push(format!("Couldn't save the rows: {error}"));
                            String::new()
                        }
                    }
                };
                let healed = if dry_run {
                    Vec::new()
                } else {
                    std::mem::take(&mut context.healed)
                };
                let output = context.output.join("\n");
                tabs::set_automated(app, tab, false);
                if hidden {
                    let _ = tabs::close_tab(app, tab);
                }
                apply_healed(app, &flow.id, healed);
                (status, output, dataset, verifications, digest)
            }
            Err(error) => (
                "failed",
                error,
                String::new(),
                Vec::new(),
                (String::new(), String::new()),
            ),
        };
    let finished = now_ms();
    // Compare with the previous finished run, so schedules can notify only on changes.
    let (changed, diff_summary) = if dry_run || status != "done" {
        (false, String::new())
    } else {
        let output_norm = normalize_output(&output);
        let output_hash = sha256_hex(&output_norm);
        with_store(app, |store| {
            let state = store.schedule.entry(flow.id.clone()).or_default();
            let found = describe_changes(state, &output_hash, &output_norm, &digest.0, &digest.1);
            state.last_output_hash = output_hash;
            state.last_output = clip(&output_norm, DIFF_OUTPUT_CHARS);
            state.last_dataset_hash = digest.0.clone();
            state.last_dataset_preview = digest.1.clone();
            found
        })
    };
    with_store(app, |store| {
        if let Some(item) = store.runs.iter_mut().find(|item| item.id == run) {
            item.status = status.into();
            item.finished = finished;
            item.output = clip(&output, 8000);
            item.dataset_id = dataset.clone();
            item.current = None;
            item.current_label.clear();
            item.pending_breakpoint = None;
            item.verifications = verifications;
            item.changed = changed;
            item.diff_summary = diff_summary.clone();
        }
        if !dry_run && let Some(saved) = store.flows.iter_mut().find(|item| item.id == flow.id) {
            saved.last_run = finished;
            saved.last_status = status.into();
        }
    });
    persist(app);
    {
        let mut runtime = runtime_lock();
        runtime.stops.remove(&run);
        runtime.tabs.remove(&run);
        runtime.controls.remove(&run);
        runtime.breakpoints.remove(&run);
    }
    runtime().1.notify_all();
    emit(app);
    audit(
        app,
        "flow",
        0,
        status,
        &format!("{} ({trigger})", flow.name),
    );
    let notify_now = flow.notify
        && status != "stopped"
        && match flow.notify_mode.as_str() {
            "onChange" => changed,
            "onFail" => status == "failed",
            _ => true,
        };
    if notify_now {
        let first = output
            .lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("");
        let title = match status {
            "done" if changed => format!("{} changed", flow.name),
            "done" => format!("{} finished", flow.name),
            _ => format!("{} failed", flow.name),
        };
        let body = if changed && !diff_summary.is_empty() {
            diff_summary.as_str()
        } else {
            first
        };
        system::toast(&title, &clip(body, 200), "");
    }
}

/// Lines of a run's output and rows kept to describe what changed in the next run.
const DIFF_OUTPUT_CHARS: usize = 8000;
const DIFF_PREVIEW_ROWS: usize = 50;
const DIFF_PREVIEW_CHARS: usize = 8000;

pub fn sha256_hex(text: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Output with whitespace collapsed and blank lines dropped, so spacing never counts as a change.
fn normalize_output(text: &str) -> String {
    text.lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// A hash of every extracted row, and a preview (`N rows`, then the first rows as JSON lines)
/// for describing changes later. Both are empty without rows.
fn rows_digest(rows: &[Map<String, Value>]) -> (String, String) {
    if rows.is_empty() {
        return (String::new(), String::new());
    }
    let lines: Vec<String> = rows
        .iter()
        .map(|row| serde_json::to_string(row).unwrap_or_default())
        .collect();
    let hash = sha256_hex(&lines.join("\n"));
    let mut preview = format!("{} rows", rows.len());
    for line in lines.iter().take(DIFF_PREVIEW_ROWS) {
        if preview.len() + line.len() + 1 > DIFF_PREVIEW_CHARS {
            break;
        }
        preview.push('\n');
        preview.push_str(line);
    }
    (hash, preview)
}

fn split_preview(preview: &str) -> (usize, Vec<&str>) {
    let mut lines = preview.lines();
    let count = lines
        .next()
        .and_then(|head| head.split_whitespace().next())
        .and_then(|number| number.parse().ok())
        .unwrap_or(0);
    (count, lines.collect())
}

/// Whether a finished run differs from the last one recorded in `state`, and a short sentence
/// saying how. The first run only sets the baseline, so it never counts as a change.
fn describe_changes(
    state: &ScheduleState,
    output_hash: &str,
    output: &str,
    dataset_hash: &str,
    dataset_preview: &str,
) -> (bool, String) {
    if state.last_output_hash.is_empty() {
        return (false, "First run. Saved as the baseline.".into());
    }
    let mut parts = Vec::new();
    if state.last_dataset_hash != dataset_hash {
        let (old_count, old_rows) = split_preview(&state.last_dataset_preview);
        let (new_count, new_rows) = split_preview(dataset_preview);
        let old_set: HashSet<&str> = old_rows.iter().copied().collect();
        let new_set: HashSet<&str> = new_rows.iter().copied().collect();
        let added = new_rows
            .iter()
            .filter(|row| !old_set.contains(*row))
            .count();
        let removed = old_rows
            .iter()
            .filter(|row| !new_set.contains(*row))
            .count();
        let mut text = if old_count == new_count {
            format!("Data changed ({new_count} rows")
        } else {
            format!("Data went from {old_count} to {new_count} rows (")
        };
        if old_count == new_count {
            text.push_str(&format!(", {added} new, {removed} removed)"));
        } else {
            text.push_str(&format!("{added} new, {removed} removed)"));
        }
        parts.push(text);
    }
    if state.last_output_hash != output_hash {
        let old_lines: HashSet<&str> = state.last_output.lines().collect();
        let new_lines: HashSet<&str> = output.lines().collect();
        let added: Vec<&str> = output
            .lines()
            .filter(|line| !old_lines.contains(line))
            .collect();
        let removed = state
            .last_output
            .lines()
            .filter(|line| !new_lines.contains(line))
            .count();
        let mut text = format!(
            "Output changed: {} new lines, {removed} removed",
            added.len()
        );
        if let Some(first) = added.first() {
            text.push_str(&format!(" (new: \"{}\")", clip(first, 100)));
        }
        parts.push(text);
    }
    if parts.is_empty() {
        return (false, "No change since the last run.".into());
    }
    (true, clip(&parts.join(". "), 400))
}

fn apply_healed(app: &AppHandle, flow_id: &str, healed: Vec<(String, FlowTarget)>) {
    if healed.is_empty() {
        return;
    }
    with_store(app, |store| {
        if let Some(flow) = store.flows.iter_mut().find(|flow| flow.id == flow_id) {
            for (step_id, target) in healed {
                if let Some(step) = flow.steps.iter_mut().find(|step| step.id == step_id) {
                    step.target = Some(target);
                }
            }
        }
    });
    persist(app);
}

/// Marks the step a run is on, so the editor and history can follow it live.
fn set_current(app: &AppHandle, run: u32, current: Option<(usize, String)>) {
    with_store(app, |store| {
        if let Some(item) = store.runs.iter_mut().find(|item| item.id == run) {
            match current {
                Some((index, label)) => {
                    item.current = Some(index);
                    item.current_label = clip(&label, 200);
                }
                None => {
                    item.current = None;
                    item.current_label.clear();
                }
            }
        }
    });
    emit(app);
}

fn set_pause_state(
    app: &AppHandle,
    run: u32,
    index: usize,
    label: &str,
    bp: Option<FlowBreakpoint>,
) {
    with_store(app, |store| {
        if let Some(item) = store.runs.iter_mut().find(|item| item.id == run) {
            if let Some(bp) = bp {
                item.status = "paused".into();
                item.current = Some(index);
                item.current_label = clip(label, 200);
                item.pending_breakpoint = Some(bp);
            } else {
                item.status = "running".into();
                item.pending_breakpoint = None;
            }
        }
    });
    emit(app);
}

fn wait_step_command(app: &AppHandle, run: u32, tab: u32) -> FlowStepCommand {
    let (mutex, condvar) = runtime();
    let mut rt = mutex.lock().expect("runtime lock");
    loop {
        if rt.stops.contains(&run) {
            return FlowStepCommand::Abort;
        }
        if let Some(cmd) = rt.controls.remove(&run) {
            return cmd;
        }
        drop(rt);
        if tabs::tab_info(app, tab).is_none() {
            return FlowStepCommand::Abort;
        }
        rt = mutex.lock().expect("runtime lock");
        if rt.stops.contains(&run) {
            return FlowStepCommand::Abort;
        }
        if let Some(cmd) = rt.controls.remove(&run) {
            return cmd;
        }
        rt = condvar
            .wait_timeout(rt, Duration::from_millis(250))
            .expect("runtime lock")
            .0;
    }
}

fn risk_name(risk: policy::Risk) -> &'static str {
    match risk {
        policy::Risk::Open => "open",
        policy::Risk::Send => "send",
        policy::Risk::Destructive => "destructive",
        policy::Risk::Payment => "payment",
        policy::Risk::Upload => "upload",
        policy::Risk::Script => "script",
        policy::Risk::Desktop => "desktop",
    }
}

struct StepAssessment {
    risk: String,
    reason: String,
    blocked: bool,
    missing: bool,
    locator_by: String,
    dry_ok: bool,
}

fn assess_target(
    context: &Context,
    target: &FlowTarget,
    flash: bool,
) -> Result<Option<(u32, String, driver::ElementInfo)>, String> {
    let val = serde_json::to_value(target).map_err(|e| e.to_string())?;
    let Some((elem, by)) = driver::locate(context.app, context.tab, &val)? else {
        return Ok(None);
    };
    if flash {
        let _ = driver::flash(context.app, context.tab, elem);
    }
    let info = driver::element_info(context.app, context.tab, elem)?;
    Ok(Some((elem, by, info)))
}

fn assess_step(context: &Context, step: &FlowStep, flash: bool) -> StepAssessment {
    let app = context.app;
    let tab = context.tab;
    let desktop = matches!(
        step.kind.as_str(),
        "desktopClick" | "desktopDrag" | "desktopType"
    );
    if desktop {
        if !context.auto.desktop_control {
            return StepAssessment {
                risk: "desktop".into(),
                reason: "Desktop control is off. Turn it on in Settings, under Automation.".into(),
                blocked: true,
                missing: false,
                locator_by: String::new(),
                dry_ok: false,
            };
        }
        return StepAssessment {
            risk: "desktop".into(),
            reason: "Desktop input acts outside the browser.".into(),
            blocked: false,
            missing: false,
            locator_by: String::new(),
            dry_ok: true,
        };
    }

    let page_free = matches!(step.kind.as_str(), "navigate" | "wait" | "notify" | "back");
    if !page_free {
        let url = tabs::tab_info(app, tab)
            .map(|info| info.url)
            .unwrap_or_default();
        if let Verdict::Block(reason) = policy::page(&context.auto, &url) {
            return StepAssessment {
                risk: String::new(),
                reason,
                blocked: true,
                missing: false,
                locator_by: String::new(),
                dry_ok: false,
            };
        }
    }

    match step.kind.as_str() {
        "navigate" => {
            let address = fill_vars(&step.url, &context.vars);
            let url = tabs::resolve(app, &address);
            match policy::open(&context.auto, url.as_str()) {
                Verdict::Block(reason) => StepAssessment {
                    risk: String::new(),
                    reason,
                    blocked: true,
                    missing: false,
                    locator_by: String::new(),
                    dry_ok: false,
                },
                Verdict::Ask { prompt, risk } => StepAssessment {
                    risk: risk_name(risk).into(),
                    reason: prompt,
                    blocked: false,
                    missing: false,
                    locator_by: String::new(),
                    dry_ok: true,
                },
                Verdict::Allow => StepAssessment {
                    risk: String::new(),
                    reason: "URL allowed.".into(),
                    blocked: false,
                    missing: false,
                    locator_by: String::new(),
                    dry_ok: true,
                },
            }
        }
        "click" => {
            if step.target.is_none() && step.x.is_some() && step.y.is_some() {
                return StepAssessment {
                    risk: String::new(),
                    reason: "Coordinate click ready.".into(),
                    blocked: false,
                    missing: false,
                    locator_by: "point".into(),
                    dry_ok: true,
                };
            }
            let Some(target) = &step.target else {
                return StepAssessment {
                    risk: String::new(),
                    reason: "This step has no element target.".into(),
                    blocked: false,
                    missing: true,
                    locator_by: String::new(),
                    dry_ok: false,
                };
            };
            match assess_target(context, target, flash) {
                Ok(Some((_elem, by, info))) => match policy::click(&context.auto, &info) {
                    Verdict::Block(reason) => StepAssessment {
                        risk: String::new(),
                        reason,
                        blocked: true,
                        missing: false,
                        locator_by: by,
                        dry_ok: false,
                    },
                    Verdict::Ask { prompt, risk } => StepAssessment {
                        risk: risk_name(risk).into(),
                        reason: prompt,
                        blocked: false,
                        missing: false,
                        locator_by: by,
                        dry_ok: true,
                    },
                    Verdict::Allow => StepAssessment {
                        risk: String::new(),
                        reason: format!("Located via {by}."),
                        blocked: false,
                        missing: false,
                        locator_by: by,
                        dry_ok: true,
                    },
                },
                Ok(None) | Err(_) => {
                    let (risk, reason) = policy::sensitive_risk(&target.name)
                        .map(|(word, r)| {
                            (
                                risk_name(r).to_string(),
                                format!("Sensitive target label (\"{word}\")."),
                            )
                        })
                        .unwrap_or_else(|| {
                            (
                                String::new(),
                                format!("Couldn't locate {}.", target.describe()),
                            )
                        });
                    StepAssessment {
                        risk,
                        reason,
                        blocked: false,
                        missing: true,
                        locator_by: String::new(),
                        dry_ok: false,
                    }
                }
            }
        }
        "type" => {
            let raw = fill_vars(&step.text, &context.vars);
            let secret = raw.contains("{{secret:");
            let Some(target) = &step.target else {
                if let Ok(Some(focused)) = driver::focused_info(app, tab)
                    && let Verdict::Ask { prompt, risk } =
                        policy::typing(&context.auto, &focused, secret)
                {
                    return StepAssessment {
                        risk: risk_name(risk).into(),
                        reason: prompt,
                        blocked: false,
                        missing: false,
                        locator_by: "focused".into(),
                        dry_ok: true,
                    };
                }
                return StepAssessment {
                    risk: String::new(),
                    reason: "Types into focused element.".into(),
                    blocked: false,
                    missing: false,
                    locator_by: "focused".into(),
                    dry_ok: true,
                };
            };
            match assess_target(context, target, flash) {
                Ok(Some((_elem, by, info))) => match policy::typing(&context.auto, &info, secret) {
                    Verdict::Block(reason) => StepAssessment {
                        risk: String::new(),
                        reason,
                        blocked: true,
                        missing: false,
                        locator_by: by,
                        dry_ok: false,
                    },
                    Verdict::Ask { prompt, risk } => StepAssessment {
                        risk: risk_name(risk).into(),
                        reason: prompt,
                        blocked: false,
                        missing: false,
                        locator_by: by,
                        dry_ok: true,
                    },
                    Verdict::Allow => StepAssessment {
                        risk: String::new(),
                        reason: format!("Located via {by}."),
                        blocked: false,
                        missing: false,
                        locator_by: by,
                        dry_ok: true,
                    },
                },
                Ok(None) | Err(_) => StepAssessment {
                    risk: String::new(),
                    reason: format!("Couldn't locate {}.", target.describe()),
                    blocked: false,
                    missing: true,
                    locator_by: String::new(),
                    dry_ok: false,
                },
            }
        }
        "press" => {
            if step.keys.eq_ignore_ascii_case("enter") || step.keys.eq_ignore_ascii_case("return") {
                let focused = driver::focused_info(app, tab).ok().flatten();
                if let Verdict::Ask { prompt, risk } =
                    policy::submit(&context.auto, focused.as_ref())
                {
                    return StepAssessment {
                        risk: risk_name(risk).into(),
                        reason: prompt,
                        blocked: false,
                        missing: false,
                        locator_by: String::new(),
                        dry_ok: true,
                    };
                }
            }
            let missing = step.keys.trim().is_empty();
            StepAssessment {
                risk: String::new(),
                reason: if missing {
                    "No key specified.".into()
                } else {
                    "Key press ready.".into()
                },
                blocked: false,
                missing,
                locator_by: String::new(),
                dry_ok: !missing,
            }
        }
        "select" | "hover" => {
            let Some(target) = &step.target else {
                return StepAssessment {
                    risk: String::new(),
                    reason: "This step has no element target.".into(),
                    blocked: false,
                    missing: true,
                    locator_by: String::new(),
                    dry_ok: false,
                };
            };
            match assess_target(context, target, flash) {
                Ok(Some((_elem, by, _info))) => StepAssessment {
                    risk: String::new(),
                    reason: format!("Located via {by}."),
                    blocked: false,
                    missing: false,
                    locator_by: by,
                    dry_ok: true,
                },
                Ok(None) | Err(_) => StepAssessment {
                    risk: String::new(),
                    reason: format!("Couldn't locate {}.", target.describe()),
                    blocked: false,
                    missing: true,
                    locator_by: String::new(),
                    dry_ok: false,
                },
            }
        }
        "scroll" => {
            if let Some(target) = &step.target {
                match assess_target(context, target, flash) {
                    Ok(Some((_elem, by, _))) => StepAssessment {
                        risk: String::new(),
                        reason: format!("Located via {by}."),
                        blocked: false,
                        missing: false,
                        locator_by: by,
                        dry_ok: true,
                    },
                    Ok(None) | Err(_) => StepAssessment {
                        risk: String::new(),
                        reason: format!("Couldn't locate {}.", target.describe()),
                        blocked: false,
                        missing: true,
                        locator_by: String::new(),
                        dry_ok: false,
                    },
                }
            } else {
                StepAssessment {
                    risk: String::new(),
                    reason: "Page scroll ready.".into(),
                    blocked: false,
                    missing: false,
                    locator_by: String::new(),
                    dry_ok: true,
                }
            }
        }
        "drag" => {
            let mut missing = false;
            let mut by = String::new();
            if let Some(target) = &step.target {
                match assess_target(context, target, flash) {
                    Ok(Some((_e, b, _))) => by = b,
                    _ => missing = true,
                }
            } else if step.x.is_none() || step.y.is_none() {
                missing = true;
            }
            if let Some(to) = &step.to {
                if !matches!(assess_target(context, to, flash), Ok(Some(_))) {
                    missing = true;
                }
            } else if step.to_x.is_none() || step.to_y.is_none() {
                missing = true;
            }
            StepAssessment {
                risk: String::new(),
                reason: if missing {
                    "Drag start or end target is missing.".into()
                } else {
                    "Drag targets located.".into()
                },
                blocked: false,
                missing,
                locator_by: by,
                dry_ok: !missing,
            }
        }
        "upload" => {
            let paths: Vec<String> = step
                .values
                .iter()
                .map(|value| fill_vars(value, &context.vars))
                .collect();
            let files_missing = paths.is_empty()
                || paths
                    .iter()
                    .any(|p| p.trim().is_empty() || !std::path::Path::new(p).is_file());
            let (located_by, target_missing) = match &step.target {
                Some(target) => match assess_target(context, target, flash) {
                    Ok(Some((_e, by, _info))) => (by, false),
                    _ => (String::new(), true),
                },
                None => (String::new(), true),
            };
            let missing = files_missing || target_missing;
            StepAssessment {
                risk: "upload".into(),
                reason: if target_missing {
                    "File input element not found.".into()
                } else if files_missing {
                    "One or more upload file paths are missing on disk.".into()
                } else {
                    "Uploads local files to the page.".into()
                },
                blocked: false,
                missing,
                locator_by: located_by,
                dry_ok: !missing,
            }
        }
        "autofillPassword" => {
            if !context.flow.allow_password_autofill {
                return StepAssessment {
                    risk: "autofill".into(),
                    reason: "Password autofill is disabled for this flow.".into(),
                    blocked: true,
                    missing: false,
                    locator_by: String::new(),
                    dry_ok: false,
                };
            }
            let (by, missing) = match &step.target {
                Some(target) => match assess_target(context, target, flash) {
                    Ok(Some((_e, by, _))) => (by, false),
                    _ => (String::new(), true),
                },
                None => (String::new(), false),
            };
            StepAssessment {
                risk: "autofill".into(),
                reason: if missing {
                    "Password autofill target not found.".into()
                } else {
                    "Triggers browser password autofill.".into()
                },
                blocked: false,
                missing,
                locator_by: by,
                dry_ok: !missing,
            }
        }
        "ai" => StepAssessment {
            risk: "ai".into(),
            reason: format!("Runs AI sub-agent: {}", clip(&step.prompt, 80)),
            blocked: false,
            missing: step.prompt.trim().is_empty(),
            locator_by: String::new(),
            dry_ok: !step.prompt.trim().is_empty(),
        },
        _ => StepAssessment {
            risk: String::new(),
            reason: "Ready.".into(),
            blocked: false,
            missing: false,
            locator_by: String::new(),
            dry_ok: true,
        },
    }
}

/// Validates a step without clicking, typing, or mutating the page.
/// Records `"dry-ok" | "dry-risk" | "dry-missing" | "dry-blocked"`.
fn run_step_dry(context: &Context, step: &FlowStep) -> StepOutcome {
    let label = step_label(step, &context.vars);
    let assessment = assess_step(context, step, true);
    let status = if assessment.blocked {
        "dry-blocked"
    } else if assessment.missing {
        "dry-missing"
    } else if !assessment.risk.is_empty() {
        "dry-risk"
    } else {
        "dry-ok"
    };
    let detail = if assessment.locator_by.is_empty() {
        assessment.reason
    } else {
        format!("{} (locator: {})", assessment.reason, assessment.locator_by)
    };
    StepOutcome {
        status,
        label,
        detail,
    }
}

fn drive(context: &mut Context) -> &'static str {
    let steps = context.flow.steps.clone();
    let last = context.to.unwrap_or(usize::MAX);
    let dry_run = context.mode == "dryRun";
    let mut step_once = context.mode == "step";
    for (index, step) in steps.iter().enumerate() {
        if index < context.from || index > last {
            continue;
        }
        if stopped(context.run) {
            return "stopped";
        }
        if tabs::tab_info(context.app, context.tab).is_none() {
            context.output.push("The tab was closed.".into());
            return "stopped";
        }
        if step.disabled {
            record(
                context.app,
                context.run,
                FlowRunStep {
                    index,
                    kind: step.kind.clone(),
                    label: clip(&step_label(step, &context.vars), 200),
                    status: "skipped".into(),
                    detail: "Turned off in the editor.".into(),
                    shot: false,
                },
            );
            continue;
        }
        let label_text = step_label(step, &context.vars);
        if dry_run {
            set_current(context.app, context.run, Some((index, label_text)));
            let outcome = run_step_dry(context, step);
            record(
                context.app,
                context.run,
                FlowRunStep {
                    index,
                    kind: step.kind.clone(),
                    label: clip(&outcome.label, 200),
                    status: outcome.status.into(),
                    detail: clip(&outcome.detail, 600),
                    shot: false,
                },
            );
            continue;
        }

        let bp_hit = runtime_lock()
            .breakpoints
            .get(&context.run)
            .is_some_and(|set| set.contains(&index));
        let need_pre_assess = step_once || bp_hit || context.break_on_risk;
        let assessment = if need_pre_assess {
            Some(assess_step(context, step, false))
        } else {
            None
        };
        let risky = assessment
            .as_ref()
            .is_some_and(|item| !item.risk.is_empty());

        if step_once || bp_hit || (context.break_on_risk && risky) {
            let (reason, risk, locator_by, dry_ok) = match assessment {
                Some(item) => {
                    let reason = if !item.reason.is_empty() {
                        item.reason
                    } else if bp_hit {
                        "Breakpoint".into()
                    } else {
                        "Step mode".into()
                    };
                    (reason, item.risk, item.locator_by, item.dry_ok)
                }
                None => (
                    if bp_hit {
                        "Breakpoint".into()
                    } else {
                        "Step mode".into()
                    },
                    String::new(),
                    String::new(),
                    true,
                ),
            };
            let bp = FlowBreakpoint {
                index,
                kind: step.kind.clone(),
                label: clip(&label_text, 200),
                reason,
                risk,
                locator_by,
                dry_ok,
            };
            set_pause_state(context.app, context.run, index, &label_text, Some(bp));
            let cmd = wait_step_command(context.app, context.run, context.tab);
            set_pause_state(context.app, context.run, index, &label_text, None);
            match cmd {
                FlowStepCommand::Abort => return "stopped",
                FlowStepCommand::Skip => {
                    record(
                        context.app,
                        context.run,
                        FlowRunStep {
                            index,
                            kind: step.kind.clone(),
                            label: clip(&label_text, 200),
                            status: "skipped".into(),
                            detail: "Skipped at breakpoint.".into(),
                            shot: false,
                        },
                    );
                    continue;
                }
                FlowStepCommand::Next => step_once = true,
                FlowStepCommand::Continue => step_once = false,
            }
        }

        set_current(context.app, context.run, Some((index, label_text)));
        let result = run_step(context, step);
        let (status, label, detail) = match &result {
            Ok(outcome) => (
                outcome.status,
                outcome.label.clone(),
                outcome.detail.clone(),
            ),
            Err(error) => ("failed", step_label(step, &context.vars), error.clone()),
        };
        let shot = result.is_err()
            && !stopped(context.run)
            && result
                .as_ref()
                .err()
                .is_none_or(|error| error != "Stopped.")
            && save_shot(context.app, context.run, index, context.tab);
        record(
            context.app,
            context.run,
            FlowRunStep {
                index,
                kind: step.kind.clone(),
                label: clip(&label, 200),
                status: status.into(),
                detail: clip(&detail, 600),
                shot,
            },
        );
        if let Err(error) = result {
            if error.starts_with("A dialog opened")
                && let Some(pending) = super::dialog::current()
            {
                let _ = super::dialog::answer(context.app, pending.tab, false, "");
            }
            if stopped(context.run) || error == "Stopped." {
                return "stopped";
            }
            if !step.optional {
                context
                    .output
                    .push(format!("Step {} failed: {error}", index + 1));
                return "failed";
            }
        }
        if !matches!(step.kind.as_str(), "wait" | "notify" | "assert") {
            driver::wait_load(context.app, context.tab, Duration::from_secs(10));
            thread::sleep(Duration::from_millis(250));
        }
    }
    "done"
}

struct StepOutcome {
    status: &'static str,
    label: String,
    detail: String,
}

fn ok(label: String, detail: impl Into<String>) -> Result<StepOutcome, String> {
    Ok(StepOutcome {
        status: "ok",
        label,
        detail: detail.into(),
    })
}

/// What a step does, in words, for the run history and the editor.
pub fn step_label(step: &FlowStep, vars: &BTreeMap<String, String>) -> String {
    let target = step
        .target
        .as_ref()
        .map(FlowTarget::describe)
        .unwrap_or_else(|| "the focused element".into());
    match step.kind.as_str() {
        "navigate" => format!("Go to {}", clip(&fill_vars(&step.url, vars), 100)),
        "click" => click_label(step, &target),
        "type" => format!(
            "Type \"{}\" into {target}",
            clip(&mask_secrets(&fill_vars(&step.text, vars)), 60)
        ),
        "press" => format!("Press {}", step.keys),
        "select" => format!("Choose {} in {target}", step.values.join(", ")),
        "scroll" => format!(
            "Scroll {}",
            if step.text.is_empty() {
                "down"
            } else {
                &step.text
            }
        ),
        "hover" => format!("Hover over {target}"),
        "wait" => format!("Wait {}s", step.seconds.max(0.1)),
        "waitFor" => format!("Wait for \"{}\"", clip(&step.text, 60)),
        "back" => "Go back".into(),
        "extract" => "Extract data".into(),
        "ai" => format!("AI: {}", clip(&step.prompt, 80)),
        "assert" => match &step.assertion {
            Some(spec) => super::assert::default_label(spec),
            None => format!("Check the page shows \"{}\"", clip(&step.text, 60)),
        },
        "notify" => format!("Notify: {}", clip(&step.text, 60)),
        "upload" => format!("Upload {}", step.values.join(", ")),
        "drag" => drag_label(step),
        "dialog" => format!(
            "Dialog: {}",
            if step.keys == "dismiss" {
                "dismiss"
            } else {
                "accept"
            }
        ),
        "desktopClick" => {
            let verb = if step.text == "right" {
                "Right-click"
            } else if step.clicks >= 2 {
                "Double-click"
            } else {
                "Click"
            };
            let place = format!(
                "{}, {}",
                step.x.unwrap_or(0.0).round(),
                step.y.unwrap_or(0.0).round()
            );
            if step.note.trim().is_empty() {
                format!("Desktop {verb} at {place}")
            } else {
                format!(
                    "Desktop {verb} in {} at {place}",
                    clip(step.note.trim(), 40)
                )
            }
        }
        "desktopDrag" => "Desktop drag".into(),
        "desktopType" => format!("Desktop type \"{}\"", clip(&step.text, 60)),
        "autofillPassword" => format!("Autofill password on {target}"),
        other => format!("Unknown step \"{other}\""),
    }
}

fn click_label(step: &FlowStep, target: &str) -> String {
    let verb = if step.clicks >= 2 {
        "Double-click"
    } else {
        "Click"
    };
    if step.target.is_none()
        && let (Some(x), Some(y)) = (step.x, step.y)
    {
        format!("{verb} at {}, {}", x.round(), y.round())
    } else {
        format!("{verb} {target}")
    }
}

fn drag_label(step: &FlowStep) -> String {
    let from = step
        .target
        .as_ref()
        .map(FlowTarget::describe)
        .unwrap_or_else(|| match (step.x, step.y) {
            (Some(x), Some(y)) => format!("{}, {}", x.round(), y.round()),
            _ => "the start".into(),
        });
    let to = step
        .to
        .as_ref()
        .map(FlowTarget::describe)
        .unwrap_or_else(|| match (step.to_x, step.to_y) {
            (Some(x), Some(y)) => format!("{}, {}", x.round(), y.round()),
            _ => "the end".into(),
        });
    format!("Drag {from} to {to}")
}

fn run_step(context: &mut Context, step: &FlowStep) -> Result<StepOutcome, String> {
    let app = context.app;
    let tab = context.tab;
    let label = step_label(step, &context.vars);
    let desktop = matches!(
        step.kind.as_str(),
        "desktopClick" | "desktopDrag" | "desktopType"
    );
    if desktop && !context.auto.desktop_control {
        return Err("Desktop control is off. Turn it on in Settings, under Automation.".into());
    }
    let page_free =
        desktop || matches!(step.kind.as_str(), "navigate" | "wait" | "notify" | "back");
    if !page_free {
        let url = tabs::tab_info(app, tab)
            .map(|info| info.url)
            .unwrap_or_default();
        if let Verdict::Block(reason) = policy::page(&context.auto, &url) {
            return Err(reason);
        }
    }
    match step.kind.as_str() {
        "navigate" => {
            let address = fill_vars(&step.url, &context.vars);
            let url = tabs::resolve(app, &address);
            if let Verdict::Block(reason) = policy::open(&context.auto, url.as_str()) {
                return Err(reason);
            }
            driver::navigate(app, tab, url.as_str())?;
            ok(label, "Loaded.")
        }
        "click" => {
            let button = if step.keys.is_empty() {
                "left"
            } else {
                step.keys.as_str()
            };
            let double = step.clicks >= 2;
            let armed = super::effects::arm(tab);
            let (healed, detail) = if step.target.is_none()
                && let (Some(x), Some(y)) = (step.x, step.y)
            {
                super::effects::guard_point(app, &context.auto, tab, x, y)?;
                driver::click_at(app, tab, x, y, button, double)?;
                (false, "Clicked.".to_string())
            } else {
                let (element, healed) = find(context, step)?;
                driver::click(app, tab, element, button, double)?;
                (healed, "Clicked.".to_string())
            };
            let detail = finish_action(context, step, &armed, detail)?;
            outcome(healed, label, detail)
        }
        "drag" => {
            let armed = super::effects::arm(tab);
            let from = drag_point(context, step, step.target.as_ref(), step.x, step.y, "start")?;
            let to = drag_point(context, step, step.to.as_ref(), step.to_x, step.to_y, "end")?;
            super::effects::guard_point(app, &context.auto, tab, from.0, from.1)?;
            super::effects::guard_point(app, &context.auto, tab, to.0, to.1)?;
            driver::drag(app, tab, from, to)?;
            let detail = finish_action(context, step, &armed, "Dragged.".into())?;
            ok(label, detail)
        }
        "dialog" => {
            let pending = super::dialog::current().ok_or("No dialog is open.")?;
            if pending.tab != tab {
                return Err("The open dialog belongs to another tab.".into());
            }
            let accept = step.keys != "dismiss";
            let text = fill_vars(&step.text, &context.vars);
            super::dialog::answer(app, tab, accept, &text)?;
            ok(label, "Answered.")
        }
        "desktopClick" => {
            let (x, y) = point_of(step.x, step.y, "Choose a point on the screen.")?;
            let button = if step.clicks >= 2 {
                "double"
            } else if step.keys == "right" {
                "right"
            } else {
                "left"
            };
            super::desktop::click_button(x, y, button)?;
            ok(label, "Clicked.")
        }
        "desktopDrag" => {
            let from = point_of(step.x, step.y, "Choose where the drag starts.")?;
            let to = point_of(step.to_x, step.to_y, "Choose where the drag ends.")?;
            super::desktop::drag(from.0, from.1, to.0, to.1)?;
            ok(label, "Dragged.")
        }
        "desktopType" => {
            let raw = fill_vars(&step.text, &context.vars);
            let (text, _) = fill_secrets(app, &raw)?;
            if text.is_empty() {
                return Err("Enter the text to type.".into());
            }
            super::desktop::type_text(&text)?;
            ok(label, "Typed.")
        }
        "type" => {
            let raw = fill_vars(&step.text, &context.vars);
            let (text, _) = fill_secrets(app, &raw)?;
            let element = match &step.target {
                Some(_) => Some(find(context, step)?),
                None => None,
            };
            driver::type_text(
                app,
                tab,
                element.map(|(element, _)| element),
                &text,
                true,
                false,
            )?;
            outcome(element.is_some_and(|(_, healed)| healed), label, "Typed.")
        }
        "press" => {
            if step.keys.trim().is_empty() {
                return Err("Choose a key to press.".into());
            }
            driver::press(app, tab, step.keys.trim())?;
            ok(label, "Pressed.")
        }
        "select" => {
            let (element, healed) = find(context, step)?;
            let values: Vec<String> = step
                .values
                .iter()
                .map(|value| fill_vars(value, &context.vars))
                .collect();
            let picked = driver::select(app, tab, element, &values)?;
            outcome(healed, label, format!("Selected {}.", picked.join(", ")))
        }
        "scroll" => {
            let screens = if step.seconds > 0.0 {
                step.seconds.min(50.0)
            } else {
                1.0
            };
            let (amount, horizontal) = match step.text.trim() {
                "up" => (-screens, false),
                "left" => (-screens, true),
                "right" => (screens, true),
                _ => (screens, false),
            };
            let element = match &step.target {
                Some(_) => Some(find(context, step)?.0),
                None => None,
            };
            let detail = driver::scroll(app, tab, element, amount, horizontal)?;
            ok(label, detail)
        }
        "hover" => {
            let (element, healed) = find(context, step)?;
            driver::hover(app, tab, element)?;
            outcome(healed, label, "Done.")
        }
        "wait" => {
            let seconds = if step.seconds > 0.0 {
                step.seconds.min(3600.0)
            } else {
                1.0
            };
            sleep_checked(context.run, Duration::from_secs_f64(seconds))?;
            ok(label, "Waited.")
        }
        "waitFor" => {
            let text = fill_vars(&step.text, &context.vars);
            let selector = step
                .target
                .as_ref()
                .map(|target| target.css.clone())
                .filter(|_| step.text.is_empty())
                .unwrap_or_default();
            let query = if step.keys == "gone" {
                WaitQuery {
                    gone: text,
                    ..WaitQuery::default()
                }
            } else {
                WaitQuery {
                    text,
                    selector,
                    ..WaitQuery::default()
                }
            };
            let limit = if step.seconds > 0.0 {
                step.seconds.min(600.0)
            } else {
                15.0
            };
            if driver::wait_for(app, tab, &query, Duration::from_secs_f64(limit))? {
                ok(label, "Done.")
            } else {
                Err("Timed out.".into())
            }
        }
        "back" => {
            driver::back(app, tab)?;
            ok(label, "Went back.")
        }
        "extract" => {
            let rows = match &step.spec {
                Some(spec) if !spec.item.trim().is_empty() => {
                    extract::collect(app, tab, spec, step.pages.max(1), &step.text)?
                }
                _ if !step.prompt.trim().is_empty() => {
                    extract::ai_rows(app, tab, &fill_vars(&step.prompt, &context.vars))?
                }
                _ => return Err("Pick what to extract first.".into()),
            };
            let count = rows.len();
            context.rows.extend(rows);
            context
                .vars
                .insert("rows".into(), context.rows.len().to_string());
            context.output.push(format!("Extracted {count} rows."));
            ok(format!("Extract {count} rows"), format!("{count} rows."))
        }
        "ai" => {
            let prompt = fill_vars(&step.prompt, &context.vars);
            if prompt.trim().is_empty() {
                return Err("Describe what the AI should do.".into());
            }
            let result = run_agent(context, &prompt, step)?;
            context.vars.insert("output".into(), result.clone());
            context.output.push(result.clone());
            ok(label, clip(&result, 600))
        }
        "assert" => {
            if let Some(spec) = &step.assertion {
                let filled = fill_assertion_vars(spec, &context.vars);
                let joined_output = context.output.join("\n");
                let eval_ctx = super::assert::EvalContext {
                    app,
                    tab,
                    output: &joined_output,
                    rows: &context.rows,
                };
                let result = super::assert::evaluate_one(&eval_ctx, &filled);
                if result.passed {
                    ok(label, result.detail)
                } else if result.soft {
                    ok(
                        label,
                        format!("Soft assertion failed (ignored): {}", result.detail),
                    )
                } else {
                    Err(result.detail)
                }
            } else {
                let text = fill_vars(&step.text, &context.vars);
                let limit = if step.seconds > 0.0 {
                    step.seconds.min(120.0)
                } else {
                    5.0
                };
                let query = WaitQuery {
                    text: text.clone(),
                    ..WaitQuery::default()
                };
                if driver::wait_for(app, tab, &query, Duration::from_secs_f64(limit))? {
                    ok(label, "Found.")
                } else {
                    Err(format!("The page doesn't show \"{}\".", clip(&text, 80)))
                }
            }
        }
        "notify" => {
            let body = fill_vars(&step.text, &context.vars);
            system::toast(&context.flow.name, &clip(&body, 300), "");
            context.output.push(body.clone());
            ok(label, "Sent.")
        }
        "upload" => {
            let (element, healed) = find(context, step)?;
            let paths: Vec<String> = step
                .values
                .iter()
                .map(|value| fill_vars(value, &context.vars))
                .collect();
            driver::upload(app, tab, element, &paths)?;
            outcome(healed, label, "Files attached.")
        }
        "autofillPassword" => {
            if !context.flow.allow_password_autofill {
                return Err(
                    "Password autofill is disabled for this flow. Enable \"Allow password autofill\" on the flow to run this step."
                        .into(),
                );
            }
            let located = match &step.target {
                Some(target) => Some(find_at(context, step, target)?),
                None => None,
            };
            let element = located.map(|(elem, _)| elem);
            let healed = located.is_some_and(|(_, healed)| healed);
            let result = crate::automation::agent::tools::browser::trigger_password_autofill(
                app, tab, element,
            )?;
            if result.filled {
                outcome(healed, label, result.detail)
            } else if result.menu_open {
                if context.flow.background {
                    return Err(format!(
                        "Password autofill opened an interactive menu in a background flow: {}",
                        result.detail
                    ));
                }
                outcome(healed, label, result.detail)
            } else {
                Err(result.detail)
            }
        }
        _ => Ok(StepOutcome {
            status: "skipped",
            label,
            detail: "This step needs a newer version of ce-automator.".into(),
        }),
    }
}

fn outcome(healed: bool, label: String, detail: impl Into<String>) -> Result<StepOutcome, String> {
    let detail = detail.into();
    if healed {
        Ok(StepOutcome {
            status: "healed",
            label,
            detail: format!("{detail} Found the element another way and updated the step."),
        })
    } else {
        ok(label, detail)
    }
}

fn point_of(x: Option<f64>, y: Option<f64>, missing: &str) -> Result<(f64, f64), String> {
    match (x, y) {
        (Some(x), Some(y)) => Ok((x, y)),
        _ => Err(missing.into()),
    }
}

fn drag_point(
    context: &mut Context,
    step: &FlowStep,
    target: Option<&FlowTarget>,
    x: Option<f64>,
    y: Option<f64>,
    which: &str,
) -> Result<(f64, f64), String> {
    if let Some(target) = target {
        let (element, _) = find_at(context, step, target)?;
        return driver::element_point(context.app, context.tab, element);
    }
    point_of(x, y, &format!("Choose the {which} of the drag."))
}

/// Applies a click's download and new tab, and fails when a dialog opened with no dialog step next.
fn finish_action(
    context: &mut Context,
    step: &FlowStep,
    armed: &super::effects::Armed,
    mut detail: String,
) -> Result<String, String> {
    let effect = super::effects::collect(context.app, armed, Duration::from_millis(1500));
    if !effect.file_name.is_empty() {
        context.vars.insert("file".into(), effect.file_name.clone());
        context.vars.insert("path".into(), effect.file_path.clone());
        detail.push_str(&format!(
            " Download: {} at {}.",
            effect.file_name, effect.file_path
        ));
    }
    if step.follow {
        if let Some(tab) = effect.tab {
            context.tab = tab;
            context.driving.watch(tab);
            if context.run != 0 {
                runtime_lock().tabs.insert(context.run, tab);
            }
            tabs::set_automated(context.app, tab, true);
            detail.push_str(&format!(" Continued in tab {tab}."));
        } else if !effect.window.is_empty() {
            detail.push_str(" A window opened. This flow stays on the current tab.");
        }
    } else if let Some(tab) = effect.tab {
        detail.push_str(&format!(" Opened tab {tab}."));
    } else if !effect.window.is_empty() {
        detail.push_str(&format!(" Opened a window ({}).", effect.window));
    }
    if let Some(pending) = super::dialog::current()
        && (pending.tab == context.tab || pending.tab == armed.opener)
        && !upcoming_dialog(context, step)
    {
        return Err(format!("A dialog opened: {}", clip(&pending.message, 200)));
    }
    Ok(detail)
}

fn upcoming_dialog(context: &Context, step: &FlowStep) -> bool {
    let Some(pos) = context
        .flow
        .steps
        .iter()
        .position(|item| item.id == step.id)
    else {
        return false;
    };
    context
        .flow
        .steps
        .iter()
        .skip(pos + 1)
        .find(|item| !item.disabled)
        .is_some_and(|item| item.kind == "dialog")
}

/// Finds a step's element: its saved locators first, waiting for the page, then the AI.
fn find(context: &mut Context, step: &FlowStep) -> Result<(u32, bool), String> {
    let target = step.target.clone().ok_or("This step has no element.")?;
    find_at(context, step, &target)
}

fn find_at(
    context: &mut Context,
    step: &FlowStep,
    target: &FlowTarget,
) -> Result<(u32, bool), String> {
    let strict = step.heal_mode == "strict";
    let value = serde_json::to_value(&target).map_err(|error| error.to_string())?;
    let start = Instant::now();
    loop {
        if stopped(context.run) {
            return Err("Stopped.".into());
        }
        if let Some((element, by)) = driver::locate(context.app, context.tab, &value)? {
            let healed = matches!(by.as_str(), "text" | "xpath");
            if healed && !strict {
                remember(context, step, target, element);
            }
            return Ok((element, healed && !strict));
        }
        if start.elapsed() >= FIND_TIMEOUT {
            break;
        }
        thread::sleep(Duration::from_millis(400));
    }
    if strict {
        return Err(format!(
            "Couldn't find {} on the page (strict heal mode).",
            target.describe()
        ));
    }
    let element = heal_with_ai(context, target)?;
    remember(context, step, target, element);
    Ok((element, true))
}

fn remember(context: &mut Context, step: &FlowStep, old: &FlowTarget, element: u32) {
    let Ok(fresh) = driver::locators_of(context.app, context.tab, element) else {
        return;
    };
    let Ok(mut target) = serde_json::from_value::<FlowTarget>(fresh) else {
        return;
    };
    target.description = old.description.clone();
    context.healed.retain(|(id, _)| *id != step.id);
    context.healed.push((step.id.clone(), target));
}

fn heal_with_ai(context: &Context, target: &FlowTarget) -> Result<u32, String> {
    let missing = format!("Couldn't find {} on the page.", target.describe());
    let current = settings::get(context.app);
    if !ai::available(context.app, &current) {
        return Err(missing);
    }
    let snap = driver::snapshot(context.app, context.tab)?;
    let prompt = format!(
        "A saved browser automation step needs this element:\n{}\nIt was recorded as role \"{}\", name \"{}\", text \"{}\", tag <{}>.\n\nThe page now has these elements:\n{}\n\nReply with JSON {{\"ref\": <number>}} for the element that does the same job, or {{\"ref\": null}} if none does.",
        target.describe(),
        target.role,
        target.name,
        clip(&target.text, 80),
        target.tag,
        snap.render(),
    );
    let reply = ai::complete(
        context.app,
        &current,
        &context.auto.agent_model,
        "You match elements between two versions of a web page. Answer with JSON only.",
        &prompt,
        true,
        Duration::from_secs(60),
    )
    .map_err(|_| missing.clone())?;
    let parsed: Value =
        serde_json::from_str(extract::json_block(&reply)).map_err(|_| missing.clone())?;
    let element = parsed
        .get("ref")
        .and_then(Value::as_u64)
        .ok_or(missing.clone())? as u32;
    driver::element_info(context.app, context.tab, element).map_err(|_| missing)?;
    Ok(element)
}

/// Hands one step to the agent in the run's tab and waits for its answer. The step's own
/// autonomy, model, token budget and access override the defaults.
fn run_agent(context: &Context, prompt: &str, step: &FlowStep) -> Result<String, String> {
    let id = agent::start_with(
        context.app,
        context.tab,
        prompt,
        agent::StartOptions {
            autonomy: step.autonomy.clone(),
            model: step.model.trim().to_string(),
            budget: step.budget,
            access: step.access.clone(),
            background: context.flow.background,
            ..agent::StartOptions::default()
        },
    )?;
    let start = Instant::now();
    loop {
        if stopped(context.run) {
            agent::stop(context.app, id);
            return Err("Stopped.".into());
        }
        let run = agent::runs()
            .into_iter()
            .find(|run| run.id == id)
            .ok_or("The agent run was removed.")?;
        match run.status.as_str() {
            "done" => return Ok(run.result),
            "failed" | "stopped" => {
                return Err(if run.result.is_empty() {
                    "The agent stopped.".into()
                } else {
                    run.result
                });
            }
            _ => {}
        }
        if start.elapsed() > AI_STEP_TIMEOUT {
            agent::stop(context.app, id);
            return Err("The agent took too long.".into());
        }
        thread::sleep(Duration::from_millis(500));
    }
}

// Playwright export.

const ARIA_ROLES: &[&str] = &[
    "button",
    "link",
    "checkbox",
    "radio",
    "tab",
    "menuitem",
    "menuitemcheckbox",
    "menuitemradio",
    "option",
    "switch",
    "combobox",
    "textbox",
    "searchbox",
    "slider",
    "spinbutton",
    "treeitem",
    "gridcell",
    "listbox",
    "heading",
    "img",
];

fn js_string(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into())
}

fn playwright_frame_root(target: &FlowTarget) -> String {
    let frame = target.frame.trim();
    if frame.is_empty() {
        "page".to_string()
    } else {
        format!(
            "page.frameLocator({})",
            js_string(&format!("iframe[src*={}]", js_string(frame)))
        )
    }
}

fn playwright_locator(target: &FlowTarget) -> String {
    let root = playwright_frame_root(target);
    if let Some((attribute, value)) = target.test_id.split_once('=') {
        if attribute == "data-testid" {
            return format!("{root}.getByTestId({})", js_string(value));
        }
        return format!(
            "{root}.locator({})",
            js_string(&format!("[{attribute}={}]", js_string(value)))
        );
    }
    if target.css.starts_with('#') {
        return format!("{root}.locator({})", js_string(&target.css));
    }
    if ARIA_ROLES.contains(&target.role.as_str()) && !target.name.trim().is_empty() {
        return format!(
            "{root}.getByRole({}, {{ name: {}, exact: true }})",
            js_string(&target.role),
            js_string(target.name.trim())
        );
    }
    if !target.css.is_empty() {
        return format!("{root}.locator({})", js_string(&target.css));
    }
    if !target.text.trim().is_empty() {
        return format!(
            "{root}.getByText({}, {{ exact: true }})",
            js_string(target.text.trim())
        );
    }
    format!(
        "{root}.locator({})",
        js_string(&format!("xpath={}", target.xpath))
    )
}

fn env_var_name(raw: &str) -> String {
    let out: String = raw
        .trim()
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect();
    if out.is_empty() {
        "PARAM".to_string()
    } else if out.starts_with(|c: char| c.is_ascii_digit()) {
        format!("V_{out}")
    } else {
        out
    }
}

fn js_prop_access(obj: &str, key: &str) -> String {
    let valid_ident = !key.is_empty()
        && key
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$');
    if valid_ident {
        format!("{obj}.{key}")
    } else {
        format!("{obj}[{}]", js_string(key))
    }
}

fn collect_playwright_params(flow: &Flow) -> BTreeMap<String, (String, bool)> {
    let mut params = BTreeMap::new();
    for spec in &flow.variable_specs {
        let name = spec.name.trim();
        if name.is_empty() || name.starts_with("secret:") {
            continue;
        }
        let default = flow
            .variables
            .get(name)
            .cloned()
            .unwrap_or_else(|| spec.default_value.clone());
        params.insert(name.to_string(), (default, spec.kind == "secret"));
    }
    for (name, val) in &flow.variables {
        let trimmed = name.trim();
        if trimmed.is_empty() || trimmed.starts_with("secret:") || params.contains_key(trimmed) {
            continue;
        }
        params.insert(trimmed.to_string(), (val.clone(), false));
    }
    params
}

/// `{{secret:name}}` becomes `process.env.NAME`, and declared flow variables become `PARAMS.name`.
fn playwright_expr(text: &str, params: &BTreeMap<String, (String, bool)>) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut literal = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        literal.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            literal.push_str(&rest[start..]);
            rest = "";
            break;
        };
        let key = after[..end].trim();
        if let Some(secret_name) = key.strip_prefix("secret:") {
            if !literal.is_empty() {
                parts.push(js_string(&literal));
                literal.clear();
            }
            let env = env_var_name(secret_name);
            parts.push(format!("(process.env.{env} ?? \"\")"));
        } else if params.contains_key(key) {
            if !literal.is_empty() {
                parts.push(js_string(&literal));
                literal.clear();
            }
            parts.push(format!("({} ?? \"\")", js_prop_access("PARAMS", key)));
        } else {
            literal.push_str(&rest[start..start + 2 + end + 2]);
        }
        rest = &after[end + 2..];
    }
    literal.push_str(rest);
    if !literal.is_empty() || parts.is_empty() {
        parts.push(js_string(&literal));
    }
    parts.join(" + ")
}

fn playwright_regex_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if matches!(
            ch,
            '\\' | '^' | '$' | '.' | '|' | '?' | '*' | '+' | '(' | ')' | '[' | ']' | '{' | '}'
        ) {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

fn playwright_assertion(
    spec: &crate::automation::assert::AssertionSpec,
    params: &BTreeMap<String, (String, bool)>,
) -> Vec<String> {
    let first_non_empty = |candidates: &[&str]| -> String {
        candidates
            .iter()
            .map(|s| s.trim())
            .find(|s| !s.is_empty())
            .unwrap_or("")
            .to_string()
    };
    let expect_prefix = if spec.soft { "expect.soft" } else { "expect" };
    match spec.kind.as_str() {
        "urlMatch" => {
            let pat = first_non_empty(&[&spec.pattern, &spec.expected, &spec.text]);
            if pat.is_empty() {
                return vec!["// URL assertion skipped (empty pattern)".into()];
            }
            if spec.mode.trim() == "exact" && !pat.contains("{{") {
                vec![format!(
                    "await {expect_prefix}(page).toHaveURL({});",
                    js_string(&pat)
                )]
            } else if spec.mode.trim() == "contains" || !pat.contains('*') {
                let re = playwright_regex_escape(&pat);
                vec![format!(
                    "await {expect_prefix}(page).toHaveURL(new RegExp({}, \"i\"));",
                    js_string(&re)
                )]
            } else {
                let re = pat
                    .split('*')
                    .map(playwright_regex_escape)
                    .collect::<Vec<_>>()
                    .join(".*");
                vec![format!(
                    "await {expect_prefix}(page).toHaveURL(new RegExp({}, \"i\"));",
                    js_string(&format!("^{re}$"))
                )]
            }
        }
        "textPresent" => {
            let text = first_non_empty(&[&spec.text, &spec.expected, &spec.pattern]);
            vec![format!(
                "await {expect_prefix}(page.getByText({}).first()).toBeVisible();",
                playwright_expr(&text, params)
            )]
        }
        "textAbsent" => {
            let text = first_non_empty(&[&spec.text, &spec.expected, &spec.pattern]);
            vec![format!(
                "await {expect_prefix}(page.getByText({})).toHaveCount(0);",
                playwright_expr(&text, params)
            )]
        }
        "selectorCount" => {
            let sel = first_non_empty(&[&spec.selector, &spec.pattern]);
            if sel.is_empty() {
                return vec!["// Selector count assertion skipped (empty selector)".into()];
            }
            let min = spec.min.unwrap_or(if spec.max.is_some() { 0 } else { 1 });
            match spec.max {
                Some(max) if min == max => vec![format!(
                    "await {expect_prefix}(page.locator({})).toHaveCount({min});",
                    js_string(&sel)
                )],
                Some(max) => vec![
                    format!(
                        "{expect_prefix}(await page.locator({}).count()).toBeGreaterThanOrEqual({min});",
                        js_string(&sel)
                    ),
                    format!(
                        "{expect_prefix}(await page.locator({}).count()).toBeLessThanOrEqual({max});",
                        js_string(&sel)
                    ),
                ],
                None => vec![format!(
                    "{expect_prefix}(await page.locator({}).count()).toBeGreaterThanOrEqual({min});",
                    js_string(&sel)
                )],
            }
        }
        "elementState" => {
            let loc = if let Some(target) = &spec.target {
                playwright_locator(target)
            } else if !spec.selector.trim().is_empty() {
                format!("page.locator({})", js_string(spec.selector.trim()))
            } else {
                return vec!["// Element state assertion skipped (no target)".into()];
            };
            let attr = spec.attr.trim();
            let expected = playwright_expr(spec.expected.trim(), params);
            match attr.to_ascii_lowercase().as_str() {
                "visible" | "exists" => {
                    if spec.expected.trim().eq_ignore_ascii_case("false") {
                        vec![format!("await {expect_prefix}({loc}).toBeHidden();")]
                    } else {
                        vec![format!("await {expect_prefix}({loc}).toBeVisible();")]
                    }
                }
                "checked" => vec![format!(
                    "await {expect_prefix}({loc}).toBeChecked({{ checked: {} }});",
                    !spec.expected.trim().eq_ignore_ascii_case("false")
                )],
                "disabled" => {
                    if spec.expected.trim().eq_ignore_ascii_case("false") {
                        vec![format!("await {expect_prefix}({loc}).toBeEnabled();")]
                    } else {
                        vec![format!("await {expect_prefix}({loc}).toBeDisabled();")]
                    }
                }
                "value" => vec![format!(
                    "await {expect_prefix}({loc}).toHaveValue({expected});"
                )],
                "" | "text" => {
                    if spec.mode.trim() == "exact" {
                        vec![format!(
                            "await {expect_prefix}({loc}).toHaveText({expected});"
                        )]
                    } else if spec.expected.trim().is_empty() {
                        vec![format!("await {expect_prefix}({loc}).not.toBeEmpty();")]
                    } else {
                        vec![format!(
                            "await {expect_prefix}({loc}).toContainText({expected});"
                        )]
                    }
                }
                _ => vec![format!(
                    "await {expect_prefix}({loc}).toHaveAttribute({}, {expected});",
                    js_string(attr)
                )],
            }
        }
        _ => vec![format!(
            "// {} (evaluated in ce-automator)",
            crate::automation::assert::default_label(spec)
        )],
    }
}

pub fn playwright(app: &AppHandle, id: &str) -> Result<String, String> {
    let flow = flow(app, id).ok_or("That flow no longer exists.")?;
    Ok(playwright_script(&flow))
}

fn playwright_click(step: &FlowStep, locator: &str) -> String {
    let method = if step.clicks >= 2 {
        "dblclick"
    } else {
        "click"
    };
    if step.target.is_none()
        && let (Some(x), Some(y)) = (step.x, step.y)
    {
        return format!("await page.mouse.{method}({}, {});", x.round(), y.round());
    }
    match step.keys.as_str() {
        "right" => format!("await {locator}.{method}({{ button: \"right\" }});"),
        "middle" => format!("await {locator}.{method}({{ button: \"middle\" }});"),
        _ => format!("await {locator}.{method}();"),
    }
}

fn playwright_drag(step: &FlowStep) -> String {
    if let (Some(from), Some(to)) = (&step.target, &step.to) {
        return format!(
            "await {}.dragTo({});",
            playwright_locator(from),
            playwright_locator(to)
        );
    }
    if let (Some(x), Some(y), Some(x2), Some(y2)) = (step.x, step.y, step.to_x, step.to_y) {
        return format!(
            "await page.mouse.move({}, {});\n  await page.mouse.down();\n  await page.mouse.move({}, {});\n  await page.mouse.up();",
            x.round(),
            y.round(),
            x2.round(),
            y2.round()
        );
    }
    "// Drag (needs a start and an end)".into()
}

fn playwright_dialog(step: &FlowStep, vars: &BTreeMap<String, String>) -> String {
    let text = fill_vars(&step.text, vars);
    if step.keys == "dismiss" {
        "page.once(\"dialog\", dialog => dialog.dismiss());".into()
    } else if text.is_empty() {
        "page.once(\"dialog\", dialog => dialog.accept());".into()
    } else {
        format!(
            "page.once(\"dialog\", dialog => dialog.accept({}));",
            js_string(&text)
        )
    }
}

pub fn playwright_script(flow: &Flow) -> String {
    let vars = &flow.variables;
    let params = collect_playwright_params(flow);
    let mut lines = vec![
        "import { test, expect } from \"@playwright/test\";".to_string(),
        String::new(),
    ];
    if !params.is_empty() {
        lines.push("const PARAMS = {".to_string());
        for (name, (default_val, is_secret)) in &params {
            let key_lit = js_string(name);
            let env = env_var_name(name);
            if *is_secret {
                lines.push(format!("  {key_lit}: process.env.{env} ?? \"\","));
            } else {
                lines.push(format!(
                    "  {key_lit}: process.env.{env} ?? {},",
                    js_string(default_val)
                ));
            }
        }
        lines.push("};".to_string());
        lines.push(String::new());
    }
    lines.push(format!(
        "test({}, async ({{ page }}) => {{",
        js_string(&flow.name)
    ));
    if !flow.start_url.is_empty() {
        lines.push(format!(
            "  await page.goto({});",
            playwright_expr(&flow.start_url, &params)
        ));
    }
    let steps: Vec<&FlowStep> = flow.steps.iter().filter(|step| !step.disabled).collect();
    for (index, step) in steps.iter().enumerate() {
        if step.kind == "dialog" {
            if index == 0 || steps[index - 1].kind == "dialog" {
                lines.push(format!("  {}", playwright_dialog(step, vars)));
            }
            continue;
        }
        if steps
            .get(index + 1)
            .is_some_and(|next| next.kind == "dialog")
        {
            lines.push(format!("  {}", playwright_dialog(steps[index + 1], vars)));
        }
        let locator = step
            .target
            .as_ref()
            .map(playwright_locator)
            .unwrap_or_else(|| "page.locator(\":focus\")".into());
        let step_lines: Vec<String> = match step.kind.as_str() {
            "navigate" => vec![format!(
                "await page.goto({});",
                playwright_expr(&step.url, &params)
            )],
            "click" => vec![playwright_click(step, &locator)],
            "drag" => vec![playwright_drag(step)],
            "type" => vec![format!(
                "await {locator}.fill({});",
                playwright_expr(&step.text, &params)
            )],
            "press" => vec![format!("await page.keyboard.press({});", js_string(&step.keys))],
            "select" => vec![format!(
                "await {locator}.selectOption([{}]);",
                step.values
                    .iter()
                    .map(|value| format!("{{ label: {} }}", playwright_expr(value, &params)))
                    .collect::<Vec<_>>()
                    .join(", ")
            )],
            "scroll" => {
                let screens = if step.seconds > 0.0 {
                    step.seconds
                } else {
                    1.0
                };
                let sign = if matches!(step.text.as_str(), "up" | "left") {
                    -1.0
                } else {
                    1.0
                };
                if matches!(step.text.as_str(), "left" | "right") {
                    vec![format!(
                        "await page.mouse.wheel({}, 0);",
                        (sign * screens * 800.0).round()
                    )]
                } else {
                    vec![format!(
                        "await page.mouse.wheel(0, {});",
                        (sign * screens * 800.0).round()
                    )]
                }
            }
            "hover" => vec![format!("await {locator}.hover();")],
            "wait" => vec![format!(
                "await page.waitForTimeout({});",
                ((if step.seconds > 0.0 {
                    step.seconds
                } else {
                    1.0
                }) * 1000.0)
                    .round()
            )],
            "waitFor" => vec![format!(
                "await page.getByText({}).first().waitFor();",
                playwright_expr(&step.text, &params)
            )],
            "back" => vec!["await page.goBack();".into()],
            "assert" => {
                if let Some(spec) = &step.assertion {
                    playwright_assertion(spec, &params)
                } else {
                    vec![format!(
                        "await expect(page.getByText({}).first()).toBeVisible();",
                        playwright_expr(&step.text, &params)
                    )]
                }
            }
            "upload" => vec![format!(
                "await {locator}.setInputFiles([{}]);",
                step.values
                    .iter()
                    .map(|value| playwright_expr(value, &params))
                    .collect::<Vec<_>>()
                    .join(", ")
            )],
            "autofillPassword" => vec![
                "// Autofill password (runs only in ce-automator): provide credentials via env vars in Playwright".into(),
                "const autofillUser = process.env.AUTOFILL_USERNAME ?? \"\";".into(),
                "const autofillPass = process.env.AUTOFILL_PASSWORD ?? \"\";".into(),
                "void autofillUser; void autofillPass;".into(),
            ],
            "extract" | "ai" | "notify" | "desktopClick" | "desktopDrag" | "desktopType" => {
                vec![format!("// {} (runs only in ce-automator)", step_label(step, vars))]
            }
            other => vec![format!("// Unknown step \"{other}\"")],
        };
        for line in step_lines {
            lines.push(format!("  {line}"));
        }
    }
    for assertion in &flow.assertions {
        for line in playwright_assertion(assertion, &params) {
            lines.push(format!("  {line}"));
        }
    }
    lines.push("});".into());
    lines.push(String::new());
    lines.join("\n")
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SchedulePromotionRequest {
    pub name: String,
    pub mode: String,
    pub trigger_kind: String,
    pub minutes: u32,
    pub time: String,
    pub days: Vec<u8>,
    pub cron: String,
    pub notify_mode: String,
    pub monitor_prompt: String,
    pub background: bool,
}

/// Promotes an agent run's goal, steps, and verification assertions into a saved scheduled Flow.
pub fn promote_schedule_from_parts(
    app: &AppHandle,
    goal: &str,
    start_url: &str,
    steps: Vec<FlowStep>,
    assertions: Vec<crate::automation::assert::AssertionSpec>,
    model: String,
    budget: u64,
    access: Option<crate::automation::agent::AgentAccess>,
    request: SchedulePromotionRequest,
) -> Result<Flow, String> {
    let trigger_kind = match request.trigger_kind.trim() {
        "" => "daily",
        kind @ ("interval" | "daily" | "weekly" | "cron" | "pageChange") => kind,
        other => return Err(format!("Unsupported schedule trigger \"{other}\".")),
    };
    if trigger_kind == "cron" {
        scheduler::CronSchedule::parse(&request.cron)?;
    }
    let trigger = FlowTrigger {
        kind: trigger_kind.to_string(),
        enabled: true,
        minutes: if request.minutes == 0 {
            60
        } else {
            request.minutes
        },
        time: if request.time.trim().is_empty() {
            "09:00".into()
        } else {
            request.time.clone()
        },
        days: request.days.clone(),
        cron: request.cron.clone(),
        ..FlowTrigger::default()
    };
    let notify_mode = match request.notify_mode.trim() {
        "" => "onChange".to_string(),
        mode @ ("always" | "onChange" | "onFail") => mode.to_string(),
        _ => "onChange".to_string(),
    };

    let use_steps = request.mode.trim() != "ai" && !steps.is_empty();
    let mut flow = if use_steps {
        let draft =
            crate::automation::playbook::build_draft(0, goal, start_url, &steps, &assertions);
        Flow {
            name: draft.name,
            description: draft.description,
            start_url: draft.start_url,
            steps: draft.steps,
            variables: draft.variables,
            variable_specs: draft.variable_specs,
            assertions: draft.assertions,
            allow_password_autofill: draft.allow_password_autofill,
            ..Flow::default()
        }
    } else {
        let prompt = goal.trim();
        if prompt.is_empty() {
            return Err("Describe what the scheduled agent should do.".into());
        }
        let allow_password_autofill = access.as_ref().is_some_and(|a| a.password_autofill);
        let ai_step = FlowStep {
            kind: "ai".into(),
            prompt: prompt.to_string(),
            autonomy: "auto".into(),
            model: clip(model.trim(), 120),
            budget,
            access,
            ..new_step()
        };
        Flow {
            name: clip(
                prompt
                    .lines()
                    .map(str::trim)
                    .find(|l| !l.is_empty())
                    .unwrap_or("Scheduled task"),
                80,
            ),
            description: clip(prompt, 500),
            start_url: start_url.trim().to_string(),
            steps: vec![ai_step],
            assertions,
            allow_password_autofill,
            ..Flow::default()
        }
    };

    if !request.name.trim().is_empty() {
        flow.name = request.name.trim().to_string();
    }
    flow.triggers = vec![trigger];
    flow.notify = true;
    flow.notify_mode = notify_mode;
    flow.monitor_prompt = clip(request.monitor_prompt.trim(), 1000);
    flow.background = request.background;
    flow.paused = false;

    save(app, flow)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_and_new_fields_survive() {
        let raw = r#"{"flows":[{"id":"a","name":"A","steps":[{"id":"s","kind":"teleport","future":{"x":1}}],"newField":true}]}"#;
        let store: Store = serde_json::from_str(raw).unwrap();
        let flow = &store.flows[0];
        assert_eq!(flow.steps[0].kind, "teleport");
        assert_eq!(flow.steps[0].extra.get("future"), Some(&json!({ "x": 1 })));
        assert_eq!(flow.extra.get("newField"), Some(&json!(true)));
        let written = serde_json::to_value(&store).unwrap();
        assert_eq!(written["flows"][0]["steps"][0]["future"]["x"], 1);
        let empty: Store = serde_json::from_str("{}").unwrap();
        assert!(empty.flows.is_empty());
    }

    #[test]
    fn older_files_get_the_new_defaults() {
        let raw = r#"{"flows":[{"id":"a","steps":[{"id":"s","kind":"click"}]}],"runs":[{"id":3,"flowId":"a","status":"running","steps":[{"index":0,"status":"ok"}]}]}"#;
        let store: Store = serde_json::from_str(raw).unwrap();
        assert!(!store.flows[0].paused);
        assert!(!store.flows[0].steps[0].disabled);
        let run = &store.runs[0];
        assert_eq!((run.current, run.from_step, run.to_step), (None, 0, None));
        assert!(!run.steps[0].shot);
        let written = serde_json::to_value(&store).unwrap();
        let again: Store = serde_json::from_value(written.clone()).unwrap();
        assert_eq!(serde_json::to_value(&again).unwrap(), written);
    }

    #[test]
    fn runs_are_capped_per_flow_and_overall() {
        let run = |id: u32, flow: &str, status: &str| FlowRun {
            id,
            flow_id: flow.into(),
            status: status.into(),
            ..FlowRun::default()
        };
        let mut runs: Vec<FlowRun> = (1..=30).map(|id| run(id, "a", "done")).collect();
        runs.push(run(31, "b", "done"));
        runs.insert(0, run(100, "a", "running"));
        let removed = trim_runs(&mut runs);
        assert_eq!(removed.len(), 5);
        assert!(removed.iter().all(|run| run.flow_id == "a" && run.id <= 5));
        assert!(runs.iter().any(|run| run.id == 100));
        assert_eq!(
            runs.iter().filter(|run| run.flow_id == "a").count(),
            MAX_FLOW_RUNS + 1
        );

        let mut many: Vec<FlowRun> = (1..=400)
            .map(|id| run(id, &format!("f{id}"), "failed"))
            .collect();
        trim_runs(&mut many);
        assert_eq!(many.len(), MAX_RUNS);
        assert_eq!(many[0].id, 101);
    }

    #[test]
    fn exports_import_as_new_paused_flows() {
        let flow = Flow {
            id: "keep-me-out".into(),
            name: "Prices".into(),
            steps: vec![FlowStep {
                id: "s1".into(),
                kind: "click".into(),
                ..FlowStep::default()
            }],
            triggers: vec![FlowTrigger::default()],
            last_run: 5,
            last_status: "done".into(),
            ..Flow::default()
        };
        let text = export_value(&flow).to_string();
        let imported = parse_export(&text).unwrap();
        assert_eq!(imported.name, "Prices");
        assert!(imported.id.is_empty());
        assert!(imported.steps[0].id.is_empty());
        assert_eq!((imported.last_run, imported.paused), (0, true));

        let bare = serde_json::to_string(&Flow {
            triggers: Vec::new(),
            ..flow.clone()
        })
        .unwrap();
        assert!(!parse_export(&bare).unwrap().paused);
        assert!(parse_export("{\"name\":\"no steps\"}").is_err());
        assert!(parse_export("not json").is_err());
    }

    #[test]
    fn variables_fill_but_secrets_wait() {
        let mut vars = BTreeMap::new();
        vars.insert("city".to_string(), "Oslo".to_string());
        assert_eq!(
            fill_vars("Weather in {{city}} {{secret:pw}} {{missing}}", &vars),
            "Weather in Oslo {{secret:pw}} {{missing}}"
        );
    }

    #[test]
    fn exports_playwright() {
        let flow = Flow {
            name: "Search".into(),
            start_url: "https://example.com".into(),
            steps: vec![
                FlowStep {
                    kind: "type".into(),
                    target: Some(FlowTarget {
                        css: "#q".into(),
                        ..FlowTarget::default()
                    }),
                    text: "hi {{secret:site-password}}".into(),
                    ..FlowStep::default()
                },
                FlowStep {
                    kind: "click".into(),
                    target: Some(FlowTarget {
                        role: "button".into(),
                        name: "Go".into(),
                        css: "form > button".into(),
                        ..FlowTarget::default()
                    }),
                    ..FlowStep::default()
                },
            ],
            ..Flow::default()
        };
        let script = playwright_script(&flow);
        assert!(script.contains("await page.goto(\"https://example.com\");"));
        assert!(
            script.contains(
                "page.locator(\"#q\").fill(\"hi \" + (process.env.SITE_PASSWORD ?? \"\"))"
            )
        );
        assert!(
            script.contains("page.getByRole(\"button\", { name: \"Go\", exact: true }).click()")
        );
    }

    #[test]
    fn clicks_and_points_round_trip() {
        let step = FlowStep {
            kind: "click".into(),
            clicks: 2,
            x: Some(12.5),
            y: Some(40.0),
            follow: true,
            ..FlowStep::default()
        };
        let back: FlowStep = serde_json::from_str(&serde_json::to_string(&step).unwrap()).unwrap();
        assert_eq!(
            (back.clicks, back.x, back.y, back.follow),
            (2, Some(12.5), Some(40.0), true)
        );
        let old: FlowStep = serde_json::from_str(r#"{"kind":"click"}"#).unwrap();
        assert_eq!(old.clicks, 0);
        assert!(old.x.is_none());
        assert!(!old.follow);
        let written = serde_json::to_value(&old).unwrap();
        let again: FlowStep = serde_json::from_value(written.clone()).unwrap();
        assert_eq!(serde_json::to_value(&again).unwrap(), written);

        let pointed = FlowStep {
            kind: "click".into(),
            x: Some(3.0),
            y: Some(4.0),
            ..FlowStep::default()
        };
        let script = playwright_script(&Flow {
            name: "Point".into(),
            steps: vec![
                pointed,
                FlowStep {
                    kind: "click".into(),
                    clicks: 2,
                    ..FlowStep::default()
                },
                FlowStep {
                    kind: "dialog".into(),
                    text: "yes".into(),
                    ..FlowStep::default()
                },
            ],
            ..Flow::default()
        });
        assert!(script.contains("page.mouse.click(3, 4)"));
        assert!(script.contains("page.once(\"dialog\", dialog => dialog.accept(\"yes\"))"));
        assert!(script.contains("dblclick()"));
    }

    #[test]
    fn times_are_cleaned() {
        assert_eq!(clean_time("7:5"), "07:05");
        assert_eq!(clean_time("25:00"), "09:00");
        assert_eq!(clean_time(""), "09:00");
    }

    #[test]
    fn flow_autofill_and_run_options_vars_round_trip() {
        let legacy_flow: Flow = serde_json::from_str(r#"{"id":"f1","steps":[]}"#).unwrap();
        assert!(!legacy_flow.allow_password_autofill);

        let flow = Flow {
            id: "f2".into(),
            name: "Login".into(),
            allow_password_autofill: true,
            steps: vec![FlowStep {
                kind: "autofillPassword".into(),
                ..FlowStep::default()
            }],
            ..Flow::default()
        };
        let json = serde_json::to_value(&flow).unwrap();
        assert_eq!(json["allowPasswordAutofill"], true);
        assert!(playwright_script(&flow).contains("Autofill password"));
        assert!(playwright_script(&flow).contains("AUTOFILL_PASSWORD"));

        let opts: RunOptions =
            serde_json::from_str(r#"{"here":true,"vars":{"env":"staging"}}"#).unwrap();
        assert!(opts.here);
        assert_eq!(opts.vars.get("env").map(String::as_str), Some("staging"));

        let default_opts: RunOptions = serde_json::from_str("{}").unwrap();
        assert!(default_opts.vars.is_empty());
    }

    #[test]
    fn phase2_serde_compat_for_steps_flows_runs_and_options() {
        let legacy_step: FlowStep = serde_json::from_str(r#"{"kind":"click"}"#).unwrap();
        assert!(legacy_step.heal_mode.is_empty());
        assert!(legacy_step.assertion.is_none());

        let step = FlowStep {
            kind: "assert".into(),
            heal_mode: "strict".into(),
            assertion: Some(crate::automation::assert::AssertionSpec {
                id: "a1".into(),
                label: "URL check".into(),
                kind: "urlMatch".into(),
                pattern: "https://example.com/*".into(),
                ..Default::default()
            }),
            ..FlowStep::default()
        };
        let step_val = serde_json::to_value(&step).unwrap();
        assert_eq!(step_val["healMode"], "strict");
        assert_eq!(step_val["assertion"]["kind"], "urlMatch");
        let step_back: FlowStep = serde_json::from_value(step_val).unwrap();
        assert_eq!(step_back, step);

        let opts: RunOptions =
            serde_json::from_str(r#"{"mode":"step","breakpoints":[1,3],"breakOnRisk":true}"#)
                .unwrap();
        assert_eq!(opts.mode, "step");
        assert_eq!(opts.breakpoints, vec![1, 3]);
        assert!(opts.break_on_risk);

        let run = FlowRun {
            id: 9,
            status: "paused".into(),
            mode: "step".into(),
            pending_breakpoint: Some(FlowBreakpoint {
                index: 1,
                kind: "click".into(),
                label: "Click Buy".into(),
                reason: "Payment risk".into(),
                risk: "payment".into(),
                locator_by: "role".into(),
                dry_ok: true,
            }),
            verifications: vec![crate::automation::assert::AssertionResult {
                id: "a1".into(),
                passed: true,
                ..Default::default()
            }],
            ..FlowRun::default()
        };
        let run_val = serde_json::to_value(&run).unwrap();
        assert_eq!(run_val["pendingBreakpoint"]["locatorBy"], "role");
        assert_eq!(run_val["pendingBreakpoint"]["dryOk"], true);
        let run_back: FlowRun = serde_json::from_value(run_val).unwrap();
        assert_eq!(run_back, run);
    }

    #[test]
    fn runtime_breakpoints_and_step_control_commands() {
        assert_eq!(parse_step_command("next").unwrap(), FlowStepCommand::Next);
        assert_eq!(
            parse_step_command("continue").unwrap(),
            FlowStepCommand::Continue
        );
        assert_eq!(parse_step_command("skip").unwrap(), FlowStepCommand::Skip);
        assert_eq!(parse_step_command("abort").unwrap(), FlowStepCommand::Abort);
        assert!(parse_step_command("bogus").is_err());

        let test_run_id = 999_001;
        set_breakpoints(test_run_id, vec![2, 5]);
        {
            let rt = runtime_lock();
            let bps = rt.breakpoints.get(&test_run_id).unwrap();
            assert!(bps.contains(&2));
            assert!(bps.contains(&5));
            assert!(!bps.contains(&3));
        }
        set_breakpoints(test_run_id, vec![3]);
        {
            let mut rt = runtime_lock();
            let bps = rt.breakpoints.get(&test_run_id).unwrap();
            assert!(!bps.contains(&2));
            assert!(bps.contains(&3));

            rt.controls.insert(test_run_id, FlowStepCommand::Skip);
            assert_eq!(
                rt.controls.remove(&test_run_id),
                Some(FlowStepCommand::Skip)
            );

            rt.breakpoints.remove(&test_run_id);
        }
    }

    #[test]
    fn phase4_playwright_params_frames_assertions_and_serde_compat() {
        let legacy_step: FlowStep = serde_json::from_str(r#"{"kind":"ai"}"#).unwrap();
        assert!(legacy_step.model.is_empty());
        assert_eq!(legacy_step.budget, 0);
        assert!(legacy_step.access.is_none());

        let legacy_flow: Flow = serde_json::from_str(r#"{"id":"f1","steps":[]}"#).unwrap();
        assert!(legacy_flow.notify_mode.is_empty());
        let legacy_trigger: FlowTrigger = serde_json::from_str(r#"{"kind":"cron"}"#).unwrap();
        assert!(legacy_trigger.cron.is_empty());

        let rich_step = FlowStep {
            kind: "ai".into(),
            prompt: "Summarize".into(),
            model: "gpt-4o".into(),
            budget: 12_000,
            access: Some(crate::automation::agent::AgentAccess {
                read_only: true,
                ..Default::default()
            }),
            ..FlowStep::default()
        };
        let step_json = serde_json::to_value(&rich_step).unwrap();
        assert_eq!(step_json["model"], "gpt-4o");
        assert_eq!(step_json["budget"], 12_000);
        assert_eq!(step_json["access"]["readOnly"], true);
        let step_back: FlowStep = serde_json::from_value(step_json).unwrap();
        assert_eq!(step_back, rich_step);

        let flow = Flow {
            name: "Iframe Search".into(),
            notify_mode: "onChange".into(),
            triggers: vec![FlowTrigger {
                kind: "cron".into(),
                cron: "0 9 * * 1-5".into(),
                ..FlowTrigger::default()
            }],
            variables: BTreeMap::from([("query".into(), "rust".into())]),
            variable_specs: vec![crate::automation::playbook::VariableSpec {
                name: "query".into(),
                label: "Query".into(),
                kind: "text".into(),
                default_value: "rust".into(),
                required: true,
                description: "Search term".into(),
            }],
            start_url: "https://example.com".into(),
            steps: vec![
                FlowStep {
                    kind: "type".into(),
                    target: Some(FlowTarget {
                        css: "#search".into(),
                        frame: "https://widgets.example".into(),
                        ..FlowTarget::default()
                    }),
                    text: "{{query}}".into(),
                    ..FlowStep::default()
                },
                FlowStep {
                    kind: "assert".into(),
                    assertion: Some(crate::automation::assert::AssertionSpec {
                        kind: "textPresent".into(),
                        text: "Results".into(),
                        ..Default::default()
                    }),
                    ..FlowStep::default()
                },
                FlowStep {
                    kind: "autofillPassword".into(),
                    ..FlowStep::default()
                },
            ],
            assertions: vec![crate::automation::assert::AssertionSpec {
                kind: "urlMatch".into(),
                pattern: "https://example.com/search*".into(),
                ..Default::default()
            }],
            ..Flow::default()
        };
        let flow_json = serde_json::to_value(&flow).unwrap();
        assert_eq!(flow_json["notifyMode"], "onChange");
        assert_eq!(flow_json["triggers"][0]["cron"], "0 9 * * 1-5");

        let script = playwright_script(&flow);
        assert!(script.contains("const PARAMS = {"));
        assert!(script.contains("\"query\": process.env.QUERY ?? \"rust\""));
        assert!(script.contains("page.frameLocator(\"iframe[src*=\\\"https://widgets.example\\\"]\").locator(\"#search\").fill((PARAMS.query ?? \"\"))"));
        assert!(
            script.contains("await expect(page.getByText(\"Results\").first()).toBeVisible();")
        );
        assert!(script.contains("await expect(page).toHaveURL(new RegExp(\"^https://example\\\\.com/search.*$\", \"i\"));"));
        assert!(script.contains("process.env.AUTOFILL_PASSWORD"));
    }
}
