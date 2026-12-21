//! The floating controls for a steps recording: one always-on-top window at the top of the
//! screen the pointer is on. It is left out of screen capture, so screenshots never show it.

use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowDisplayAffinity, SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE,
};

pub const CONTROLS: &str = "steps-controls";

fn logical_size(mode: &str) -> (f64, f64) {
    match mode {
        "comment" => (440.0, 156.0),
        "hidden" => (176.0, 48.0),
        _ => (440.0, 56.0),
    }
}

pub fn open(app: &AppHandle) -> Result<(), String> {
    close(app);
    let builder = tauri::WebviewWindowBuilder::new(
        app,
        CONTROLS,
        WebviewUrl::External(crate::paths::internal_url(app, CONTROLS)),
    )
    .title("Steps Recorder")
    .inner_size(440.0, 56.0)
    .decorations(false)
    .shadow(false)
    .skip_taskbar(true)
    .resizable(false)
    .focused(false)
    .visible(false)
    .always_on_top(true)
    .transparent(true);
    #[cfg(all(windows, debug_assertions))]
    let builder = match crate::paths::dev_window_data_directory(CONTROLS) {
        Some(dir) => builder.data_directory(dir),
        None => builder,
    };
    let window = builder.build().map_err(|error| error.to_string())?;
    place(&window, "pill");
    exclude(&window)?;
    window.show().map_err(|e| e.to_string())?;
    let mut affinity = 0;
    let raw = window.hwnd().map_err(|error| error.to_string())?;
    unsafe { GetWindowDisplayAffinity(HWND(raw.0), &mut affinity) }
        .map_err(|error| format!("Could not check screenshot exclusion: {error}"))?;
    if affinity != WDA_EXCLUDEFROMCAPTURE.0 {
        return Err("Windows did not exclude the recording controls from capture.".into());
    }
    Ok(())
}

pub fn close(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(CONTROLS) {
        let _ = window.destroy();
    }
}

/// Grows the bar to hold the comment box, keeping its top edge where it is.
pub fn set_mode(app: &AppHandle, mode: &str) -> Result<(), String> {
    let Some(window) = app.get_webview_window(CONTROLS) else {
        return Ok(());
    };
    let scale = window.scale_factor().unwrap_or(1.0);
    let (logical_w, logical_h) = logical_size(mode);
    let width = (logical_w * scale).round().max(1.0) as u32;
    let height = (logical_h * scale).round().max(1.0) as u32;
    let outer = window.outer_position().map_err(|error| error.to_string())?;
    let outer_size = window.outer_size().map_err(|error| error.to_string())?;
    let x = outer.x + (outer_size.width as i32 - width as i32) / 2;
    let _ = window.set_position(PhysicalPosition::new(x, outer.y));
    let _ = window.set_size(PhysicalSize::new(width, height));
    if mode == "comment" {
        let _ = window.set_focus();
    }
    Ok(())
}

fn place(window: &WebviewWindow, mode: &str) {
    let (x, y) = crate::screen_capture::cursor();
    let work = unsafe {
        let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(monitor, &mut info);
        info.rcWork
    };
    // The new window can still report the scale of its original monitor.
    let scale = window
        .monitor_from_point(x as f64, y as f64)
        .ok()
        .flatten()
        .map(|monitor| monitor.scale_factor())
        .unwrap_or(1.0);
    let (logical_w, logical_h) = logical_size(mode);
    let width = (logical_w * scale).round() as i32;
    let height = (logical_h * scale).round() as i32;
    let left = work.left + ((work.right - work.left) - width) / 2;
    let top = work.top + (12.0 * scale).round() as i32;
    let _ = window.set_position(PhysicalPosition::new(left, top));
    let _ = window.set_size(PhysicalSize::new(width.max(1) as u32, height.max(1) as u32));
}

fn exclude(window: &WebviewWindow) -> Result<(), String> {
    let raw = window.hwnd().map_err(|error| error.to_string())?;
    unsafe { SetWindowDisplayAffinity(HWND(raw.0), WDA_EXCLUDEFROMCAPTURE) }
        .map_err(|error| format!("Could not exclude recording controls from screenshots: {error}"))
}
