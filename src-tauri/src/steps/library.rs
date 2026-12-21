//! Sessions on disk: `{folder}/{id}/session.json` with `step-001.png` and `thumb-001.jpg` beside
//! it, plus `sessions.json` as a catalog. A session folder that is missing from the catalog is
//! picked up again the next time the list is read.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;
use serde::{Deserialize, Serialize};
use tauri::AppHandle;

use super::describe::{self, Summary};
use super::system::SystemInfo;
use super::uia::Element;

const SESSION_FILE: &str = "session.json";
const CATALOG_FILE: &str = "sessions.json";
const KINDS: &[&str] = &[
    "click",
    "doubleClick",
    "rightClick",
    "middleClick",
    "drag",
    "scroll",
    "type",
    "keys",
    "focus",
    "comment",
    "screenshot",
];
const ANNOTATIONS: &[&str] = &["arrow", "box", "text", "blur"];

static CATALOG: Mutex<()> = Mutex::new(());

/// A spot on a screenshot, as fractions of its width and height.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

/// A box on a screenshot, as fractions of its width and height.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Frame {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Annotation {
    pub id: String,
    /// `arrow`, `box`, `text`, or `blur`.
    pub kind: String,
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
    pub color: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Step {
    pub id: String,
    /// `click`, `doubleClick`, `rightClick`, `middleClick`, `drag`, `scroll`, `type`, `keys`,
    /// `focus`, `comment`, or `screenshot`.
    pub kind: String,
    /// Milliseconds since the recording started, without pauses.
    pub at: u64,
    /// Unix milliseconds.
    pub timestamp: u64,
    pub description: String,
    /// The description was written by hand, so it is not rewritten.
    pub edited: bool,
    pub note: String,
    pub app: String,
    pub exe: String,
    pub window: String,
    pub element: Option<Element>,
    pub click: Option<Point>,
    pub drag_to: Option<Point>,
    /// The control's box on the screenshot.
    pub target: Option<Frame>,
    pub text: String,
    pub masked: bool,
    pub keys: String,
    /// How many times `keys` was pressed in a row.
    pub count: u32,
    /// Wheel notches. Positive is up or right.
    pub scroll: i32,
    pub horizontal: bool,
    pub image: String,
    pub thumb: String,
    pub width: u32,
    pub height: u32,
    pub annotations: Vec<Annotation>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Session {
    pub id: String,
    pub title: String,
    pub title_edited: bool,
    pub created_at: u64,
    pub ended_at: u64,
    pub duration_ms: u64,
    pub scope: String,
    pub image_format: String,
    pub highlight_color: String,
    pub system: Option<SystemInfo>,
    pub steps: Vec<Step>,
}

impl Session {
    pub fn begin(id: &str, title: &str, settings: &super::StepsFile, app: &AppHandle) -> Self {
        Self {
            id: id.into(),
            title: title.chars().take(180).collect(),
            title_edited: !title.is_empty(),
            created_at: now_ms(),
            ended_at: 0,
            duration_ms: 0,
            scope: settings.scope.clone(),
            image_format: settings.image_format.clone(),
            highlight_color: settings.highlight_color.clone(),
            system: settings
                .include_system_info
                .then(|| super::system::collect(app)),
            steps: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SessionEntry {
    pub id: String,
    pub title: String,
    pub created_at: u64,
    pub duration_ms: u64,
    pub step_count: u32,
    pub apps: Vec<String>,
    /// The first step's thumbnail file, or empty.
    pub thumb: String,
    pub folder: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Catalog {
    items: Vec<SessionEntry>,
}

/// A session with its generated summary, as the tool shows it.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionView {
    pub session: Session,
    pub summary: Summary,
    pub folder: String,
}

/// The parts of a step a person can change.
#[derive(Clone, Debug, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StepEdit {
    pub id: String,
    pub description: String,
    pub edited: bool,
    pub note: String,
    pub annotations: Vec<Annotation>,
}

impl Default for StepEdit {
    fn default() -> Self {
        Self {
            id: String::new(),
            description: String::new(),
            edited: false,
            note: String::new(),
            annotations: Vec::new(),
        }
    }
}

/// A title, and the steps in their new order. A step left out is deleted with its images.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SessionPatch {
    pub id: String,
    pub title: Option<String>,
    pub steps: Option<Vec<StepEdit>>,
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|time| time.as_millis() as u64)
        .unwrap_or(0)
}

pub fn root() -> PathBuf {
    super::folder()
}

pub fn default_root() -> PathBuf {
    documents_folder()
        .unwrap_or_else(|| {
            std::env::var_os("USERPROFILE")
                .map(PathBuf::from)
                .unwrap_or_default()
                .join("Documents")
        })
        .join("CE Automator")
        .join("Steps")
}

fn documents_folder() -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Documents, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    unsafe {
        let raw = SHGetKnownFolderPath(&FOLDERID_Documents, KF_FLAG_DEFAULT, None).ok()?;
        let path = raw.to_string().ok();
        CoTaskMemFree(Some(raw.0 as *const core::ffi::c_void));
        path.filter(|path| !path.is_empty()).map(PathBuf::from)
    }
}

pub fn new_id() -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{:x}{n:x}", now_ms())
}

pub fn safe_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.chars().all(|c| c.is_ascii_hexdigit())
}

/// A screenshot or thumbnail name this module wrote, and nothing that could leave the folder.
pub fn safe_file(name: &str) -> bool {
    (name.starts_with("step-") || name.starts_with("thumb-"))
        && name.len() <= 40
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
        && !name.contains("..")
}

pub fn session_dir(id: &str) -> Result<PathBuf, String> {
    if !safe_id(id) {
        return Err("That session is no longer here.".into());
    }
    Ok(root().join(id))
}

pub fn prepare(id: &str) -> Result<PathBuf, String> {
    let dir = session_dir(id)?;
    fs::create_dir_all(root())
        .and_then(|_| fs::create_dir(&dir))
        .map_err(|error| format!("Couldn't start the recording. {error}"))?;
    Ok(dir)
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    crate::files::read_json_checked(path).ok().flatten()
}

use crate::files::write_json;

pub fn save_session(dir: &Path, session: &Session) -> Result<(), String> {
    write_json(&dir.join(SESSION_FILE), session)
        .map_err(|error| format!("Couldn't save the session. {error}"))
}

pub fn load_session(id: &str) -> Result<Session, String> {
    let dir = session_dir(id)?;
    let mut session: Session =
        read_json(&dir.join(SESSION_FILE)).ok_or("That session is no longer here.")?;
    session.id = id.to_owned();
    normalize(&mut session);
    Ok(session)
}

/// Older or hand-edited files keep loading. Unknown kinds become comments.
fn normalize(session: &mut Session) {
    if !super::is_hex_color(&session.highlight_color) {
        session.highlight_color = super::StepsFile::default().highlight_color;
    }
    if session.image_format != "jpeg" {
        session.image_format = "png".into();
    }
    for (index, step) in session.steps.iter_mut().enumerate() {
        if step.id.is_empty() {
            step.id = format!("x{}", index + 1);
        }
        if !KINDS.contains(&step.kind.as_str()) {
            step.kind = "comment".into();
        }
        if !step.image.is_empty() && !safe_file(&step.image) {
            step.image.clear();
        }
        if !step.thumb.is_empty() && !safe_file(&step.thumb) {
            step.thumb.clear();
        }
        step.annotations = clean_annotations(std::mem::take(&mut step.annotations));
    }
}

fn clean_annotations(items: Vec<Annotation>) -> Vec<Annotation> {
    items
        .into_iter()
        .filter(|item| ANNOTATIONS.contains(&item.kind.as_str()))
        .filter(|item| {
            [item.x1, item.y1, item.x2, item.y2]
                .iter()
                .all(|v| v.is_finite())
        })
        .take(100)
        .enumerate()
        .map(|(index, mut item)| {
            item.x1 = item.x1.clamp(0.0, 1.0);
            item.y1 = item.y1.clamp(0.0, 1.0);
            item.x2 = item.x2.clamp(0.0, 1.0);
            item.y2 = item.y2.clamp(0.0, 1.0);
            if !super::is_hex_color(&item.color) {
                item.color = "#ef4444".into();
            }
            item.text = item.text.chars().take(500).collect();
            if item.id.is_empty() {
                item.id = format!("a{}", index + 1);
            }
            item
        })
        .collect()
}

pub fn view(id: &str) -> Result<SessionView, String> {
    let session = load_session(id)?;
    Ok(view_of(session))
}

fn view_of(session: Session) -> SessionView {
    let summary = describe::summary(&session);
    let folder = session_dir(&session.id)
        .map(|dir| dir.to_string_lossy().into_owned())
        .unwrap_or_default();
    SessionView {
        session,
        summary,
        folder,
    }
}

pub fn entry_of(session: &Session) -> SessionEntry {
    let summary = describe::summary(session);
    SessionEntry {
        id: session.id.clone(),
        title: session.title.clone(),
        created_at: session.created_at,
        duration_ms: session.duration_ms,
        step_count: session.steps.len() as u32,
        apps: summary.apps.iter().map(|app| app.app.clone()).collect(),
        thumb: session
            .steps
            .iter()
            .find(|step| !step.thumb.is_empty())
            .map(|step| step.thumb.clone())
            .unwrap_or_default(),
        folder: session_dir(&session.id)
            .map(|dir| dir.to_string_lossy().into_owned())
            .unwrap_or_default(),
    }
}

pub fn list() -> Vec<SessionEntry> {
    let _guard = CATALOG.lock().expect("steps catalog");
    let root = root();
    let path = root.join(CATALOG_FILE);
    let mut catalog: Catalog = read_json(&path).unwrap_or_default();
    let before = catalog.items.len();
    catalog
        .items
        .retain(|item| safe_id(&item.id) && root.join(&item.id).join(SESSION_FILE).is_file());
    let mut changed = catalog.items.len() != before;
    if let Ok(entries) = fs::read_dir(&root) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !safe_id(&name) || catalog.items.iter().any(|item| item.id == name) {
                continue;
            }
            let Some(mut session) = read_json::<Session>(&entry.path().join(SESSION_FILE)) else {
                continue;
            };
            if session.ended_at == 0 && super::status().session_id == name {
                continue;
            }
            session.id = name;
            normalize(&mut session);
            if session.steps.is_empty() {
                continue;
            }
            catalog.items.push(entry_of(&session));
            changed = true;
        }
    }
    catalog
        .items
        .sort_by(|a, b| b.created_at.cmp(&a.created_at));
    for item in &mut catalog.items {
        item.folder = root.join(&item.id).to_string_lossy().into_owned();
    }
    if changed {
        let _ = write_json(&path, &catalog);
    }
    catalog.items
}

pub fn upsert(entry: SessionEntry) {
    let _guard = CATALOG.lock().expect("steps catalog");
    let path = root().join(CATALOG_FILE);
    let mut catalog: Catalog = read_json(&path).unwrap_or_default();
    catalog.items.retain(|item| item.id != entry.id);
    catalog.items.insert(0, entry);
    let _ = write_json(&path, &catalog);
}

pub fn update(patch: SessionPatch) -> Result<SessionView, String> {
    let mut session = load_session(&patch.id)?;
    let dir = session_dir(&patch.id)?;
    if let Some(title) = patch.title.as_ref() {
        let title = title.trim();
        if title.is_empty() {
            session.title_edited = false;
            session.title = describe::title_for(&session);
        } else {
            session.title = title.chars().take(180).collect();
            session.title_edited = true;
        }
    }
    let mut obsolete = Vec::new();
    if let Some(edits) = patch.steps {
        let mut kept = Vec::with_capacity(edits.len());
        let mut old = std::mem::take(&mut session.steps);
        for edit in edits {
            let Some(index) = old.iter().position(|step| step.id == edit.id) else {
                continue;
            };
            let mut step = old.remove(index);
            step.note = edit.note.chars().take(4000).collect();
            step.annotations = clean_annotations(edit.annotations);
            let description = edit.description.trim();
            if edit.edited && !description.is_empty() {
                step.description = description.chars().take(1000).collect();
                step.edited = true;
            } else {
                step.edited = false;
                step.description = describe::describe(&step);
            }
            kept.push(step);
        }
        for removed in old {
            for file in [&removed.image, &removed.thumb] {
                if !file.is_empty()
                    && safe_file(file)
                    && !kept
                        .iter()
                        .any(|step| &step.image == file || &step.thumb == file)
                {
                    obsolete.push(dir.join(file));
                }
            }
        }
        session.steps = kept;
    }
    save_session(&dir, &session)?;
    // Keep the previous session usable if writing the edit fails.
    for path in obsolete {
        let _ = fs::remove_file(path);
    }
    upsert(entry_of(&session));
    Ok(view_of(session))
}

/// A comment with no screenshot, placed before the step at `index` (or at the end).
pub fn insert_comment(id: &str, index: usize, text: &str) -> Result<SessionView, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("Write a comment first.".into());
    }
    let mut session = load_session(id)?;
    let dir = session_dir(id)?;
    let at = session
        .steps
        .get(index.saturating_sub(1))
        .map(|step| step.at)
        .unwrap_or(session.duration_ms);
    let mut number = session.steps.len() + 1;
    while session
        .steps
        .iter()
        .any(|step| step.id == format!("c{number}"))
    {
        number += 1;
    }
    let mut step = Step {
        id: format!("c{number}"),
        kind: "comment".into(),
        at,
        timestamp: now_ms(),
        text: text.chars().take(2000).collect(),
        ..Step::default()
    };
    step.description = describe::describe(&step);
    let index = index.min(session.steps.len());
    session.steps.insert(index, step);
    save_session(&dir, &session)?;
    upsert(entry_of(&session));
    Ok(view_of(session))
}

pub fn delete(id: &str) -> Result<(), String> {
    let dir = session_dir(id)?;
    {
        let _guard = CATALOG.lock().expect("steps catalog");
        let path = root().join(CATALOG_FILE);
        let mut catalog: Catalog = read_json(&path).unwrap_or_default();
        catalog.items.retain(|item| item.id != id);
        let _ = write_json(&path, &catalog);
    }
    if dir.is_dir() && dir.join(SESSION_FILE).is_file() {
        fs::remove_dir_all(&dir)
            .map_err(|error| format!("Couldn't delete the session. {error}"))?;
    }
    Ok(())
}

pub fn image_path(id: &str, file: &str) -> Result<PathBuf, String> {
    if !safe_file(file) {
        return Err("That screenshot is no longer here.".into());
    }
    let path = session_dir(id)?.join(file);
    if !path.is_file() {
        return Err("That screenshot is no longer here.".into());
    }
    Ok(path)
}

pub fn mime_of(file: &str) -> &'static str {
    if file.ends_with(".jpg") || file.ends_with(".jpeg") {
        "image/jpeg"
    } else {
        "image/png"
    }
}

pub fn image_data_url(id: &str, file: &str) -> Result<String, String> {
    let path = image_path(id, file)?;
    let bytes =
        fs::read(&path).map_err(|error| format!("Couldn't read the screenshot. {error}"))?;
    Ok(format!(
        "data:{};base64,{}",
        mime_of(file),
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

#[cfg(test)]
mod tests {
    use super::{Session, safe_file, safe_id};

    #[test]
    fn an_older_session_keeps_loading() {
        let mut session: Session = serde_json::from_str(
            r#"{"id":"ab","steps":[{"kind":"wave","image":"../x.png","annotations":[{"kind":"box","x1":2,"y1":0.5,"x2":0.1,"y2":0.2}]}]}"#,
        )
        .unwrap();
        super::normalize(&mut session);
        let step = &session.steps[0];
        assert_eq!(step.kind, "comment");
        assert!(step.image.is_empty());
        assert_eq!(step.annotations[0].x1, 1.0);
        assert_eq!(step.annotations[0].color, "#ef4444");
        assert_eq!(session.image_format, "png");
    }

    #[test]
    fn only_our_files_and_ids_are_read() {
        assert!(safe_file("step-001.png"));
        assert!(safe_file("thumb-012.jpg"));
        assert!(!safe_file("../session.json"));
        assert!(!safe_file("session.json"));
        assert!(safe_id("19af3c"));
        assert!(!safe_id("..\\x"));
    }
}
