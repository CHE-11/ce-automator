mod config;
pub mod credentials;
mod hud;
mod mic_test;
pub use config::{Config, read_config};
use deskdrive::{
    audio::{self, AudioBackend, MicrophoneControl},
    control::{self, SessionEvent},
    overlay::OverlayEvent,
};
use serde_json::{Value, json};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use tauri::{AppHandle, Emitter, Manager, Webview};

static SESSION: Mutex<Option<Arc<Session>>> = Mutex::new(None);
static NEXT: AtomicU64 = AtomicU64::new(1);
static BUSY: AtomicBool = AtomicBool::new(false);
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
struct Session {
    controller: std::sync::OnceLock<std::sync::Weak<control::ControlHandle>>,
    focus: std::sync::OnceLock<deskdrive::overlay::FocusOverlay>,
    desktop: std::sync::OnceLock<Arc<deskdrive::desktop::Win32Desktop>>,
    target: std::sync::atomic::AtomicIsize,
    id: u64,
    view: Mutex<Value>,
    stop: tokio::sync::Notify,
    mic: MicrophoneControl,
    talk: control::PushToTalk,
    send: futures::channel::mpsc::UnboundedSender<OverlayEvent>,
    config: Config,
}
impl Session {
    fn change(&self, f: impl FnOnce(&mut Value)) {
        f(&mut self.view.lock().unwrap())
    }
    fn snapshot(&self) -> Value {
        self.view.lock().unwrap().clone()
    }
}
pub fn active() -> bool {
    BUSY.load(Ordering::Acquire)
}
pub fn claim_agent() -> Result<impl Drop, String> {
    let guard = SESSION.lock().unwrap();
    if guard.is_some() {
        return Err("Stop DeskDrive before using Agent desktop control.".into());
    }
    Ok(guard)
}
pub fn interrupt() {
    deskdrive::debug::configure(false, 10, 0);
    deskdrive::debug::clear();
    if let Some(s) = SESSION.lock().unwrap().as_ref() {
        s.talk.abort();
        s.stop.notify_one()
    }
}
fn settings_route(fragment: &str) -> bool {
    matches!(
        fragment.split('?').next(),
        Some("/settings" | "/desk-drive")
    )
}

static LAST_FAILURE: Mutex<Option<String>> = Mutex::new(None);

#[tauri::command]
pub async fn desk_drive_debug(
    app: AppHandle,
    webview: Webview,
    action: String,
    revision: Option<u64>,
    image_id: Option<u64>,
    audio_id: Option<u64>,
) -> Result<Value, String> {
    use deskdrive::debug;
    if crate::guest::active()
        || !webview.label().starts_with("tab-")
        || webview.url().ok() != Some(crate::paths::internal_url(&app, "desk-drive"))
    {
        return Err("Open DeskDrive settings to view diagnostics.".into());
    }
    match action.as_str() {
        "start" => debug::configure_sent_media(true),
        "stop" => debug::configure_sent_media(false),
        "audio" => {
            use base64::{Engine, engine::general_purpose::STANDARD};
            let wav = audio_id.and_then(debug::sent_audio);
            return Ok(json!(wav.map(|bytes| STANDARD.encode(bytes))));
        }
        "image" => {
            let image = image_id.and_then(debug::sent_image);
            return Ok(json!(image.as_deref()));
        }
        "clear" => debug::clear(),
        "read" => {}
        _ => return Err("Unknown debug action.".into()),
    }
    let Some((revision, enabled, entries)) = debug::recent_since(revision) else {
        return Ok(Value::Null);
    };
    let rows: Vec<_> = entries
        .iter()
        .map(|e| {
            json!({
                "id": e.id, "turn": e.turn, "request": e.request,
                "observation":e.observation, "bounds": e.bounds,
                "at": e.at.as_millis(), "kind": e.kind, "text": e.text.as_str(),
                "model": e.model.as_ref(), "elapsed": e.elapsed.map(|d| d.as_millis()),
                "audioMs": match &e.media {
                    Some(debug::Media::Audio(pcm, rate)) => Some(pcm.len() * 1000 / *rate as usize),
                    _ => None,
                },
                "hasImage": matches!(e.media, Some(debug::Media::Encoded(_))),
            })
        })
        .collect();
    Ok(json!({ "enabled": enabled, "revision": revision, "rows": rows }))
}

fn notify(app: &AppHandle) {
    for (label, w) in app.webviews() {
        if label.starts_with("ui")
            || label == hud::LABEL
            || (label.starts_with("tab-")
                && w.url().is_ok_and(|u| {
                    u.origin() == crate::paths::app_origin(app).origin()
                        && u.fragment().is_some_and(settings_route)
                }))
        {
            let _ = w.emit_to(tauri::EventTarget::webview(label), "deskdrive-change", ());
        }
    }
}
async fn run(
    app: &AppHandle,
    s: Arc<Session>,
    bridge: hud::Bridge,
    audio: Arc<dyn AudioBackend>,
) -> Result<(), String> {
    let (routes, models) = s.config.models(app)?;
    let mut desktop = deskdrive::desktop::Win32Desktop::new().map_err(err)?;
    let host = app.clone();
    desktop.tab_snapshot = Some(Arc::new(move |hwnd| {
        let (label, _) = host
            .windows()
            .into_iter()
            .find(|(_, window)| window.hwnd().is_ok_and(|handle| handle.0 as isize == hwnd))?;
        let (active, ids) = crate::tabs::strip_state(&host, &label)?;
        Some(deskdrive::desktop::BrowserTabs { active, ids })
    }));
    desktop.push_to_talk = Some(s.talk.clone());
    desktop.escape_only = true;
    let desktop = Arc::new(desktop);
    s.desktop
        .set(desktop.clone())
        .map_err(|_| "Desktop already initialized")?;
    routes.performance.unwrap_or_default().apply();
    deskdrive::resolver::configure(s.config.targeting.clone());
    let width = if s.config.focus_border {
        s.config.focus_border_width
    } else {
        0
    };
    let rgb = u32::from_str_radix(s.config.focus_border_color.trim_start_matches('#'), 16)
        .unwrap_or(0x8250e7);
    let [_, r, g, b] = rgb.to_be_bytes();
    if let Ok(overlay) = deskdrive::overlay::FocusOverlay::start(desktop.clone(), width, [r, g, b])
    {
        let _ = s.focus.set(overlay);
    }
    let _window = hud::create(app, &s.config)?;
    let h = control::start_control(
        control::ControlConfig {
            start_paused: true,
            explicit_pause_only: desktop.escape_only,
            push_to_talk: Some(s.talk.clone()),
            ..Default::default()
        },
        desktop,
        Arc::new(bridge),
        (!s.config.text_only).then(|| audio.clone()),
        models,
    )
    .await
    .map_err(err)?;
    let h = Arc::new(h);
    let mut events = h.events().await.map_err(err)?;
    let _ = s.controller.set(Arc::downgrade(&h));
    let mut tick = tokio::time::interval(std::time::Duration::from_millis(100));
    let mut prev = Value::Null;
    loop {
        tokio::select! {
        biased;
        _=s.stop.notified()=>{let _=h.stop().await;break},
        _=tick.tick()=>{
        let foreground=unsafe{windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow()}.0 as isize;
        if foreground!=0 && foreground!=deskdrive::desktop::BROWSER_HUD.load(Ordering::Acquire){
            s.target.store(foreground,Ordering::Relaxed);
        }
        let recording = s.mic.recording();
        s.change(|v| {
            v["recording"] = json!(recording);
            v["level"] = json!(if recording { s.mic.level() } else { 0 });
            v["speaking"] = json!(audio.is_playing());
        });
        let now=s.snapshot();
        if now!=prev{notify(app);prev=now}
        if prev["state"]=="terminated"{break}
        },
        e=events.recv()=>match e{
        Ok(SessionEvent::ConversationCleared)=>s.change(|v|{
            v["history"]=json!([]);
            for field in ["answer","command","partial","error","action","activity","turn","review"] {
                v[field]=Value::Null;
            }
        }),
        Ok(SessionEvent::Text(t))=>s.change(|v|{
        let mut text=v["answer"].as_str().unwrap_or_default().to_owned();text.push_str(&t);
        v["answer"]=json!(text.chars().rev().take(8000).collect::<Vec<_>>().into_iter().rev().collect::<String>());
        }),
        Ok(SessionEvent::State(control::SessionState::Terminated))=>break,
        Err(tokio::sync::broadcast::error::RecvError::Closed)=>return Err("Controller disconnected".into()),
        Ok(SessionEvent::Error(message))=>s.change(|v|{
            v["error"]=if message == deskdrive::desktop::DesktopError::InputLagged.to_string() {
                json!(message)
            } else if message.starts_with("Audio capture failed: Recording exceeded") {
                json!("Recording exceeded five minutes. Hold Space to try again.")
            } else if message.starts_with("Audio capture failed:") || message.starts_with("Audio unavailable:") {
                json!("Microphone unavailable. Check the selected device and Windows microphone access, then hold Space to retry.")
            } else {
                json!("DeskDrive could not finish this request. Check the device, provider and model.")
            };
        }),
        _=>{}
        }
        }
    }
    Ok(())
}
fn start(app: AppHandle) -> Result<Value, String> {
    let config = crate::settings::get(&app).desk_drive;
    config.models(&app)?;
    let talk = control::PushToTalk::default();
    let (audio, mic) = audio::talk_audio(talk.clone());
    mic.select((!config.microphone.is_empty()).then(|| config.microphone.clone()));
    let (send, rx) = futures::channel::mpsc::unbounded();
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let view = json!({"id":id,"state":"starting","history":[],"scale":config.scale,"textOnly":config.text_only,"microphone":config.microphone});
    let s = Arc::new(Session {
        controller: Default::default(),
        focus: Default::default(),
        desktop: Default::default(),
        target: Default::default(),
        id,
        view: Mutex::new(view.clone()),
        stop: Default::default(),
        mic,
        talk,
        send,
        config,
    });
    {
        let mut slot = SESSION.lock().unwrap();
        if mic_test::running() {
            return Err("Stop the microphone test before starting DeskDrive.".into());
        }
        if slot.is_some() || crate::automation::agent::desktop_session_active() {
            return Err("Desktop control is already active.".into());
        }
        *slot = Some(s.clone());
        BUSY.store(true, Ordering::Release);
    }
    notify(&app);
    tauri::async_runtime::spawn(async move {
        let bridge = hud::Bridge(s.clone(), Mutex::new(Some(rx)));
        let result = run(&app, s.clone(), bridge, audio).await;
        if let Some(w) = app.get_webview_window(hud::LABEL) {
            let _ = w.destroy();
        }
        deskdrive::desktop::BROWSER_HUD.store(0, Ordering::Release);
        deskdrive::performance::reset();
        *SESSION.lock().unwrap() = None;
        BUSY.store(false, Ordering::Release);
        if result.is_err() {
            let message = if s.snapshot()["state"] == "starting" {
                "DeskDrive failed to start. Check Windows device permissions and model settings."
            } else {
                "DeskDrive lost its controller. Check the desktop before restarting the session."
            };
            *LAST_FAILURE.lock().unwrap() = Some(message.into());
            let _ = app.emit_to(
                tauri::EventTarget::webview("ui"),
                "deskdrive-failed",
                message,
            );
        }
        notify(&app);
    });
    Ok(view)
}
#[tauri::command]
pub async fn desk_drive(
    app: AppHandle,
    webview: Webview,
    action: String,
    id: Option<u64>,
    value: Option<String>,
) -> Result<Value, String> {
    let url = webview.url().map_err(err)?;
    let origin = crate::paths::internal_url(&app, "");
    let hud = webview.label() == hud::LABEL;
    let settings = url.fragment().is_some_and(settings_route);
    let ui = webview.label().starts_with("ui");
    if crate::guest::active() || url.origin() != origin.origin() || !(ui || settings || hud) {
        return Err("Unavailable here".into());
    }
    let value = value.unwrap_or_default();
    match action.as_str() {
        "status" => {
            return Ok(SESSION
                .lock()
                .unwrap()
                .as_ref()
                .map(|s| s.snapshot())
                .unwrap_or(
                    json!({"id":0,"state":"idle","error":LAST_FAILURE.lock().unwrap().clone()}),
                ));
        }
        "start" if ui || settings => {
            *LAST_FAILURE.lock().unwrap() = None;
            let result = start(app.clone());
            if let Err(error) = &result {
                *LAST_FAILURE.lock().unwrap() = Some(error.clone());
                notify(&app);
            }
            return result;
        }
        "settings" if hud || settings || ui => {
            let target = "ce://desk-drive";
            let window = if hud {
                "main".to_owned()
            } else {
                webview.window().label().to_owned()
            };
            if let Some(tab) = crate::tabs::snapshot(&app)
                .tabs
                .iter()
                .find(|tab| tab.window == window && tab.url == target)
            {
                crate::tabs::activate(&app, tab.id)?;
            } else {
                crate::tabs::create_tab_on(&app, &window, Some(target.into()), false, None)?;
            }
            if let Some(w) = app.get_window(&window) {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
            return Ok(Value::Null);
        }
        "playback" if settings && !active() => {
            let (audio, _) = audio::interactive_audio();
            let tone = (0..9600)
                .map(|i| ((i as f32 * 0.1152).sin() * 2400.) as i16)
                .collect();
            audio.play_24k(tone).await.map_err(err)?;
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            return Ok(Value::Null);
        }
        "inputLevels" if settings => {
            let tab = webview
                .label()
                .strip_prefix("tab-")
                .and_then(|id| id.parse::<u32>().ok());
            if tab.is_none() || tab != crate::tabs::active_in(&app, webview.window().label()) {
                return Ok(Value::Null);
            }
            return Ok(json!(crate::microphone::input_levels().await?));
        }
        "meter" if settings && !active() => {
            return mic_test::run(&app, &webview, id.unwrap_or_default(), value).await;
        }
        "stopMeter" if settings => {
            mic_test::stop(webview.label(), id.unwrap_or_default());
            return Ok(Value::Null);
        }
        "devices" => return MicrophoneControl::choices().map(|d| json!(d)).map_err(err),
        "targetingStatus" if settings => {
            return tauri::async_runtime::spawn_blocking(|| {
                json!({"automation":deskdrive::resolver::automation_available(),
                    "ocr":deskdrive::resolver::ocr::available()})
            })
            .await
            .map_err(err);
        }
        "benchmarkGrounding" if settings => {
            if SESSION.lock().unwrap().is_some() {
                return Err("Stop the active DeskDrive session before testing icons.".into());
            }
            let profile: deskdrive::resolver::Settings =
                serde_json::from_str(&value).map_err(err)?;
            return Ok(json!(profile.benchmark_icons().await?));
        }
        "testGrounding" if settings => {
            let profile: deskdrive::resolver::Settings =
                serde_json::from_str(&value).map_err(err)?;
            profile.validate()?;
            profile.test().await?;
            return Ok(Value::Null);
        }
        "test" if settings => {
            let cfg = crate::settings::get(&app).desk_drive;
            let (routes, bundle) = cfg.models(&app)?;
            let mut results = vec![format!(
                "Speech input: {} · Audio output: {}",
                bundle.capabilities.speech_input, bundle.capabilities.brain_audio_output
            )];
            for role in [
                &routes.routing.brain,
                &routes.routing.speech,
                &routes.routing.motor,
                &routes.routing.verify,
            ] {
                if let Some(p) = routes.profiles.get(role) {
                    if let Ok(endpoint) = p.endpoint_url() {
                        if let Ok(url) = tauri::Url::parse(endpoint) {
                            let ok = deskdrive::models::routing::endpoint_reachable(&url).await;
                            results.push(format!(
                                "{role}: {}",
                                if ok { "reachable" } else { "unreachable" }
                            ));
                        }
                    }
                }
            }
            return Ok(json!(results.join(" · ")));
        }
        _ => {}
    }
    let s = SESSION
        .lock()
        .unwrap()
        .clone()
        .filter(|s| Some(s.id) == id)
        .ok_or("Session ended")?;
    if hud && matches!(action.as_str(), "command" | "resume" | "confirm") {
        use windows::Win32::{
            Foundation::HWND,
            UI::WindowsAndMessaging::{GetForegroundWindow, SetForegroundWindow},
        };
        let target = s.target.load(Ordering::Relaxed);
        unsafe {
            if target != 0
                && GetForegroundWindow().0 as isize
                    == deskdrive::desktop::BROWSER_HUD.load(Ordering::Acquire)
            {
                let _ = SetForegroundWindow(HWND(target as _));
            }
        }
    }
    let event = match action.as_str() {
        "stop" => {
            s.talk.abort();
            s.stop.notify_one();
            return Ok(Value::Null);
        }
        "mute" => {
            s.talk.mute(value == "true");
            s.mic.muted.store(value == "true", Ordering::Relaxed);
            s.change(|v| v["muted"] = json!(value == "true"));
            return Ok(Value::Null);
        }
        "pause" => OverlayEvent::PauseClicked,
        "resume" => {
            s.change(|v| v["error"] = Value::Null);
            OverlayEvent::ResumeClicked
        }
        "edit" => OverlayEvent::BeginEdit,
        "cancel" => OverlayEvent::CancelEdit,
        "command" if !value.trim().is_empty() => OverlayEvent::SubmitCommand(value),
        "confirm" if hud => OverlayEvent::ConfirmClicked(value.parse().map_err(err)?),
        "reject" if hud => OverlayEvent::CancelClicked(value.parse().map_err(err)?),
        "clearConversation" if hud => {
            let controller = s
                .controller
                .get()
                .and_then(std::sync::Weak::upgrade)
                .ok_or("Session ended")?;
            controller.clear_conversation().await.map_err(err)?;
            deskdrive::debug::clear();
            return Ok(Value::Null);
        }
        "showNumbers" if hud => {
            if !s.focus.get().is_some_and(|overlay| overlay.show_numbers()) {
                return Err("Unable to show screen numbers.".into());
            }
            return Ok(Value::Null);
        }
        "sources" if hud => {
            let desktop = s.desktop.get().ok_or("Desktop unavailable")?;
            return Ok(json!(desktop.capture_sources().map_err(err)?));
        }
        "previewSource" if hud => {
            let desktop = s.desktop.get().ok_or("Desktop unavailable")?;
            desktop.preview_source(&value);
            return Ok(Value::Null);
        }
        "source" if hud => {
            let desktop = s.desktop.get().ok_or("Desktop unavailable")?;
            desktop.select_source(&value).map_err(err)?;
            // Discard pending coordinates and the old provider schema together.
            if matches!(
                s.snapshot()["state"].as_str(),
                Some("running" | "reviewing")
            ) {
                s.send
                    .unbounded_send(OverlayEvent::PauseClicked)
                    .map_err(err)?;
            }
            s.change(|v| v["source"] = json!(value));
            return Ok(Value::Null);
        }
        "mic" => {
            s.talk.abort();
            s.mic.select((!value.is_empty()).then(|| value.clone()));
            s.change(|v| v["microphone"] = json!(value));
            return Ok(Value::Null);
        }
        "expand" if hud => {
            hud::resize(
                &app.get_webview_window(hud::LABEL).ok_or("HUD closed")?,
                &s.config,
                &value,
            )?;
            return Ok(Value::Null);
        }
        _ => return Err("Unknown DeskDrive operation".into()),
    };
    s.send.unbounded_send(event).map_err(err)?;
    Ok(Value::Null)
}
