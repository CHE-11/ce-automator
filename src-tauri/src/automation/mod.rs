//! Browser automation: the page driver, the AI agent, recorded flows, extraction,
//! the scheduler and the local MCP server.

pub mod agent;
pub mod assert;
pub mod desktop;
pub mod desktop_a11y;
pub mod desktop_hud;
pub mod desktop_programs;
pub mod desktop_teach;
pub mod dialog;
pub mod driver;
pub mod effects;
pub mod extract;
pub mod flows;
pub mod mcp;
pub mod panel;
pub mod playbook;
pub mod playbook_io;
pub mod policy;
pub mod recorder;
pub mod scheduler;
pub mod scrub;

use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

use crate::{paths, tabs};

const LOG_FILE: &str = "automation-log.jsonl";
const LOG_LIMIT: u64 = 2_000_000;

/// Whether a flow or the agent is driving this tab. JavaScript dialogs are deferred then.
pub fn driving(tab: u32) -> bool {
    agent::run_for_tab(tab).is_some() || flows::is_driving(tab)
}

/// Stops whatever was driving the tab and forgets its page state.
pub fn tab_closed(app: &AppHandle, tab: u32) {
    agent::tab_closed(app, tab);
    recorder::tab_closed(app, tab);
    flows::tab_closed(app, tab);
    driver::forget(tab);
    crate::page_console::clear_diagnostics(tab);
}

/// A `data:` URL for a JPEG, for thumbnails shown in the UI.
pub fn jpeg_data_url(bytes: &[u8]) -> String {
    format!(
        "data:image/jpeg;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

/// Today's date in UTC as `YYYY-MM-DD`.
pub fn today() -> String {
    let days = (now_ms() / 86_400_000) as i64;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Days since 1970-01-01 to a calendar date (Howard Hinnant's algorithm).
pub fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max).collect();
    out.push('…');
    out
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct AuditEntry {
    pub at: u64,
    pub source: String,
    pub tab: u32,
    pub url: String,
    pub action: String,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_id: Option<String>,
}

// The log and live events carry only a lookup key. Keep the model's original
// JPEG in this process, bounded independently of the number of open inspectors.
#[derive(Default)]
struct AuditImages(VecDeque<(String, String, String)>);

impl AuditImages {
    fn insert(&mut self, profile: String, jpeg: &str) -> Option<String> {
        const MAX_BYTES: usize = 32 * 1024 * 1024;
        if jpeg.is_empty() || jpeg.len() > MAX_BYTES {
            return None;
        }
        let id = format!("{:032x}", rand::random::<u128>());
        let mut bytes = self.0.iter().map(|(_, _, data)| data.len()).sum::<usize>() + jpeg.len();
        while self.0.len() >= 50 || bytes > MAX_BYTES {
            bytes -= self.0.pop_front()?.2.len();
        }
        self.0.push_back((profile, id.clone(), jpeg.to_owned()));
        Some(id)
    }

    fn get(&self, profile: &str, id: &str) -> Option<&str> {
        self.0.iter().find(|(owner, key, _)| owner == profile && key == id)
            .map(|(_, _, data)| data.as_str())
    }
}

static AUDIT_IMAGES: Mutex<AuditImages> = Mutex::new(AuditImages(VecDeque::new()));

pub fn audit_image(id: &str) -> Option<String> {
    let profile = crate::profiles::active_id();
    let images = AUDIT_IMAGES.lock().ok()?;
    let jpeg = images.get(&profile, id)?;
    Some(format!("data:image/jpeg;base64,{jpeg}"))
}

/// Appends one automated action to `automation-log.jsonl` in the profile folder.
pub fn audit(app: &AppHandle, source: &str, tab: u32, action: &str, detail: &str) {
    audit_with_image(app, source, tab, action, detail, None);
}

fn audit_with_image(
    app: &AppHandle,
    source: &str,
    tab: u32,
    action: &str,
    detail: &str,
    image: Option<&str>,
) {
    let path = paths::data_file(app, LOG_FILE);
    if fs::metadata(&path).is_ok_and(|meta| meta.len() > LOG_LIMIT) {
        let _ = fs::rename(&path, path.with_extension("jsonl.old"));
    }
    let info = tabs::tab_info(app, tab);
    let image_id = image
        .filter(|_| tab == 0 || info.as_ref().is_some_and(|tab| !tab.ephemeral))
        .and_then(|jpeg| {
            let profile = crate::profiles::active_id();
            AUDIT_IMAGES.lock().ok()?.insert(profile, jpeg)
        });
    let entry = AuditEntry {
        at: now_ms(),
        source: source.to_string(),
        tab,
        url: info.map(|info| info.url).unwrap_or_default(),
        action: action.to_string(),
        detail: clip(detail, 400),
        image_id,
    };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(line) = serde_json::to_string(&entry)
        && let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path)
    {
        let _ = writeln!(file, "{line}");
    }
    let _ = app.emit("automation-audit", entry);
}

fn parse_audit_lines<R: BufRead>(
    reader: R,
    limit: usize,
    tab: Option<u32>,
    since: Option<u64>,
) -> Vec<AuditEntry> {
    let cap = limit.clamp(1, 500);
    let mut ring = VecDeque::with_capacity(cap);
    for line in reader.lines().map_while(Result::ok) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(entry) = serde_json::from_str::<AuditEntry>(trimmed) else {
            continue;
        };
        if let Some(wanted_tab) = tab
            && entry.tab != wanted_tab
        {
            continue;
        }
        if let Some(min_at) = since
            && entry.at < min_at
        {
            continue;
        }
        if ring.len() == cap {
            ring.pop_front();
        }
        ring.push_back(entry);
    }
    ring.into_iter().rev().collect()
}

/// Reads recent entries from `automation-log.jsonl`, newest first.
pub fn read_audit_log(
    app: &AppHandle,
    limit: usize,
    tab: Option<u32>,
    since: Option<u64>,
) -> Vec<AuditEntry> {
    let path = paths::data_file(app, LOG_FILE);
    let Ok(file) = File::open(path) else {
        return Vec::new();
    };
    let mut entries = parse_audit_lines(BufReader::new(file), limit, tab, since);
    let profile = crate::profiles::active_id();
    let images = AUDIT_IMAGES.lock().ok();
    for entry in &mut entries {
        entry.image_id = entry.image_id.take().filter(|id| {
            images.as_ref().is_some_and(|cache| cache.get(&profile, id).is_some())
        });
    }
    entries
}

/// Resolves `{{secret:name}}` placeholders from the automation vault. Returns the text and
/// whether it held a secret.
pub fn fill_secrets(app: &AppHandle, text: &str) -> Result<(String, bool), String> {
    let mut out = String::new();
    let mut rest = text;
    let mut found = false;
    while let Some(start) = rest.find("{{secret:") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 9..];
        let Some(end) = after.find("}}") else {
            out.push_str(&rest[start..]);
            rest = "";
            break;
        };
        let name = after[..end].trim();
        let value = crate::secrets::vault_resolve(app, name)?
            .ok_or_else(|| format!("There is no saved secret named \"{name}\"."))?;
        out.push_str(&value);
        found = true;
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    Ok((out, found))
}

/// The text with each secret placeholder shown as dots, for logs and the UI.
pub fn mask_secrets(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{secret:") {
        out.push_str(&rest[..start]);
        match rest[start..].find("}}") {
            Some(end) => {
                out.push_str("•••");
                rest = &rest[start + end + 2..];
            }
            None => {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_masks() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_454), (2026, 1, 1));
        assert_eq!(mask_secrets("user {{secret:pw}} end"), "user ••• end");
        assert_eq!(clip("abcdef", 3), "abc…");
    }

    #[test]
    fn look_images_stay_with_their_entries_and_expire() {
        let mut cache = AuditImages::default();
        let first = cache.insert("a".into(), "first").unwrap();
        let second = cache.insert("a".into(), "second").unwrap();
        assert_eq!(cache.get("a", &first), Some("first"));
        assert_eq!(cache.get("b", &first), None);
        let entry = AuditEntry { image_id: Some(second.clone()), ..Default::default() };
        let line = serde_json::to_string(&entry).unwrap();
        assert!(!line.contains("second"));
        assert_eq!(serde_json::from_str::<AuditEntry>(&line).unwrap(), entry);
        for _ in 0..49 {
            cache.insert("a".into(), "new");
        }
        assert_eq!(cache.get("a", &first), None);
        assert_eq!(cache.get("a", &second), Some("second"));
    }

    #[test]
    fn audit_log_filters_and_orders_newest_first() {
        let raw = concat!(
            "{\"at\":100,\"source\":\"agent\",\"tab\":1,\"url\":\"https://a.test\",\"action\":\"click\",\"detail\":\"first\"}\n",
            "not-json\n",
            "{\"at\":200,\"source\":\"flow\",\"tab\":2,\"url\":\"https://b.test\",\"action\":\"type\",\"detail\":\"second\"}\n",
            "{\"at\":300,\"source\":\"agent\",\"tab\":1,\"url\":\"https://a.test\",\"action\":\"extract\",\"detail\":\"third\"}\n",
            "{\"at\":400,\"source\":\"agent\",\"tab\":1,\"url\":\"https://a.test\",\"action\":\"done\",\"detail\":\"fourth\"}\n",
        );
        let all = parse_audit_lines(std::io::Cursor::new(raw), 10, None, None);
        assert_eq!(all.len(), 4);
        assert_eq!(all[0].at, 400);
        assert_eq!(all[3].at, 100);

        let filtered = parse_audit_lines(std::io::Cursor::new(raw), 2, Some(1), Some(200));
        assert_eq!(filtered.len(), 2);
        assert_eq!(filtered[0].action, "done");
        assert_eq!(filtered[1].action, "extract");

        let clamped = parse_audit_lines(std::io::Cursor::new(raw), 0, None, None);
        assert_eq!(clamped.len(), 1);
        assert_eq!(clamped[0].at, 400);
    }
}
