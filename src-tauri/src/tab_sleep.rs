use std::time::Duration;

use tauri::AppHandle;

use crate::{tabs, webview2};

const TICK: Duration = Duration::from_secs(1);
const SLEEP_EVERY: u32 = 30;

/// Reloads tabs on a timer and suspends background tabs that have been off screen long enough.
pub fn init(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let mut ticks = 0u32;
        loop {
            std::thread::sleep(TICK);
            ticks += 1;
            refresh_due(&app);
            crate::system::apply_launch(&app);
            if ticks.is_multiple_of(5) {
                crate::system::refresh_tray(&app);
            }
            if crate::system::saver_active(&app) || ticks.is_multiple_of(SLEEP_EVERY) {
                tabs::wake_pinned(&app);
                for id in tabs::sleep_candidates(&app) {
                    if !playing_media(&app, id) {
                        let _ = tabs::sleep_tab(&app, id);
                    }
                }
            }
            crate::system::sync_frames(&app);
            crate::status::tick(&app);
        }
    });
}

/// The page has a video or audio element that is still playing, muted or between sounds.
/// Suspending it mid-playback leaves the sound running and the picture frozen when it is shown.
fn playing_media(app: &AppHandle, id: u32) -> bool {
    let Some(webview) = tabs::page_view(app, id) else {
        return false;
    };
    webview2::evaluate(
        &webview,
        r#"(function(){function busy(doc,depth){if(!doc||depth>4)return false;try{var media=doc.querySelectorAll("video,audio");for(var i=0;i<media.length;i++){if(!media[i].paused&&!media[i].ended)return true}var frames=doc.querySelectorAll("iframe,frame");for(var n=0;n<frames.length;n++){try{if(busy(frames[n].contentDocument,depth+1))return true}catch(e){}}}catch(e){}return false}return busy(document,0)})()"#,
        Duration::from_secs(2),
        "Couldn't read the page.",
    )
    .is_ok_and(|value| value.as_bool() == Some(true))
}

fn refresh_due(app: &AppHandle) {
    for (id, watch) in tabs::refresh_due(app) {
        tabs::stamp_refresh(app, id);
        if watch {
            if let Some(webview) = tabs::page_view(app, id) {
                let mark = webview2::evaluate(
                    &webview,
                    r#"(function(){var text=document.body?document.body.innerText:"";var h=0;for(var i=0;i<text.length;i+=17)h=(h*33+text.charCodeAt(i))>>>0;return text.length+":"+h})()"#,
                    Duration::from_secs(2),
                    "Couldn't read the page.",
                );
                if let Ok(value) = mark {
                    let text = value.as_str().unwrap_or("").to_string();
                    if tabs::note_content(app, id, &text) {
                        tabs::emit_tabs(app);
                    }
                }
            }
        }
        let _ = tabs::reload(app, id);
    }
}
