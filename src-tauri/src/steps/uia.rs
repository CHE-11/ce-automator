//! What is under the pointer or has the keyboard, read through UI Automation, plus the window and
//! the program it belongs to. Everything here runs on the steps worker thread.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{CloseHandle, HWND, POINT, RECT};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomation2, IUIAutomationElement,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GA_ROOTOWNER, GetAncestor, GetClassNameW, GetForegroundWindow, GetWindowTextW,
    GetWindowThreadProcessId, IsWindowVisible, WindowFromPoint,
};
use windows::core::{Interface, PCWSTR, PWSTR};

/// The control an action landed on.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Element {
    pub name: String,
    /// The localized control type, such as `button` or `edit`.
    pub control_type: String,
    pub automation_id: String,
    /// The nearest named container, such as the menu or the group the control is in.
    pub parent: String,
    pub parent_type: String,
    pub password: bool,
    /// Screen pixels. Not saved; the step keeps a box relative to its screenshot.
    #[serde(skip)]
    pub bounds: Option<RECT>,
}

#[derive(Clone, Debug, Default)]
pub struct Window {
    pub hwnd: isize,
    pub title: String,
    pub class: String,
    pub exe: String,
    pub app: String,
    pub pid: u32,
}

impl Window {
    pub fn is_ours(&self) -> bool {
        self.pid == std::process::id()
    }

    /// The desktop and the taskbar are not windows a step should switch to.
    pub fn is_shell(&self) -> bool {
        matches!(
            self.class.as_str(),
            "Progman"
                | "WorkerW"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "NotifyIconOverflowWindow"
        ) || (self.exe.eq_ignore_ascii_case("explorer.exe") && self.title.is_empty())
    }

    /// A menu or popup owned by `target` belongs to that window too.
    pub fn belongs_to(&self, target: isize) -> bool {
        if target == 0 {
            return false;
        }
        if self.hwnd == target {
            return true;
        }
        let hwnd = HWND(self.hwnd as *mut core::ffi::c_void);
        let owner = unsafe { GetAncestor(hwnd, GA_ROOTOWNER) };
        !owner.0.is_null() && owner.0 as isize == target
    }
}

thread_local! {
    static AUTOMATION: RefCell<Option<IUIAutomation>> = const { RefCell::new(None) };
}

fn with_automation<T>(read: impl FnOnce(&IUIAutomation) -> Option<T>) -> Option<T> {
    AUTOMATION.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_none() {
            let created: Option<IUIAutomation> =
                unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok() };
            if let Some(automation) = created.as_ref() {
                // A hung app would otherwise stall every step after it.
                if let Ok(second) = automation.cast::<IUIAutomation2>() {
                    unsafe {
                        let _ = second.SetConnectionTimeout(1500);
                        let _ = second.SetTransactionTimeout(1500);
                    }
                }
            }
            *slot = created;
        }
        let automation = slot.clone()?;
        read(&automation)
    })
}

pub fn element_at(x: i32, y: i32) -> Option<Element> {
    with_automation(|automation| {
        let element = unsafe { automation.ElementFromPoint(POINT { x, y }) }.ok()?;
        Some(read(automation, &element))
    })
}

pub fn focused() -> Option<Element> {
    with_automation(|automation| {
        let element = unsafe { automation.GetFocusedElement() }.ok()?;
        Some(read(automation, &element))
    })
}

fn read(automation: &IUIAutomation, element: &IUIAutomationElement) -> Element {
    let mut found = Element {
        name: clean(
            &unsafe { element.CurrentName() }
                .map(|name| name.to_string())
                .unwrap_or_default(),
        ),
        control_type: unsafe { element.CurrentLocalizedControlType() }
            .map(|kind| kind.to_string().trim().to_lowercase())
            .unwrap_or_default(),
        automation_id: unsafe { element.CurrentAutomationId() }
            .map(|id| id.to_string())
            .unwrap_or_default(),
        password: unsafe { element.CurrentIsPassword() }
            .map(|flag| flag.as_bool())
            .unwrap_or(true),
        bounds: unsafe { element.CurrentBoundingRectangle() }
            .ok()
            .filter(|rect| rect.right > rect.left && rect.bottom > rect.top),
        ..Element::default()
    };
    let Ok(walker) = (unsafe { automation.ControlViewWalker() }) else {
        return found;
    };
    let mut current = element.clone();
    for depth in 0..6 {
        let Ok(parent) = (unsafe { walker.GetParentElement(&current) }) else {
            break;
        };
        let name = clean(
            &unsafe { parent.CurrentName() }
                .map(|name| name.to_string())
                .unwrap_or_default(),
        );
        let kind = unsafe { parent.CurrentLocalizedControlType() }
            .map(|kind| kind.to_string().trim().to_lowercase())
            .unwrap_or_default();
        if !name.is_empty() {
            if found.name.is_empty() && depth < 2 && kind != "window" {
                // Text inside a button, or an icon inside a list item, takes the name around it.
                found.name = name;
                found.control_type = kind;
                found.bounds = unsafe { parent.CurrentBoundingRectangle() }
                    .ok()
                    .filter(|rect| rect.right > rect.left && rect.bottom > rect.top);
            } else if kind != "window" {
                found.parent = name;
                found.parent_type = kind;
                break;
            } else {
                break;
            }
        }
        current = parent;
    }
    found
}

/// One line, no control characters, and short enough for a sentence.
fn clean(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    let line: String = line.chars().filter(|c| !c.is_control()).collect();
    if line.chars().count() > 80 {
        let mut short: String = line.chars().take(77).collect();
        short.push_str("...");
        short
    } else {
        line
    }
}

pub fn window_at(x: i32, y: i32) -> Option<Window> {
    let hwnd = unsafe { WindowFromPoint(POINT { x, y }) };
    if hwnd.0.is_null() {
        return None;
    }
    let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
    window(if root.0.is_null() { hwnd } else { root })
}

pub fn foreground() -> Option<Window> {
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.0.is_null() {
        return None;
    }
    window(hwnd)
}

pub fn foreground_hwnd() -> isize {
    unsafe { GetForegroundWindow() }.0 as isize
}

pub fn is_visible(hwnd: isize) -> bool {
    unsafe { IsWindowVisible(HWND(hwnd as *mut core::ffi::c_void)) }.as_bool()
}

pub fn by_handle(id: isize) -> Option<Window> {
    window(HWND(id as *mut core::ffi::c_void))
}

fn window(hwnd: HWND) -> Option<Window> {
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    if pid == 0 {
        return None;
    }
    let mut title = text_of(hwnd);
    if title.is_empty() {
        // Menus and popups have no title. The window that owns them does.
        let owner = unsafe { GetAncestor(hwnd, GA_ROOTOWNER) };
        if !owner.0.is_null() && owner != hwnd {
            title = text_of(owner);
        }
    }
    let path = process_path(pid);
    let exe = path.rsplit(['\\', '/']).next().unwrap_or(&path).to_string();
    Some(Window {
        hwnd: hwnd.0 as isize,
        title: clean(&title),
        class: class_of(hwnd),
        app: app_label(&path, &exe),
        exe,
        pid,
    })
}

fn text_of(hwnd: HWND) -> String {
    let mut buffer = [0u16; 512];
    let length = unsafe { GetWindowTextW(hwnd, &mut buffer) };
    if length <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buffer[..length as usize])
}

fn class_of(hwnd: HWND) -> String {
    let mut buffer = [0u16; 256];
    let length = unsafe { GetClassNameW(hwnd, &mut buffer) };
    if length <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buffer[..length as usize])
}

fn process_path(pid: u32) -> String {
    if pid == 0 {
        return String::new();
    }
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buffer = [0u16; 1024];
        let mut length = buffer.len() as u32;
        let queried = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        );
        let _ = CloseHandle(process);
        if queried.is_err() {
            return String::new();
        }
        String::from_utf16_lossy(&buffer[..length as usize])
    }
}

static LABELS: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

/// The name a person knows a program by: its file description, or a tidy file name.
fn app_label(path: &str, exe: &str) -> String {
    if exe.is_empty() {
        return String::new();
    }
    let key = path.to_ascii_lowercase();
    if let Some(label) = LABELS
        .lock()
        .ok()
        .and_then(|labels| labels.as_ref().and_then(|map| map.get(&key).cloned()))
    {
        return label;
    }
    let label = known_label(exe)
        .map(str::to_string)
        .or_else(|| description_of(path))
        .unwrap_or_else(|| tidy_exe(exe));
    if let Ok(mut labels) = LABELS.lock() {
        labels
            .get_or_insert_with(HashMap::new)
            .insert(key, label.clone());
    }
    label
}

/// Some descriptions are not what anyone calls the program.
fn known_label(exe: &str) -> Option<&'static str> {
    Some(match exe.to_ascii_lowercase().as_str() {
        "explorer.exe" => "File Explorer",
        "msedge.exe" => "Microsoft Edge",
        "chrome.exe" => "Google Chrome",
        "firefox.exe" => "Firefox",
        "excel.exe" => "Excel",
        "winword.exe" => "Word",
        "powerpnt.exe" => "PowerPoint",
        "outlook.exe" | "olk.exe" => "Outlook",
        "onenote.exe" => "OneNote",
        "ms-teams.exe" | "teams.exe" => "Microsoft Teams",
        "applicationframehost.exe" => "Windows app",
        "systemsettings.exe" => "Settings",
        "searchhost.exe" | "searchapp.exe" => "Windows Search",
        "startmenuexperiencehost.exe" => "Start",
        "shellexperiencehost.exe" => "Windows shell",
        "windowsterminal.exe" => "Windows Terminal",
        "code.exe" => "Visual Studio Code",
        "cursor.exe" => "Cursor",
        "mmc.exe" => "Microsoft Management Console",
        _ => return None,
    })
}

fn tidy_exe(exe: &str) -> String {
    let stem = exe
        .strip_suffix(".exe")
        .or_else(|| exe.strip_suffix(".EXE"))
        .unwrap_or(exe);
    let mut chars = stem.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn description_of(path: &str) -> Option<String> {
    if path.is_empty() {
        return None;
    }
    let wide: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let size = GetFileVersionInfoSizeW(PCWSTR(wide.as_ptr()), None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(PCWSTR(wide.as_ptr()), None, size, data.as_mut_ptr().cast()).ok()?;
        let mut pointer = std::ptr::null_mut();
        let mut length = 0u32;
        let translation: Vec<u16> = "\\VarFileInfo\\Translation"
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let (language, page) = if VerQueryValueW(
            data.as_ptr().cast(),
            PCWSTR(translation.as_ptr()),
            &mut pointer,
            &mut length,
        )
        .as_bool()
            && length >= 4
            && !pointer.is_null()
        {
            let pair = pointer as *const u16;
            (*pair, *pair.add(1))
        } else {
            (0x0409, 0x04B0)
        };
        let key: Vec<u16> = format!("\\StringFileInfo\\{language:04x}{page:04x}\\FileDescription")
            .encode_utf16()
            .chain(Some(0))
            .collect();
        if !VerQueryValueW(
            data.as_ptr().cast(),
            PCWSTR(key.as_ptr()),
            &mut pointer,
            &mut length,
        )
        .as_bool()
            || length == 0
            || pointer.is_null()
        {
            return None;
        }
        let text = std::slice::from_raw_parts(pointer as *const u16, length as usize);
        let text = String::from_utf16_lossy(text)
            .trim_end_matches('\0')
            .trim()
            .to_string();
        (!text.is_empty() && text.len() <= 80).then_some(text)
    }
}

#[cfg(test)]
mod tests {
    use super::{clean, tidy_exe};

    #[test]
    fn names_are_one_short_line() {
        assert_eq!(clean("  Save\nAs  "), "Save");
        assert_eq!(clean(&"x".repeat(100)).chars().count(), 80);
    }

    #[test]
    fn a_file_name_reads_like_a_program() {
        assert_eq!(tidy_exe("notepad.exe"), "Notepad");
        assert_eq!(tidy_exe(""), "");
    }
}
