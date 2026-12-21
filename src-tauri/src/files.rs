use std::collections::HashSet;
use std::ffi::{OsStr, c_void};
use std::fs;
use std::io::{self, Write};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde::de::DeserializeOwned;
use windows::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};
use windows::core::PCWSTR;

use crate::file_lock;

#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteW(
        hwnd: *mut c_void,
        operation: *const u16,
        file: *const u16,
        parameters: *const u16,
        directory: *const u16,
        show_cmd: i32,
    ) -> isize;
}

pub fn reveal_path(path: &Path) -> Result<(), String> {
    let mut command = Command::new("explorer.exe");
    if path.is_file() {
        command.arg("/select,").arg(path);
    } else if path.exists() {
        command.arg(path);
    } else {
        let parent = path
            .parent()
            .filter(|parent| parent.exists())
            .ok_or_else(|| format!("Path does not exist: {}", path.display()))?;
        command.arg(parent);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("Could not show {} in Explorer: {error}", path.display()))?;
    Ok(())
}

pub fn open_with_default(path: &Path) -> Result<(), String> {
    if !path.is_file() {
        return Err(format!("File does not exist: {}", path.display()));
    }
    let file = wide(path.as_os_str());
    let operation = wide(OsStr::new("open"));
    let code = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            operation.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        )
    };
    if code > 32 {
        return Ok(());
    }
    Err(format!("Could not open {} (error {code}).", path.display()))
}

/// Hands a link such as `claude://…` to the app Windows has registered for its scheme.
pub fn open_uri(uri: &str) -> Result<(), String> {
    let file = wide(OsStr::new(uri));
    let operation = wide(OsStr::new("open"));
    let code = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            operation.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        )
    };
    if code > 32 {
        return Ok(());
    }
    if code == 31 || code == 27 {
        return Err("Windows has no app that opens this link.".into());
    }
    Err(format!(
        "Couldn't open the app for this link (error {code})."
    ))
}

/// Asks the app registered for this file to print it.
pub fn print_document(path: &Path) -> Result<(), String> {
    if !path.is_file() {
        return Err(format!("File does not exist: {}", path.display()));
    }
    let file = wide(path.as_os_str());
    let operation = wide(OsStr::new("print"));
    let code = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            operation.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        )
    };
    if code > 32 {
        return Ok(());
    }
    if code == 31 || code == 27 {
        return Err("Windows has no app that can print this file.".into());
    }
    Err(format!("Couldn't print {} (error {code}).", path.display()))
}

/// Paths handed out before the file exists, so two saves of the same name do not pick one path.
fn claimed_paths() -> &'static Mutex<HashSet<PathBuf>> {
    static CLAIMED: LazyLock<Mutex<HashSet<PathBuf>>> =
        LazyLock::new(|| Mutex::new(HashSet::new()));
    &CLAIMED
}

/// Returns `dir/name`, or `dir/name (n).ext` when that file already exists or is already claimed.
pub fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let name = sanitize_file_name(name);
    let mut claimed = claimed_paths()
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    // A file that has landed no longer needs a claim. A deleted file can use its name again.
    claimed.retain(|path| !path.exists());
    let free = |candidate: &Path| !candidate.exists() && !claimed.contains(candidate);
    let candidate = dir.join(&name);
    let chosen = if free(&candidate) {
        candidate
    } else {
        let path = Path::new(&name);
        let stem = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| name.clone());
        let extension = path
            .extension()
            .map(|extension| format!(".{}", extension.to_string_lossy()))
            .unwrap_or_default();
        (1..)
            .map(|index| dir.join(format!("{stem} ({index}){extension}")))
            .find(|candidate| free(candidate))
            .unwrap_or(candidate)
    };
    claimed.insert(chosen.clone());
    chosen
}

pub fn sanitize_file_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|character| match character {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            character if character.is_control() => '_',
            character => character,
        })
        .collect();
    let trimmed = cleaned.trim().trim_end_matches('.').to_string();
    if trimmed.is_empty() {
        "download".to_string()
    } else {
        trimmed
    }
}

pub fn copy_dir(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to)
        .map_err(|error| format!("Could not create {}: {error}", to.display()))?;
    let entries = fs::read_dir(from)
        .map_err(|error| format!("Could not read {}: {error}", from.display()))?;
    for entry in entries.flatten() {
        let source = entry.path();
        let target = to.join(entry.file_name());
        if source.is_dir() {
            copy_dir(&source, &target)?;
        } else {
            fs::copy(&source, &target)
                .map_err(|error| format!("Could not copy {}: {error}", source.display()))?;
        }
    }
    Ok(())
}

/// How long a sharing violation may last before a read or replace gives up. A sync client
/// such as MEGA keeps a file open while it hashes, uploads or downloads it.
const BUSY_WAIT: Duration = Duration::from_millis(3000);
/// How long an empty or unparsable file is re-read before it counts as damaged. A sync client
/// writes a downloaded file in place, so a read can land in the middle of it.
const SETTLE_WAIT: Duration = Duration::from_millis(2000);

/// Access denied, sharing violation and lock violation: another process has the file open.
fn transient(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(5 | 32 | 33))
}

fn retry<T>(mut op: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let started = Instant::now();
    let mut delay = Duration::from_millis(25);
    loop {
        match op() {
            Err(error) if transient(&error) && started.elapsed() < BUSY_WAIT => {
                std::thread::sleep(delay);
                delay = (delay * 2).min(Duration::from_millis(400));
            }
            other => return other,
        }
    }
}

pub enum Settled {
    Missing,
    Json(Vec<u8>),
    /// Still empty or not JSON after `SETTLE_WAIT`.
    Damaged,
}

/// Reads a JSON file, waiting out a process that has it open and a write still in progress.
/// The error is a sharing violation that did not clear.
pub fn read_settled(path: &Path) -> io::Result<Settled> {
    let started = Instant::now();
    loop {
        let bytes = match retry(|| fs::read(path)) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Settled::Missing),
            Err(error) => return Err(error),
        };
        if !bytes.iter().all(u8::is_ascii_whitespace)
            && serde_json::from_slice::<serde::de::IgnoredAny>(&bytes).is_ok()
        {
            return Ok(Settled::Json(bytes));
        }
        if started.elapsed() >= SETTLE_WAIT {
            return Ok(Settled::Damaged);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

enum ReadError {
    /// Another process kept the file open the whole time.
    Busy(io::Error),
    /// The file stayed empty, not JSON, or not the shape `T` expects.
    Damaged,
}

fn read_parsed<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, ReadError> {
    match read_settled(path).map_err(ReadError::Busy)? {
        Settled::Missing => Ok(None),
        Settled::Json(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| ReadError::Damaged),
        Settled::Damaged => Err(ReadError::Damaged),
    }
}

fn keep_damaged(path: &Path) {
    let _ = fs::copy(path, path.with_extension("json.bak"));
}

/// A file that exists but no longer parses is kept as `<name>.json.bak` so the next save
/// does not silently replace the user's data.
pub fn read_json<T: DeserializeOwned + Default>(path: &Path) -> T {
    let _lock = file_lock::lock(path).inspect_err(|error| eprintln!("read_json: {error}"));
    match read_parsed(path) {
        Ok(value) => value.unwrap_or_default(),
        Err(ReadError::Damaged) => {
            keep_damaged(path);
            T::default()
        }
        Err(ReadError::Busy(error)) => {
            eprintln!("read_json: {} stayed busy: {error}", path.display());
            T::default()
        }
    }
}

/// Like `read_json`, but a file another process keeps open is an error instead of the default.
/// Use it before a write, so a busy file is never saved over with defaults.
pub fn read_json_checked<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    let _lock = file_lock::lock(path)?;
    match read_parsed(path) {
        Ok(value) => Ok(value),
        Err(ReadError::Damaged) => {
            keep_damaged(path);
            Ok(None)
        }
        Err(ReadError::Busy(error)) => Err(format!(
            "{} is in use by another program: {error}",
            path.display()
        )),
    }
}

/// Reads, changes and writes a store while holding its lock, so another process cannot write
/// in between.
pub fn update_json<T, R>(path: &Path, change: impl FnOnce(&mut T) -> R) -> Result<R, String>
where
    T: DeserializeOwned + Serialize + Default,
{
    let _lock = file_lock::lock(path)?;
    let mut value: T = read_json_checked(path)?.unwrap_or_default();
    let result = change(&mut value);
    write_json(path, &value)?;
    Ok(result)
}

/// Writes UTF-8 text to an absolute path, creating parent folders when needed.
pub fn write_text_file(path: &Path, text: &str) -> Result<(), String> {
    if !path.is_absolute() {
        return Err("Choose a full file path.".into());
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("Could not create {}: {error}", parent.display()))?;
        }
    }
    fs::write(path, text).map_err(|error| format!("Could not write {}: {error}", path.display()))
}

pub fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value).map_err(|error| error.to_string())?;
    write_bytes_atomic(path, text.as_bytes())
}

/// Replaces `path` in one step. Unchanged content is not rewritten, so the sync client has
/// nothing to upload.
pub fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let _lock = file_lock::lock(path)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("Could not create {}: {error}", parent.display()))?;
    }
    if fs::read(path).is_ok_and(|existing| existing == bytes) {
        return Ok(());
    }
    let temp = temp_path(path);
    let result = write_synced(&temp, bytes).and_then(|()| replace(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    if path
        .extension()
        .is_some_and(|extension| extension == "json")
    {
        let _ = fs::remove_file(path.with_extension("json.tmp"));
    }
    result.map_err(|error| format!("Could not write {}: {error}", path.display()))
}

/// MEGA's default exclusions skip names that start with `~`. The process id keeps two
/// processes from sharing one temp file.
fn temp_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    path.with_file_name(format!("~{name}.{}.tmp", std::process::id()))
}

fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = retry(|| fs::File::create(path))?;
    file.write_all(bytes)?;
    file.sync_all()
}

fn replace(from: &Path, to: &Path) -> io::Result<()> {
    let from = wide(from.as_os_str());
    let to = wide(to.as_os_str());
    retry(|| {
        unsafe {
            MoveFileExW(
                PCWSTR(from.as_ptr()),
                PCWSTR(to.as_ptr()),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        }
        .map_err(|_| io::Error::last_os_error())
    })
}

fn wide(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use std::os::windows::fs::OpenOptionsExt;

    #[derive(Default, Serialize, Deserialize, PartialEq, Debug)]
    struct Counter {
        count: u32,
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ce-files-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn hold_open(path: &Path, for_ms: u64) -> std::thread::JoinHandle<()> {
        let file = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(path)
            .unwrap();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(for_ms));
            drop(file);
        })
    }

    fn leftovers(dir: &Path) -> Vec<String> {
        fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".tmp") || name.ends_with(".bak"))
            .collect()
    }

    #[test]
    fn a_name_still_being_saved_is_not_handed_out_again() {
        let dir = scratch("unique");
        let first = unique_path(&dir, "page.md");
        let second = unique_path(&dir, "page.md");
        assert_eq!(first, dir.join("page.md"));
        assert_eq!(second, dir.join("page (1).md"));
    }

    #[test]
    fn concurrent_updates_keep_every_change() {
        let dir = scratch("concurrent");
        let path = dir.join("counter.json");
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let path = path.clone();
                std::thread::spawn(move || {
                    for _ in 0..50 {
                        update_json(&path, |counter: &mut Counter| counter.count += 1).unwrap();
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        assert_eq!(read_json::<Counter>(&path).count, 400);
        assert!(leftovers(&dir).is_empty());
    }

    #[test]
    fn a_file_held_open_by_another_program_is_waited_for() {
        let dir = scratch("held");
        let path = dir.join("settings.json");
        write_json(&path, &Counter { count: 7 }).unwrap();

        let release = hold_open(&path, 300);
        assert_eq!(read_json::<Counter>(&path).count, 7);
        release.join().unwrap();

        let release = hold_open(&path, 300);
        write_json(&path, &Counter { count: 8 }).unwrap();
        release.join().unwrap();
        assert_eq!(read_json::<Counter>(&path).count, 8);
        assert!(leftovers(&dir).is_empty());
    }

    #[test]
    fn a_file_still_being_written_is_read_once_complete() {
        let dir = scratch("partial");
        let path = dir.join("downloads.json");
        fs::write(&path, "{\"count\": ").unwrap();
        let writer = {
            let path = path.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(300));
                fs::write(&path, "{\"count\": 3}").unwrap();
            })
        };
        assert_eq!(read_json::<Counter>(&path).count, 3);
        writer.join().unwrap();
        assert!(leftovers(&dir).is_empty());
    }

    #[test]
    fn a_damaged_file_is_kept_as_bak_and_defaults_load() {
        let dir = scratch("damaged");
        let path = dir.join("bookmarks.json");
        fs::write(&path, "not json").unwrap();
        assert_eq!(read_json::<Counter>(&path), Counter::default());
        assert_eq!(
            fs::read_to_string(dir.join("bookmarks.json.bak")).unwrap(),
            "not json"
        );
    }

    #[test]
    fn unchanged_content_is_not_rewritten() {
        let dir = scratch("unchanged");
        let path = dir.join("extensions.json");
        fs::write(dir.join("extensions.json.tmp"), "old").unwrap();
        write_json(&path, &Counter { count: 1 }).unwrap();
        let before = fs::metadata(&path).unwrap().modified().unwrap();
        std::thread::sleep(Duration::from_millis(50));
        write_json(&path, &Counter { count: 1 }).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), before);
        assert!(leftovers(&dir).is_empty());
    }
}
