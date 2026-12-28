//! Agent runs: their shared state, the controls the panel calls, approvals and finishing.

use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::json;
use tauri::{AppHandle, Emitter};

use crate::ai::{self, ChatMessage, ChatPart};
use crate::automation::desktop_programs::{self, DesktopProgramRef};
use crate::automation::flows::FlowStep;
use crate::automation::policy::{self, Risk, Verdict};
use crate::automation::{audit, clip, now_ms};
use crate::settings::sleep_site_key;
use crate::{settings, system, tabs};

use super::attach::{self, AgentAttachment};
use super::{run_loop, store};

pub const MAX_RUNS: usize = 100;
/// Older runs drop their thumbnails so each `agent-changed` event stays small.
const THUMB_RUNS: usize = 3;
/// Runs sent with all their steps. Older finished runs send none; `agent_run` loads them.
const FULL_RUNS: usize = 12;
const MAX_STEPS_KEPT: usize = 400;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StepFeedback {
    pub rating: i8,
    pub note: String,
    pub at: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct AgentArtifact {
    pub kind: String,
    pub title: String,
    pub dataset_id: String,
    pub columns: Vec<String>,
    pub rows_preview: Vec<serde_json::Map<String, serde_json::Value>>,
    pub total_rows: usize,
    pub path: String,
    pub name: String,
    pub mime: String,
    pub preview: String,
    pub data: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AgentStep {
    /// `think`, `action`, `tool`, `approved`, `blocked`, `error`, `user` or `answer`.
    pub kind: String,
    pub text: String,
    pub detail: String,
    pub thumb: Option<String>,
    pub at: u64,
    /// Pointer, as fractions of the viewport, for the live marker.
    pub px: Option<f64>,
    pub py: Option<f64>,
    pub px2: Option<f64>,
    pub py2: Option<f64>,
    /// Model messages that existed before this user message, so an edit can rewind to it.
    /// Missing on older runs; those are found in the transcript instead.
    pub transcript_at: Option<u32>,
    pub url: String,
    pub tool_name: String,
    pub flow_step_start: Option<u32>,
    pub flow_step_end: Option<u32>,
    pub turn_id: Option<u32>,
    pub feedback: Option<StepFeedback>,
    pub artifact: Option<AgentArtifact>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AgentApproval {
    pub id: u32,
    /// `confirm` asks allow or deny. `question` asks for a typed answer.
    pub kind: String,
    pub prompt: String,
    /// What a `confirm` could do: `open`, `send`, `destructive`, `payment`, `upload`, `script`,
    /// `desktop` or `budget`. Blank for questions.
    pub risk: String,
}

/// A dialog, download or new tab the panel shows while a run is active.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AgentNotice {
    pub kind: String,
    pub text: String,
    pub detail: String,
    pub tab_id: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PlanItem {
    pub text: String,
    /// `pending`, `active`, `done` or `skipped`.
    pub status: String,
}

fn default_page_navigation() -> bool {
    true
}

/// Most tabs one run may be limited to.
const MAX_ALLOWED_TABS: usize = 64;
/// Most windows one run may be limited to.
const MAX_ALLOWED_WINDOWS: usize = 32;

/// A window the user picked for desktop control. `id` is the HWND as a decimal string.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct DesktopWindowRef {
    pub id: String,
    pub title: String,
    pub exe: String,
}

/// What a run may reach. Tools outside it are not offered to the model.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct AgentAccess {
    /// `site` keeps the run on one site. `browser` lets it go anywhere automation may.
    pub sites: String,
    /// The site a `site` run is held to. Filled in from the first web page it works on.
    pub site: String,
    /// Load another website or a search in the current tab. Off, the run stays on the
    /// current domain and can only change pages by clicking.
    #[serde(default = "default_page_navigation")]
    pub page_navigation: bool,
    /// Open, switch, read and close other tabs.
    pub tabs: bool,
    /// History, bookmarks, downloads and saved flows.
    pub browser_data: bool,
    /// Save files to the Downloads folder and upload local files to pages.
    pub files: bool,
    pub clipboard: bool,
    /// Read and write the agent's notes.
    pub memory: bool,
    /// Start helper agents in background tabs.
    pub helpers: bool,
    /// Run JavaScript in pages, when Settings also allows it.
    pub scripts: bool,
    pub notifications: bool,
    /// Use the mouse and keyboard outside the browser, when Settings also allows it.
    pub desktop: bool,
    /// `desktop` is every monitor. `windows` is only `allowed_windows`.
    pub desktop_scope: String,
    /// Windows a `windows` run may control. Empty with `desktop` means every monitor.
    pub allowed_windows: Vec<DesktopWindowRef>,
    /// Programs this run may start. Empty means it cannot open any program.
    pub allowed_programs: Vec<DesktopProgramRef>,
    /// Trigger password manager autofill (such as Bitwarden) without reading passwords.
    pub password_autofill: bool,
    /// Restrict the run to read-only inspection and extraction tools.
    pub read_only: bool,
    /// Ask mode. The run may only read and scroll the current page.
    pub view_only: bool,
    /// When not empty, the only other tabs the run may switch to, read or list. Its own tab
    /// and tabs it opens itself always stay reachable. Empty means every tab in the window.
    pub allowed_tabs: Vec<u32>,
}

impl Default for AgentAccess {
    fn default() -> Self {
        Self {
            sites: "browser".into(),
            site: String::new(),
            page_navigation: true,
            tabs: true,
            browser_data: true,
            files: true,
            clipboard: true,
            memory: true,
            helpers: true,
            scripts: false,
            notifications: true,
            desktop: false,
            desktop_scope: "desktop".into(),
            allowed_windows: Vec::new(),
            allowed_programs: Vec::new(),
            password_autofill: false,
            read_only: false,
            view_only: false,
            allowed_tabs: Vec::new(),
        }
    }
}

impl AgentAccess {
    pub fn normalize(mut self) -> Self {
        if self.sites != "site" {
            self.sites = "browser".into();
            self.site.clear();
        }
        self.site = clip(self.site.trim(), 200);
        let mut seen = std::collections::HashSet::new();
        self.allowed_tabs
            .retain(|tab| *tab != 0 && seen.insert(*tab));
        self.allowed_tabs.truncate(MAX_ALLOWED_TABS);
        if self.desktop_scope != "windows" {
            self.desktop_scope = "desktop".into();
        }
        let mut seen_windows = std::collections::HashSet::new();
        self.allowed_windows.retain(|window| {
            let id = window.id.trim();
            valid_hwnd_id(id) && seen_windows.insert(id.to_string())
        });
        for window in &mut self.allowed_windows {
            window.id = window.id.trim().to_string();
            window.title = clip(window.title.trim(), 200);
            window.exe = clip(window.exe.trim(), 120);
        }
        self.allowed_windows.truncate(MAX_ALLOWED_WINDOWS);
        desktop_programs::normalize(&mut self.allowed_programs);
        self
    }

    /// The tighter of two access sets, for a helper started by a run.
    fn within(mut self, parent: &AgentAccess) -> Self {
        if parent.sites == "site" {
            self.sites = "site".into();
            self.site = parent.site.clone();
        }
        self.page_navigation &= parent.page_navigation;
        self.tabs &= parent.tabs;
        self.browser_data &= parent.browser_data;
        self.files &= parent.files;
        self.clipboard &= parent.clipboard;
        self.memory &= parent.memory;
        self.scripts &= parent.scripts;
        self.notifications &= parent.notifications;
        self.view_only |= parent.view_only;
        self.read_only |= parent.read_only || parent.view_only;
        if !parent.allowed_tabs.is_empty() {
            self.allowed_tabs = parent.allowed_tabs.clone();
        }
        self.helpers = false;
        self.desktop = false;
        self.allowed_programs = parent.allowed_programs.clone();
        if parent.desktop_scope == "windows" {
            self.desktop_scope = "windows".into();
            self.allowed_windows = parent.allowed_windows.clone();
        }
        self.password_autofill = false;
        self
    }
}

fn valid_hwnd_id(id: &str) -> bool {
    !id.is_empty() && id != "0" && id.len() <= 20 && id.bytes().all(|byte| byte.is_ascii_digit())
}

/// The question shown the first time this run wants the desktop.
pub(super) fn desktop_ask(access: &AgentAccess) -> String {
    let ask = desktop_window_ask(access);
    let names: Vec<&str> = access
        .allowed_programs
        .iter()
        .map(|program| {
            if program.name.is_empty() {
                program.exe.as_str()
            } else {
                program.name.as_str()
            }
        })
        .filter(|name| !name.is_empty())
        .take(3)
        .collect();
    if names.is_empty() {
        return ask;
    }
    let extra = if access.allowed_programs.len() > names.len() {
        format!(" and {} more", access.allowed_programs.len() - names.len())
    } else {
        String::new()
    };
    format!("{ask} It may open {}{}.", names.join(", "), extra)
}

fn desktop_window_ask(access: &AgentAccess) -> String {
    if access.desktop_scope == "windows" && !access.allowed_windows.is_empty() {
        let names: Vec<&str> = access
            .allowed_windows
            .iter()
            .map(|window| {
                if window.title.is_empty() {
                    window.exe.as_str()
                } else {
                    window.title.as_str()
                }
            })
            .filter(|name| !name.is_empty())
            .take(3)
            .collect();
        if names.is_empty() {
            return "Let the agent use the mouse and keyboard in the chosen windows for this task?"
                .into();
        }
        let extra = if access.allowed_windows.len() > names.len() {
            format!(" and {} more", access.allowed_windows.len() - names.len())
        } else {
            String::new()
        };
        return format!(
            "Let the agent use the mouse and keyboard in {}{} for this task?",
            names.join(", "),
            extra
        );
    }
    "Let the agent use the mouse and keyboard outside the browser for this task?".into()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct ForkOrigin {
    pub run_id: u32,
    pub step_index: u32,
    pub at_url: String,
    pub mode: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ForkOptions {
    pub prompt_override: Option<String>,
    pub model: Option<String>,
    pub autonomy: Option<String>,
    pub access: Option<AgentAccess>,
    pub tab_mode: String,
    pub assertions: Option<Vec<crate::automation::assert::AssertionSpec>>,
}

/// One note on a parent run's message bus: a dispatch to a helper, a helper's result, or a steer.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct HelperMessage {
    pub from_id: u32,
    pub to_id: u32,
    /// `dispatch`, `result`, `failed` or `steer`.
    pub kind: String,
    pub text: String,
    pub at: u64,
}

const MAX_HELPER_MESSAGES: usize = 200;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AgentRun {
    pub id: u32,
    /// `agent` for runs started from the panel, `mcp` for actions from an MCP client.
    pub source: String,
    pub tab_id: u32,
    pub window: String,
    pub goal: String,
    /// `running`, `waiting`, `paused`, `done`, `failed` or `stopped`.
    pub status: String,
    pub steps: Vec<AgentStep>,
    /// Steps the run has. `steps` is empty for older runs sent in a list.
    pub step_count: u32,
    pub approval: Option<AgentApproval>,
    pub result: String,
    pub started: u64,
    pub finished: u64,
    pub actions: u32,
    pub max_steps: u32,
    /// `ask`, `auto` or `full`.
    pub autonomy: String,
    /// Model override for this run. Blank uses the agent model from Settings.
    pub model: String,
    pub tokens_in: u64,
    pub tokens_out: u64,
    /// Tokens the run may use before it asks to keep going. Zero has no limit.
    pub budget: u64,
    pub plan: Vec<PlanItem>,
    /// The run that started this one as a helper.
    pub parent: Option<u32>,
    /// Works in a background tab and notifies when it finishes.
    pub background: bool,
    /// Page actions that can be saved as a flow.
    pub flow_steps: u32,
    /// Address of the tab when the run started.
    pub start_url: String,
    pub access: AgentAccess,
    /// A JavaScript dialog waiting on this run's tab.
    pub dialog: Option<AgentNotice>,
    /// The download the last page action started.
    pub download: Option<AgentNotice>,
    /// The tab or window the last page action opened.
    pub opened_tab: Option<AgentNotice>,
    /// Live tab IDs for the inspector. Never restore them into another session.
    #[serde(skip_deserializing, skip_serializing_if = "Vec::is_empty")]
    pub opened_tab_ids: Vec<u32>,
    /// Latest desktop screenshot, as a small JPEG data URL.
    pub screen: Option<String>,
    /// Title of the window in `screen`, when the shot is one window.
    #[serde(default)]
    pub screen_label: String,
    /// Risk kinds the user already allowed for the rest of this run (for example `send`).
    pub allowed_risks: Vec<String>,
    /// Sources the run cited while researching (URLs).
    pub sources: Vec<String>,
    pub profile_id: String,
    pub gold: bool,
    pub rating: i8,
    pub tags: Vec<String>,
    pub injected_memory_ids: Vec<String>,
    pub hard_stop: bool,
    pub max_cost_usd: f64,
    pub assertions: Vec<crate::automation::assert::AssertionSpec>,
    pub verifications: Vec<crate::automation::assert::AssertionResult>,
    pub promoted_flow_id: Option<String>,
    #[serde(default)]
    pub forked_from: Option<ForkOrigin>,
    /// Provider override for this run (`openai`, `claude`, `custom`, `local`). Blank uses Settings.
    #[serde(default)]
    pub provider: String,
    /// Thinking effort override (`low`, `medium`, `high`). Blank uses the provider's setting.
    #[serde(default)]
    pub thinking: String,
    /// Set when this run is one lane of a model or tab comparison.
    #[serde(default)]
    pub arena_id: Option<String>,
    #[serde(default)]
    pub arena_label: Option<String>,
    /// Dispatches, results and steers between this run and its helpers.
    #[serde(default)]
    pub messages: Vec<HelperMessage>,
}

impl AgentRun {
    pub fn active(&self) -> bool {
        matches!(self.status.as_str(), "running" | "waiting" | "paused")
    }
}

/// How a run starts, from the panel or a flow. Blank fields use the settings.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StartOptions {
    pub autonomy: String,
    pub model: String,
    pub background: bool,
    /// Other tabs whose text the agent reads before it starts.
    pub context_tabs: Vec<u32>,
    pub budget: u64,
    /// Guidance for the model that the panel doesn't show as part of the goal.
    pub instructions: String,
    /// Blank uses the default access.
    pub access: Option<AgentAccess>,
    /// Images and text files included with the opening message.
    pub attachments: Vec<AgentAttachment>,
    pub max_steps: Option<u32>,
    pub max_cost_usd: f64,
    pub hard_stop: bool,
    pub profile_id: String,
    pub pinned_targets: Vec<crate::automation::driver::AgentPickedTarget>,
    pub assertions: Vec<crate::automation::assert::AssertionSpec>,
    pub max_verify_retries: u8,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub thinking: String,
    #[serde(default)]
    pub arena_id: Option<String>,
    #[serde(default)]
    pub arena_label: Option<String>,
    #[serde(skip)]
    pub parent: Option<u32>,
}

pub(super) enum Answer {
    Allow(bool),
    Reply(String),
}

pub(super) struct RunState {
    pub run: AgentRun,
    pub stop: bool,
    /// The next MCP `session` call fails once, then a later call may start a new session.
    /// `stop` itself stays set so an action already in flight still refuses to touch the page.
    pub reject_next: bool,
    pub paused: bool,
    pub answer: Option<(u32, Answer)>,
    pub pending_risk: Option<Risk>,
    pub notes: Vec<String>,
    /// Attachments waiting to go out with the next user note (images/text files).
    pub pending_user_parts: Vec<ChatPart>,
    /// Attachments for the opening task message.
    pub opening_parts: Vec<ChatPart>,
    /// Last activity, for ending idle MCP sessions.
    pub touched: u64,
    /// The model conversation, kept so a finished run can take a follow-up.
    pub transcript: Vec<ChatMessage>,
    pub flow_steps: Vec<FlowStep>,
    /// Tabs this run opened, which it may close.
    pub opened: Vec<u32>,
    /// Tabs spawned by page actions are visible in the inspector but confer no ownership.
    spawned_tabs: Vec<u32>,
    pub context_tabs: Vec<u32>,
    pub instructions: String,
    /// The follow-up that restarted a finished run.
    pub follow_up: Option<String>,
    /// The run's thread is still going, perhaps winding down after a stop.
    pub working: bool,
    /// The user already allowed desktop control for this run.
    pub desktop_ok: bool,
    /// Screen pixels per pixel of the last desktop screenshot.
    pub screen_scale: f64,
    /// Origin and size of the last desktop screenshot.
    pub screen_frame: crate::automation::desktop::ScreenFrame,
    /// Tab and image width returned by `look` for the next model turn.
    pub pending_look: Option<(u32, u32)>,
    /// Controls from the latest `read_screen`.
    pub screen_controls: Vec<crate::automation::desktop_a11y::DesktopControl>,
    /// HWND id of the window the last desktop read or window shot used.
    pub active_window: String,
    /// Registrable domain this tab must stay on while page navigation is off.
    pub nav_domain: String,
    /// The tab was taken to another website while page navigation is off.
    pub page_left: bool,
    /// An edit waiting for the run thread to rewind the live transcript and start again.
    rewind: Option<Edit>,
    /// Bumps when an edit restarts the run, so the old thread cannot finish over it.
    pub(super) epoch: u64,
    pub pinned_targets: Vec<crate::automation::driver::AgentPickedTarget>,
    pub current_turn: u32,
    pub max_verify_retries: u8,
    pub ephemeral_tab: bool,
    pub turn_records: Vec<super::training::TurnRecord>,
    pub pending_rejected_turn: Option<u32>,
    /// The arena opened this run's tab, so picking a winner may close it.
    pub arena_owns_tab: bool,
}

/// A submitted edit: replace this user message and drop everything after it.
#[derive(Debug, Clone)]
struct Edit {
    /// `None` edits the opening task when it is not stored as its own step.
    index: Option<usize>,
    text: String,
}

impl RunState {
    fn new(run: AgentRun) -> Self {
        Self {
            run,
            stop: false,
            reject_next: false,
            paused: false,
            answer: None,
            pending_risk: None,
            notes: Vec::new(),
            pending_user_parts: Vec::new(),
            opening_parts: Vec::new(),
            touched: now_ms(),
            transcript: Vec::new(),
            flow_steps: Vec::new(),
            opened: Vec::new(),
            spawned_tabs: Vec::new(),
            context_tabs: Vec::new(),
            instructions: String::new(),
            follow_up: None,
            working: false,
            desktop_ok: false,
            screen_scale: 1.0,
            screen_frame: crate::automation::desktop::ScreenFrame::default(),
            pending_look: None,
            screen_controls: Vec::new(),
            active_window: String::new(),
            nav_domain: String::new(),
            page_left: false,
            rewind: None,
            epoch: 0,
            pinned_targets: Vec::new(),
            current_turn: 0,
            max_verify_retries: 1,
            ephemeral_tab: false,
            turn_records: Vec::new(),
            pending_rejected_turn: None,
            arena_owns_tab: false,
        }
    }
}

#[derive(Default)]
pub(super) struct Agents {
    pub runs: Vec<RunState>,
    pub next_run: u32,
    pub next_approval: u32,
}

impl Agents {
    pub fn get(&mut self, id: u32) -> Option<&mut RunState> {
        self.runs.iter_mut().find(|state| state.run.id == id)
    }
}

fn shared() -> &'static (Mutex<Agents>, Condvar) {
    static AGENTS: OnceLock<(Mutex<Agents>, Condvar)> = OnceLock::new();
    AGENTS.get_or_init(|| (Mutex::new(Agents::default()), Condvar::new()))
}

pub(super) fn lock() -> MutexGuard<'static, Agents> {
    shared().0.lock().expect("agents lock")
}

pub(super) fn with_run<T>(id: u32, change: impl FnOnce(&mut RunState) -> T) -> Option<T> {
    let mut agents = lock();
    agents.get(id).map(change)
}

pub(super) fn wake() {
    shared().1.notify_all();
}

/// Loads saved runs. Runs that were working when the browser closed count as stopped.
pub fn init(app: &AppHandle) {
    let saved = store::load(app);
    let mut agents = lock();
    for item in saved {
        if agents.runs.iter().any(|state| state.run.id == item.run.id) {
            continue;
        }
        let mut run = item.run;
        if run.active() || run.finished == 0 {
            run.status = "stopped".into();
            run.finished = run.finished.max(run.started);
            run.approval = None;
            if run.result.is_empty() {
                run.result = "The browser closed during this run.".into();
            }
        }
        agents.next_run = agents.next_run.max(run.id);
        let mut state = RunState::new(run);
        state.transcript = item.transcript;
        state.flow_steps = item.flow_steps;
        agents.runs.push(state);
    }
    agents.runs.sort_by_key(|state| state.run.id);
}

fn listed(state: &RunState, full: bool) -> AgentRun {
    let mut run = if full || state.run.active() {
        state.run.clone()
    } else {
        AgentRun {
            steps: Vec::new(),
            ..state.run.clone()
        }
    };
    run.step_count = state.run.steps.len() as u32;
    run.flow_steps = state.flow_steps.len() as u32;
    run.opened_tab_ids.clone_from(&state.opened);
    run.opened_tab_ids.extend_from_slice(&state.spawned_tabs);
    run
}

/// Every run, newest first. Older finished runs come without their steps.
pub fn runs() -> Vec<AgentRun> {
    let agents = lock();
    let count = agents.runs.len();
    agents
        .runs
        .iter()
        .enumerate()
        .rev()
        .map(|(index, state)| listed(state, index + FULL_RUNS >= count))
        .collect()
}

/// One run with all its steps.
pub fn run_detail(id: u32) -> Option<AgentRun> {
    lock()
        .runs
        .iter()
        .find(|state| state.run.id == id)
        .map(|state| listed(state, true))
}

pub(super) fn emit(app: &AppHandle) {
    let _ = app.emit("agent-changed", runs());
    crate::automation::desktop_hud::sync(app);
}

/// The model's reply as it is written. Empty text clears it.
pub(super) fn emit_delta(app: &AppHandle, id: u32, text: &str, thinking: &str) {
    let limit = output_chars(&settings::get(app));
    let _ = app.emit(
        "agent-delta",
        json!({ "runId": id, "text": clip(text, limit), "thinking": clip(thinking, limit) }),
    );
}

/// Writes runs to `agent-runs.json` on another thread.
pub(super) fn save(app: &AppHandle) {
    let snapshot = {
        let agents = lock();
        store::snapshot(&agents.runs)
    };
    store::save(app, snapshot);
}

/// The run that is driving `tab`, if any.
pub fn run_for_tab(tab: u32) -> Option<u32> {
    lock()
        .runs
        .iter()
        .find(|state| state.run.tab_id == tab && state.run.active())
        .map(|state| state.run.id)
}

fn check_ready(app: &AppHandle, current: &settings::BrowserSettings) -> Result<(), String> {
    if !current.automation.enabled {
        return Err("Automation is turned off in Settings.".into());
    }
    if !ai::available(app, current) {
        return Err("Set up an AI provider in Settings, under AI, to use the agent.".into());
    }
    Ok(())
}

pub fn start_with(
    app: &AppHandle,
    tab: u32,
    goal: &str,
    options: StartOptions,
) -> Result<u32, String> {
    let prepared = attach::prepare(&options.attachments)?;
    let goal = goal.trim();
    if goal.is_empty() && prepared.parts.is_empty() {
        return Err("Describe what the agent should do.".into());
    }
    let goal = if goal.is_empty() {
        "Look at the attached files."
    } else {
        goal
    };
    let current = settings::get(app);
    let provider = clip(options.provider.trim(), 20);
    let thinking = clip(options.thinking.trim(), 20);
    check_ready(
        app,
        &ai::settings_with_target(
            &current,
            &ai::ModelTarget {
                provider: provider.clone(),
                ..ai::ModelTarget::default()
            },
        ),
    )?;
    let info = tabs::tab_info(app, tab).ok_or("That tab is closed.")?;
    if current.ai_blocked(&info.url) {
        return Err(settings::AI_SITE_BLOCKED.into());
    }
    if run_for_tab(tab).is_some() {
        return Err("An agent is already working in this tab.".into());
    }
    let mut autonomy = policy::autonomy(if options.autonomy.trim().is_empty() {
        &current.automation.default_autonomy
    } else {
        &options.autonomy
    });
    let mut model = clip(options.model.trim(), 120);
    let mut provider = provider;
    let mut thinking = thinking;
    let mut access = options.access.clone().unwrap_or_default().normalize();
    if access.sites == "site" && access.site.is_empty() {
        access.site = sleep_site_key(&info.url);
    }
    if let Some(parent) = options.parent
        && let Some((level, parent_model, parent_access, parent_provider, parent_thinking)) =
            with_run(parent, |state| {
                (
                    state.run.autonomy.clone(),
                    state.run.model.clone(),
                    state.run.access.clone(),
                    state.run.provider.clone(),
                    state.run.thinking.clone(),
                )
            })
    {
        autonomy = policy::lower_autonomy(autonomy, &level);
        if provider.is_empty() {
            provider = parent_provider;
            thinking = parent_thinking;
            if model.is_empty() {
                model = parent_model;
            }
        } else if model.is_empty() && provider == parent_provider {
            model = parent_model;
        }
        access = access.within(&parent_access);
    }
    let nav_domain = if access.page_navigation {
        String::new()
    } else {
        crate::paths::site_of(&info.url)
    };
    let context_tabs: Vec<u32> = options
        .context_tabs
        .iter()
        .copied()
        .filter(|id| {
            *id != tab
                && tabs::tab_info(app, *id).is_some_and(|other| {
                    other.window == info.window
                        || (!other.ephemeral
                            && !other.automated
                            && is_site_tab(&other.url)
                            && !matches!(
                                policy::page(&current.automation, &other.url),
                                policy::Verdict::Block(_)
                            ))
                })
        })
        .take(6)
        .collect();
    let max_steps = options
        .max_steps
        .map(|steps| steps.clamp(1, settings::MAX_AGENT_STEPS))
        .unwrap_or(current.automation.max_steps);
    let max_cost_usd = if options.max_cost_usd.is_finite() && options.max_cost_usd > 0.0 {
        options.max_cost_usd
    } else {
        0.0
    };
    let profile_id = clip(options.profile_id.trim(), 80);
    let id = {
        let mut agents = lock();
        agents.next_run += 1;
        let id = agents.next_run;
        let mut state = RunState::new(AgentRun {
            id,
            source: "agent".into(),
            tab_id: tab,
            window: info.window.clone(),
            goal: clip(goal, input_chars(&current)),
            status: "running".into(),
            started: now_ms(),
            max_steps,
            autonomy: autonomy.into(),
            model,
            budget: options.budget,
            parent: options.parent,
            background: options.background,
            start_url: info.url.clone(),
            sources: if info.url.starts_with("http://") || info.url.starts_with("https://") {
                vec![clip(&info.url, 500)]
            } else {
                Vec::new()
            },
            access,
            profile_id,
            hard_stop: options.hard_stop,
            max_cost_usd,
            assertions: options.assertions,
            provider,
            thinking,
            arena_id: options.arena_id.clone(),
            arena_label: options.arena_label.clone(),
            ..AgentRun::default()
        });
        state.context_tabs = context_tabs;
        state.nav_domain = nav_domain;
        state.instructions = clip(options.instructions.trim(), input_chars(&current));
        state.opening_parts = prepared.parts.clone();
        state.pinned_targets = options.pinned_targets;
        state.max_verify_retries = if options.max_verify_retries > 0 {
            options.max_verify_retries
        } else {
            1
        };
        state.ephemeral_tab = tabs::tab_info(app, tab).is_some_and(|t| t.ephemeral);
        state.working = true;
        let goal_text = state.run.goal.clone();
        let suffix = attach::step_suffix(&prepared);
        let mut user = step_within(
            "user",
            &if suffix.is_empty() {
                goal_text
            } else {
                format!("{goal_text} {suffix}")
            },
            &prepared.detail,
            input_chars(&current),
        );
        user.thumb = prepared.thumb;
        user.transcript_at = Some(0);
        add_step(&mut state.run, user);
        agents.runs.push(state);
        trim_runs(&mut agents);
        id
    };
    tabs::set_automated(app, tab, true);
    emit(app);
    run_loop::spawn(app, id);
    Ok(id)
}

/// Sends a follow-up to a run. A finished run picks up where it stopped, with its history.
/// `tab` is where to continue when the run's own tab has closed.
pub fn continue_run(
    app: &AppHandle,
    id: u32,
    text: &str,
    tab: Option<u32>,
    attachments: &[AgentAttachment],
) -> Result<(), String> {
    let prepared = attach::prepare(attachments)?;
    let text = text.trim();
    if text.is_empty() && prepared.parts.is_empty() {
        return Ok(());
    }
    let text = if text.is_empty() {
        "Look at the attached files."
    } else {
        text
    };
    let (active, source, own_tab, working) = with_run(id, |state| {
        (
            state.run.active(),
            state.run.source.clone(),
            state.run.tab_id,
            state.working,
        )
    })
    .ok_or("That run was removed.")?;
    if active {
        return reply(app, id, text, attachments);
    }
    if working {
        return Err("The agent is still stopping. Try again in a moment.".into());
    }
    if source != "agent" {
        return Err("MCP sessions can't take follow-ups. Start a new task.".into());
    }
    let current = settings::get(app);
    check_ready(app, &current)?;
    let tab = if tabs::tab_info(app, own_tab).is_some() {
        own_tab
    } else {
        tab.filter(|tab| tabs::tab_info(app, *tab).is_some())
            .ok_or("The run's tab is closed. Open a tab for it to work in.")?
    };
    if run_for_tab(tab).is_some_and(|other| other != id) {
        return Err("An agent is already working in this tab.".into());
    }
    if tabs::tab_info(app, tab).is_some_and(|info| current.ai_blocked(&info.url)) {
        return Err(settings::AI_SITE_BLOCKED.into());
    }
    let suffix = attach::step_suffix(&prepared);
    let restarted = with_run(id, |state| {
        if state.run.active() || state.working {
            return false;
        }
        state.working = true;
        let earlier = std::mem::take(&mut state.run.result);
        let previous_status = state.run.status.clone();
        state.follow_up = Some(if state.transcript.is_empty() && !earlier.is_empty() {
            format!(
                "{text}\n\n(Your earlier answer was: {})",
                clip(&earlier, 3000)
            )
        } else {
            text.to_string()
        });
        state.opening_parts = prepared.parts.clone();
        state.run.status = "running".into();
        state.run.finished = 0;
        state.run.approval = None;
        state.run.verifications.clear();
        state.run.tab_id = tab;
        if state.run.max_steps == 0 {
            state.run.max_steps = current.automation.max_steps;
        }
        state.stop = false;
        state.paused = false;
        state.answer = None;
        state.notes.clear();
        state.ephemeral_tab = tabs::tab_info(app, tab).is_some_and(|t| t.ephemeral);
        // The result card unmounts once the run is active again. Keep that text in the chat
        // when no step already shows it, then record the follow-up under it.
        keep_result_visible(
            &mut state.run,
            &earlier,
            previous_status == "failed",
            output_chars(&current),
        );
        let mut user = step_within(
            "user",
            &if suffix.is_empty() {
                text.to_string()
            } else {
                format!("{text} {suffix}")
            },
            &prepared.detail,
            input_chars(&current),
        );
        user.thumb = prepared.thumb.clone();
        user.transcript_at = Some(state.transcript.len() as u32);
        add_step(&mut state.run, user);
        true
    })
    .unwrap_or(false);
    if !restarted {
        return reply(app, id, text, attachments);
    }
    tabs::set_automated(app, tab, true);
    emit(app);
    run_loop::spawn(app, id);
    Ok(())
}

/// The run that shows an MCP client's actions, moved to `tab`. Starts one when none is active.
pub fn session(app: &AppHandle, tab: u32, client: &str) -> Result<u32, String> {
    let existing = {
        let mut agents = lock();
        agents
            .runs
            .iter_mut()
            .find(|state| state.run.source == "mcp" && (state.run.active() || state.reject_next))
            .map(|state| {
                state.touched = now_ms();
                (
                    state.run.id,
                    state.stop || state.reject_next,
                    state.run.tab_id,
                )
            })
    };
    if let Some((id, stopped, current)) = existing {
        if stopped {
            with_run(id, |state| state.reject_next = false);
            finish(app, id, "stopped", "Stopped by the user.");
            return Err("The user stopped this MCP session in the Agent tab. Call again to start a new one.".into());
        }
        if current != tab && tab != 0 {
            switch_to(app, id, current, tab);
        }
        return Ok(id);
    }
    let window = tabs::tab_info(app, tab)
        .map(|info| info.window)
        .unwrap_or_else(|| tabs::focused_window(app));
    let id = {
        let mut agents = lock();
        agents.next_run += 1;
        let id = agents.next_run;
        agents.runs.push(RunState::new(AgentRun {
            id,
            source: "mcp".into(),
            tab_id: tab,
            window,
            goal: if client.trim().is_empty() {
                "MCP client".into()
            } else {
                clip(client.trim(), 120)
            },
            status: "running".into(),
            started: now_ms(),
            autonomy: "ask".into(),
            ..AgentRun::default()
        }));
        trim_runs(&mut agents);
        id
    };
    if tab != 0 {
        tabs::set_automated(app, tab, true);
    }
    emit(app);
    Ok(id)
}

/// Waits while the user has taken over an MCP session. Errors once they stop it.
pub fn session_checkpoint(id: u32) -> Result<(), String> {
    checkpoint(id).map_err(|_| "The user stopped this MCP session.".to_string())
}

/// Records one MCP action in the panel.
pub fn session_step(app: &AppHandle, id: u32, ok: bool, text: &str, detail: &str) {
    with_run(id, |state| {
        state.touched = now_ms();
        state.run.actions += 1;
        add_step(
            &mut state.run,
            step(if ok { "action" } else { "error" }, text, detail),
        );
    });
    emit(app);
}

/// Applies a policy verdict to an MCP action, asking the user in the Agent tab when needed.
pub fn session_gate(app: &AppHandle, id: u32, verdict: Verdict) -> Result<(), String> {
    if let Verdict::Ask { .. } = &verdict {
        let window = with_run(id, |state| state.run.window.clone()).unwrap_or_default();
        if !window.is_empty() {
            let _ = crate::tabs::open_agent_tab(app, &window, Some(id));
        }
    }
    gate(app, id, verdict)
}

/// Ends MCP sessions with no calls for `idle_ms`.
pub fn end_idle_sessions(app: &AppHandle, idle_ms: u64) {
    let now = now_ms();
    let idle: Vec<u32> = lock()
        .runs
        .iter()
        .filter(|state| {
            state.run.source == "mcp"
                && state.run.active()
                && state.run.approval.is_none()
                && !state.paused
                && now.saturating_sub(state.touched) > idle_ms
        })
        .map(|state| state.run.id)
        .collect();
    for id in idle {
        finish(app, id, "done", "The MCP client went quiet.");
    }
}

fn trim_runs(agents: &mut Agents) {
    while agents.runs.len() > MAX_RUNS {
        let Some(index) = agents
            .runs
            .iter()
            .position(|state| !state.run.active() && !state.run.gold)
        else {
            break;
        };
        agents.runs.remove(index);
    }
    let count = agents.runs.len();
    for state in agents
        .runs
        .iter_mut()
        .take(count.saturating_sub(THUMB_RUNS))
    {
        for step in &mut state.run.steps {
            step.thumb = None;
        }
    }
}

fn children(id: u32) -> Vec<u32> {
    lock()
        .runs
        .iter()
        .filter(|state| state.run.parent == Some(id) && state.run.active())
        .map(|state| state.run.id)
        .collect()
}

/// Active helpers this run started.
pub(super) fn active_children(id: u32) -> Vec<(u32, String)> {
    lock()
        .runs
        .iter()
        .filter(|state| state.run.parent == Some(id) && state.run.active())
        .map(|state| (state.run.id, state.run.goal.clone()))
        .collect()
}

/// Adds a message to a run, keeping the newest.
fn push_message(run: &mut AgentRun, message: HelperMessage) {
    run.messages.push(message);
    if run.messages.len() > MAX_HELPER_MESSAGES {
        let excess = run.messages.len() - MAX_HELPER_MESSAGES;
        run.messages.drain(0..excess);
    }
}

/// Records a dispatch, result or steer on a run's message bus.
pub fn push_helper_message(app: &AppHandle, run_id: u32, mut msg: HelperMessage) {
    if msg.at == 0 {
        msg.at = now_ms();
    }
    msg.text = clip(&msg.text, 3000);
    if with_run(run_id, |state| push_message(&mut state.run, msg)).is_some() {
        emit(app);
    }
}

/// Stops every active helper a run started. Returns how many were stopped.
pub fn stop_children(app: &AppHandle, parent_id: u32) -> usize {
    let ids = children(parent_id);
    for id in &ids {
        stop(app, *id);
    }
    ids.len()
}

/// Sends the user's note to every active helper of a run. Returns how many received it.
pub fn steer_helpers(app: &AppHandle, parent_id: u32, text: &str) -> usize {
    let text = clip(text.trim(), 3000);
    if text.is_empty() {
        return 0;
    }
    let ids = children(parent_id);
    let mut sent = Vec::new();
    for id in ids {
        let delivered = with_run(id, |state| {
            if !state.run.active() {
                return false;
            }
            state.notes.push(format!("Message from the user: {text}"));
            true
        })
        .unwrap_or(false);
        if delivered {
            sent.push(id);
        }
    }
    if !sent.is_empty() {
        with_run(parent_id, |state| {
            for id in &sent {
                push_message(
                    &mut state.run,
                    HelperMessage {
                        from_id: parent_id,
                        to_id: *id,
                        kind: "steer".into(),
                        text: text.clone(),
                        at: now_ms(),
                    },
                );
            }
        });
        wake();
        emit(app);
    }
    sent.len()
}

pub fn stop(app: &AppHandle, id: u32) {
    let active = with_run(id, |state| {
        if !state.run.active() {
            return false;
        }
        // A stop cancels an edit that has not restarted yet, so the chat is left as it is.
        state.rewind = None;
        state.stop = true;
        state.paused = false;
        if state.run.source == "mcp" {
            state.reject_next = true;
        }
        true
    })
    .unwrap_or(false);
    wake();
    if active {
        finish(app, id, "stopped", "Stopped.");
    }
}

/// Stops every active run in the focused window. Escape uses this so a key aimed at the page
/// wins over a click or keystroke the model already chose.
pub fn stop_focused(app: &AppHandle) -> bool {
    stop_window(app, &tabs::focused_window(app))
}

/// Stops every run that is driving the Windows desktop, whichever window is in front.
pub fn stop_desktop(app: &AppHandle) -> bool {
    let ids: Vec<u32> = lock()
        .runs
        .iter()
        .filter(|state| desktop_session(state))
        .map(|state| state.run.id)
        .collect();
    if ids.is_empty() {
        return false;
    }
    for id in ids {
        stop(app, id);
    }
    true
}

/// A run the user has allowed to use the desktop, and that is still going.
pub fn desktop_session_active() -> bool {
    lock().runs.iter().any(desktop_session)
}

fn desktop_session(state: &RunState) -> bool {
    state.run.active() && state.run.access.desktop && state.desktop_ok
}

fn stop_window(app: &AppHandle, window: &str) -> bool {
    let ids: Vec<u32> = lock()
        .runs
        .iter()
        .filter(|state| state.run.window == window && state.run.active())
        .map(|state| state.run.id)
        .collect();
    if ids.is_empty() {
        return false;
    }
    for id in ids {
        stop(app, id);
    }
    true
}

pub fn answer(app: &AppHandle, id: u32, approval: u32, allow: bool) {
    let rejected = with_run(id, |state| {
        if state
            .run
            .approval
            .as_ref()
            .is_some_and(|item| item.id == approval)
        {
            let prompt = state
                .run
                .approval
                .as_ref()
                .map(|item| item.prompt.clone())
                .unwrap_or_default();
            state.answer = Some((approval, Answer::Allow(allow)));
            if !allow && !state.ephemeral_tab {
                let turn_id = state
                    .turn_records
                    .last()
                    .map(|r| r.turn_id)
                    .unwrap_or_else(|| state.current_turn.max(1));
                state.pending_rejected_turn = Some(turn_id);
                return Some(snapshot_from_state(
                    state,
                    turn_id,
                    "approval_denied",
                    &prompt,
                    "",
                ));
            }
        }
        None
    })
    .flatten();
    wake();
    emit(app);
    flush_rejected(app, rejected);
}

/// Answers the agent's question, or adds an instruction to a running agent.
pub fn reply(
    app: &AppHandle,
    id: u32,
    text: &str,
    attachments: &[AgentAttachment],
) -> Result<(), String> {
    let prepared = attach::prepare(attachments)?;
    let text = text.trim();
    if text.is_empty() && prepared.parts.is_empty() {
        return Ok(());
    }
    let text = if text.is_empty() {
        "Look at the attached files."
    } else {
        text
    };
    let tab = with_run(id, |state| state.run.tab_id).ok_or("That run has finished.")?;
    let current = settings::get(app);
    if tabs::tab_info(app, tab).is_some_and(|info| current.ai_blocked(&info.url)) {
        return Err(settings::AI_SITE_BLOCKED.into());
    }
    let message_limit = input_chars(&current);
    let suffix = attach::step_suffix(&prepared);
    with_run(id, |state| {
        if !state.run.active() {
            return Err("That run has finished.".to_string());
        }
        match &state.run.approval {
            Some(approval) if approval.kind == "question" => {
                state.answer = Some((approval.id, Answer::Reply(text.to_string())));
                state.pending_user_parts.extend(prepared.parts.clone());
            }
            _ => {
                state.notes.push(format!("Message from the user: {text}"));
                state.pending_user_parts.extend(prepared.parts.clone());
            }
        }
        let mut user = step_within(
            "user",
            &if suffix.is_empty() {
                text.to_string()
            } else {
                format!("{text} {suffix}")
            },
            &prepared.detail,
            message_limit,
        );
        user.thumb = prepared.thumb.clone();
        add_step(&mut state.run, user);
        Ok(())
    })
    .ok_or("That run has finished.")??;
    wake();
    emit(app);
    Ok(())
}

/// Replaces a user message and drops the chat after it, then runs again from that point.
/// `step_index` is none when the opening task is shown without its own step.
pub fn edit_message(
    app: &AppHandle,
    id: u32,
    step_index: Option<u32>,
    text: &str,
) -> Result<(), String> {
    let current = settings::get(app);
    check_ready(app, &current)?;
    let text = clip(text.trim(), input_chars(&current));
    if text.is_empty() {
        return Err("Write a message.".into());
    }
    let edit = Edit {
        index: step_index.map(|index| index as usize),
        text,
    };
    for child in children(id) {
        stop(app, child);
    }
    let (deferred, tab, rejected) = with_run(id, |state| {
        if state.run.source != "agent" {
            return Err("MCP sessions can't be edited.".to_string());
        }
        let tab = state.run.tab_id;
        if tabs::tab_info(app, tab).is_none() {
            return Err("The run's tab is closed. Open a tab for it to work in.".into());
        }
        if tabs::tab_info(app, tab).is_some_and(|info| current.ai_blocked(&info.url)) {
            return Err(settings::AI_SITE_BLOCKED.into());
        }
        if state.working {
            state.rewind = Some(edit);
            state.stop = true;
            return Ok((true, tab, None));
        }
        let mut messages = std::mem::take(&mut state.transcript);
        let rejected = restart_from_edit(state, &mut messages, edit)?;
        state.transcript = messages;
        state.working = true;
        Ok((false, tab, rejected))
    })
    .ok_or("That run was removed.")??;
    flush_rejected(app, rejected);
    if deferred {
        wake();
        emit_delta(app, id, "", "");
        emit(app);
        return Ok(());
    }
    tabs::set_automated(app, tab, true);
    emit_delta(app, id, "", "");
    emit(app);
    save(app);
    run_loop::spawn(app, id);
    Ok(())
}

pub(super) enum TurnEnd {
    /// An edit rewound the transcript. Run another turn.
    Resume,
    /// The turn is over. `already_finished` means a stop already closed the run.
    Done { already_finished: bool },
}

/// Stores the transcript and ends the turn, unless an edit is waiting. One lock, so an edit
/// cannot land between "keep going" and "this run is idle".
pub(super) fn end_turn(app: &AppHandle, id: u32, messages: Vec<ChatMessage>) -> TurnEnd {
    let (outcome, rejected) = with_run(id, |state| {
        let mut messages = messages;
        if let Some(edit) = state.rewind.take()
            && let Ok(rejected) = restart_from_edit(state, &mut messages, edit)
        {
            state.transcript = messages;
            state.working = true;
            return (TurnEnd::Resume, rejected);
        }
        state.transcript = messages;
        state.follow_up = None;
        state.working = false;
        (
            TurnEnd::Done {
                already_finished: state.run.finished != 0,
            },
            None,
        )
    })
    .unwrap_or((
        TurnEnd::Done {
            already_finished: true,
        },
        None,
    ));
    flush_rejected(app, rejected);
    outcome
}

struct RejectedSnapshot {
    run_id: u32,
    turn_id: u32,
    reason: &'static str,
    url: String,
    prompt_summary: String,
    rejected_text: String,
    rejected_calls: Vec<super::training::ToolCallRecord>,
    note: String,
}

fn snapshot_from_state(
    state: &RunState,
    turn_id: u32,
    reason: &'static str,
    prompt_override: &str,
    note: &str,
) -> RejectedSnapshot {
    let rec = state
        .turn_records
        .iter()
        .rev()
        .find(|r| r.turn_id == turn_id)
        .or_else(|| state.turn_records.last());
    let url = rec
        .map(|r| r.url.clone())
        .filter(|u| !u.is_empty())
        .or_else(|| {
            state
                .run
                .steps
                .iter()
                .rev()
                .find(|s| !s.url.is_empty())
                .map(|s| s.url.clone())
        })
        .unwrap_or_else(|| state.run.start_url.clone());
    let prompt_summary = if !prompt_override.trim().is_empty() {
        clip(prompt_override.trim(), 500)
    } else if let Some(r) = rec
        && !r.compact_observation.trim().is_empty()
    {
        clip(&r.compact_observation, 500)
    } else {
        clip(&state.run.goal, 500)
    };
    let rejected_text = rec
        .map(|r| r.assistant_text.clone())
        .filter(|t| !t.trim().is_empty())
        .or_else(|| {
            state
                .run
                .steps
                .iter()
                .rev()
                .find(|s| {
                    matches!(s.kind.as_str(), "think" | "answer" | "action" | "error")
                        && !s.text.is_empty()
                })
                .map(|s| s.text.clone())
        })
        .unwrap_or_default();
    let rejected_calls = rec.map(|r| r.tool_calls.clone()).unwrap_or_default();
    RejectedSnapshot {
        run_id: state.run.id,
        turn_id,
        reason,
        url,
        prompt_summary,
        rejected_text,
        rejected_calls,
        note: note.to_string(),
    }
}

fn flush_rejected(app: &AppHandle, snap: Option<RejectedSnapshot>) {
    let Some(snap) = snap else {
        return;
    };
    super::training::record_rejected_branch(
        app,
        snap.run_id,
        snap.turn_id,
        snap.reason,
        &snap.url,
        &snap.prompt_summary,
        &snap.rejected_text,
        snap.rejected_calls,
        &snap.note,
    );
}

fn restart_from_edit(
    state: &mut RunState,
    messages: &mut Vec<ChatMessage>,
    edit: Edit,
) -> Result<Option<RejectedSnapshot>, String> {
    let first = match edit.index {
        None => true,
        Some(index) => {
            let step = state.run.steps.get(index).ok_or("That message is gone.")?;
            if step.kind != "user" {
                return Err("Only your messages can be edited.".into());
            }
            state
                .run
                .steps
                .iter()
                .take(index + 1)
                .filter(|step| step.kind == "user")
                .count()
                == 1
        }
    };
    let ordinal = match edit.index {
        Some(index) => state
            .run
            .steps
            .iter()
            .take(index)
            .filter(|step| step.kind == "user")
            .count(),
        None => 0,
    };
    let removed_actions = match edit.index {
        Some(index) => state.run.steps[index + 1..]
            .iter()
            .filter(|step| step.kind == "action")
            .count(),
        None => state
            .run
            .steps
            .iter()
            .filter(|step| step.kind == "action")
            .count(),
    };
    let min_flow_start = match edit.index {
        Some(index) => state.run.steps[index + 1..]
            .iter()
            .filter_map(|step| step.flow_step_start)
            .min(),
        None => Some(0),
    };
    let rejected = if !state.ephemeral_tab {
        let tail_steps = match edit.index {
            Some(index) => state.run.steps.get(index + 1..).unwrap_or(&[]),
            None => &state.run.steps[..],
        };
        if !tail_steps.is_empty() || !state.turn_records.is_empty() {
            let turn_id = tail_steps
                .iter()
                .find_map(|s| s.turn_id)
                .filter(|&t| t > 0)
                .or_else(|| state.turn_records.last().map(|r| r.turn_id))
                .unwrap_or_else(|| state.current_turn.max(1));
            state.pending_rejected_turn = Some(turn_id);
            let snap = snapshot_from_state(state, turn_id, "user_edit", &edit.text, "");
            state.turn_records.retain(|r| r.turn_id < turn_id);
            Some(snap)
        } else {
            None
        }
    } else {
        None
    };
    if let Some(index) = edit.index {
        state.run.steps.truncate(index + 1);
        state.run.steps[index].text = edit.text.clone();
    } else {
        state.run.steps.clear();
        let mut user = step("user", &edit.text, "");
        user.transcript_at = Some(0);
        add_step(&mut state.run, user);
    }
    if edit.index.is_none() {
        state.flow_steps.clear();
    } else if let Some(flow_cut) = min_flow_start {
        state.flow_steps.truncate(flow_cut as usize);
    } else if removed_actions > 0 {
        let keep = state.flow_steps.len().saturating_sub(removed_actions);
        state.flow_steps.truncate(keep);
    }
    if first {
        state.run.goal = edit.text.clone();
        state.follow_up = None;
        messages.clear();
    } else {
        cut_transcript(messages, &state.run.steps, ordinal);
        state.follow_up = Some(edit.text);
    }
    state.run.actions = state.run.actions.saturating_sub(removed_actions as u32);
    state.run.result.clear();
    state.run.approval = None;
    state.run.plan.clear();
    state.run.dialog = None;
    state.run.download = None;
    state.run.opened_tab = None;
    state.run.screen = None;
    state.run.verifications.clear();
    state.run.finished = 0;
    state.run.status = "running".into();
    state.stop = false;
    state.paused = false;
    state.answer = None;
    state.pending_risk = None;
    state.notes.clear();
    state.pending_user_parts.clear();
    state.opening_parts.clear();
    state.epoch = state.epoch.wrapping_add(1);
    Ok(rejected)
}

/// Drops model messages from this user turn onward. Earlier notes that shared its
/// transcript message are put back, because the edited text is sent on its own.
fn cut_transcript(messages: &mut Vec<ChatMessage>, steps: &[AgentStep], ordinal: usize) {
    let keep = message_keep(steps, messages, ordinal).min(messages.len());
    let stamp = user_stamp(steps, ordinal);
    let prior = stamp
        .map(|stamp| {
            steps
                .iter()
                .filter(|step| step.kind == "user")
                .take(ordinal)
                .filter(|step| step.transcript_at == Some(stamp))
                .map(|step| step.text.clone())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    messages.truncate(keep);
    if prior.is_empty() {
        return;
    }
    messages.push(ChatMessage::User(
        prior
            .into_iter()
            .map(|text| ChatPart::Text(format!("Message from the user: {text}")))
            .collect(),
    ));
}

fn user_stamp(steps: &[AgentStep], ordinal: usize) -> Option<u32> {
    steps
        .iter()
        .filter(|step| step.kind == "user")
        .nth(ordinal)
        .and_then(|step| step.transcript_at)
}

/// How many transcript messages to keep so the `ordinal`th user turn is dropped.
fn message_keep(steps: &[AgentStep], messages: &[ChatMessage], ordinal: usize) -> usize {
    if ordinal == 0 {
        return 0;
    }
    if let Some(at) = user_stamp(steps, ordinal) {
        return at as usize;
    }
    let marks = user_markers(messages);
    // A compacted opening task still has a step but no transcript marker.
    let summarized = matches!(messages.first(), Some(ChatMessage::User(parts))
        if parts.iter().any(|part| matches!(part, ChatPart::Text(text)
            if text.trim_start().starts_with("Task:")
                && text.contains("PROGRESS SO FAR")
                && !text.contains("Follow-up from the user:"))));
    let index = if summarized { ordinal - 1 } else { ordinal };
    marks.get(index).copied().unwrap_or(messages.len())
}

/// Transcript index where each user turn begins, in chat order.
fn user_markers(messages: &[ChatMessage]) -> Vec<usize> {
    let mut marks = Vec::new();
    for (index, message) in messages.iter().enumerate() {
        let ChatMessage::User(parts) = message else {
            continue;
        };
        let mut saw_opening = false;
        for part in parts {
            let ChatPart::Text(text) = part else {
                continue;
            };
            let text = text.trim_start();
            if !saw_opening
                && (text.starts_with("Task:") || text.starts_with("Follow-up from the user:"))
            {
                let summary = text.starts_with("Task:")
                    && text.contains("PROGRESS SO FAR")
                    && !text.contains("Follow-up from the user:");
                if !summary {
                    marks.push(index);
                }
                saw_opening = true;
                continue;
            }
            if text.starts_with("Message from the user:") {
                marks.push(index);
            }
        }
    }
    marks
}

/// Records where a mid-run user note sits in the live transcript, before that note is added.
pub(super) fn stamp_recent_user_steps(id: u32, count: usize, at: u32) {
    if count == 0 {
        return;
    }
    with_run(id, |state| {
        let mut left = count;
        for step in state.run.steps.iter_mut().rev() {
            if step.kind != "user" {
                continue;
            }
            if step.transcript_at.is_some() {
                break;
            }
            step.transcript_at = Some(at);
            left -= 1;
            if left == 0 {
                break;
            }
        }
    });
}

/// Changes how much a run may do without asking. A waiting approval the new level covers is
/// allowed at once.
pub fn set_autonomy(app: &AppHandle, id: u32, level: &str) -> Result<(), String> {
    let level = policy::autonomy(level);
    with_run(id, |state| {
        if state.run.source != "agent" {
            return Err("MCP sessions always ask.".to_string());
        }
        state.run.autonomy = level.into();
        if let (Some(approval), Some(risk)) = (&state.run.approval, state.pending_risk)
            && approval.kind == "confirm"
            && policy::autonomy_allows(level, risk)
        {
            state.answer = Some((approval.id, Answer::Allow(true)));
        }
        Ok(())
    })
    .ok_or("That run was removed.")??;
    wake();
    emit(app);
    Ok(())
}

/// Changes what a run may reach. Holding a run to one site uses the site of its current tab.
pub fn set_access(app: &AppHandle, id: u32, access: AgentAccess) -> Result<(), String> {
    let mut access = access.normalize();
    let tab = with_run(id, |state| state.run.tab_id).ok_or("That run was removed.")?;
    if access.sites == "site" && access.site.is_empty() {
        access.site = tabs::tab_info(app, tab)
            .map(|info| sleep_site_key(&info.url))
            .unwrap_or_default();
    }
    let site = tabs::tab_info(app, tab)
        .map(|info| crate::paths::site_of(&info.url))
        .unwrap_or_default();
    with_run(id, |state| {
        if state.run.source != "agent" {
            return Err("MCP sessions use the MCP server's settings.".to_string());
        }
        let turning_off = state.run.access.page_navigation && !access.page_navigation;
        state.run.access = access;
        if state.run.access.page_navigation {
            state.nav_domain.clear();
            state.page_left = false;
        } else if turning_off || state.nav_domain.is_empty() {
            state.nav_domain = site;
            state.page_left = false;
        }
        Ok(())
    })
    .ok_or("That run was removed.")??;
    emit(app);
    Ok(())
}

/// Replaces the run's plan checklist. Used by the panel when the user edits it.
pub fn update_plan(app: &AppHandle, id: u32, plan: Vec<PlanItem>) -> Result<(), String> {
    let plan: Vec<PlanItem> = plan
        .into_iter()
        .filter_map(|item| {
            let text = clip(item.text.trim(), 200);
            if text.is_empty() {
                return None;
            }
            let status = match item.status.as_str() {
                "active" | "done" | "skipped" => item.status,
                _ => "pending".into(),
            };
            Some(PlanItem { text, status })
        })
        .take(25)
        .collect();
    with_run(id, |state| {
        if !state.run.active() && state.run.finished != 0 {
            return Err("That run has finished.".to_string());
        }
        state.run.plan = plan;
        Ok(())
    })
    .ok_or("That run was removed.")??;
    emit(app);
    Ok(())
}

/// Allows this risk kind for the rest of the run, and approves the waiting prompt when it matches.
pub fn allow_risk(app: &AppHandle, id: u32, risk: &str) -> Result<(), String> {
    let risk = risk.trim().to_ascii_lowercase();
    if risk.is_empty() || risk == "budget" || risk == "payment" || risk == "upload" {
        return Err("That action still needs a one-off yes.".into());
    }
    with_run(id, |state| {
        if state.run.source != "agent" {
            return Err("MCP sessions always ask.".to_string());
        }
        if !state
            .run
            .allowed_risks
            .iter()
            .any(|item| item.eq_ignore_ascii_case(&risk))
        {
            state.run.allowed_risks.push(risk.clone());
        }
        if let Some(approval) = &state.run.approval
            && approval.kind == "confirm"
            && approval.risk.eq_ignore_ascii_case(&risk)
        {
            state.answer = Some((approval.id, Answer::Allow(true)));
        }
        Ok(())
    })
    .ok_or("That run was removed.")??;
    wake();
    emit(app);
    Ok(())
}

/// Steers a run from the execution cockpit: retry, skip, replan, or verify.
pub fn cockpit(app: &AppHandle, id: u32, action: &str) -> Result<(), String> {
    let note = match action.trim() {
        "retry" => {
            "User cockpit: retry the last failed or blocked action. Use a different approach if the same one failed."
        }
        "skip" => {
            "User cockpit: skip the current plan step or last failing action and continue with the rest."
        }
        "replan" => {
            "User cockpit: stop and rewrite the plan from the current page state, then continue carefully."
        }
        "verify" => {
            "User cockpit: verify the last consequential action succeeded (page state, confirmation, or result), then continue or report what is wrong."
        }
        _ => return Err("Unknown cockpit action.".into()),
    };
    let (active, rejected) = with_run(id, |state| {
        let rejected = if action.trim() == "retry" && !state.ephemeral_tab {
            let turn_id = state
                .turn_records
                .last()
                .map(|r| r.turn_id)
                .unwrap_or_else(|| state.current_turn.max(1));
            state.pending_rejected_turn = Some(turn_id);
            Some(snapshot_from_state(state, turn_id, "cockpit_retry", "", ""))
        } else {
            None
        };
        (state.run.active(), rejected)
    })
    .ok_or("That run was removed.")?;
    flush_rejected(app, rejected);
    if active {
        reply(app, id, note, &[])
    } else {
        continue_run(app, id, note, None, &[])
    }
}

/// Records a page URL on the run (start page, navigations, and research reads).
pub(super) fn note_source(app: &AppHandle, id: u32, url: &str) {
    let url = url.trim();
    if url.is_empty() || !(url.starts_with("http://") || url.starts_with("https://")) {
        return;
    }
    let clipped = clip(url, 500);
    let changed = with_run(id, |state| {
        if state
            .run
            .sources
            .iter()
            .any(|item| item.eq_ignore_ascii_case(&clipped))
        {
            return false;
        }
        if state.run.sources.len() >= 40 {
            state.run.sources.remove(0);
        }
        state.run.sources.push(clipped);
        true
    })
    .unwrap_or(false);
    if changed {
        emit(app);
    }
}

/// What the run may reach now.
pub(super) fn access(id: u32) -> AgentAccess {
    with_run(id, |state| state.run.access.clone()).unwrap_or_default()
}

/// Why opening `site` (a registrable domain, or empty) is refused while page navigation
/// is off and the tab is held to `domain`.
pub(super) fn page_destination(domain: &str, site: &str) -> Result<(), String> {
    if site.is_empty() || site == domain {
        return Ok(());
    }
    if domain.is_empty() {
        return Err(
            "Page navigation is off, and this tab is not on a website, so opening one is refused. Click links on this page, or turn Page navigation on."
                .into(),
        );
    }
    Err(format!(
        "Page navigation is off, so this tab stays on {domain}. {site} is a different website. Click a link on {domain}, or go back."
    ))
}

struct PageLock {
    domain: String,
    left: bool,
}

/// `adopt` records the current page as the domain the tab must stay on.
fn decide_hold(
    navigation: bool,
    lock: &mut PageLock,
    site: &str,
    adopt: bool,
) -> Result<(), String> {
    if navigation {
        lock.left = false;
        return Ok(());
    }
    if adopt && lock.domain.is_empty() && !lock.left && !site.is_empty() {
        lock.domain = site.to_string();
        return Ok(());
    }
    if !site.is_empty() && (lock.domain.is_empty() || site != lock.domain) {
        lock.left = true;
        return page_destination(&lock.domain, site);
    }
    lock.left = false;
    Ok(())
}

/// The domain a run must stay on while page navigation is off.
pub(super) fn nav_domain(id: u32) -> String {
    with_run(id, |state| state.nav_domain.clone()).unwrap_or_default()
}

/// The tab is showing `url`. When page navigation is off, leaving its domain is refused.
/// `adopt` locks an empty domain to this page, which is for the page already open, not a destination.
pub(super) fn hold_page(id: u32, url: &str, adopt: bool) -> Result<(), String> {
    let site = crate::paths::site_of(url);
    with_run(id, |state| {
        let mut lock = PageLock {
            domain: state.nav_domain.clone(),
            left: state.page_left,
        };
        let result = decide_hold(state.run.access.page_navigation, &mut lock, &site, adopt);
        state.nav_domain = lock.domain;
        state.page_left = lock.left;
        result
    })
    .unwrap_or(Ok(()))
}

/// Whether the run may open `url` in this tab. Clicks on the current site are allowed.
pub(super) fn destination_allowed(id: u32, url: &str) -> Result<(), String> {
    let site = crate::paths::site_of(url);
    with_run(id, |state| {
        if state.run.access.page_navigation {
            Ok(())
        } else {
            page_destination(&state.nav_domain, &site)
        }
    })
    .unwrap_or(Ok(()))
}

/// Holds a `site` run to its site. The first web page fills the site in when it is blank.
pub(super) fn site_allowed(id: u32, url: &str) -> Result<(), String> {
    let host = sleep_site_key(url);
    if host.is_empty() {
        return Ok(());
    }
    with_run(id, |state| {
        let access = &mut state.run.access;
        if access.sites != "site" {
            return Ok(());
        }
        if access.site.is_empty() {
            access.site = host.clone();
            return Ok(());
        }
        if host == access.site || host.ends_with(&format!(".{}", access.site)) {
            Ok(())
        } else {
            Err(format!(
                "This run may only work on {}, and {host} is another site. Go back, or finish and tell the user. They can allow the whole browser from the lock menu.",
                access.site
            ))
        }
    })
    .unwrap_or(Ok(()))
}

fn is_site_tab(url: &str) -> bool {
    url.starts_with("https:") || url.starts_with("http:") || url.starts_with("file:")
}

// "All tabs" stays scoped to the run's window. Only explicitly checked tabs may
// cross the window boundary. A mention alone supplies context, not tool access.
fn tab_in_scope(same_window: bool, allowed: &[u32], tab: u32) -> bool {
    (same_window && allowed.is_empty()) || allowed.contains(&tab)
}

pub(super) fn tab_allowed(id: u32, info: &tabs::TabInfo) -> bool {
    with_run(id, |state| {
        let same = state.run.window == info.window;
        if !same && (!state.run.access.tabs || info.ephemeral || !is_site_tab(&info.url)) {
            return false;
        }
        state.run.tab_id == info.id
            || state.opened.contains(&info.id)
            || tab_in_scope(same, &state.run.access.allowed_tabs, info.id)
    })
    .unwrap_or(false)
}

/// Keeps `tab` reachable for a run limited to chosen tabs, such as the tab it is leaving.
pub(super) fn keep_tab_allowed(id: u32, tab: u32) {
    with_run(id, |state| {
        let allowed = &mut state.run.access.allowed_tabs;
        if !allowed.is_empty() && tab != 0 && !allowed.contains(&tab) {
            allowed.push(tab);
        }
    });
}

/// Pauses the agent before its next action so the user can use the page.
pub fn take_over(app: &AppHandle, id: u32) {
    with_run(id, |state| {
        if state.run.active() {
            state.paused = true;
            state.run.status = "paused".into();
        }
    });
    emit(app);
}

pub fn resume(app: &AppHandle, id: u32) {
    let site = with_run(id, |state| {
        (!state.run.access.page_navigation).then_some(state.run.tab_id)
    })
    .flatten()
    .and_then(|tab| tabs::tab_info(app, tab))
    .map(|info| crate::paths::site_of(&info.url))
    .unwrap_or_default();
    with_run(id, |state| {
        if state.paused {
            state.paused = false;
            state.run.status = "running".into();
            if !state.run.access.page_navigation {
                state.nav_domain = site;
                state.page_left = false;
            }
            state.notes.push(
                "The user took over the page for a while and may have changed it. Look at the new page state before acting.".into(),
            );
        }
    });
    wake();
    emit(app);
}

/// Forgets finished runs.
pub fn clear(app: &AppHandle) {
    lock().runs.retain(|state| state.run.active());
    save(app);
    emit(app);
}

/// Forgets one run, stopping it first.
pub fn delete(app: &AppHandle, id: u32) {
    stop(app, id);
    lock().runs.retain(|state| state.run.id != id);
    save(app);
    emit(app);
}

/// Stops runs whose tab closed.
pub fn tab_closed(app: &AppHandle, tab: u32) {
    if let Some(id) = run_for_tab(tab) {
        stop(app, id);
    }
    let mut agents = lock();
    for state in &mut agents.runs {
        state.opened.retain(|opened| *opened != tab);
        state.spawned_tabs.retain(|opened| *opened != tab);
    }
}

pub(super) fn step(kind: &str, text: &str, detail: &str) -> AgentStep {
    step_within(kind, text, detail, 4_000)
}

/// A chat message. `limit` is in characters and follows the token setting, so a long
/// task or reply is not cut off while tokens remain.
fn step_within(kind: &str, text: &str, detail: &str, limit: usize) -> AgentStep {
    AgentStep {
        kind: kind.into(),
        text: clip(text, limit),
        detail: clip(detail, limit),
        thumb: None,
        at: now_ms(),
        ..AgentStep::default()
    }
}

/// Characters the prompt may keep. About four characters to a token, and never
/// shorter than the old 4,000-character task.
fn input_chars(settings: &settings::BrowserSettings) -> usize {
    chars_for_tokens(settings.ai_max_input_tokens).max(4_000)
}

/// Characters a reply may keep. Never shorter than the old 8,000-character result.
fn output_chars(settings: &settings::BrowserSettings) -> usize {
    chars_for_tokens(settings.ai_max_output_tokens).max(8_000)
}

fn chars_for_tokens(tokens: u32) -> usize {
    (tokens as usize).saturating_mul(4)
}

fn add_step(run: &mut AgentRun, step: AgentStep) {
    run.steps.push(step);
    if run.steps.len() > MAX_STEPS_KEPT {
        run.steps.remove(0);
    }
}

/// Copies a finished run's result into the chat before a follow-up clears the result card.
/// A think, answer, or error step that already shows the text is left as it is.
fn keep_result_visible(run: &mut AgentRun, result: &str, failed: bool, limit: usize) {
    let result = result.trim();
    if result.is_empty() || result == "Stopped." || result == "Finished." {
        return;
    }
    let clipped = clip(result, limit);
    for step in run.steps.iter_mut().rev() {
        if step.kind == "user" {
            break;
        }
        if !matches!(step.kind.as_str(), "think" | "answer" | "error") {
            continue;
        }
        let text = step.text.trim().to_string();
        if text.is_empty() {
            continue;
        }
        if text == clipped {
            return;
        }
        // The step was stored shorter than the result card. Lengthen that same message.
        if text.len() >= 80 && clipped.starts_with(&text) {
            step.text = clipped;
            return;
        }
    }
    let mut kept = step(if failed { "think" } else { "answer" }, &clipped, "");
    kept.text = clipped;
    add_step(run, kept);
}

pub(super) fn push_step(app: &AppHandle, id: u32, kind: &str, text: &str, detail: &str) {
    push_step_meta(app, id, kind, text, detail, "", "", None, None);
}

#[allow(clippy::too_many_arguments)]
pub fn push_step_meta(
    app: &AppHandle,
    id: u32,
    kind: &str,
    text: &str,
    detail: &str,
    url: &str,
    tool_name: &str,
    flow_range: Option<(u32, u32)>,
    transcript_at: Option<u32>,
) {
    let settings = settings::get(app);
    let limit = match kind {
        "user" => input_chars(&settings),
        "think" | "answer" => output_chars(&settings),
        _ => 4_000,
    };
    let mut item = step_within(kind, text, detail, limit);
    item.url = clip(url.trim(), 500);
    item.tool_name = clip(tool_name.trim(), 80);
    if let Some((start, end)) = flow_range {
        item.flow_step_start = Some(start);
        item.flow_step_end = Some(end);
    }
    item.transcript_at = transcript_at;
    with_run(id, |state| {
        item.turn_id = Some(state.current_turn);
        add_step(&mut state.run, item);
    });
    emit(app);
}

pub fn rate_step(
    app: &AppHandle,
    run_id: u32,
    step_index: usize,
    rating: i8,
    note: String,
    save_correction: bool,
) -> Result<AgentRun, String> {
    let rating = rating.clamp(-1, 1);
    let note = clip(note.trim(), 800);
    let (run, step_kind, step_text, step_url, injected_ids, rejected, turns_to_flush) =
        with_run(run_id, |state| {
            let Some(step) = state.run.steps.get_mut(step_index) else {
                return Err("That step doesn't exist.".to_string());
            };
            if rating == 0 && note.is_empty() {
                step.feedback = None;
            } else {
                step.feedback = Some(StepFeedback {
                    rating,
                    note: note.clone(),
                    at: now_ms(),
                });
            }
            let step_kind = step.kind.clone();
            let step_text = step.text.clone();
            let step_url = if step.url.is_empty() {
                state.run.start_url.clone()
            } else {
                step.url.clone()
            };
            let step_turn_id = step.turn_id;
            if step_kind == "answer" {
                state.run.rating = rating;
            }
            let injected_ids = state.run.injected_memory_ids.clone();
            let rejected = if rating == -1 && !state.ephemeral_tab {
                let turn_id = step_turn_id
                    .filter(|&t| t > 0)
                    .or_else(|| state.turn_records.last().map(|r| r.turn_id))
                    .unwrap_or_else(|| state.current_turn.max(1));
                let mut snap = snapshot_from_state(state, turn_id, "thumbs_down", "", &note);
                if !step_url.is_empty() {
                    snap.url = step_url.clone();
                }
                if snap.rejected_text.is_empty() && !step_text.is_empty() {
                    snap.rejected_text = step_text.clone();
                }
                Some(snap)
            } else {
                None
            };
            let turns_to_flush = if !state.ephemeral_tab && !state.turn_records.is_empty() {
                Some(state.turn_records.clone())
            } else {
                None
            };
            Ok((
                listed(state, true),
                step_kind,
                step_text,
                step_url,
                injected_ids,
                rejected,
                turns_to_flush,
            ))
        })
        .ok_or("That run was removed.")??;
    save(app);
    emit(app);
    flush_rejected(app, rejected);
    if let Some(turns) = turns_to_flush {
        let _ = super::training::save_trajectory(
            app,
            run_id,
            &run.goal,
            &run.start_url,
            &run.source,
            run.gold,
            &turns,
        );
    }
    if save_correction && !note.is_empty() {
        let correction_text = if step_text.trim().is_empty() {
            note.clone()
        } else {
            format!("Instead of \"{}\": {}", clip(step_text.trim(), 180), note)
        };
        let site = sleep_site_key(&step_url);
        let _ = super::memory::save(
            app,
            super::memory::MemoryItem {
                text: correction_text,
                site,
                category: "correction".into(),
                source_url: step_url,
                source_run: run_id,
                source: "feedback".into(),
                rating: if rating < 0 { 1 } else { i32::from(rating) },
                ..super::memory::MemoryItem::default()
            },
        );
    }
    if step_kind == "answer" && rating != 0 && !injected_ids.is_empty() {
        super::memory::record_outcome(app, &injected_ids, rating > 0);
    }
    Ok(run)
}

pub fn set_run_gold(app: &AppHandle, run_id: u32, gold: bool) -> Result<AgentRun, String> {
    let (run, turns_to_flush) = with_run(run_id, |state| {
        state.run.gold = gold;
        let turns = if gold && !state.ephemeral_tab && !state.turn_records.is_empty() {
            Some(state.turn_records.clone())
        } else {
            None
        };
        (listed(state, true), turns)
    })
    .ok_or("That run was removed.")?;
    save(app);
    emit(app);
    if let Some(turns) = turns_to_flush {
        let _ = super::training::save_trajectory(
            app,
            run_id,
            &run.goal,
            &run.start_url,
            &run.source,
            true,
            &turns,
        );
    }
    Ok(run)
}

/// Truncates a cloned transcript prefix to at most `limit` messages while ensuring no
/// `Assistant { calls }` is left without its matching `ToolResult`s and no dangling `ToolResult`
/// exists without its preceding `Assistant` call.
pub(crate) fn snap_transcript_boundary(messages: &[ChatMessage], limit: usize) -> Vec<ChatMessage> {
    let mut out: Vec<ChatMessage> = messages.iter().take(limit).cloned().collect();
    loop {
        let mut incomplete_at = None;
        for (idx, msg) in out.iter().enumerate() {
            let ChatMessage::Assistant { calls, .. } = msg else {
                continue;
            };
            if calls.is_empty() {
                continue;
            }
            let mut results_after = std::collections::HashSet::new();
            for next in &out[idx + 1..] {
                match next {
                    ChatMessage::ToolResult { call_id, .. } => {
                        results_after.insert(call_id.as_str());
                    }
                    ChatMessage::Assistant { .. } => break,
                    ChatMessage::User(_) => {}
                }
            }
            if !calls.iter().all(|c| results_after.contains(c.id.as_str())) {
                incomplete_at = Some(idx);
                break;
            }
        }
        if let Some(cut) = incomplete_at {
            out.truncate(cut);
        } else {
            break;
        }
    }
    let mut active_calls = std::collections::HashSet::new();
    let mut cleaned = Vec::with_capacity(out.len());
    for msg in out {
        match &msg {
            ChatMessage::Assistant { calls, .. } => {
                active_calls.clear();
                for c in calls {
                    active_calls.insert(c.id.clone());
                }
                cleaned.push(msg);
            }
            ChatMessage::ToolResult { call_id, .. } => {
                if active_calls.remove(call_id) {
                    cleaned.push(msg);
                }
            }
            ChatMessage::User(_) => {
                cleaned.push(msg);
            }
        }
    }
    cleaned
}

fn transcript_limit_for_step(
    steps: &[AgentStep],
    transcript: &[ChatMessage],
    clamped_idx: usize,
) -> usize {
    if steps.is_empty() || transcript.is_empty() {
        return 0;
    }
    let target = &steps[clamped_idx];
    if target.kind == "user"
        && let Some(at) = target.transcript_at
    {
        return (at as usize).min(transcript.len());
    }
    let max_turn = steps[..=clamped_idx]
        .iter()
        .filter_map(|s| s.turn_id)
        .filter(|&t| t > 0)
        .max();
    let Some(t) = max_turn else {
        if steps[..=clamped_idx].iter().all(|s| s.kind == "user") {
            return 0;
        }
        return (transcript.len() * (clamped_idx + 1)) / steps.len().max(1);
    };
    let mut later_turns = std::collections::BTreeSet::new();
    for s in &steps[clamped_idx + 1..] {
        if let Some(tid) = s.turn_id
            && tid > t
        {
            later_turns.insert(tid);
        }
    }
    if later_turns.is_empty() {
        return transcript.len();
    }
    let assistant_indices: Vec<usize> = transcript
        .iter()
        .enumerate()
        .filter_map(|(i, m)| matches!(m, ChatMessage::Assistant { .. }).then_some(i))
        .collect();
    if assistant_indices.len() <= later_turns.len() {
        return 0;
    }
    let mut cut = assistant_indices[assistant_indices.len() - later_turns.len()];
    while cut > 1 && matches!(transcript[cut - 1], ChatMessage::User(_)) {
        cut -= 1;
    }
    cut
}

/// Forks an existing run from `step_index`, creating a new independent run without mutating the source.
pub fn fork_at(
    app: &AppHandle,
    run_id: u32,
    step_index: usize,
    options: ForkOptions,
) -> Result<u32, String> {
    let current = settings::get(app);
    check_ready(app, &current)?;

    struct ForkSource {
        tab_id: u32,
        window: String,
        goal: String,
        start_url: String,
        autonomy: String,
        model: String,
        access: AgentAccess,
        assertions: Vec<crate::automation::assert::AssertionSpec>,
        budget: u64,
        max_steps: u32,
        max_cost_usd: f64,
        hard_stop: bool,
        profile_id: String,
        instructions: String,
        max_verify_retries: u8,
        clamped_idx: usize,
        at_url: String,
        cloned_steps: Vec<AgentStep>,
        cloned_flow_steps: Vec<FlowStep>,
        snapped_transcript: Vec<ChatMessage>,
    }

    let src = with_run(run_id, |state| {
        let clamped_idx = if state.run.steps.is_empty() {
            0
        } else {
            step_index.min(state.run.steps.len() - 1)
        };
        let cloned_steps = if state.run.steps.is_empty() {
            Vec::new()
        } else {
            state.run.steps[..=clamped_idx].to_vec()
        };
        let flow_end = cloned_steps
            .iter()
            .filter_map(|s| s.flow_step_end.or(s.flow_step_start))
            .max()
            .map(|end| (end as usize).min(state.flow_steps.len()))
            .unwrap_or(0);
        let cloned_flow_steps = state.flow_steps[..flow_end].to_vec();
        let limit = transcript_limit_for_step(&state.run.steps, &state.transcript, clamped_idx);
        let snapped_transcript = snap_transcript_boundary(&state.transcript, limit);
        let at_url = cloned_steps
            .iter()
            .rev()
            .find(|s| !s.url.trim().is_empty())
            .map(|s| s.url.trim().to_string())
            .unwrap_or_else(|| state.run.start_url.clone());
        ForkSource {
            tab_id: state.run.tab_id,
            window: state.run.window.clone(),
            goal: state.run.goal.clone(),
            start_url: state.run.start_url.clone(),
            autonomy: state.run.autonomy.clone(),
            model: state.run.model.clone(),
            access: state.run.access.clone(),
            assertions: state.run.assertions.clone(),
            budget: state.run.budget,
            max_steps: state.run.max_steps,
            max_cost_usd: state.run.max_cost_usd,
            hard_stop: state.run.hard_stop,
            profile_id: state.run.profile_id.clone(),
            instructions: state.instructions.clone(),
            max_verify_retries: state.max_verify_retries,
            clamped_idx,
            at_url,
            cloned_steps,
            cloned_flow_steps,
            snapped_transcript,
        }
    })
    .ok_or("That run was removed.")?;

    let tab_mode = match options.tab_mode.trim() {
        "current_tab" => "current_tab",
        "replay_prefix" => "replay_prefix",
        _ => "new_tab_at_url",
    };

    let autonomy = options
        .autonomy
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(policy::autonomy)
        .map(str::to_string)
        .unwrap_or_else(|| src.autonomy.clone());
    let model = options
        .model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| clip(s, 120))
        .unwrap_or_else(|| src.model.clone());
    let mut access = options
        .access
        .map(AgentAccess::normalize)
        .unwrap_or_else(|| src.access.clone());
    let assertions = options.assertions.unwrap_or_else(|| src.assertions.clone());

    let source_ephemeral = tabs::tab_info(app, src.tab_id).is_some_and(|t| t.ephemeral);
    let target_window = if src.window.is_empty() {
        tabs::focused_window(app)
    } else {
        src.window.clone()
    };

    let target_tab = match tab_mode {
        "current_tab" => {
            let info = tabs::tab_info(app, src.tab_id).ok_or("The source run's tab is closed.")?;
            if run_for_tab(src.tab_id).is_some() {
                return Err("An agent is already working in this tab.".into());
            }
            if current.ai_blocked(&info.url) {
                return Err(settings::AI_SITE_BLOCKED.into());
            }
            src.tab_id
        }
        "replay_prefix" => {
            if !src.start_url.trim().is_empty() && current.ai_blocked(&src.start_url) {
                return Err(settings::AI_SITE_BLOCKED.into());
            }
            let open_url = if src.start_url.trim().is_empty() {
                tabs::resolve(app, "about:blank")
            } else {
                tabs::resolve(app, src.start_url.trim())
            };
            let new_tab = tabs::open(
                app,
                tabs::OpenTab {
                    window: target_window.clone(),
                    ephemeral: source_ephemeral,
                    ..tabs::OpenTab::new(open_url)
                },
            )?;
            crate::automation::driver::wait_load(app, new_tab, Duration::from_secs(15));
            crate::automation::flows::run_ephemeral_steps(
                app,
                new_tab,
                &src.start_url,
                &src.cloned_flow_steps,
                access.password_autofill,
            )?;
            if let Some(info) = tabs::tab_info(app, new_tab)
                && current.ai_blocked(&info.url)
            {
                return Err(settings::AI_SITE_BLOCKED.into());
            }
            new_tab
        }
        _ => {
            if !src.at_url.trim().is_empty() && current.ai_blocked(&src.at_url) {
                return Err(settings::AI_SITE_BLOCKED.into());
            }
            let open_url = if src.at_url.trim().is_empty() {
                tabs::resolve(app, crate::paths::NEW_TAB)
            } else {
                tabs::resolve(app, src.at_url.trim())
            };
            let new_tab = tabs::open(
                app,
                tabs::OpenTab {
                    window: target_window.clone(),
                    ephemeral: source_ephemeral,
                    ..tabs::OpenTab::new(open_url)
                },
            )?;
            crate::automation::driver::wait_load(app, new_tab, Duration::from_secs(15));
            new_tab
        }
    };

    let tab_info = tabs::tab_info(app, target_tab).ok_or("That tab is closed.")?;
    if current.ai_blocked(&tab_info.url) {
        return Err(settings::AI_SITE_BLOCKED.into());
    }
    if run_for_tab(target_tab).is_some() {
        return Err("An agent is already working in this tab.".into());
    }
    if access.sites == "site" && access.site.is_empty() {
        access.site = sleep_site_key(&tab_info.url);
    }
    let nav_domain = if access.page_navigation {
        String::new()
    } else {
        crate::paths::site_of(&tab_info.url)
    };

    let prompt_override = options
        .prompt_override
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| clip(s, input_chars(&current)));

    let mut cloned_steps = src.cloned_steps;
    let mut goal = src.goal;
    let follow_up = match (prompt_override, src.snapped_transcript.is_empty()) {
        (Some(text), true) => {
            goal = text.clone();
            if let Some(first) = cloned_steps.first_mut()
                && first.kind == "user"
            {
                first.text = text;
            } else {
                let mut user = step_within("user", &text, "", input_chars(&current));
                user.transcript_at = Some(0);
                cloned_steps.insert(0, user);
            }
            None
        }
        (Some(text), false) => {
            let mut user = step_within("user", &text, "", input_chars(&current));
            user.transcript_at = Some(src.snapped_transcript.len() as u32);
            user.url = clip(&tab_info.url, 500);
            cloned_steps.push(user);
            Some(text)
        }
        (None, false) => Some(
            "Continue from this forked checkpoint based on the current page state.".to_string(),
        ),
        (None, true) => None,
    };

    let mut sources = Vec::new();
    for step in &cloned_steps {
        let u = step.url.trim();
        if (u.starts_with("http://") || u.starts_with("https://"))
            && !sources
                .iter()
                .any(|item: &String| item.eq_ignore_ascii_case(u))
        {
            sources.push(clip(u, 500));
        }
    }
    if (tab_info.url.starts_with("http://") || tab_info.url.starts_with("https://"))
        && !sources
            .iter()
            .any(|item| item.eq_ignore_ascii_case(&tab_info.url))
    {
        sources.push(clip(&tab_info.url, 500));
    }

    let actions_count = cloned_steps.iter().filter(|s| s.kind == "action").count() as u32;
    let start_url = if tab_info.url.is_empty() {
        src.start_url
    } else {
        tab_info.url.clone()
    };

    let new_id = {
        let mut agents = lock();
        agents.next_run += 1;
        let id = agents.next_run;
        let mut state = RunState::new(AgentRun {
            id,
            source: "agent".into(),
            tab_id: target_tab,
            window: tab_info.window,
            goal,
            status: "running".into(),
            steps: cloned_steps,
            started: now_ms(),
            actions: actions_count,
            max_steps: if src.max_steps > 0 {
                src.max_steps
            } else {
                current.automation.max_steps
            },
            autonomy,
            model,
            budget: src.budget,
            flow_steps: src.cloned_flow_steps.len() as u32,
            start_url,
            access,
            sources,
            profile_id: src.profile_id,
            hard_stop: src.hard_stop,
            max_cost_usd: src.max_cost_usd,
            assertions,
            forked_from: Some(ForkOrigin {
                run_id,
                step_index: src.clamped_idx as u32,
                at_url: src.at_url,
                mode: tab_mode.to_string(),
            }),
            ..AgentRun::default()
        });
        state.transcript = src.snapped_transcript;
        state.flow_steps = src.cloned_flow_steps;
        state.instructions = src.instructions;
        state.follow_up = follow_up;
        state.nav_domain = nav_domain;
        state.max_verify_retries = src.max_verify_retries;
        state.ephemeral_tab = tab_info.ephemeral;
        state.working = true;
        agents.runs.push(state);
        trim_runs(&mut agents);
        id
    };

    tabs::set_automated(app, target_tab, true);
    emit(app);
    save(app);
    run_loop::spawn(app, new_id);
    Ok(new_id)
}

pub fn set_last_artifact(id: u32, artifact: AgentArtifact) {
    with_run(id, |state| {
        if let Some(last) = state.run.steps.last_mut() {
            last.artifact = Some(artifact);
        }
    });
}

pub fn set_assertions(
    app: &AppHandle,
    run_id: u32,
    assertions: Vec<crate::automation::assert::AssertionSpec>,
) -> Result<AgentRun, String> {
    let run = with_run(run_id, |state| {
        state.run.assertions = assertions;
        listed(state, true)
    })
    .ok_or("That run was removed.")?;
    save(app);
    emit(app);
    Ok(run)
}

pub fn set_verifications(
    app: &AppHandle,
    run_id: u32,
    results: Vec<crate::automation::assert::AssertionResult>,
) {
    let updated = with_run(run_id, |state| {
        state.run.verifications = results;
    })
    .is_some();
    if updated {
        save(app);
        emit(app);
    }
}

pub fn set_promoted_flow(app: &AppHandle, run_id: u32, flow_id: String) {
    let updated = with_run(run_id, |state| {
        state.run.promoted_flow_id = Some(flow_id);
    })
    .is_some();
    if updated {
        save(app);
        emit(app);
    }
}

fn slice_flow_from_state(
    state: &RunState,
    step_indices: Option<&[usize]>,
) -> (
    String,
    String,
    Vec<FlowStep>,
    Vec<crate::automation::assert::AssertionSpec>,
) {
    let steps = match step_indices {
        None => state.flow_steps.clone(),
        Some(indices) => {
            let mut sorted = indices.to_vec();
            sorted.sort_unstable();
            sorted.dedup();
            let mut out = Vec::new();
            for index in sorted {
                let Some(step) = state.run.steps.get(index) else {
                    continue;
                };
                if let (Some(start), Some(end)) = (step.flow_step_start, step.flow_step_end) {
                    let start = (start as usize).min(state.flow_steps.len());
                    let end = (end as usize).min(state.flow_steps.len());
                    if end > start {
                        out.extend(state.flow_steps[start..end].iter().cloned());
                    }
                }
            }
            out
        }
    };
    (
        state.run.goal.clone(),
        state.run.start_url.clone(),
        steps,
        state.run.assertions.clone(),
    )
}

pub fn slice_flow_steps(
    run_id: u32,
    step_indices: Option<&[usize]>,
) -> Result<
    (
        String,
        String,
        Vec<FlowStep>,
        Vec<crate::automation::assert::AssertionSpec>,
    ),
    String,
> {
    with_run(run_id, |state| slice_flow_from_state(state, step_indices))
        .ok_or_else(|| "That run was removed.".to_string())
}

pub(super) fn latest_dataset_rows(
    app: &AppHandle,
    steps: &[AgentStep],
) -> Vec<serde_json::Map<String, serde_json::Value>> {
    let dataset_id = steps.iter().rev().find_map(|step| {
        step.artifact
            .as_ref()
            .filter(|artifact| !artifact.dataset_id.is_empty())
            .map(|artifact| artifact.dataset_id.clone())
    });
    let Some(id) = dataset_id else {
        return Vec::new();
    };
    let Ok(dataset) = crate::automation::extract::get(app, &id) else {
        return Vec::new();
    };
    dataset
        .data
        .into_iter()
        .map(|row| {
            row.into_iter()
                .map(|(key, value)| (key, serde_json::Value::String(value)))
                .collect()
        })
        .collect()
}

pub fn run_assertions(
    app: &AppHandle,
    run_id: u32,
    one: Option<crate::automation::assert::AssertionSpec>,
) -> Result<Vec<crate::automation::assert::AssertionResult>, String> {
    let (tab, output, steps, assertions) = with_run(run_id, |state| {
        let output = if !state.run.result.is_empty() {
            state.run.result.clone()
        } else {
            state
                .run
                .steps
                .iter()
                .rev()
                .find(|step| {
                    matches!(step.kind.as_str(), "answer" | "think") && !step.text.is_empty()
                })
                .map(|step| step.text.clone())
                .unwrap_or_default()
        };
        (
            state.run.tab_id,
            output,
            state.run.steps.clone(),
            state.run.assertions.clone(),
        )
    })
    .ok_or_else(|| "That run was removed.".to_string())?;
    let rows = latest_dataset_rows(app, &steps);
    let ctx = crate::automation::assert::EvalContext {
        app,
        tab,
        output: &output,
        rows: &rows,
    };
    let results = match &one {
        Some(spec) => vec![crate::automation::assert::evaluate_one(&ctx, spec)],
        None => crate::automation::assert::evaluate_all(&ctx, &assertions),
    };
    if one.is_none() {
        set_verifications(app, run_id, results.clone());
    }
    Ok(results)
}

pub(super) fn set_last_thumb(id: u32, thumb: String) {
    with_run(id, |state| {
        if let Some(last) = state
            .run
            .steps
            .iter_mut()
            .rev()
            .find(|step| step.kind == "action")
            && last.thumb.is_none()
        {
            last.thumb = Some(thumb);
        }
    });
}

/// Draws the live marker on the action just recorded.
pub(super) fn set_last_point(id: u32, px: f64, py: f64, px2: Option<f64>, py2: Option<f64>) {
    with_run(id, |state| {
        if let Some(last) = state.run.steps.last_mut() {
            last.px = Some(px.clamp(0.0, 1.0));
            last.py = Some(py.clamp(0.0, 1.0));
            last.px2 = px2.map(|value| value.clamp(0.0, 1.0));
            last.py2 = py2.map(|value| value.clamp(0.0, 1.0));
        }
    });
}

/// Replaces the download and new-tab lines. `None` clears that line.
pub(super) fn set_page_result(
    app: &AppHandle,
    id: u32,
    download: Option<AgentNotice>,
    opened: Option<AgentNotice>,
) {
    with_run(id, |state| {
        state.run.download = download;
        if let Some(notice) = &opened
            && notice.kind == "tab"
            && notice.tab_id != 0
            && !state.spawned_tabs.contains(&notice.tab_id)
        {
            state.spawned_tabs.push(notice.tab_id);
        }
        state.run.opened_tab = opened;
    });
    emit(app);
}

/// Shows a JavaScript dialog on the run that is driving `tab`.
pub fn note_dialog(app: &AppHandle, tab: u32, kind: &str, message: &str, default_text: &str) {
    let Some(id) = run_for_tab(tab) else {
        return;
    };
    with_run(id, |state| {
        state.run.dialog = Some(AgentNotice {
            kind: kind.into(),
            text: clip(message, 500),
            detail: clip(default_text, 300),
            tab_id: tab,
        });
    });
    emit(app);
}

/// Clears the dialog banner for every run on `tab`.
pub fn clear_dialog(app: &AppHandle, tab: u32) {
    let mut changed = false;
    {
        let mut agents = lock();
        for state in &mut agents.runs {
            if state
                .run
                .dialog
                .as_ref()
                .is_some_and(|notice| notice.tab_id == tab)
            {
                state.run.dialog = None;
                changed = true;
            }
        }
    }
    if changed {
        emit(app);
    }
}

/// The tab a run is driving.
pub fn run_tab(id: u32) -> Option<u32> {
    with_run(id, |state| state.run.tab_id)
}

/// Asks the first time this run wants the Windows desktop, then remembers the answer.
pub(super) fn approve_desktop(app: &AppHandle, id: u32) -> Result<(), String> {
    let done = with_run(id, |state| state.desktop_ok).unwrap_or(false);
    if done {
        return Ok(());
    }
    let ask = with_run(id, |state| desktop_ask(&state.run.access)).unwrap_or_else(|| {
        "Let the agent use the mouse and keyboard outside the browser for this task?".into()
    });
    gate(app, id, policy::Verdict::ask(Risk::Desktop, ask))?;
    let _ownership = crate::desk_drive::claim_agent()?;
    with_run(id, |state| state.desktop_ok = true);
    crate::automation::desktop_hud::sync(app);
    Ok(())
}

pub(super) fn screen_frame(id: u32) -> crate::automation::desktop::ScreenFrame {
    with_run(id, |state| state.screen_frame.clone())
        .unwrap_or_else(crate::automation::desktop::ScreenFrame::default)
}

pub(super) fn set_screen(
    app: &AppHandle,
    id: u32,
    thumb: String,
    frame: crate::automation::desktop::ScreenFrame,
    label: &str,
) {
    with_run(id, |state| {
        state.run.screen = Some(thumb);
        state.run.screen_label = label.to_string();
        if frame.scale.is_finite() && frame.scale > 0.0 {
            state.screen_scale = frame.scale;
        }
        if !frame.window_id.is_empty() {
            state.active_window = frame.window_id.clone();
        }
        state.screen_frame = frame;
    });
    emit(app);
}

pub(super) fn set_controls(
    id: u32,
    controls: Vec<crate::automation::desktop_a11y::DesktopControl>,
    window_id: &str,
) {
    with_run(id, |state| {
        state.screen_controls = controls;
        if !window_id.is_empty() {
            state.active_window = window_id.to_string();
        }
    });
}

pub(super) fn screen_controls(id: u32) -> Vec<crate::automation::desktop_a11y::DesktopControl> {
    with_run(id, |state| state.screen_controls.clone()).unwrap_or_default()
}

pub(super) fn active_window(id: u32) -> String {
    with_run(id, |state| state.active_window.clone()).unwrap_or_default()
}

pub(super) struct Stopped;

/// Waits while the user has taken over. Errors once the run is stopped.
pub(super) fn checkpoint(id: u32) -> Result<(), Stopped> {
    let (mutex, condvar) = shared();
    let mut agents = mutex.lock().expect("agents lock");
    loop {
        let Some(state) = agents.get(id) else {
            return Err(Stopped);
        };
        if state.stop || state.run.finished != 0 {
            return Err(Stopped);
        }
        if !state.paused {
            return Ok(());
        }
        agents = condvar
            .wait_timeout(agents, Duration::from_millis(500))
            .expect("agents lock")
            .0;
    }
}

/// Sleeps, returning as soon as the user stops the run.
pub(super) fn pause(id: u32, total: Duration) -> Result<(), Stopped> {
    let slice = Duration::from_millis(100);
    let mut left = total;
    loop {
        checkpoint(id)?;
        if left.is_zero() {
            return Ok(());
        }
        let step = if left < slice { left } else { slice };
        std::thread::sleep(step);
        left = left.saturating_sub(step);
    }
}

pub(super) fn halted(id: u32) -> bool {
    with_run(id, |state| {
        state.stop || state.run.finished != 0 || !state.run.active()
    })
    .unwrap_or(true)
}

pub(super) fn wait_for_finish(
    app: &AppHandle,
    id: u32,
    stop_flag: &std::sync::atomic::AtomicBool,
    timeout: Duration,
) -> Option<AgentRun> {
    let deadline = std::time::Instant::now() + timeout;
    let mut guard = lock();
    loop {
        if let Some(state) = guard.runs.iter().find(|s| s.run.id == id)
            && !state.run.active()
        {
            return Some(listed(state, true));
        }
        if stop_flag.load(std::sync::atomic::Ordering::Relaxed) {
            drop(guard);
            stop(app, id);
            return run_detail(id);
        }
        let now = std::time::Instant::now();
        if now >= deadline {
            drop(guard);
            stop(app, id);
            return run_detail(id);
        }
        let wait = (deadline - now).min(Duration::from_millis(500));
        let (next, _) = shared().1.wait_timeout(guard, wait).expect("agents lock");
        guard = next;
    }
}

pub(super) fn halt(id: u32) -> Result<(), String> {
    if halted(id) {
        Err("Stopped.".into())
    } else {
        Ok(())
    }
}

pub fn risk_name(risk: Risk) -> &'static str {
    match risk {
        Risk::Open => "open",
        Risk::Send => "send",
        Risk::Destructive => "destructive",
        Risk::Payment => "payment",
        Risk::Upload => "upload",
        Risk::Script => "script",
        Risk::Desktop => "desktop",
    }
}

fn panel_hidden(app: &AppHandle, window: &str) -> bool {
    tabs::agent_panel_width(app, window) <= 0.0
}

/// Shows a prompt in the agent panel and waits for the user. `None` when the run stopped.
pub(super) fn ask(
    app: &AppHandle,
    id: u32,
    kind: &str,
    prompt: &str,
    risk: Option<Risk>,
    label: &str,
) -> Option<Answer> {
    let (approval, notify) = {
        let mut agents = lock();
        if agents
            .get(id)
            .is_none_or(|state| state.stop || state.run.finished != 0)
        {
            return None;
        }
        agents.next_approval += 1;
        let approval = agents.next_approval;
        let state = agents.get(id)?;
        state.answer = None;
        state.pending_risk = risk;
        state.run.status = "waiting".into();
        state.run.approval = Some(AgentApproval {
            id: approval,
            kind: kind.into(),
            prompt: clip(prompt, 600),
            risk: label.into(),
        });
        let notify = (state.run.source == "agent").then(|| {
            (
                state.run.background,
                state.run.window.clone(),
                state.run.goal.clone(),
            )
        });
        (approval, notify)
    };
    emit(app);
    if let Some((background, window, goal)) = notify
        && settings::get(app).automation.agent_notify
        && (background || panel_hidden(app, &window))
    {
        system::toast(
            &format!("Agent needs you: {}", clip(&goal, 60)),
            &clip(prompt, 200),
            "",
        );
    }
    let (mutex, condvar) = shared();
    let mut agents = mutex.lock().expect("agents lock");
    let answer = loop {
        let Some(state) = agents.get(id) else {
            break None;
        };
        if state.stop || state.run.finished != 0 {
            break None;
        }
        if let Some((answered, _)) = &state.answer
            && *answered == approval
        {
            break state.answer.take().map(|(_, answer)| answer);
        }
        agents = condvar
            .wait_timeout(agents, Duration::from_millis(500))
            .expect("agents lock")
            .0;
    };
    if let Some(state) = agents.get(id) {
        state.run.approval = None;
        state.pending_risk = None;
        if state.run.status == "waiting" && !state.stop && state.run.finished == 0 {
            state.run.status = if state.paused {
                "paused".into()
            } else {
                "running".into()
            };
        }
    }
    drop(agents);
    emit(app);
    answer
}

/// Runs or refuses an action after the policy, the run's autonomy and the user decide.
pub(super) fn gate(app: &AppHandle, id: u32, verdict: Verdict) -> Result<(), String> {
    match verdict {
        Verdict::Allow => Ok(()),
        Verdict::Block(reason) => Err(reason),
        Verdict::Ask { prompt, risk } => {
            let (level, allowed) = with_run(id, |state| {
                (state.run.autonomy.clone(), state.run.allowed_risks.clone())
            })
            .unwrap_or_default();
            let risk_label = risk_name(risk);
            if policy::autonomy_allows(&level, risk)
                || allowed
                    .iter()
                    .any(|item| item.eq_ignore_ascii_case(risk_label))
            {
                let how = if policy::autonomy_allows(&level, risk) {
                    format!("{level} autonomy")
                } else {
                    format!("allowed {risk_label} for this run")
                };
                push_step(
                    app,
                    id,
                    "approved",
                    &prompt,
                    &format!("Went ahead without asking ({how})."),
                );
                return Ok(());
            }
            match ask(app, id, "confirm", &prompt, Some(risk), risk_label) {
                Some(Answer::Allow(true)) => Ok(()),
                Some(_) => Err(
                    "The user declined this action. Don't try it again. Find another way or finish."
                        .into(),
                ),
                None => Err("Stopped.".into()),
            }
        }
    }
}

/// Asks whether to go on past a limit. True to keep going.
pub(super) fn ask_more(app: &AppHandle, id: u32, prompt: &str) -> bool {
    matches!(
        ask(app, id, "confirm", prompt, None, "budget"),
        Some(Answer::Allow(true))
    )
}

pub(super) fn current_tab(id: u32) -> Option<u32> {
    with_run(id, |state| state.run.tab_id)
}

pub(super) fn finish(app: &AppHandle, id: u32, status: &str, result: &str) {
    finish_at(app, id, None, status, result);
}

/// Finishes only when this thread still owns the run. An edit bumps the epoch and the old
/// thread must not write "stopped" over the restarted chat.
pub(super) fn finish_if_current(app: &AppHandle, id: u32, epoch: u64, status: &str, result: &str) {
    finish_at(app, id, Some(epoch), status, result);
}

fn finish_at(app: &AppHandle, id: u32, epoch: Option<u64>, status: &str, result: &str) {
    let result_limit = output_chars(&settings::get(app));
    let closed = with_run(id, |state| {
        if state.run.finished != 0 || epoch.is_some_and(|epoch| state.epoch != epoch) {
            return None;
        }
        // A stop already requested wins over a model reply that finishes in the same moment.
        let status = if state.stop { "stopped" } else { status };
        let result = if state.stop {
            "Stopped.".to_string()
        } else {
            clip(result, result_limit)
        };
        state.run.status = status.into();
        state.run.result = result.clone();
        state.run.finished = now_ms();
        state.run.approval = None;
        state.pending_risk = None;
        state.paused = false;
        Some((
            state.run.tab_id,
            state.run.source.clone(),
            status.to_string(),
            result,
            state.run.parent,
            state.run.background,
            state.run.window.clone(),
            state.run.goal.clone(),
        ))
    });
    let Some(Some((tab, source, status, result, parent, background, window, goal))) = closed else {
        return;
    };
    tabs::set_automated(app, tab, false);
    audit(app, &source, tab, &status, &result);
    for child in children(id) {
        stop(app, child);
    }
    if let Some(parent) = parent {
        with_run(parent, |state| {
            state.notes.push(format!(
                "Helper #{id} ({}) finished with status {status}: {}",
                clip(&goal, 120),
                clip(&result, 3000)
            ));
            push_message(
                &mut state.run,
                HelperMessage {
                    from_id: id,
                    to_id: parent,
                    kind: if status == "done" { "result" } else { "failed" }.into(),
                    text: clip(&result, 3000),
                    at: now_ms(),
                },
            );
        });
    }
    if source == "agent"
        && parent.is_none()
        && status != "stopped"
        && settings::get(app).automation.agent_notify
        && (background || panel_hidden(app, &window))
    {
        let title = if status == "done" {
            "Agent finished"
        } else {
            "Agent couldn't finish"
        };
        system::toast(
            &format!("{title}: {}", clip(&goal, 60)),
            &clip(&result, 200),
            "",
        );
    }
    emit_delta(app, id, "", "");
    wake();
    emit(app);
    if source == "agent" {
        save(app);
    }
}

/// One lane of an arena: a model (or a tab) to run the same prompt against.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ArenaEntry {
    pub label: String,
    pub provider: String,
    pub model: String,
    pub thinking: String,
    /// The tab a `tabs` arena lane works in.
    pub tab_id: Option<u32>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArenaSession {
    pub arena_id: String,
    pub mode: String,
    pub run_ids: Vec<u32>,
}

const MAX_ARENA_LANES: usize = 4;

fn new_arena_id() -> String {
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let count = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("arena-{}-{count}", now_ms())
}

/// Runs one prompt in several lanes at once. `models` mode opens a background copy of `tab_id`'s
/// page per lane, so no two runs share a tab. `tabs` mode runs each lane in its own `tab_id`.
pub fn start_arena(
    app: &AppHandle,
    tab_id: u32,
    goal: &str,
    entries: Vec<ArenaEntry>,
    mode: &str,
    options: Option<StartOptions>,
) -> Result<ArenaSession, String> {
    let mode = if mode.trim() == "tabs" {
        "tabs"
    } else {
        "models"
    };
    if entries.len() < 2 || entries.len() > MAX_ARENA_LANES {
        return Err(format!("Pick 2 to {MAX_ARENA_LANES} lanes to compare."));
    }
    if goal.trim().is_empty() {
        return Err("Describe what the agents should do.".into());
    }
    let base = options.unwrap_or_default();
    // Where each lane works, and whether the arena opened the tab.
    let mut lanes: Vec<(u32, bool)> = Vec::new();
    let mut opened: Vec<u32> = Vec::new();
    let undo = |opened: &[u32], started: &[u32]| {
        for run in started {
            stop(app, *run);
        }
        for tab in opened {
            let _ = tabs::close_tab(app, *tab);
        }
    };
    if mode == "tabs" {
        for entry in &entries {
            let tab = entry.tab_id.ok_or("Pick a tab for every lane.")?;
            if lanes.iter().any(|(other, _)| *other == tab) {
                return Err("Each lane needs its own tab.".into());
            }
            if tabs::tab_info(app, tab).is_none() {
                return Err("One of the chosen tabs is closed.".into());
            }
            if run_for_tab(tab).is_some() {
                return Err("An agent is already working in one of the chosen tabs.".into());
            }
            lanes.push((tab, false));
        }
    } else {
        let info = tabs::tab_info(app, tab_id).ok_or("That tab is closed.")?;
        let web = info.url.starts_with("http://") || info.url.starts_with("https://");
        for _ in &entries {
            match tabs::create_tab_on(
                app,
                &info.window,
                if web { Some(info.url.clone()) } else { None },
                true,
                None,
            ) {
                Ok(tab) => {
                    opened.push(tab);
                    lanes.push((tab, true));
                }
                Err(error) => {
                    undo(&opened, &[]);
                    return Err(error);
                }
            }
        }
    }
    let arena_id = new_arena_id();
    let mut run_ids: Vec<u32> = Vec::new();
    for (entry, (tab, owned)) in entries.iter().zip(lanes.iter()) {
        let label = if entry.label.trim().is_empty() {
            if entry.model.trim().is_empty() {
                format!("Lane {}", run_ids.len() + 1)
            } else {
                entry.model.trim().to_string()
            }
        } else {
            clip(entry.label.trim(), 60)
        };
        let lane = StartOptions {
            provider: entry.provider.trim().to_string(),
            model: entry.model.trim().to_string(),
            thinking: entry.thinking.trim().to_string(),
            arena_id: Some(arena_id.clone()),
            arena_label: Some(label),
            background: base.background || *owned,
            parent: None,
            ..base.clone()
        };
        match start_with(app, *tab, goal, lane) {
            Ok(id) => {
                with_run(id, |state| state.arena_owns_tab = *owned);
                run_ids.push(id);
            }
            Err(error) => {
                undo(&opened, &run_ids);
                return Err(error);
            }
        }
    }
    emit(app);
    Ok(ArenaSession {
        arena_id,
        mode: mode.into(),
        run_ids,
    })
}

fn arena_runs(arena_id: &str) -> Vec<AgentRun> {
    lock()
        .runs
        .iter()
        .filter(|state| state.run.arena_id.as_deref() == Some(arena_id))
        .map(|state| state.run.clone())
        .collect()
}

/// Stops every active lane of an arena. Returns how many were stopped.
pub fn stop_arena(app: &AppHandle, arena_id: &str) -> usize {
    let ids: Vec<u32> = arena_runs(arena_id)
        .into_iter()
        .filter(AgentRun::active)
        .map(|run| run.id)
        .collect();
    for id in &ids {
        stop(app, *id);
    }
    ids.len()
}

/// Marks one lane as the winner. Each other lane becomes a rejected example paired with the
/// winner's answer for training. `close_losers` also stops them and closes tabs the arena opened.
pub fn pick_arena_winner(
    app: &AppHandle,
    arena_id: &str,
    winner_run_id: u32,
    close_losers: bool,
) -> Result<(), String> {
    let lanes = arena_runs(arena_id);
    let winner = lanes
        .iter()
        .find(|run| run.id == winner_run_id)
        .ok_or("That run isn't part of this arena.")?;
    let label = winner.arena_label.clone().unwrap_or_default();
    for loser in lanes.iter().filter(|run| run.id != winner_run_id) {
        let note = format!(
            "Arena: lane {} ({}) was preferred over {} ({}).",
            label,
            if winner.model.is_empty() {
                &winner.provider
            } else {
                &winner.model
            },
            loser.arena_label.clone().unwrap_or_default(),
            if loser.model.is_empty() {
                &loser.provider
            } else {
                &loser.model
            },
        );
        super::training::record_rejected_branch(
            app,
            loser.id,
            0,
            "arena_loss",
            &loser.start_url,
            &loser.goal,
            &loser.result,
            Vec::new(),
            &note,
        );
        super::training::complete_preference_pair(app, loser.id, 0, &winner.result, Vec::new());
    }
    if close_losers {
        for loser in lanes.iter().filter(|run| run.id != winner_run_id) {
            stop(app, loser.id);
            let owned = with_run(loser.id, |state| state.arena_owns_tab).unwrap_or(false);
            if owned && tabs::tab_info(app, loser.tab_id).is_some() {
                let _ = tabs::close_tab(app, loser.tab_id);
            }
        }
    }
    emit(app);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_with(steps: &[(&str, &str)]) -> AgentRun {
        let mut run = AgentRun::default();
        for (kind, text) in steps {
            add_step(&mut run, step(kind, text, ""));
        }
        run
    }

    #[test]
    fn inspector_tabs_are_live_and_do_not_grant_ownership() {
        let mut state = RunState::new(AgentRun::default());
        state.opened.push(7);
        state.spawned_tabs.push(8);
        for full in [false, true] {
            let listed = listed(&state, full);
            let wire = serde_json::to_value(&listed).unwrap();
            assert_eq!(wire["openedTabIds"], json!([7, 8]));
            let restored: AgentRun = serde_json::from_value(wire).unwrap();
            assert!(restored.opened_tab_ids.is_empty());
        }
        assert_eq!(state.opened, vec![7]);
        assert!(state.run.opened_tab_ids.is_empty());
    }

    #[test]
    fn follow_up_keeps_a_result_the_chat_does_not_already_show() {
        let mut run = run_with(&[("think", "Looking at the page.")]);
        keep_result_visible(&mut run, "Paris is the capital.", false, 8_000);
        assert_eq!(run.steps.len(), 2);
        assert_eq!(run.steps[1].kind, "answer");
        assert_eq!(run.steps[1].text, "Paris is the capital.");
    }

    #[test]
    fn follow_up_does_not_copy_a_result_already_in_the_chat() {
        let mut run = run_with(&[("answer", "Paris is the capital.")]);
        keep_result_visible(&mut run, "Paris is the capital.", false, 8_000);
        assert_eq!(run.steps.len(), 1);
    }

    #[test]
    fn follow_up_lengthens_a_clipped_copy_of_the_same_answer() {
        let body = "a".repeat(100);
        let full = format!("{body} and more");
        let mut run = run_with(&[("think", &body)]);
        keep_result_visible(&mut run, &full, false, 8_000);
        assert_eq!(run.steps.len(), 1);
        assert_eq!(run.steps[0].text, full);
    }

    #[test]
    fn follow_up_skips_a_stopped_note() {
        let mut run = AgentRun::default();
        keep_result_visible(&mut run, "Stopped.", false, 8_000);
        assert!(run.steps.is_empty());
    }

    #[test]
    fn a_failed_result_is_kept_as_an_agent_message() {
        let mut run = AgentRun::default();
        keep_result_visible(&mut run, "The page never loaded.", true, 8_000);
        assert_eq!(run.steps[0].kind, "think");
        assert_eq!(run.steps[0].text, "The page never loaded.");
    }

    #[test]
    fn other_windows_require_explicit_tab_access() {
        assert!(super::tab_in_scope(true, &[], 42));
        assert!(!super::tab_in_scope(false, &[], 42));
        assert!(!super::tab_in_scope(false, &[7], 42));
        assert!(!super::tab_in_scope(true, &[7], 42));
        assert!(super::tab_in_scope(false, &[42], 42));
        assert!(!super::is_site_tab("ce://agent"));
    }

    #[test]
    fn missing_page_navigation_stays_allowed() {
        let access: AgentAccess = serde_json::from_str("{}").expect("parse");
        assert!(access.page_navigation);
        assert!(!access.password_autofill);
        let denied: AgentAccess =
            serde_json::from_str(r#"{"pageNavigation":false,"passwordAutofill":true}"#)
                .expect("parse");
        assert!(!denied.page_navigation);
        assert!(denied.password_autofill);
        let child = AgentAccess {
            password_autofill: true,
            ..AgentAccess::default()
        }
        .within(&denied);
        assert!(!child.password_autofill);
    }

    #[test]
    fn desktop_scope_defaults_and_normalizes() {
        let access: AgentAccess = serde_json::from_str("{}").expect("parse");
        assert_eq!(access.desktop_scope, "desktop");
        assert!(access.allowed_windows.is_empty());
        assert!(access.allowed_programs.is_empty());
        let messy = AgentAccess {
            desktop_scope: "nope".into(),
            allowed_windows: vec![
                DesktopWindowRef {
                    id: " 10 ".into(),
                    title: "Notes".into(),
                    exe: "notes.exe".into(),
                },
                DesktopWindowRef {
                    id: "10".into(),
                    title: "Other".into(),
                    exe: "other.exe".into(),
                },
                DesktopWindowRef {
                    id: "0".into(),
                    title: "Zero".into(),
                    exe: String::new(),
                },
            ],
            ..AgentAccess::default()
        }
        .normalize();
        assert_eq!(messy.desktop_scope, "desktop");
        assert_eq!(messy.allowed_windows.len(), 1);
        assert_eq!(messy.allowed_windows[0].id, "10");
        assert_eq!(messy.allowed_windows[0].title, "Notes");
        let named = AgentAccess {
            desktop_scope: "windows".into(),
            allowed_windows: vec![
                DesktopWindowRef {
                    id: "4".into(),
                    title: "Notepad".into(),
                    exe: "notepad.exe".into(),
                },
                DesktopWindowRef {
                    id: "5".into(),
                    title: "Calculator".into(),
                    exe: "calc.exe".into(),
                },
                DesktopWindowRef {
                    id: "6".into(),
                    title: String::new(),
                    exe: "paint.exe".into(),
                },
                DesktopWindowRef {
                    id: "7".into(),
                    title: "Mail".into(),
                    exe: "mail.exe".into(),
                },
            ],
            ..AgentAccess::default()
        };
        assert_eq!(
            desktop_ask(&named),
            "Let the agent use the mouse and keyboard in Notepad, Calculator, paint.exe and 1 more for this task?"
        );
    }

    #[test]
    fn page_navigation_stays_on_the_registrable_domain() {
        let domain = crate::paths::site_of("https://www.example.co.uk/start");
        let same = crate::paths::site_of("https://blog.example.co.uk/next");
        let other = crate::paths::site_of("https://example.com/search");
        assert_eq!(domain, "example.co.uk");
        assert!(page_destination(&domain, &same).is_ok());
        assert!(page_destination(&domain, &other).is_err());
        assert!(page_destination(&domain, "").is_ok());
        assert!(page_destination("", &other).is_err());

        let mut lock = PageLock {
            domain: domain.clone(),
            left: false,
        };
        assert!(decide_hold(false, &mut lock, &same, false).is_ok());
        assert!(!lock.left);
        assert!(decide_hold(false, &mut lock, &other, false).is_err());
        assert!(lock.left);
        assert_eq!(lock.domain, domain);

        lock.left = true;
        lock.domain.clear();
        assert!(decide_hold(false, &mut lock, &other, true).is_err());
        assert!(lock.domain.is_empty());

        lock.left = false;
        assert!(decide_hold(false, &mut lock, &domain, true).is_ok());
        assert_eq!(lock.domain, domain);
        assert!(decide_hold(true, &mut lock, &other, false).is_ok());
    }

    fn user_msg(text: &str) -> ChatMessage {
        ChatMessage::User(vec![ChatPart::Text(text.into())])
    }

    fn assistant(text: &str) -> ChatMessage {
        ChatMessage::Assistant {
            text: text.into(),
            calls: Vec::new(),
        }
    }

    fn stamped(text: &str, at: u32) -> AgentStep {
        let mut step = step("user", text, "");
        step.transcript_at = Some(at);
        step
    }

    #[test]
    fn editing_the_opening_message_drops_the_transcript() {
        let mut run = AgentRun::default();
        run.goal = "old".into();
        add_step(&mut run, stamped("old", 0));
        add_step(&mut run, step("think", "did it", ""));
        add_step(&mut run, stamped("next", 2));
        let mut state = RunState::new(run);
        let mut messages = vec![
            user_msg("Task: old"),
            assistant("did it"),
            user_msg("Follow-up from the user: next"),
        ];
        restart_from_edit(
            &mut state,
            &mut messages,
            Edit {
                index: Some(0),
                text: "new".into(),
            },
        )
        .expect("edit");
        assert_eq!(state.run.goal, "new");
        assert_eq!(state.run.steps.len(), 1);
        assert_eq!(state.run.steps[0].text, "new");
        assert!(messages.is_empty());
        assert!(state.follow_up.is_none());
        assert_eq!(state.run.status, "running");
        assert_eq!(state.epoch, 1);
    }

    #[test]
    fn editing_a_later_message_keeps_the_prefix() {
        let mut run = AgentRun::default();
        run.goal = "old".into();
        add_step(&mut run, stamped("old", 0));
        add_step(&mut run, step("think", "did it", ""));
        add_step(&mut run, stamped("next", 2));
        add_step(&mut run, step("think", "after", ""));
        let mut state = RunState::new(run);
        let mut messages = vec![
            user_msg("Task: old"),
            assistant("did it"),
            user_msg("Follow-up from the user: next"),
            assistant("after"),
        ];
        restart_from_edit(
            &mut state,
            &mut messages,
            Edit {
                index: Some(2),
                text: "changed".into(),
            },
        )
        .expect("edit");
        assert_eq!(state.run.steps.len(), 3);
        assert_eq!(state.run.steps[2].text, "changed");
        assert_eq!(state.run.goal, "old");
        assert_eq!(messages.len(), 2);
        assert_eq!(state.follow_up.as_deref(), Some("changed"));
    }

    #[test]
    fn notes_that_share_a_stamp_are_put_back() {
        let steps = vec![
            stamped("open", 0),
            stamped("first note", 4),
            stamped("second note", 4),
        ];
        let mut messages = vec![
            user_msg("Task: open"),
            assistant("a"),
            assistant("b"),
            assistant("c"),
            user_msg("Message from the user: first note"),
        ];
        messages[4] = ChatMessage::User(vec![
            ChatPart::Text("Message from the user: first note".into()),
            ChatPart::Text("Message from the user: second note".into()),
        ]);
        cut_transcript(&mut messages, &steps, 2);
        assert_eq!(messages.len(), 5);
        let ChatMessage::User(parts) = &messages[4] else {
            panic!("prior note");
        };
        assert_eq!(parts.len(), 1);
        let ChatPart::Text(text) = &parts[0] else {
            panic!("text");
        };
        assert_eq!(text, "Message from the user: first note");
    }

    #[test]
    fn markers_skip_a_progress_summary() {
        let messages = vec![
            user_msg("Task: open\n\nPROGRESS SO FAR\nlooked around"),
            assistant("still going"),
            user_msg("Follow-up from the user: now do this"),
            user_msg("Message from the user: and this"),
        ];
        let marks = user_markers(&messages);
        assert_eq!(marks, vec![2, 3]);
        let steps = vec![
            step("user", "open", ""),
            step("user", "now do this", ""),
            step("user", "and this", ""),
        ];
        assert_eq!(message_keep(&steps, &messages, 0), 0);
        assert_eq!(message_keep(&steps, &messages, 1), 2);
        assert_eq!(message_keep(&steps, &messages, 2), 3);
    }

    #[test]
    fn read_only_access_defaults_false_and_propagates_to_helpers() {
        let access: AgentAccess = serde_json::from_str("{}").expect("parse");
        assert!(!access.read_only);
        let ro = AgentAccess {
            read_only: true,
            ..AgentAccess::default()
        };
        let child = AgentAccess::default().within(&ro);
        assert!(child.read_only);
    }

    #[test]
    fn helper_messages_and_arena_ids_stay_compatible_with_old_runs() {
        let old: AgentRun = serde_json::from_str(r#"{"id":7,"goal":"g"}"#).expect("parse");
        assert!(old.messages.is_empty());
        assert_eq!(old.arena_id, None);
        assert_eq!(old.arena_label, None);
        assert!(old.provider.is_empty());
        let mut run = AgentRun {
            id: 8,
            provider: "claude".into(),
            arena_id: Some("arena-1".into()),
            arena_label: Some("Claude".into()),
            ..AgentRun::default()
        };
        push_message(
            &mut run,
            HelperMessage {
                from_id: 9,
                to_id: 8,
                kind: "result".into(),
                text: "done".into(),
                at: 5,
            },
        );
        let json = serde_json::to_value(&run).expect("serialize");
        assert_eq!(json["arenaId"], "arena-1");
        assert_eq!(json["messages"][0]["fromId"], 9);
        assert_eq!(json["messages"][0]["kind"], "result");
        let back: AgentRun = serde_json::from_value(json).expect("roundtrip");
        assert_eq!(back.messages.len(), 1);
        assert_eq!(back.messages[0].to_id, 8);
        assert_eq!(back.arena_id.as_deref(), Some("arena-1"));
        let options: StartOptions =
            serde_json::from_str(r#"{"provider":"local","arenaId":"a"}"#).expect("options");
        assert_eq!(options.provider, "local");
        assert_eq!(options.arena_id.as_deref(), Some("a"));
        let entry: ArenaEntry = serde_json::from_str(r#"{"label":"x","tabId":3}"#).expect("entry");
        assert_eq!(entry.tab_id, Some(3));
        assert!(entry.model.is_empty());
    }

    #[test]
    fn helper_messages_keep_only_the_newest() {
        let mut run = AgentRun::default();
        for index in 0..(MAX_HELPER_MESSAGES as u64 + 20) {
            push_message(
                &mut run,
                HelperMessage {
                    at: index,
                    ..HelperMessage::default()
                },
            );
        }
        assert_eq!(run.messages.len(), MAX_HELPER_MESSAGES);
        assert_eq!(run.messages[0].at, 20);
    }

    #[test]
    fn restart_from_edit_truncates_flow_steps_by_flow_range() {
        use crate::automation::flows::{self, FlowStep};
        let mut run = AgentRun::default();
        run.goal = "old".into();
        add_step(&mut run, stamped("old", 0));
        let mut s1 = step("action", "Type and submit", "");
        s1.flow_step_start = Some(0);
        s1.flow_step_end = Some(2);
        add_step(&mut run, s1);
        add_step(&mut run, stamped("next", 2));
        let mut s3 = step("tool", "Extract 5 rows", "");
        s3.flow_step_start = Some(2);
        s3.flow_step_end = Some(3);
        add_step(&mut run, s3);

        let mut state = RunState::new(run);
        state.flow_steps = vec![
            FlowStep {
                kind: "type".into(),
                ..flows::new_step()
            },
            FlowStep {
                kind: "press".into(),
                ..flows::new_step()
            },
            FlowStep {
                kind: "extract".into(),
                ..flows::new_step()
            },
        ];
        let mut messages = vec![
            user_msg("Task: old"),
            assistant("step1"),
            user_msg("Follow-up from the user: next"),
            assistant("step3"),
        ];
        restart_from_edit(
            &mut state,
            &mut messages,
            Edit {
                index: Some(2),
                text: "changed".into(),
            },
        )
        .expect("edit");
        assert_eq!(state.flow_steps.len(), 2);
    }

    #[test]
    fn trim_runs_keeps_gold_runs() {
        let mut agents = Agents::default();
        let mut gold_run = AgentRun {
            id: 1,
            status: "done".into(),
            gold: true,
            ..AgentRun::default()
        };
        gold_run.finished = 1;
        agents.runs.push(RunState::new(gold_run));
        for id in 2..=(MAX_RUNS as u32 + 5) {
            let mut run = AgentRun {
                id,
                status: "done".into(),
                ..AgentRun::default()
            };
            run.finished = 1;
            agents.runs.push(RunState::new(run));
        }
        trim_runs(&mut agents);
        assert_eq!(agents.runs.len(), MAX_RUNS);
        assert!(
            agents
                .runs
                .iter()
                .any(|state| state.run.id == 1 && state.run.gold)
        );
    }

    #[test]
    fn slice_flow_steps_respects_step_indices_and_order() {
        use crate::automation::flows::{self, FlowStep};
        let mut run = AgentRun::default();
        run.goal = "Extract prices".into();
        run.start_url = "https://shop.test".into();
        let mut s0 = step("action", "Click search", "");
        s0.flow_step_start = Some(0);
        s0.flow_step_end = Some(2);
        let mut s1 = step("think", "Thinking", "");
        let mut s2 = step("tool", "Extract rows", "");
        s2.flow_step_start = Some(2);
        s2.flow_step_end = Some(3);
        s1.url = "https://shop.test".into();
        add_step(&mut run, s0);
        add_step(&mut run, s1);
        add_step(&mut run, s2);

        let mut state = RunState::new(run);
        state.flow_steps = vec![
            FlowStep {
                kind: "click".into(),
                ..flows::new_step()
            },
            FlowStep {
                kind: "type".into(),
                ..flows::new_step()
            },
            FlowStep {
                kind: "extract".into(),
                ..flows::new_step()
            },
        ];

        let (goal, start_url, all_steps, _) = slice_flow_from_state(&state, None);
        assert_eq!(goal, "Extract prices");
        assert_eq!(start_url, "https://shop.test");
        assert_eq!(all_steps.len(), 3);

        let (_, _, subset, _) = slice_flow_from_state(&state, Some(&[2, 0, 2, 99]));
        assert_eq!(subset.len(), 3);
        assert_eq!(subset[0].kind, "click");
        assert_eq!(subset[1].kind, "type");
        assert_eq!(subset[2].kind, "extract");

        let (_, _, only_extract, _) = slice_flow_from_state(&state, Some(&[2]));
        assert_eq!(only_extract.len(), 1);
        assert_eq!(only_extract[0].kind, "extract");
    }

    #[test]
    fn snap_transcript_boundary_preserves_tool_call_pairs() {
        use crate::ai::ToolCall;

        let make_call = |id: &str| ToolCall {
            id: id.into(),
            name: "click".into(),
            arguments: serde_json::json!({"ref": 1}),
        };
        let make_result = |id: &str| ChatMessage::ToolResult {
            call_id: id.into(),
            parts: vec![ChatPart::Text(format!("res {id}"))],
        };

        let messages = vec![
            user_msg("Task: start"),
            ChatMessage::Assistant {
                text: "calling two".into(),
                calls: vec![make_call("c1"), make_call("c2")],
            },
            make_result("c1"),
            make_result("c2"),
            ChatMessage::Assistant {
                text: "calling one".into(),
                calls: vec![make_call("c3")],
            },
            make_result("c3"),
        ];

        assert!(snap_transcript_boundary(&messages, 0).is_empty());
        assert_eq!(snap_transcript_boundary(&messages, 1).len(), 1);
        // Limit 2 or 3 cuts inside the [Assistant(c1,c2), c1, c2] group -> snaps back to len 1.
        assert_eq!(snap_transcript_boundary(&messages, 2).len(), 1);
        assert_eq!(snap_transcript_boundary(&messages, 3).len(), 1);
        // Limit 4 includes the full [Assistant(c1,c2), c1, c2] group.
        assert_eq!(snap_transcript_boundary(&messages, 4).len(), 4);
        // Limit 5 cuts after Assistant(c3) without its ToolResult -> snaps back to 4.
        assert_eq!(snap_transcript_boundary(&messages, 5).len(), 4);
        // Limit 6 keeps everything.
        assert_eq!(snap_transcript_boundary(&messages, 6).len(), 6);

        // Dangling ToolResult with no preceding Assistant call is stripped.
        let with_dangling = vec![make_result("orphan"), user_msg("Task: x")];
        let snapped = snap_transcript_boundary(&with_dangling, 10);
        assert_eq!(snapped.len(), 1);
        assert!(matches!(snapped[0], ChatMessage::User(_)));
    }

    #[test]
    fn fork_origin_serde_roundtrip() {
        let origin = ForkOrigin {
            run_id: 42,
            step_index: 7,
            at_url: "https://example.com/cart".into(),
            mode: "replay_prefix".into(),
        };
        let val = serde_json::to_value(&origin).unwrap();
        assert_eq!(val["runId"], 42);
        assert_eq!(val["stepIndex"], 7);
        assert_eq!(val["atUrl"], "https://example.com/cart");
        assert_eq!(val["mode"], "replay_prefix");
        let back: ForkOrigin = serde_json::from_value(val).unwrap();
        assert_eq!(back, origin);

        let legacy_run: AgentRun = serde_json::from_str(r#"{"id":1,"goal":"test"}"#).unwrap();
        assert!(legacy_run.forked_from.is_none());

        let forked_run = AgentRun {
            id: 2,
            forked_from: Some(origin.clone()),
            ..AgentRun::default()
        };
        let run_val = serde_json::to_value(&forked_run).unwrap();
        let run_back: AgentRun = serde_json::from_value(run_val).unwrap();
        assert_eq!(run_back.forked_from, Some(origin));

        let opts: ForkOptions = serde_json::from_str(
            r#"{"promptOverride":"Try other tab","tabMode":"current_tab","model":"gpt-4o"}"#,
        )
        .unwrap();
        assert_eq!(opts.prompt_override.as_deref(), Some("Try other tab"));
        assert_eq!(opts.tab_mode, "current_tab");
        assert_eq!(opts.model.as_deref(), Some("gpt-4o"));
    }

    #[test]
    fn transcript_limit_for_step_tracks_turns_and_user_stamps() {
        use crate::ai::ToolCall;

        let call = |id: &str| ToolCall {
            id: id.into(),
            name: "click".into(),
            arguments: serde_json::json!({}),
        };
        let mut s0 = stamped("open", 0);
        s0.turn_id = Some(0);
        let mut s1 = step("think", "t1", "");
        s1.turn_id = Some(1);
        let mut s2 = step("action", "a1", "");
        s2.turn_id = Some(1);
        let mut s3 = step("think", "t2", "");
        s3.turn_id = Some(2);
        let mut s4 = step("answer", "done", "");
        s4.turn_id = Some(2);
        let steps = vec![s0, s1, s2, s3, s4];

        let transcript = vec![
            user_msg("Task: open"),
            ChatMessage::Assistant {
                text: "t1".into(),
                calls: vec![call("c1")],
            },
            ChatMessage::ToolResult {
                call_id: "c1".into(),
                parts: vec![ChatPart::Text("ok".into())],
            },
            assistant("done"),
        ];

        assert_eq!(transcript_limit_for_step(&steps, &transcript, 0), 0);
        let mid_limit = transcript_limit_for_step(&steps, &transcript, 2);
        assert_eq!(mid_limit, 3);
        let snapped_mid = snap_transcript_boundary(&transcript, mid_limit);
        assert_eq!(snapped_mid.len(), 3);
        assert_eq!(transcript_limit_for_step(&steps, &transcript, 4), 4);
    }
}

pub(super) fn switch_to(app: &AppHandle, id: u32, from: u32, to: u32) {
    with_run(id, |state| state.run.tab_id = to);
    if from != to {
        tabs::set_automated(app, from, false);
        tabs::set_automated(app, to, true);
    }
    emit(app);
}
