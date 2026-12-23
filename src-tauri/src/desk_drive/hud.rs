use super::*;
use deskdrive::overlay::*;
use futures::{StreamExt, future::BoxFuture, stream::BoxStream};
use tauri::{PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

pub const LABEL: &str = "deskdrive-hud";
pub fn create(app: &AppHandle, c: &Config) -> Result<WebviewWindow, String> {
    let url = crate::paths::internal_url(app, LABEL);
    let builder = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::External(url))
        .title("DeskDrive")
        .always_on_top(true)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(false)
        .visible(false)
        .focused(false)
        .skip_taskbar(true)
        .content_protected(true);
    #[cfg(debug_assertions)]
    let builder = match crate::paths::dev_window_data_directory(LABEL) {
        Some(dir) => builder.data_directory(dir),
        None => builder,
    };
    let w = builder.build().map_err(err)?;
    deskdrive::desktop::BROWSER_HUD.store(w.hwnd().map_err(err)?.0 as isize, Ordering::Release);
    resize(&w, c, "false")?;
    w.on_window_event(|event| {
        if matches!(event, tauri::WindowEvent::CloseRequested { .. }) {
            interrupt()
        }
    });
    w.show().map_err(err)?;
    Ok(w)
}
pub fn resize(w: &WebviewWindow, c: &Config, mode: &str) -> Result<(), String> {
    let tucked = mode == "tucked";
    let docked = tucked || mode.starts_with("top-");
    let expanded = matches!(mode, "true" | "top-expanded");
    let monitor = w
        .cursor_position()
        .ok()
        .and_then(|p| w.monitor_from_point(p.x, p.y).ok().flatten())
        .or_else(|| w.primary_monitor().ok().flatten())
        .ok_or("No display")?;
    let a = monitor.work_area();
    let s = monitor.scale_factor() * c.scale as f64 / 100.;
    let width = (((if tucked { 84. } else { 480. }) * s) as u32).min(a.size.width);
    let height = (((if tucked {
        22.
    } else if expanded {
        380.
    } else {
        58.
    }) * s) as u32)
        .min(a.size.height);
    let gap = ((c.offset as f64 * s) as u32).min(a.size.height - height);
    let y = if docked {
        0
    } else if c.bottom {
        a.size.height - height - gap
    } else {
        gap
    };
    w.set_size(PhysicalSize::new(width, height)).map_err(err)?;
    w.set_position(PhysicalPosition::new(
        a.position.x + ((a.size.width - width) / 2) as i32,
        a.position.y + y as i32,
    ))
    .map_err(err)?;
    Ok(())
}
pub struct Bridge(
    pub Arc<Session>,
    pub Mutex<Option<futures::channel::mpsc::UnboundedReceiver<OverlayEvent>>>,
);
impl Overlay for Bridge {
    fn present_hud(
        &self,
        scene: Scene,
        ctx: HudContext,
    ) -> BoxFuture<'_, Result<(), OverlayError>> {
        if matches!(scene.pill, PillState::Running | PillState::Reviewing(_)) {
            self.0.change(|v| {
                if v["turn"] != ctx.generation_id {
                    if v["command"].is_string() || v["answer"].is_string() {
                        let turn = json!({"command":v["command"], "answer":v["answer"]});
                        if let Some(history) = v["history"].as_array_mut() {
                            if history.len() >= 20 {
                                history.remove(0);
                            }
                            history.push(turn);
                        }
                    }
                    v["turn"] = json!(ctx.generation_id);
                    v["command"] = json!(ctx.command.as_deref());
                    v["answer"] = Value::Null;
                    v["partial"] = Value::Null;
                    v["error"] = Value::Null;
                    v["activity"] = json!("Thinking");
                }
            });
        }
        self.present(scene)
    }
    fn activity(&self, label: &str) {
        self.0.change(|v| v["activity"] = json!(label));
    }
    fn live_transcript(&self, text: &str) {
        self.0.change(|v| v["command"] = json!(text));
    }
    fn present(&self, scene: Scene) -> BoxFuture<'_, Result<(), OverlayError>> {
        self.0.change(|v| {
            v["review"] = Value::Null;
            let state = match scene.pill {
                PillState::Reviewing(r) => {
                    v["review"] = json!({"id":r.review_id,"summary":r.summary});
                    "reviewing"
                }
                PillState::Ready => "ready",
                PillState::Listening => "listening",
                PillState::Running => "running",
                PillState::Paused => "paused",
                PillState::Editing => "editing",
                PillState::Offline => "offline",
                PillState::Terminated => "terminated",
            };
            v["state"] = json!(state);
            if matches!(state, "ready" | "listening" | "running") {
                v["hasStarted"] = json!(true);
            }
            if state != "running" {
                if !matches!(state, "listening" | "ready")
                    || !matches!(
                        v["activity"].as_str(),
                        Some("Completed" | "Waiting for clarification")
                    )
                {
                    v["activity"] = Value::Null;
                }
                v["action"] = Value::Null;
            }
        });
        Box::pin(async { Ok(()) })
    }
    fn feedback(&self, cue: HudCue) {
        self.0.change(|v| match cue.kind {
            HudCueKind::Partial(t) => v["partial"] = json!(t),
            HudCueKind::ActionFinished => v["action"] = Value::Null,
            HudCueKind::Phase(p) => {
                v["activity"] = json!(match p {
                    HudPhase::Locating => "Locating target",
                    HudPhase::Checking => "Verifying",
                    HudPhase::Moving => "Moving",
                    HudPhase::Clicking => "Clicking",
                    HudPhase::Dragging => "Dragging",
                    HudPhase::Scrolling => "Scrolling",
                    HudPhase::Thinking => "Thinking",
                    HudPhase::Typing => "Typing",
                });
            }
            _ => {}
        });
    }
    fn events(&self) -> BoxStream<'static, Result<OverlayEvent, OverlayError>> {
        Box::pin(self.1.lock().unwrap().take().unwrap().map(Ok))
    }
    fn hide_for_capture(&self) -> BoxFuture<'_, Result<(), OverlayError>> {
        Box::pin(async { Ok(()) })
    }
    fn restore_after_capture(&self) -> BoxFuture<'_, Result<(), OverlayError>> {
        Box::pin(async { Ok(()) })
    }
}
