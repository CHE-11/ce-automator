//! Recorder - Steps: every click, typed field, shortcut, scroll, and window switch becomes a
//! numbered step with a screenshot and a sentence written from UI Automation.
//!
//! The hotkey starts a recording with the saved options and stops a running one. A finished
//! recording opens the tool with the new session selected.

pub mod commands;
mod describe;
mod export;
mod hook;
mod library;
mod overlay;
mod pdf;
mod shot;
mod system;
mod uia;
mod video;
mod worker;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

mod encode;
mod shortcuts;
mod targets;
use shortcuts::usable_hotkey;

pub use export::ExportRequest;
pub use library::{SessionEntry, SessionPatch, SessionView};

pub const DEFAULT_HOTKEY: &str = "Ctrl+Shift+Win+S";
const SCOPES: &[&str] = &["monitor", "window"];
const FORMATS: &[&str] = &["png", "jpeg"];
const DEFAULT_COLOR: &str = "#f97316";
const DEFAULT_EXCLUDED: &[&str] = &[
    "KeePass.exe",
    "KeePassXC.exe",
    "1Password.exe",
    "Bitwarden.exe",
];

static APP: OnceLock<AppHandle> = OnceLock::new();
static SETTINGS: Mutex<Option<StepsState>> = Mutex::new(None);
static SESSION: Mutex<Option<Live>> = Mutex::new(None);
static STOPPING: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StepsFile {
    pub enabled: bool,
    pub hotkey: String,
    /// Empty uses steps-recorder in Settings Sync, or the Documents default without sync.
    pub folder: String,
    /// `monitor` (the screen under the action) or `window` (the window that was used).
    pub scope: String,
    /// `png` or `jpeg`.
    pub image_format: String,
    pub jpeg_quality: u8,
    /// A recording stops by itself after this many steps.
    pub max_steps: u32,
    /// The click ring, element box, and step badge, as `#rrggbb`.
    pub highlight_color: String,
    pub capture_keyboard: bool,
    /// Every typed text is replaced with "hidden text". Password fields are always hidden.
    pub mask_all_text: bool,
    /// Program file names whose windows are never recorded.
    pub excluded_apps: Vec<String>,
    pub minimize_on_start: bool,
    pub include_system_info: bool,
}

impl Default for StepsFile {
    fn default() -> Self {
        Self {
            enabled: false,
            hotkey: DEFAULT_HOTKEY.into(),
            folder: String::new(),
            scope: "monitor".into(),
            image_format: "png".into(),
            jpeg_quality: 85,
            max_steps: 500,
            highlight_color: DEFAULT_COLOR.into(),
            capture_keyboard: true,
            mask_all_text: true,
            excluded_apps: DEFAULT_EXCLUDED.iter().map(|app| app.to_string()).collect(),
            minimize_on_start: true,
            include_system_info: true,
        }
    }
}

impl StepsFile {
    pub fn normalize(&mut self) {
        let fallback = Self::default();
        self.hotkey = usable_hotkey(&self.hotkey).unwrap_or_else(|| DEFAULT_HOTKEY.into());
        self.folder = self.folder.trim().to_string();
        if !SCOPES.contains(&self.scope.as_str()) {
            self.scope = fallback.scope;
        }
        if !FORMATS.contains(&self.image_format.as_str()) {
            self.image_format = fallback.image_format;
        }
        if !(40..=100).contains(&self.jpeg_quality) {
            self.jpeg_quality = fallback.jpeg_quality;
        }
        if !(10..=2000).contains(&self.max_steps) {
            self.max_steps = fallback.max_steps;
        }
        if !is_hex_color(&self.highlight_color) {
            self.highlight_color = fallback.highlight_color;
        }
        self.highlight_color = self.highlight_color.to_ascii_lowercase();
        let mut seen = Vec::<String>::new();
        let mut apps = Vec::new();
        for app in &self.excluded_apps {
            let app = app.trim().trim_matches('"').to_string();
            let key = app.to_ascii_lowercase();
            if app.is_empty() || app.len() > 260 || seen.contains(&key) {
                continue;
            }
            seen.push(key);
            apps.push(app);
        }
        apps.truncate(100);
        self.excluded_apps = apps;
    }

    fn excludes(&self, exe: &str) -> bool {
        !exe.is_empty()
            && self.excluded_apps.iter().any(|app| {
                app.eq_ignore_ascii_case(exe)
                    || app.eq_ignore_ascii_case(exe.trim_end_matches(".exe"))
            })
    }
}

pub(crate) fn is_hex_color(value: &str) -> bool {
    value.len() == 7 && value.starts_with('#') && value[1..].chars().all(|c| c.is_ascii_hexdigit())
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepsState {
    pub settings: StepsFile,
    /// The folder sessions go to, with the default filled in.
    pub folder: String,
}

pub struct Steps {
    app: AppHandle,
}

impl Steps {
    pub fn start(app: AppHandle) -> Self {
        let _ = APP.set(app.clone());
        let steps = Self { app };
        steps.reload();
        steps
    }

    pub fn state(&self) -> StepsState {
        current_state()
    }

    pub fn save(&self, mut next: StepsFile) -> Result<StepsState, String> {
        next.hotkey = usable_hotkey(&next.hotkey)
            .ok_or_else(|| "Pick a shortcut that uses Ctrl, Alt, or Win.".to_string())?;
        next.normalize();
        let session = SESSION.lock().map_err(|_| "The recorder is busy.")?;
        if session.is_some() && next.folder != settings().folder {
            return Err("Stop recording before changing the sessions folder.".into());
        }
        shortcuts::register(&self.app, &next)?;
        if let Err(error) =
            crate::files::write_json(&crate::paths::data_file(&self.app, "steps.json"), &next)
        {
            let _ = shortcuts::register(&self.app, &settings());
            return Err(error);
        }
        let state = self.apply(next);
        drop(session);
        let _ = self.app.emit("steps-settings", &state.settings);
        Ok(state)
    }

    pub fn reload(&self) {
        let mut file: StepsFile =
            crate::files::read_json(&crate::paths::data_file(&self.app, "steps.json"));
        file.normalize();
        if let Err(e) = shortcuts::register(&self.app, &file) {
            eprintln!("Steps shortcut: {e}");
            file.enabled = false;
        }
        self.apply(file);
    }

    fn apply(&self, file: StepsFile) -> StepsState {
        let sync = crate::paths::data_dir(&self.app)
            .to_string_lossy()
            .into_owned();
        let state = state_of(file, &sync);
        if let Ok(mut slot) = SETTINGS.lock() {
            *slot = Some(state.clone());
        }
        state
    }
}

fn settings() -> StepsFile {
    current_state().settings
}

fn current_state() -> StepsState {
    SETTINGS
        .lock()
        .ok()
        .and_then(|slot| slot.clone())
        .unwrap_or_else(|| state_of(StepsFile::default(), ""))
}

fn state_of(settings: StepsFile, sync: &str) -> StepsState {
    let folder = if !settings.folder.is_empty() {
        PathBuf::from(&settings.folder)
    } else if !sync.is_empty() {
        PathBuf::from(sync).join("steps-recorder")
    } else {
        library::default_root()
    };
    StepsState {
        folder: folder.to_string_lossy().into_owned(),
        settings,
    }
}

/// The folder sessions are saved to and read from.
pub fn folder() -> PathBuf {
    PathBuf::from(current_state().folder)
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StartRequest {
    /// `monitor` or `window`. Empty uses the saved setting.
    pub scope: String,
    pub title: String,
    /// An `HMONITOR` or `HWND` from the screen and window list. Empty follows the pointer.
    pub target: String,
    /// A single recording can override the default without changing preferences.
    pub masked: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepsStatus {
    /// `idle`, `recording`, `paused`, or `stopping`.
    pub phase: String,
    pub session_id: String,
    pub steps: u32,
    pub elapsed_ms: u64,
    pub masked: bool,
    pub last: String,
    pub max_steps: u32,
}

/// Shared between the worker, the commands, and the controls window.
pub(crate) struct Control {
    pub paused: AtomicBool,
    pub masked: AtomicBool,
    pub steps: AtomicU32,
    pub last: Mutex<String>,
    pub id: String,
    pub max_steps: u32,
    clock: Mutex<Clock>,
}

struct Clock {
    started: Instant,
    held: Duration,
    paused_at: Option<Instant>,
}

impl Control {
    /// Time spent recording, without the pauses.
    pub fn elapsed_ms(&self) -> u64 {
        let clock = self.clock.lock().expect("steps clock");
        let mut held = clock.held;
        if let Some(at) = clock.paused_at {
            held += at.elapsed();
        }
        clock.started.elapsed().saturating_sub(held).as_millis() as u64
    }

    fn set_paused(&self, paused: bool) {
        let mut clock = self.clock.lock().expect("steps clock");
        match (paused, clock.paused_at) {
            (true, None) => clock.paused_at = Some(Instant::now()),
            (false, Some(at)) => {
                clock.held += at.elapsed();
                clock.paused_at = None;
            }
            _ => {}
        }
        self.paused.store(paused, Ordering::Relaxed);
    }
}

struct Live {
    control: Arc<Control>,
    sender: Sender<worker::Event>,
    worker: Option<JoinHandle<()>>,
}

pub fn running() -> bool {
    SESSION
        .lock()
        .map(|session| session.is_some())
        .unwrap_or(false)
}

/// The hotkey stops a running recording, or starts one with the saved options.
pub fn hotkey(app: &AppHandle) {
    if running() || settings().enabled {
        quick_toggle(app);
    }
}

/// Stops a running recording, or starts one. Used by the hotkey and the launcher.
pub fn quick_toggle(app: &AppHandle) {
    let app = app.clone();
    thread::spawn(move || {
        if running() {
            let _ = stop_and_open(&app);
            return;
        }
        if let Err(error) = start(&app, StartRequest::default()) {
            let _ = app.emit("steps-error", error);
        }
    });
}

pub fn start(app: &AppHandle, request: StartRequest) -> Result<StepsStatus, String> {
    let mut slot = SESSION
        .lock()
        .map_err(|_| "The recorder is busy.".to_string())?;
    if slot.is_some() || STOPPING.load(Ordering::Acquire) {
        return Err("A steps recording is already running.".into());
    }
    let mut file = settings();
    if SCOPES.contains(&request.scope.as_str()) {
        file.scope = request.scope.clone();
    }
    file.mask_all_text = request.masked.unwrap_or(file.mask_all_text);
    let aim = worker::aim_from(&file.scope, request.target.trim())?;
    if aim.window != 0 {
        let target = uia::by_handle(aim.window).ok_or("The selected window closed.")?;
        if target.is_ours() || file.excludes(&target.exe) {
            return Err("This window is excluded from recording.".into());
        }
    }
    let id = library::new_id();
    let dir = library::prepare(&id)?;
    let session = library::Session::begin(&id, request.title.trim(), &file, app);
    if let Err(error) = library::save_session(&dir, &session) {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(error);
    }
    let control = Arc::new(Control {
        paused: AtomicBool::new(false),
        masked: AtomicBool::new(file.mask_all_text),
        steps: AtomicU32::new(0),
        last: Mutex::new(String::new()),
        id: id.clone(),
        max_steps: file.max_steps,
        clock: Mutex::new(Clock {
            started: Instant::now(),
            held: Duration::ZERO,
            paused_at: None,
        }),
    });
    let minimize = file.minimize_on_start;
    let (sender, receiver) = mpsc::channel();
    if let Err(error) = hook::start(sender.clone(), file.capture_keyboard) {
        hook::stop();
        let _ = std::fs::remove_dir_all(&dir);
        return Err(error);
    }
    let context = worker::Context::new(
        app.clone(),
        control.clone(),
        file,
        dir.clone(),
        session,
        aim,
    );
    let handle = thread::Builder::new()
        .name("steps-worker".into())
        .spawn(move || worker::run(context, receiver));
    let handle = match handle {
        Ok(handle) => handle,
        Err(error) => {
            hook::stop();
            let _ = std::fs::remove_dir_all(&dir);
            return Err(error.to_string());
        }
    };
    *slot = Some(Live {
        control: control.clone(),
        sender,
        worker: Some(handle),
    });
    drop(slot);
    if let Err(error) = overlay::open(app) {
        let _ = stop(app);
        return Err(format!("Recording controls could not open: {error}"));
    }
    if minimize && let Some(main) = app.get_window("main") {
        let _ = main.minimize();
    }
    let status = snapshot(&control, "recording");
    let _ = app.emit("steps-status", &status);
    Ok(status)
}

pub fn pause(app: &AppHandle) -> Result<StepsStatus, String> {
    let status = with_control(|control| {
        control.set_paused(true);
        snapshot(control, "paused")
    })?;
    let _ = app.emit("steps-status", &status);
    Ok(status)
}

pub fn resume(app: &AppHandle) -> Result<StepsStatus, String> {
    let status = with_control(|control| {
        control.set_paused(false);
        snapshot(control, "recording")
    })?;
    let _ = app.emit("steps-status", &status);
    Ok(status)
}

pub fn set_masked(app: &AppHandle, masked: bool) -> Result<StepsStatus, String> {
    let status = with_control(|control| {
        control.masked.store(masked, Ordering::Relaxed);
        snapshot(control, phase_of(control))
    })?;
    let _ = app.emit("steps-status", &status);
    Ok(status)
}

pub fn add_comment(text: String) -> Result<(), String> {
    let text = text.trim().to_string();
    if text.is_empty() {
        return Err("Write a comment first.".into());
    }
    send(worker::Event::Comment(text.chars().take(2000).collect()))
}

pub fn add_screenshot() -> Result<(), String> {
    send(worker::Event::Screenshot)
}

fn send(event: worker::Event) -> Result<(), String> {
    let session = SESSION
        .lock()
        .map_err(|_| "The recorder is busy.".to_string())?;
    let live = session.as_ref().ok_or("No steps recording is running.")?;
    if live.control.paused.load(Ordering::Relaxed) || STOPPING.load(Ordering::Acquire) {
        return Err("Resume recording before adding a step.".into());
    }
    live.sender
        .send(event)
        .map_err(|_| "The steps recording has stopped.".to_string())
}

/// Ends the recording and saves the session. Fails when nothing was recorded.
pub fn stop(app: &AppHandle) -> Result<SessionEntry, String> {
    if STOPPING.swap(true, Ordering::AcqRel) {
        return Err("The recording is already stopping.".into());
    }
    let result = stop_inner(app);
    STOPPING.store(false, Ordering::Release);
    result
}

fn stop_inner(app: &AppHandle) -> Result<SessionEntry, String> {
    let (sender, control) = {
        let session = SESSION
            .lock()
            .map_err(|_| "The recorder is busy.".to_string())?;
        let live = session.as_ref().ok_or("No steps recording is running.")?;
        (live.sender.clone(), live.control.clone())
    };
    let _ = app.emit("steps-status", snapshot(&control, "stopping"));
    hook::stop();
    let (reply, answer) = mpsc::channel();
    let result = if sender.send(worker::Event::Stop(reply)).is_ok() {
        answer
            .recv_timeout(Duration::from_secs(60))
            .unwrap_or_else(|_| Err("The recording did not finish saving.".into()))
    } else {
        Err("The steps recording has stopped.".into())
    };
    let worker = SESSION
        .lock()
        .ok()
        .and_then(|mut session| session.take())
        .and_then(|mut live| live.worker.take());
    if let Some(worker) = worker {
        let _ = worker.join();
    }
    overlay::close(app);
    let _ = app.emit("steps-status", idle_status());
    result
}

/// Stops the recording and brings the tool forward with the new session selected.
pub fn stop_and_open(app: &AppHandle) -> Result<SessionEntry, String> {
    let result = stop(app);
    if let Some(window) = app.get_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }

    match &result {
        Ok(entry) => {
            let _ = app.emit("steps-saved", entry.clone());
        }
        Err(error) => {
            let _ = app.emit("steps-error", error.clone());
        }
    }
    result
}

/// Ends a recording without waiting, for app exit. The worker still writes what it has.
pub fn abandon() {
    hook::stop();
    let live = SESSION.lock().ok().and_then(|mut session| session.take());
    if let Some(mut live) = live {
        let (reply, answer) = mpsc::channel();
        if live.sender.send(worker::Event::Stop(reply)).is_ok() {
            let _ = answer.recv_timeout(Duration::from_secs(5));
        }
        if let Some(worker) = live.worker.take() {
            let _ = worker.join();
        }
    }
}

pub fn status() -> StepsStatus {
    SESSION
        .lock()
        .ok()
        .and_then(|session| {
            session
                .as_ref()
                .map(|live| snapshot(&live.control, phase_of(&live.control)))
        })
        .unwrap_or_else(idle_status)
}

pub fn set_controls_mode(app: &AppHandle, mode: &str) -> Result<(), String> {
    overlay::set_mode(app, mode)
}

pub fn library_list() -> Vec<SessionEntry> {
    library::list()
}

pub fn library_session(id: &str) -> Result<SessionView, String> {
    library::view(id)
}

pub fn library_update(patch: SessionPatch) -> Result<SessionView, String> {
    ensure_finished(&patch.id)?;
    library::update(patch)
}

pub fn library_insert_comment(id: &str, index: usize, text: &str) -> Result<SessionView, String> {
    ensure_finished(id)?;
    library::insert_comment(id, index, text)
}

fn ensure_finished(id: &str) -> Result<(), String> {
    if SESSION
        .lock()
        .ok()
        .is_some_and(|session| session.as_ref().is_some_and(|live| live.control.id == id))
    {
        return Err("Stop the recording before changing it.".into());
    }
    Ok(())
}

pub fn library_delete(id: &str) -> Result<(), String> {
    ensure_finished(id)?;
    library::delete(id)
}

pub fn library_image(id: &str, file: &str) -> Result<String, String> {
    library::image_data_url(id, file)
}

pub fn library_export(app: &AppHandle, request: ExportRequest) -> Result<String, String> {
    export::export(app, request)
}

pub fn library_copy_text(id: &str) -> Result<(), String> {
    let view = library::view(id)?;
    let text = describe::text_report(&view.session, &view.summary, true);
    crate::ocr::copy_text(&text)
}

fn with_control<T>(change: impl FnOnce(&Control) -> T) -> Result<T, String> {
    let session = SESSION
        .lock()
        .map_err(|_| "The recorder is busy.".to_string())?;
    let live = session.as_ref().ok_or("No steps recording is running.")?;
    Ok(change(&live.control))
}

fn phase_of(control: &Control) -> &'static str {
    if STOPPING.load(Ordering::Relaxed) {
        "stopping"
    } else if control.paused.load(Ordering::Relaxed) {
        "paused"
    } else {
        "recording"
    }
}

pub(crate) fn snapshot(control: &Control, phase: &str) -> StepsStatus {
    StepsStatus {
        phase: phase.into(),
        session_id: control.id.clone(),
        steps: control.steps.load(Ordering::Relaxed),
        elapsed_ms: control.elapsed_ms(),
        masked: control.masked.load(Ordering::Relaxed),
        last: control
            .last
            .lock()
            .map(|last| last.clone())
            .unwrap_or_default(),
        max_steps: control.max_steps,
    }
}

pub(crate) fn publish(app: &AppHandle, control: &Control) {
    let _ = app.emit("steps-status", snapshot(control, phase_of(control)));
}

fn idle_status() -> StepsStatus {
    StepsStatus {
        phase: "idle".into(),
        session_id: String::new(),
        steps: 0,
        elapsed_ms: 0,
        masked: settings().mask_all_text,
        last: String::new(),
        max_steps: settings().max_steps,
    }
}

#[cfg(test)]
mod tests {
    use super::{DEFAULT_HOTKEY, StepsFile};

    #[test]
    fn session_folder_follows_sync_unless_overridden() {
        let state = super::state_of(StepsFile::default(), "sync");
        assert_eq!(
            super::PathBuf::from(state.folder),
            super::PathBuf::from("sync").join("steps-recorder")
        );
        assert!(state.settings.folder.is_empty());
        let mut custom = state.settings;
        custom.folder = "custom".into();
        assert_eq!(super::state_of(custom, "sync").folder, "custom");
        assert_eq!(
            super::state_of(StepsFile::default(), "").folder,
            super::library::default_root().to_string_lossy()
        );
    }

    #[test]
    fn start_mask_is_optional_for_shortcuts_and_older_clients() {
        for (json, expected) in [
            (r#"{}"#, None),
            (r#"{"masked":true}"#, Some(true)),
            (r#"{"masked":false}"#, Some(false)),
        ] {
            let request: super::StartRequest = serde_json::from_str(json).unwrap();
            assert_eq!(request.masked, expected);
        }
    }

    #[test]
    fn an_empty_section_gets_the_defaults() {
        let mut file: StepsFile = serde_json::from_str("{}").unwrap();
        file.normalize();
        assert_eq!(file, StepsFile::default());
        assert!(file.mask_all_text);
        assert!(!file.enabled);
        assert!(file.excluded_apps.iter().any(|app| app == "KeePass.exe"));
    }

    #[test]
    fn retired_values_fall_back_and_kept_values_stay() {
        let mut file: StepsFile = serde_json::from_str(
            r##"{"scope":"region","imageFormat":"webp","jpegQuality":5,"maxSteps":0,"highlightColor":"red","hotkey":"s","maskAllText":true,"excludedApps":[" a.exe ","A.exe",""]}"##,
        )
        .unwrap();
        file.normalize();
        assert_eq!(file.scope, "monitor");
        assert_eq!(file.image_format, "png");
        assert_eq!(file.jpeg_quality, 85);
        assert_eq!(file.max_steps, 500);
        assert_eq!(file.highlight_color, "#f97316");
        assert_eq!(file.hotkey, DEFAULT_HOTKEY);
        assert!(file.mask_all_text);
        assert_eq!(file.excluded_apps, vec!["a.exe".to_string()]);
    }

    #[test]
    fn an_empty_target_follows_the_pointer() {
        let aim = super::worker::aim_from("monitor", "").unwrap();
        assert_eq!(aim.monitor, 0);
        assert_eq!(aim.window, 0);
        let aim = super::worker::aim_from("window", "").unwrap();
        assert_eq!(aim.window, 0);
    }

    #[test]
    fn an_excluded_app_matches_with_or_without_exe() {
        let file = StepsFile {
            excluded_apps: vec!["KeePass".into()],
            ..StepsFile::default()
        };
        assert!(file.excludes("keepass.exe"));
        assert!(!file.excludes("notepad.exe"));
    }
}

fn output_size(width: u32, height: u32, max_long: u32) -> (u32, u32) {
    let scale = (max_long.clamp(640, 3840) as f64 / width.max(height).max(1) as f64).min(1.);
    let even = |v: u32| ((v as f64 * scale).round() as u32).max(2) & !1;
    (even(width), even(height))
}
