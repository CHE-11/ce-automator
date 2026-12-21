//! Programs the user has allowed the agent to start. The list begins empty.

use std::collections::HashSet;
use std::fs;
use std::os::windows::ffi::OsStringExt;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, IPersistFile, STGM_READ,
};
use windows::Win32::UI::Shell::{
    FOLDERID_CommonPrograms, FOLDERID_Programs, IShellLinkW, KNOWN_FOLDER_FLAG,
    SHGetKnownFolderPath, ShellLink,
};
use windows::core::{Interface, PWSTR};

use crate::automation::clip;

/// Most programs one run may be allowed to open.
pub const MAX_PROGRAMS: usize = 32;
const LIST_LIMIT: usize = 200;

/// A program the user permitted, or one the picker can offer.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct DesktopProgramRef {
    pub name: String,
    /// File name of `path`, such as `notepad.exe` or `Calculator.lnk`.
    pub exe: String,
    /// Absolute path that `open_program` launches. Never taken from the model.
    pub path: String,
    /// Left out of the permissions list. An @ mention can still allow it for one task.
    #[serde(default)]
    pub hidden: bool,
    /// This task's @ mention allows the program even when Permissions does not.
    #[serde(default)]
    pub mentioned: bool,
}

/// Drops unsafe, duplicate, and extra entries. Older files that omit the list stay empty.
pub fn normalize(programs: &mut Vec<DesktopProgramRef>) {
    let mut seen = HashSet::new();
    programs.retain(|program| {
        let exe = program.exe.trim();
        let path = program.path.trim();
        valid_program(exe, path) && seen.insert(exe.to_ascii_lowercase())
    });
    for program in programs.iter_mut() {
        program.exe = program.exe.trim().to_string();
        program.path = program.path.trim().to_string();
        let name = clip(program.name.trim(), 120);
        program.name = if name.is_empty() {
            program.exe.clone()
        } else {
            name
        };
    }
    programs.truncate(MAX_PROGRAMS);
}

/// The one allowed program `query` names, or an error the model can use.
pub fn match_program<'a>(
    programs: &'a [DesktopProgramRef],
    query: &str,
) -> Result<&'a DesktopProgramRef, String> {
    let query = query.trim();
    if programs.is_empty() {
        return Err(
            "No programs are allowed. The user has not permitted any in Permissions.".into(),
        );
    }
    if query.is_empty() {
        return Err("Name the program to open.".into());
    }
    let matches: Vec<_> = programs
        .iter()
        .filter(|program| names_program(program, query))
        .collect();
    if matches.len() == 1 {
        return Ok(matches[0]);
    }
    let list = programs
        .iter()
        .map(|program| {
            if program.name.is_empty() {
                program.exe.as_str()
            } else {
                program.name.as_str()
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    if matches.len() > 1 {
        return Err(format!("Name one program. Allowed programs: {list}."));
    }
    Err(format!(
        "That program is not allowed. Allowed programs: {list}."
    ))
}

/// Whether a window belongs to an allowed app, so the agent can use what it just opened.
pub fn controls_window(program: &DesktopProgramRef, window_exe: &str) -> bool {
    program.exe.eq_ignore_ascii_case(window_exe)
        && program.exe.to_ascii_lowercase().ends_with(".exe")
        && (!is_shell_host(&program.exe) || terminal_program(&program.exe) || program.mentioned)
}

/// Starts the program the user saved. The path is the one from Permissions, not the model.
pub fn launch(program: &DesktopProgramRef) -> Result<(), String> {
    let path = Path::new(program.path.trim());
    if !valid_program(program.exe.trim(), program.path.trim()) || !path.is_file() {
        return Err(format!("{} is not installed.", display_name(program)));
    }
    crate::files::open_with_default(path).map_err(|_| {
        format!(
            "Couldn't open {}. Windows refused to start it.",
            display_name(program)
        )
    })
}

/// Start-menu programs, plus a few Windows apps, for the permissions picker.
pub fn list() -> Vec<DesktopProgramRef> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    // System apps go in first so Command Prompt and PowerShell stay on the list
    // when the Start menu has more shortcuts than the cap.
    for (name, file) in system_apps() {
        let path = PathBuf::from(file);
        if !path.is_file() {
            continue;
        }
        let Some(exe) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        push_program(
            &mut found,
            &mut seen,
            DesktopProgramRef {
                name: name.to_string(),
                exe: exe.to_string(),
                path: path.display().to_string(),
                ..Default::default()
            },
        );
    }
    for folder in [
        known_folder(&FOLDERID_Programs),
        known_folder(&FOLDERID_CommonPrograms),
    ]
    .into_iter()
    .flatten()
    {
        let mut visits = 0usize;
        walk_shortcuts(&folder, &mut found, &mut seen, &mut visits);
    }
    found.sort_by(|left, right| {
        left.name
            .to_ascii_lowercase()
            .cmp(&right.name.to_ascii_lowercase())
    });
    found.truncate(LIST_LIMIT);
    // Shell hosts stay out of the permissions checkboxes. An @ mention can still grant one.
    for (name, file) in hidden_programs() {
        let path = PathBuf::from(&file);
        if !path.is_file() {
            continue;
        }
        let Some(exe) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let key = exe.to_ascii_lowercase();
        if !seen.insert(key) {
            continue;
        }
        found.push(DesktopProgramRef {
            name: name.to_string(),
            exe: exe.to_string(),
            path: path.display().to_string(),
            hidden: true,
            ..Default::default()
        });
    }
    found
}

fn names_program(program: &DesktopProgramRef, query: &str) -> bool {
    if program.name.eq_ignore_ascii_case(query) || program.exe.eq_ignore_ascii_case(query) {
        return true;
    }
    let stem = program
        .exe
        .rsplit_once('.')
        .map(|(stem, _)| stem)
        .unwrap_or(program.exe.as_str());
    stem.eq_ignore_ascii_case(query)
}

fn valid_program(exe: &str, path: &str) -> bool {
    if !valid_identity(exe) {
        return false;
    }
    let path = Path::new(path);
    if !path.is_absolute() {
        return false;
    }
    if path
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return false;
    }
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case(exe))
}

fn valid_identity(exe: &str) -> bool {
    let lower = exe.to_ascii_lowercase();
    !exe.is_empty()
        && exe.len() <= 120
        && !exe.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|'])
        && (lower.ends_with(".exe") || lower.ends_with(".lnk"))
}

fn is_shell_host(exe: &str) -> bool {
    matches!(
        exe.to_ascii_lowercase().as_str(),
        "explorer.exe"
            | "cmd.exe"
            | "powershell.exe"
            | "pwsh.exe"
            | "wscript.exe"
            | "cscript.exe"
            | "rundll32.exe"
            | "regsvr32.exe"
            | "msiexec.exe"
            | "applicationframehost.exe"
    )
}

/// Command Prompt and PowerShell are programs the user can allow. Other shell hosts stay hidden.
fn terminal_program(exe: &str) -> bool {
    matches!(
        exe.to_ascii_lowercase().as_str(),
        "cmd.exe" | "powershell.exe" | "pwsh.exe"
    )
}

fn display_name(program: &DesktopProgramRef) -> &str {
    if program.name.is_empty() {
        program.exe.as_str()
    } else {
        program.name.as_str()
    }
}

fn system_apps() -> Vec<(String, String)> {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
    let mut apps = [
        ("Notepad", "notepad.exe"),
        ("Paint", "mspaint.exe"),
        ("Calculator", "calc.exe"),
        ("WordPad", "write.exe"),
        ("Snipping Tool", "SnippingTool.exe"),
        ("Character Map", "charmap.exe"),
    ]
    .into_iter()
    .map(|(name, file)| (name.to_string(), format!(r"{root}\System32\{file}")))
    .collect::<Vec<_>>();
    apps.push((
        "Command Prompt".to_string(),
        format!(r"{root}\System32\cmd.exe"),
    ));
    apps.push((
        "Windows PowerShell".to_string(),
        format!(r"{root}\System32\WindowsPowerShell\v1.0\powershell.exe"),
    ));
    for path in [
        r"C:\Program Files\PowerShell\7\pwsh.exe",
        r"C:\Program Files\PowerShell\7-preview\pwsh.exe",
    ] {
        if Path::new(path).is_file() {
            apps.push(("PowerShell".to_string(), path.to_string()));
            break;
        }
    }
    apps
}

/// Programs the permissions list does not offer. Mentioning one allows it for that task.
fn hidden_programs() -> Vec<(String, String)> {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
    [
        ("File Explorer", format!(r"{root}\explorer.exe")),
        (
            "Windows Script Host",
            format!(r"{root}\System32\wscript.exe"),
        ),
        (
            "Console Script Host",
            format!(r"{root}\System32\cscript.exe"),
        ),
        ("RunDLL", format!(r"{root}\System32\rundll32.exe")),
        ("Regsvr32", format!(r"{root}\System32\regsvr32.exe")),
        ("Windows Installer", format!(r"{root}\System32\msiexec.exe")),
    ]
    .into_iter()
    .map(|(name, path)| (name.to_string(), path))
    .collect()
}

fn push_program(
    found: &mut Vec<DesktopProgramRef>,
    seen: &mut HashSet<String>,
    program: DesktopProgramRef,
) {
    if found.len() >= LIST_LIMIT || !valid_program(&program.exe, &program.path) {
        return;
    }
    let key = if program.exe.to_ascii_lowercase().ends_with(".exe") {
        program.exe.to_ascii_lowercase()
    } else {
        program.path.to_ascii_lowercase()
    };
    if seen.insert(key) {
        found.push(program);
    }
}

fn walk_shortcuts(
    dir: &Path,
    found: &mut Vec<DesktopProgramRef>,
    seen: &mut HashSet<String>,
    visits: &mut usize,
) {
    if *visits > 4_000 || found.len() >= LIST_LIMIT {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        *visits += 1;
        if *visits > 4_000 || found.len() >= LIST_LIMIT {
            return;
        }
        let path = entry.path();
        if path.is_dir() {
            walk_shortcuts(&path, found, seen, visits);
            continue;
        }
        let is_link = path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("lnk"));
        if !is_link {
            continue;
        }
        if let Some(program) = shortcut_program(&path) {
            push_program(found, seen, program);
        }
    }
}

fn shortcut_program(link_path: &Path) -> Option<DesktopProgramRef> {
    let name = link_path.file_stem()?.to_str()?.trim();
    if name.is_empty() || skipped_name(name) {
        return None;
    }
    let (target, arguments) = read_shortcut(link_path)?;
    let target_path = PathBuf::from(target.trim());
    let target_exe = target_path
        .file_name()
        .and_then(|file| file.to_str())
        .unwrap_or("")
        .to_string();
    let lower = target_exe.to_ascii_lowercase();
    if lower.ends_with(".exe")
        && target_path.is_file()
        && (!is_shell_host(&target_exe) || terminal_program(&target_exe))
    {
        return Some(DesktopProgramRef {
            name: name.to_string(),
            exe: target_exe,
            path: target_path.display().to_string(),
            ..Default::default()
        });
    }
    let app_folder = arguments.to_ascii_lowercase().contains("appsfolder")
        || lower == "applicationframehost.exe";
    if !app_folder {
        return None;
    }
    let exe = link_path.file_name()?.to_str()?.to_string();
    Some(DesktopProgramRef {
        name: name.to_string(),
        exe,
        path: link_path.display().to_string(),
        ..Default::default()
    })
}

fn skipped_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [
        "uninstall",
        "readme",
        "help",
        "documentation",
        "website",
        "what's new",
        "release notes",
    ]
    .iter()
    .any(|word| lower.contains(word))
}

fn read_shortcut(path: &Path) -> Option<(String, String)> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(
            &ShellLink,
            None::<&windows::core::IUnknown>,
            CLSCTX_INPROC_SERVER,
        )
        .ok()?;
        let file: IPersistFile = link.cast().ok()?;
        file.Load(&windows::core::HSTRING::from(path.as_os_str()), STGM_READ)
            .ok()?;
        let mut target = [0u16; 1024];
        link.GetPath(&mut target, std::ptr::null_mut(), 0).ok()?;
        let mut arguments = [0u16; 1024];
        let args = link
            .GetArguments(&mut arguments)
            .ok()
            .map(|_| wide_string(&arguments))
            .unwrap_or_default();
        Some((wide_string(&target), args))
    }
}

fn wide_string(buffer: &[u16]) -> String {
    let end = buffer
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
    unsafe {
        let raw = SHGetKnownFolderPath(id, KNOWN_FOLDER_FLAG(0), None).ok()?;
        let path = pwstr_path(raw);
        CoTaskMemFree(Some(raw.0 as *const core::ffi::c_void));
        if path.as_os_str().is_empty() {
            None
        } else {
            Some(path)
        }
    }
}

fn pwstr_path(raw: PWSTR) -> PathBuf {
    if raw.0.is_null() {
        return PathBuf::new();
    }
    unsafe {
        let mut length = 0usize;
        while *raw.0.add(length) != 0 {
            length += 1;
        }
        let slice = std::slice::from_raw_parts(raw.0, length);
        PathBuf::from(std::ffi::OsString::from_wide(slice))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(name: &str, exe: &str, path: &str) -> DesktopProgramRef {
        DesktopProgramRef {
            name: name.into(),
            exe: exe.into(),
            path: path.into(),
            ..Default::default()
        }
    }

    #[test]
    fn programs_default_to_none_and_reject_unsafe_paths() {
        let mut programs = vec![
            program(
                "Notepad",
                " notepad.exe ",
                r"C:\Windows\System32\notepad.exe",
            ),
            program("Again", "notepad.exe", r"C:\Windows\System32\notepad.exe"),
            program("Cmd", "cmd.exe", r"C:\Windows\System32\cmd.exe"),
            program("Relative", "paint.exe", r"paint.exe"),
            program("Climb", "paint.exe", r"C:\Windows\..\paint.exe"),
            program("Mismatch", "paint.exe", r"C:\Windows\System32\notepad.exe"),
        ];
        // Command Prompt is a program the user can allow and then control.
        normalize(&mut programs);
        assert_eq!(programs.len(), 2);
        assert_eq!(programs[0].name, "Notepad");
        assert_eq!(programs[0].exe, "notepad.exe");
        assert_eq!(programs[1].exe, "cmd.exe");
        assert!(match_program(&[], "Notepad").is_err());
        assert_eq!(match_program(&programs, "notepad").unwrap().name, "Notepad");
        assert!(match_program(&programs, "Paint").is_err());
        assert!(controls_window(&programs[0], "notepad.exe"));
        assert!(controls_window(&programs[1], "cmd.exe"));
        let explorer = program("Explorer", "explorer.exe", r"C:\Windows\explorer.exe");
        assert!(!controls_window(&explorer, "explorer.exe"));
        let mentioned = DesktopProgramRef {
            mentioned: true,
            ..explorer
        };
        assert!(controls_window(&mentioned, "explorer.exe"));
    }
}
