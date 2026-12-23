use super::{Config, active, err};
use deskdrive::{
    audio,
    models::{Ctx, RoutingConfig, Speech, SpeechEvent, routing},
};
use futures::{StreamExt, channel::mpsc};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, EventTarget, Webview};
use tokio::{sync::Notify, time::{Duration, Instant}};

// Use only the recognition adapter. A test must never start desktop control,
// play a model reply, or require credentials for unrelated routes.
fn recognizer(cfg: &Config) -> Result<Arc<dyn Speech>, String> {
    cfg.validate_storage()?;
    let routes = RoutingConfig::from_toml_str(&cfg.routes).map_err(err)?;
    let vault = routing::vault::BrowserVault::new(&crate::profiles::active_id())?;
    routing::browser_recognizer(&routes, &vault, &cfg.credentials).map_err(err)
}

struct Test {
    label: String,
    id: u64,
    cancel: Arc<Notify>,
}

static TEST: Mutex<Option<Test>> = Mutex::new(None);

pub(super) fn running() -> bool { TEST.lock().unwrap().is_some() }

pub(super) fn stop(label: &str, id: u64) {
    if let Some(test) = TEST.lock().unwrap().as_ref()
        && test.label == label && test.id == id
    {
        test.cancel.notify_one();
    }
}

pub(super) async fn run(app: &AppHandle, view: &Webview, id: u64, device: String) -> Result<Value, String> {
    let tab = view.label().strip_prefix("tab-").and_then(|s| s.parse::<u32>().ok())
        .ok_or("Open DeskDrive settings to test the microphone.")?;
    let window = view.window();
    let cancel = Arc::new(Notify::new());
    {
        let session = super::SESSION.lock().unwrap();
        if session.is_some() { return Err("Stop DeskDrive before testing the microphone.".into()); }
        let mut slot = TEST.lock().unwrap();
        if slot.is_some() {
            return Err("A microphone test is already running.".into());
        }
        *slot = Some(Test { label: view.label().into(), id, cancel: cancel.clone() });
    }
    let check = async {
        loop {
            if active() || crate::tabs::active_in(app, window.label()) != Some(tab) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    };
    let result = tokio::select! {
        biased;
        _ = check => Err("Microphone test interrupted.".into()),
        _ = cancel.notified() => Err("Microphone test stopped.".into()),
        result = listen(app, view, id, device) => result,
    };
    TEST.lock().unwrap().take();
    result
}

#[derive(Default)]
struct Transcript {
    completed: String,
    text: String,
}

impl Transcript {
    fn update(&mut self, event: SpeechEvent) -> bool {
        // Each partial replaces the current phrase, but never earlier phrases.
        let complete = matches!(event, SpeechEvent::Final(_));
        let (SpeechEvent::Partial(phrase) | SpeechEvent::Final(phrase)) = event else {
            return false;
        };
        self.text.clone_from(&self.completed);
        if !self.text.is_empty() && !phrase.trim().is_empty() {
            self.text.push(' ');
        }
        self.text.push_str(phrase.trim());
        if complete {
            self.completed.clone_from(&self.text);
        }
        true
    }
}

async fn listen(app: &AppHandle, view: &Webview, id: u64, device: String) -> Result<Value, String> {
    let model = recognizer(&crate::settings::get(app).desk_drive);
    let emit = |payload: Value| {
        view.emit_to(EventTarget::webview(view.label()), "deskdrive-mic-test", payload).map_err(err)
    };
    let (audio, mic) = audio::interactive_audio();
    mic.select((!device.is_empty()).then_some(device));
    // Buffer at most three seconds of mono PCM, including provider handshake time.
    // Closing the sender flushes the recognizer without extending microphone use.
    let (tx, rx) = mpsc::unbounded();
    let capture = async move {
        let mut samples = audio.capture_16k().take_until(tokio::time::sleep(Duration::from_secs(3))).boxed();
        let mut peak = 0;
        while let Some(frame) = samples.next().await {
            let frame = frame.map_err(err)?;
            peak = peak.max(mic.level());
            let _ = tx.unbounded_send(frame);
        }
        drop(tx);
        emit(json!({"id":id,"peak":peak}))?;
        Ok::<_, String>(peak)
    };
    let mut transcript = Transcript::default();
    let transcribe = async {
        let ctx = Ctx {
            session_id: format!("mic-test-{id}"),
            generation_id: id,
            deadline: Instant::now() + Duration::from_secs(15),
            cancellation_token: Default::default(),
        };
        let mut events = model?.open(ctx, rx.boxed());
        while let Some(event) = events.next().await {
            if transcript.update(event.map_err(err)?) {
                emit(json!({"id":id,"text":transcript.text}))?;
            }
        }
        Ok::<_, String>(())
    };
    let report = async {
        let error = transcribe.await.err();
        if let Some(message) = &error {
            emit(json!({"id":id,"error":message}))?;
        }
        Ok::<_, String>(error)
    };
    let (peak, error) = tokio::try_join!(capture, report)?;
    Ok(json!({"peak":peak,"text":transcript.text,"error":error}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_saved_recognition_profile_is_needed() {
        let mut routes = RoutingConfig::from_toml_str(&Config::default().routes).unwrap();
        let vault = routing::vault::BrowserVault::new("test").unwrap();
        let bindings = std::collections::BTreeMap::from([("live".into(), "invalid".into())]);
        let build = |routes: &RoutingConfig| routing::browser_recognizer(routes, &vault, &bindings);
        // Passthrough uses the Live credential rules, but a separate local
        // recognizer needs no key for the brain or its other adapters.
        assert!(build(&routes).err().unwrap().to_string().contains("live"));
        routes.routing.speech = "whisper".into();
        assert!(build(&routes).is_ok());
        routes.routing.speech = "disabled".into();
        assert!(build(&routes).is_err());
    }

    #[test]
    fn partials_replace_the_current_phrase_and_only_input_text_is_shown() {
        let mut transcript = Transcript::default();
        assert!(transcript.update(SpeechEvent::Partial("tes".into())));
        assert_eq!(transcript.text, "tes");
        transcript.update(SpeechEvent::Partial("test".into()));
        assert_eq!(transcript.text, "test");
        transcript.update(SpeechEvent::Final("Test.".into()));
        assert!(!transcript.update(SpeechEvent::Audio(vec![1])));
        transcript.update(SpeechEvent::Partial(" next".into()));
        assert_eq!(transcript.text, "Test. next");
        transcript.update(SpeechEvent::Final("Next.".into()));
        assert_eq!(transcript.text, "Test. Next.");
    }
}
