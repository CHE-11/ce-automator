//! The stop bar shown while a run is driving the Windows desktop, and the Ctrl+Shift+S chord that stops it.
//! The chord is watched only while that session is active. Escape stays with the app in front, and with the agent.

use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use tauri::webview::{Color, WebviewWindowBuilder};
use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateRoundRectRgn, DeleteObject, GetMonitorInfoW, HGDIOBJ, MONITOR_DEFAULTTONEAREST,
    MONITORINFO, MonitorFromPoint, SetWindowRgn,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetClientRect, GetCursorPos, GetMessageW, GetSystemMetrics,
    GetWindowRect, HC_ACTION, HWND_TOPMOST, IsWindowVisible, KBDLLHOOKSTRUCT, LLKHF_INJECTED,
    LLKHF_LOWER_IL_INJECTED, MSG, PM_NOREMOVE, PeekMessageW, SM_CXSCREEN, SM_CYSCREEN, SW_HIDE,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetWindowPos, SetWindowsHookExW,
    ShowWindow, TranslateMessage, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use crate::paths;

const LABEL: &str = "desktop-hud";
const BAR_WIDTH: i32 = 500;
const BAR_HEIGHT: i32 = 52;
const BAR_MARGIN: i32 = 18;
const VK_S: u32 = 0x53;

static APP: OnceLock<AppHandle> = OnceLock::new();
static DESKTOP_ARMED: AtomicBool = AtomicBool::new(false);
static APPLIED: AtomicBool = AtomicBool::new(false);
static STOPPING: AtomicBool = AtomicBool::new(false);
static HUD: AtomicIsize = AtomicIsize::new(0);
static APPLY: std::sync::Mutex<()> = std::sync::Mutex::new(());
static LEFT_WIN: AtomicBool = AtomicBool::new(false);
static RIGHT_WIN: AtomicBool = AtomicBool::new(false);
static HOOK: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub fn start(app: &AppHandle) {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    let app = app.clone();
    let _ = std::thread::Builder::new()
        .name("desktop-stop".into())
        .spawn(move || {
            let _ = APP.set(app);
            unsafe { hook_loop() };
        });
}

/// Shows or hides the bar to match whether a desktop session is running.
pub fn sync(app: &AppHandle) {
    let armed = crate::automation::agent::desktop_session_active();
    DESKTOP_ARMED.store(armed, Ordering::SeqCst);
    if APPLIED.load(Ordering::SeqCst) == armed {
        return;
    }
    let app = app.clone();
    let _ = std::thread::Builder::new()
        .name("desktop-hud".into())
        .spawn(move || apply(&app));
}

pub fn is_hud(hwnd: HWND) -> bool {
    let ours = HUD.load(Ordering::Acquire);
    ours != 0 && hwnd.0 as isize == ours
}

/// Screen point, in physical pixels, lies on the visible stop bar.
pub fn covers(x: i32, y: i32) -> bool {
    let raw = HUD.load(Ordering::Acquire);
    if raw == 0 {
        return false;
    }
    let hwnd = HWND(raw as *mut c_void);
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return false;
        }
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return false;
        }
        x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
    }
}

fn apply(app: &AppHandle) {
    let _guard = APPLY.lock().expect("desktop hud");
    let armed = DESKTOP_ARMED.load(Ordering::SeqCst);
    if APPLIED.load(Ordering::SeqCst) == armed {
        return;
    }
    let ok = if armed { show(app) } else { hide(app) };
    if ok {
        APPLIED.store(armed, Ordering::SeqCst);
    }
}

fn show(app: &AppHandle) -> bool {
    let window = match app.get_webview_window(LABEL) {
        Some(window) => window,
        None => match create(app) {
            Ok(window) => window,
            Err(error) => {
                eprintln!("desktop hud: {error}");
                return false;
            }
        },
    };
    if let Err(error) = place(&window) {
        eprintln!("desktop hud: {error}");
        return false;
    }
    true
}

fn hide(app: &AppHandle) -> bool {
    let Some(window) = app.get_webview_window(LABEL) else {
        return true;
    };
    // Shown with SetWindowPos, so hide the native window directly. Tauri's hide can miss it
    // when that call comes from the worker that owns the bar.
    let Ok(hwnd) = window.hwnd() else {
        return false;
    };
    let hwnd = HWND(hwnd.0 as *mut c_void);
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
    true
}

fn create(app: &AppHandle) -> Result<WebviewWindow, String> {
    let url = paths::internal_url(app, "desktop-hud");
    let builder = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::External(url))
        .title(crate::profiles::dev_window_title("Desktop use"))
        .inner_size(BAR_WIDTH as f64, BAR_HEIGHT as f64)
        .decorations(false)
        .shadow(false)
        .skip_taskbar(true)
        .resizable(false)
        .focused(false)
        .visible(false)
        .always_on_top(true)
        .background_color(Color(7, 8, 12, 255));
    #[cfg(all(windows, debug_assertions))]
    let builder = match paths::dev_window_data_directory(LABEL) {
        Some(dir) => builder.data_directory(dir),
        None => builder,
    };
    let window = builder.build().map_err(|error| error.to_string())?;
    let _ = remember_hwnd(&window);
    Ok(window)
}

fn place(window: &WebviewWindow) -> Result<(), String> {
    let (work, dpi) = work_area();
    let width = scale(BAR_WIDTH, dpi);
    let height = scale(BAR_HEIGHT, dpi);
    let margin = scale(BAR_MARGIN, dpi);
    let span = (work.right - work.left - width).max(0);
    let x = work.left + span / 2;
    let y = work.bottom - height - margin;
    window
        .set_size(PhysicalSize::new(width as u32, height as u32))
        .map_err(|error| error.to_string())?;
    window
        .set_position(PhysicalPosition::new(x, y))
        .map_err(|error| error.to_string())?;
    let hwnd = remember_hwnd(window)?;
    round_pill(hwnd, width, height);
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
    Ok(())
}

fn remember_hwnd(window: &WebviewWindow) -> Result<HWND, String> {
    let hwnd = window.hwnd().map_err(|error| error.to_string())?;
    let value = hwnd.0 as isize;
    if value == 0 {
        return Err("The stop bar has no window.".into());
    }
    HUD.store(value, Ordering::Release);
    Ok(HWND(value as *mut c_void))
}

fn round_pill(hwnd: HWND, width: i32, height: i32) {
    let (width, height) = client_size(hwnd).unwrap_or((width, height));
    if width < 8 || height < 8 {
        return;
    }
    let diameter = height;
    let region = unsafe { CreateRoundRectRgn(0, 0, width + 1, height + 1, diameter, diameter) };
    if region.0.is_null() {
        return;
    }
    if unsafe { SetWindowRgn(hwnd, Some(region), true) } == 0 {
        let _ = unsafe { DeleteObject(HGDIOBJ(region.0)) };
    }
}

fn client_size(hwnd: HWND) -> Option<(i32, i32)> {
    let mut rect = RECT::default();
    if unsafe { GetClientRect(hwnd, &mut rect) }.is_err() {
        return None;
    }
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    (width >= 8 && height >= 8).then_some((width, height))
}

fn work_area() -> (RECT, u32) {
    unsafe {
        let mut cursor = POINT::default();
        let point = if GetCursorPos(&mut cursor).is_ok() {
            cursor
        } else {
            POINT { x: 0, y: 0 }
        };
        let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
        let mut info = monitor_info();
        if GetMonitorInfoW(monitor, &mut info).as_bool() {
            let mut dpi_x = 96u32;
            let mut dpi_y = 96u32;
            if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y).is_err() {
                dpi_x = 96;
            }
            return (info.rcWork, dpi_x.max(96));
        }
        let width = GetSystemMetrics(SM_CXSCREEN);
        let height = GetSystemMetrics(SM_CYSCREEN);
        (
            RECT {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            },
            96,
        )
    }
}

fn monitor_info() -> MONITORINFO {
    let mut info: MONITORINFO = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    info
}

fn scale(px: i32, dpi: u32) -> i32 {
    px * dpi as i32 / 96
}

unsafe fn hook_loop() {
    let mut message = MSG::default();
    // The low-level hook is delivered on this thread. The queue has to exist before the hook
    // is installed, or keystrokes never arrive.
    let _ = unsafe { PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE) };
    match unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(desktop_stop_proc), None, 0) } {
        Ok(hook) => {
            // The handle is Copy and is not unhooked on drop. Keep the address so it stays obvious.
            HOOK.store(hook.0 as usize, Ordering::Release);
            eprintln!("desktop stop key: Ctrl+Shift+S");
        }
        Err(error) => {
            eprintln!("desktop stop key: {error}");
            return;
        }
    }
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.as_bool() {
        let _ = unsafe { TranslateMessage(&message) };
        unsafe { DispatchMessageW(&message) };
    }
}

unsafe extern "system" fn desktop_stop_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && lparam.0 != 0 {
        let message = wparam.0 as u32;
        let down = message == WM_KEYDOWN || message == WM_SYSKEYDOWN;
        let up = message == WM_KEYUP || message == WM_SYSKEYUP;
        if down || up {
            let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
            let injected = (info.flags.0 & (LLKHF_INJECTED.0 | LLKHF_LOWER_IL_INJECTED.0)) != 0;
            if !injected {
                note_win(info.vkCode, down);
            }
            let win = LEFT_WIN.load(Ordering::Relaxed)
                || RIGHT_WIN.load(Ordering::Relaxed)
                || held(VK_LWIN)
                || held(VK_RWIN);
            if (DESKTOP_ARMED.load(Ordering::Relaxed) || crate::desk_drive::active())
                && is_stop_chord(
                    info.vkCode,
                    win,
                    held(VK_CONTROL),
                    held(VK_MENU),
                    held(VK_SHIFT),
                    injected,
                )
            {
                if down {
                    request_stop();
                }
                return LRESULT(1);
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

fn note_win(vk: u32, down: bool) {
    if vk == u32::from(VK_LWIN.0) {
        LEFT_WIN.store(down, Ordering::Relaxed);
    } else if vk == u32::from(VK_RWIN.0) {
        RIGHT_WIN.store(down, Ordering::Relaxed);
    }
}

/// Ctrl+Shift+S stops the session. Win+S is left alone so it still opens Windows Search.
/// Escape stays with the agent and the app in front.
fn is_stop_chord(vk: u32, win: bool, ctrl: bool, alt: bool, shift: bool, injected: bool) -> bool {
    vk == VK_S && ctrl && shift && !win && !alt && !injected
}

fn held(key: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY) -> bool {
    unsafe { (GetAsyncKeyState(i32::from(key.0)) as u16) & 0x8000 != 0 }
}

fn request_stop() {
    crate::desk_drive::interrupt();
    if STOPPING.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(|| {
        if let Some(app) = APP.get() {
            let _ = crate::automation::agent::stop_desktop(app);
        }
        STOPPING.store(false, Ordering::Release);
    });
}

#[cfg(test)]
mod tests {
    use super::is_stop_chord;

    #[test]
    fn ctrl_shift_s_stops_and_win_s_does_not() {
        assert!(is_stop_chord(0x53, false, true, false, true, false));
        assert!(!is_stop_chord(0x53, true, false, false, false, false));
        assert!(!is_stop_chord(0x53, true, true, false, true, false));
        assert!(!is_stop_chord(0x1B, false, true, false, true, false));
        assert!(!is_stop_chord(0x53, false, true, false, false, false));
        assert!(!is_stop_chord(0x53, false, false, false, true, false));
        assert!(!is_stop_chord(0x53, false, true, true, true, false));
        assert!(!is_stop_chord(0x53, false, true, false, true, true));
    }
}
