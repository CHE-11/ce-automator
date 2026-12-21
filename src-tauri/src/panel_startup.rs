//! Keep session restore metadata-only until the browser has settled.
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use tauri::AppHandle;

use crate::{paths, session::SessionFile, tabs};

pub const RECOVERY_MESSAGE: &str =
    "Panels collapsed after a crash. Close and reopen the browser to retry.";

static RESTORING: AtomicBool = AtomicBool::new(false);
static RECOVERY: AtomicBool = AtomicBool::new(false);
static MARKER_LOCK: Mutex<()> = Mutex::new(());
static LOG: Mutex<()> = Mutex::new(());

pub fn restoring() -> bool {
    RESTORING.load(Ordering::Acquire)
}

// Keep diagnostics local and bounded. Never include document URLs or page content.
pub fn log(app: &AppHandle, event: &str) {
    if crate::guest::active() {
        return;
    }
    let Ok(_guard) = LOG.lock() else {
        return;
    };
    let dir = paths::root_local_dir(app);
    let _ = fs::create_dir_all(&dir);
    let path = dir.join("panels.log");
    if fs::metadata(&path).is_ok_and(|m| m.len() >= 512 * 1024) {
        let _ = fs::rename(&path, dir.join("panels.previous.log"));
    }
    let ms = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let (used, total) = crate::status::system_memory();
        let available = total.saturating_sub(used) / (1024 * 1024);
        let _ = writeln!(
            file,
            "{ms} pid={} available_mib={available} {event}",
            std::process::id()
        );
    }
}

pub fn begin(app: &AppHandle) {
    if !crate::guest::active() {
        RESTORING.store(true, Ordering::Release);
        // Check before WebView2 can start an installed worker, even when the
        // previous process died before it could read session.json.
        let recovery = marker(app).exists();
        RECOVERY.store(recovery, Ordering::Release);
        log(app, &format!("startup begin recovery={recovery}"));
        if !recovery {
            arm(app);
        }
    }
}

fn marker(app: &AppHandle) -> std::path::PathBuf {
    paths::profile_dir(app).join("restoring-panels.json")
}

pub fn recovering() -> bool {
    RECOVERY.load(Ordering::Acquire)
}

fn collapse_panels(file: &mut SessionFile) -> usize {
    let mut count = 0;
    for panel in file.side_panels.iter_mut().chain(
        file.tabs.iter_mut().flat_map(|tab| &mut tab.side_panels),
    ) {
        // Built-ins need a full WebView too. Keep their geometry and pinning
        // but let the first explicit expansion pay the cost of loading them.
        if !panel.collapsed {
            panel.collapsed = true;
            count += 1;
        }
    }
    count
}

pub fn recover(app: &AppHandle, file: &mut SessionFile) {
    let count = collapse_panels(file);
    log(app, &format!("restored {count} expanded panel records as collapsed"));
}

/// Only restart when the next process can detect this failure.
pub fn arm(app: &AppHandle) -> bool {
    if crate::guest::active() || recovering() {
        return false;
    }
    let _guard = MARKER_LOCK.lock().expect("startup marker");
    let result = fs::create_dir_all(paths::profile_dir(app))
        .and_then(|_| fs::write(marker(app), b"[]"));
    if let Err(error) = result {
        log(app, &format!("recovery marker failed {:?}", error.kind()));
        return false;
    }
    true
}

pub fn clear(app: &AppHandle) {
    let _guard = MARKER_LOCK.lock().expect("startup marker");
    if !crate::guest::active()
        && !crate::page_errors::restarting()
        && fs::remove_file(marker(app)).is_ok()
    {
        log(app, "restore marker cleared");
    }
}

pub fn resume(app: &AppHandle) {
    RESTORING.store(false, Ordering::Release);
    log(app, "resuming panel layout");
    for window in tabs::browser_labels(app) {
        crate::automation::panel::prepare_active_panels(app, &window);
        tabs::place_dock_views(app, &window);
    }
    // Keep recovery active until a clean shutdown, even if a second failure
    // happens well after the UI has appeared.
    if recovering() {
        let params = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("id", "0")
            .append_pair("message", RECOVERY_MESSAGE)
            .append_pair("undo", "0")
            .finish();
        let _ = tabs::show_toast(app, tabs::WINDOW, &params);
        return;
    }
    // A successful navigate call only queues the WebView2 load.
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(15));
        clear(&app);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins_wait_for_expansion_even_on_a_clean_start() {
        let mut file = SessionFile::default();
        for id in [
            tabs::AGENT_PANEL_ID,
            tabs::AUTOMATIONS_PANEL_ID,
            tabs::SCRIPTING_PANEL_ID,
            tabs::CONSOLE_PANEL_ID,
        ] {
            file.side_panels.push(tabs::DockRecord {
                id: id.into(),
                pinned: true,
                width: 380.0,
                ..Default::default()
            });
        }
        assert_eq!(collapse_panels(&mut file), 4);
        assert_eq!(collapse_panels(&mut file), 0);
        assert!(file.side_panels.iter().all(|panel| {
            panel.collapsed && panel.pinned && panel.width == 380.0
        }));
    }

}
