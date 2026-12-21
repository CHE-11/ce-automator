//! Windows, monitors, and screen regions Record can capture, plus the HWND or monitor a take uses.

use serde::Serialize;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_EXSTYLE, GetWindowLongPtrW, GetWindowRect, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, MONITORINFOF_PRIMARY, WS_EX_TOOLWINDOW,
};
use windows::core::BOOL;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingTarget {
    pub id: String,
    pub kind: String,
    pub label: String,
}

pub fn list() -> Vec<RecordingTarget> {
    let mut found: Vec<RecordingTarget> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(enum_monitor),
            LPARAM(&mut found as *mut Vec<RecordingTarget> as isize),
        );
        let _ = EnumWindows(
            Some(enum_window),
            LPARAM(&mut found as *mut Vec<RecordingTarget> as isize),
        );
    }
    found
}

fn monitor_info(monitor: isize) -> Option<MONITORINFO> {
    if monitor == 0 {
        return None;
    }
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..MONITORINFO::default()
    };
    let ok = unsafe {
        GetMonitorInfoW(HMONITOR(monitor as *mut core::ffi::c_void), &mut info).as_bool()
    };
    ok.then_some(info)
}

fn is_ours(hwnd: HWND) -> bool {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid == std::process::id()
}

unsafe extern "system" fn enum_window(hwnd: HWND, data: LPARAM) -> BOOL {
    let found = unsafe { &mut *(data.0 as *mut Vec<RecordingTarget>) };
    if !unsafe { IsWindowVisible(hwnd).as_bool() } || unsafe { IsIconic(hwnd).as_bool() } {
        return BOOL(1);
    }
    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
    if style & (WS_EX_TOOLWINDOW.0 as isize) != 0 || is_ours(hwnd) {
        return BOOL(1);
    }
    let Some(title) = window_title(hwnd.0 as isize) else {
        return BOOL(1);
    };
    if title == "Program Manager" {
        return BOOL(1);
    }
    let mut rect = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut rect).is_err() } {
        return BOOL(1);
    }
    if rect.right - rect.left < 80 || rect.bottom - rect.top < 80 {
        return BOOL(1);
    }
    found.push(RecordingTarget {
        id: (hwnd.0 as isize).to_string(),
        kind: "window".into(),
        label: title,
    });
    BOOL(1)
}

unsafe extern "system" fn enum_monitor(
    monitor: HMONITOR,
    _: HDC,
    _: *mut RECT,
    data: LPARAM,
) -> BOOL {
    let found = unsafe { &mut *(data.0 as *mut Vec<RecordingTarget>) };
    let number = found.iter().filter(|item| item.kind == "display").count() + 1;
    let size = monitor_label(monitor.0 as isize).unwrap_or_else(|| "Screen".into());
    let primary = monitor_info(monitor.0 as isize)
        .is_some_and(|info| info.dwFlags & MONITORINFOF_PRIMARY != 0);
    found.push(RecordingTarget {
        id: (monitor.0 as isize).to_string(),
        kind: "display".into(),
        label: if primary {
            format!("Screen {number}: {size} (main)")
        } else {
            format!("Screen {number}: {size}")
        },
    });
    BOOL(1)
}

fn window_title(hwnd: isize) -> Option<String> {
    let mut buffer = [0u16; 256];
    let length = unsafe { GetWindowTextW(HWND(hwnd as *mut core::ffi::c_void), &mut buffer) };
    if length <= 0 {
        return None;
    }
    let title = String::from_utf16_lossy(&buffer[..length as usize])
        .trim()
        .to_string();
    (!title.is_empty()).then_some(title)
}

fn monitor_label(monitor: isize) -> Option<String> {
    let rect = monitor_info(monitor)?.rcMonitor;
    Some(format!(
        "{}×{}",
        rect.right - rect.left,
        rect.bottom - rect.top
    ))
}
