//! The Windows desktop, for a run that Settings and the user have both allowed.
//! Coordinates are pixels of the virtual screen, which can be negative when a monitor
//! sits to the left of the primary one.

use std::mem::size_of;
use std::thread;
use std::time::Duration;

use image::ImageEncoder;
use serde::Serialize;

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSEEVENTF_ABSOLUTE,
    MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN,
    MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput,
    VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GA_ROOT, GetAncestor, GetClassNameW, GetForegroundWindow, GetSystemMetrics,
    GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible,
    SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_RESTORE,
    SetForegroundWindow, ShowWindow, WindowFromPoint,
};
use windows::core::{BOOL, PWSTR};

use crate::automation::driver::{self, Shot};

/// Most top-level windows returned to the picker and the model.
const WINDOW_LIMIT: usize = 80;

/// Where a desktop screenshot sits on the virtual screen.
#[derive(Clone, Debug)]
pub struct ScreenFrame {
    /// Screen pixels per pixel of the image.
    pub scale: f64,
    pub origin_x: f64,
    pub origin_y: f64,
    /// Image size in pixels.
    pub width: f64,
    pub height: f64,
    /// HWND id when the shot is one window. Empty for the whole desktop.
    pub window_id: String,
}

impl Default for ScreenFrame {
    fn default() -> Self {
        Self {
            scale: 1.0,
            origin_x: 0.0,
            origin_y: 0.0,
            width: 0.0,
            height: 0.0,
            window_id: String::new(),
        }
    }
}

/// A JPEG plus the frame that maps its pixels back to the screen.
pub struct Capture {
    pub shot: Shot,
    pub frame: ScreenFrame,
}

/// A visible top-level window.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopWindow {
    /// HWND as a decimal string.
    pub id: String,
    pub title: String,
    pub exe: String,
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    pub minimized: bool,
}

impl DesktopWindow {
    pub fn contains(&self, x: f64, y: f64) -> bool {
        let x = x.round() as i32;
        let y = y.round() as i32;
        x >= self.left
            && y >= self.top
            && x < self.left.saturating_add(self.width)
            && y < self.top.saturating_add(self.height)
    }
}

/// Maps a pixel of the last screenshot to a virtual-screen point.
pub fn image_point(frame: &ScreenFrame, x: f64, y: f64) -> Result<(f64, f64), String> {
    if frame.width <= 0.0 || frame.height <= 0.0 {
        return Err("Call look_screen first.".into());
    }
    if !x.is_finite() || !y.is_finite() || x < 0.0 || y < 0.0 || x > frame.width || y > frame.height
    {
        return Err("That point is outside the screenshot.".into());
    }
    let scale = if frame.scale.is_finite() && frame.scale > 0.0 {
        frame.scale
    } else {
        1.0
    };
    Ok((frame.origin_x + x * scale, frame.origin_y + y * scale))
}

/// A JPEG of the virtual screen, no wider than 1280.
pub fn capture_desktop() -> Result<Capture, String> {
    let origin_x = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
    let origin_y = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
    let width = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
    let height = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) };
    let image = capture_rect(origin_x, origin_y, width, height)?;
    encode(image, origin_x as f64, origin_y as f64, String::new())
}

/// A JPEG of one window's screen rectangle.
pub fn capture_window(window: &DesktopWindow) -> Result<Capture, String> {
    if window.minimized {
        return Err("That window is minimized. Call focus_window first.".into());
    }
    let image = capture_rect(window.left, window.top, window.width, window.height)?;
    encode(
        image,
        window.left as f64,
        window.top as f64,
        window.id.clone(),
    )
}

pub fn click(x: f64, y: f64) -> Result<(), String> {
    click_button(x, y, "left")
}

pub fn click_button(x: f64, y: f64, button: &str) -> Result<(), String> {
    avoid_stop_bar(x, y)?;
    move_to(x, y)?;
    match button {
        "right" => {
            send_mouse(MOUSEEVENTF_RIGHTDOWN, x, y, 0)?;
            send_mouse(MOUSEEVENTF_RIGHTUP, x, y, 0)
        }
        "double" => {
            send_mouse(MOUSEEVENTF_LEFTDOWN, x, y, 0)?;
            send_mouse(MOUSEEVENTF_LEFTUP, x, y, 0)?;
            thread::sleep(Duration::from_millis(40));
            send_mouse(MOUSEEVENTF_LEFTDOWN, x, y, 0)?;
            send_mouse(MOUSEEVENTF_LEFTUP, x, y, 0)
        }
        _ => {
            send_mouse(MOUSEEVENTF_LEFTDOWN, x, y, 0)?;
            send_mouse(MOUSEEVENTF_LEFTUP, x, y, 0)
        }
    }
}

pub fn drag(x: f64, y: f64, to_x: f64, to_y: f64) -> Result<(), String> {
    for step in 0..=8 {
        let t = f64::from(step) / 8.0;
        avoid_stop_bar(x + (to_x - x) * t, y + (to_y - y) * t)?;
    }
    move_to(x, y)?;
    send_mouse(MOUSEEVENTF_LEFTDOWN, x, y, 0)?;
    for step in 1..=8 {
        let t = f64::from(step) / 8.0;
        let at_x = x + (to_x - x) * t;
        let at_y = y + (to_y - y) * t;
        move_to(at_x, at_y)?;
    }
    send_mouse(MOUSEEVENTF_LEFTUP, to_x, to_y, 0)
}

/// `delta` is wheel notches. Positive scrolls up.
pub fn scroll(x: f64, y: f64, delta: i32) -> Result<(), String> {
    let notches = delta.clamp(-10, 10);
    if notches == 0 {
        return Ok(());
    }
    move_to(x, y)?;
    send_mouse(MOUSEEVENTF_WHEEL, x, y, (notches * 120) as u32)
}

pub fn type_text(text: &str) -> Result<(), String> {
    for ch in text.chars() {
        key_char(ch, false)?;
        key_char(ch, true)?;
    }
    Ok(())
}

/// Presses a named key. Modifiers are held for that key only.
pub fn press_key(key: &str, ctrl: bool, alt: bool, shift: bool, win: bool) -> Result<(), String> {
    let (vk, extended) = key_code(key)?;
    let mods = [
        (ctrl, 0x11u16, false),
        (alt, 0x12, false),
        (shift, 0x10, false),
        (win, 0x5B, true),
    ];
    for (on, code, ext) in mods {
        if on {
            send_vk(code, false, ext)?;
        }
    }
    send_vk(vk, false, extended)?;
    send_vk(vk, true, extended)?;
    for (on, code, ext) in mods.into_iter().rev() {
        if on {
            send_vk(code, true, ext)?;
        }
    }
    Ok(())
}

pub fn focus(window: &DesktopWindow) -> Result<(), String> {
    let hwnd = parse_hwnd(&window.id)?;
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
            thread::sleep(Duration::from_millis(120));
        }
    }
    send_vk(0x12, false, false)?;
    let brought = unsafe { SetForegroundWindow(hwnd).as_bool() };
    let _ = send_vk(0x12, true, false);
    let front = unsafe { GetForegroundWindow() };
    if brought || front == hwnd {
        Ok(())
    } else {
        Err("Couldn't bring that window forward.".into())
    }
}

pub fn parse_hwnd(id: &str) -> Result<HWND, String> {
    let value: usize = id
        .trim()
        .parse()
        .map_err(|_| "That window id is not valid.".to_string())?;
    if value == 0 {
        return Err("That window id is not valid.".into());
    }
    let hwnd = HWND(value as *mut core::ffi::c_void);
    if unsafe { IsWindow(Some(hwnd)).as_bool() } {
        Ok(hwnd)
    } else {
        Err("That window is gone.".into())
    }
}

pub fn hwnd_id(hwnd: HWND) -> String {
    (hwnd.0 as usize).to_string()
}

/// Visible titled top-level windows.
pub fn list_windows() -> Vec<DesktopWindow> {
    let mut found = Vec::new();
    unsafe {
        let _ = EnumWindows(
            Some(collect),
            LPARAM(&mut found as *mut Vec<DesktopWindow> as isize),
        );
    }
    found.truncate(WINDOW_LIMIT);
    found
}

/// The top-level window under a screen point. Used while teaching on the desktop.
pub fn window_at(x: i32, y: i32) -> Option<DesktopWindow> {
    let hwnd = unsafe { WindowFromPoint(POINT { x, y }) };
    if hwnd.is_invalid() {
        return None;
    }
    let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
    let hwnd = if root.is_invalid() { hwnd } else { root };
    describe(hwnd)
}

pub fn foreground_window() -> Option<DesktopWindow> {
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_invalid() {
        return None;
    }
    describe(hwnd)
}

pub fn format_window(window: &DesktopWindow) -> String {
    let minimized = if window.minimized { " minimized" } else { "" };
    format!(
        "id={} title=\"{}\" exe={} at {},{} {}x{}{minimized}",
        window.id,
        window.title.replace('"', "'"),
        if window.exe.is_empty() {
            "unknown"
        } else {
            window.exe.as_str()
        },
        window.left,
        window.top,
        window.width,
        window.height,
    )
}

fn encode(
    image: image::RgbaImage,
    origin_x: f64,
    origin_y: f64,
    window_id: String,
) -> Result<Capture, String> {
    let width = image.width();
    let rgb = image::DynamicImage::ImageRgba8(image).into_rgb8();
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 70)
        .write_image(
            rgb.as_raw(),
            rgb.width(),
            rgb.height(),
            image::ExtendedColorType::Rgb8,
        )
        .map_err(|error| error.to_string())?;
    let shot = driver::shrink_jpeg(&bytes, 1280, 70)?;
    let scale = if shot.width == 0 {
        1.0
    } else {
        width as f64 / shot.width as f64
    };
    Ok(Capture {
        frame: ScreenFrame {
            scale,
            origin_x,
            origin_y,
            width: shot.width as f64,
            height: shot.height as f64,
            window_id,
        },
        shot,
    })
}

fn capture_rect(
    origin_x: i32,
    origin_y: i32,
    width: i32,
    height: i32,
) -> Result<image::RgbaImage, String> {
    if width <= 0 || height <= 0 || width > 16_000 || height > 16_000 {
        return Err("No screen to capture.".into());
    }
    unsafe {
        let desktop = GetDC(None);
        if desktop.is_invalid() {
            return Err("Couldn't read the screen.".into());
        }
        let memory = CreateCompatibleDC(Some(desktop));
        let bitmap = CreateCompatibleBitmap(desktop, width, height);
        let previous = SelectObject(memory, bitmap.into());
        let copied = BitBlt(
            memory,
            0,
            0,
            width,
            height,
            Some(desktop),
            origin_x,
            origin_y,
            SRCCOPY,
        );
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0 as u32,
                ..BITMAPINFOHEADER::default()
            },
            bmiColors: [Default::default()],
        };
        let mut pixels = vec![0u8; (width as usize) * (height as usize) * 4];
        let rows = GetDIBits(
            memory,
            bitmap,
            0,
            height as u32,
            Some(pixels.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );
        SelectObject(memory, previous);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(memory);
        ReleaseDC(None, desktop);
        if copied.is_err() || rows == 0 {
            return Err("Couldn't read the screen.".into());
        }
        for pixel in pixels.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        image::RgbaImage::from_raw(width as u32, height as u32, pixels)
            .ok_or_else(|| "Couldn't read the screen.".into())
    }
}

unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> BOOL {
    unsafe {
        let list = &mut *(data.0 as *mut Vec<DesktopWindow>);
        if list.len() >= WINDOW_LIMIT {
            return BOOL(1);
        }
        if let Some(window) = describe(hwnd)
            && keep_window(hwnd, &window)
        {
            list.push(window);
        }
        BOOL(1)
    }
}

fn avoid_stop_bar(x: f64, y: f64) -> Result<(), String> {
    if crate::automation::desktop_hud::covers(x.round() as i32, y.round() as i32) {
        Err("That is the user's stop bar. Don't click it.".into())
    } else {
        Ok(())
    }
}

fn keep_window(hwnd: HWND, window: &DesktopWindow) -> bool {
    if crate::automation::desktop_hud::is_hud(hwnd) || window.title.is_empty() {
        return false;
    }
    if !window.minimized && (window.width < 40 || window.height < 40) {
        return false;
    }
    if !on_virtual_screen(window) {
        return false;
    }
    let class = class_name(hwnd);
    !matches!(class.as_str(), "Progman" | "WorkerW")
}

/// Parked webviews sit far off the virtual screen. They are not windows the user can pick.
fn on_virtual_screen(window: &DesktopWindow) -> bool {
    if window.minimized {
        return true;
    }
    let origin_x = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
    let origin_y = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
    let width = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
    let height = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) };
    intersects_screen(
        window.left,
        window.top,
        window.width,
        window.height,
        origin_x,
        origin_y,
        width,
        height,
    )
}

fn intersects_screen(
    left: i32,
    top: i32,
    width: i32,
    height: i32,
    origin_x: i32,
    origin_y: i32,
    screen_w: i32,
    screen_h: i32,
) -> bool {
    let right = origin_x.saturating_add(screen_w);
    let bottom = origin_y.saturating_add(screen_h);
    left < right
        && top < bottom
        && left.saturating_add(width) > origin_x
        && top.saturating_add(height) > origin_y
}

fn describe(hwnd: HWND) -> Option<DesktopWindow> {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return None;
        }
        if cloaked(hwnd) {
            return None;
        }
        let mut buffer = [0u16; 256];
        let count = GetWindowTextW(hwnd, &mut buffer);
        if count <= 0 {
            return None;
        }
        let title = String::from_utf16_lossy(&buffer[..count as usize]);
        let title = title.trim();
        if title.is_empty() {
            return None;
        }
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return None;
        }
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        let minimized = IsIconic(hwnd).as_bool();
        if (width <= 0 || height <= 0) && !minimized {
            return None;
        }
        Some(DesktopWindow {
            id: hwnd_id(hwnd),
            title: title.to_string(),
            exe: exe_name(hwnd),
            left: rect.left,
            top: rect.top,
            width: width.max(0),
            height: height.max(0),
            minimized,
        })
    }
}

fn cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    let read = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut _,
            size_of::<u32>() as u32,
        )
    };
    read.is_ok() && cloaked != 0
}

fn class_name(hwnd: HWND) -> String {
    let mut buffer = [0u16; 128];
    let count = unsafe { GetClassNameW(hwnd, &mut buffer) };
    if count <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buffer[..count as usize])
}

fn exe_name(hwnd: HWND) -> String {
    unsafe {
        let mut pid = 0u32;
        if GetWindowThreadProcessId(hwnd, Some(&mut pid)) == 0 || pid == 0 {
            return String::new();
        }
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buffer = [0u16; 512];
        let mut size = buffer.len() as u32;
        let name = if QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut size,
        )
        .is_ok()
        {
            let path = String::from_utf16_lossy(&buffer[..size as usize]);
            path.rsplit(['\\', '/']).next().unwrap_or("").to_string()
        } else {
            String::new()
        };
        let _ = CloseHandle(process);
        name
    }
}

pub fn move_to(x: f64, y: f64) -> Result<(), String> {
    send_mouse(MOUSEEVENTF_MOVE, x, y, 0)
}

fn send_mouse(
    flags: windows::Win32::UI::Input::KeyboardAndMouse::MOUSE_EVENT_FLAGS,
    x: f64,
    y: f64,
    data: u32,
) -> Result<(), String> {
    let (dx, dy) = absolute(x, y);
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: data,
                dwFlags: flags | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let sent = unsafe { SendInput(&[input], size_of::<INPUT>() as i32) };
    if sent == 0 {
        Err("The desktop ignored the mouse.".into())
    } else {
        Ok(())
    }
}

fn absolute(x: f64, y: f64) -> (i32, i32) {
    let origin_x = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
    let origin_y = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
    let width = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) }.max(1);
    let height = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) }.max(1);
    let dx = ((x.round() as i32 - origin_x) * 65535) / width;
    let dy = ((y.round() as i32 - origin_y) * 65535) / height;
    (dx.clamp(0, 65535), dy.clamp(0, 65535))
}

fn key_char(ch: char, up: bool) -> Result<(), String> {
    let mut flags = KEYEVENTF_UNICODE;
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0),
                wScan: ch as u16,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    send_input(input)
}

fn send_vk(vk: u16, up: bool, extended: bool) -> Result<(), String> {
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    if extended {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    send_input(input)
}

fn send_input(input: INPUT) -> Result<(), String> {
    let sent = unsafe { SendInput(&[input], size_of::<INPUT>() as i32) };
    if sent == 0 {
        Err("The desktop ignored the keyboard.".into())
    } else {
        Ok(())
    }
}

fn key_code(name: &str) -> Result<(u16, bool), String> {
    let key = name.trim().to_ascii_lowercase();
    let pair = match key.as_str() {
        "enter" | "return" => Some((0x0D, false)),
        "escape" | "esc" => Some((0x1B, false)),
        "tab" => Some((0x09, false)),
        "backspace" => Some((0x08, false)),
        "delete" | "del" => Some((0x2E, true)),
        "left" => Some((0x25, true)),
        "up" => Some((0x26, true)),
        "right" => Some((0x27, true)),
        "down" => Some((0x28, true)),
        "home" => Some((0x24, true)),
        "end" => Some((0x23, true)),
        "pageup" => Some((0x21, true)),
        "pagedown" => Some((0x22, true)),
        "space" => Some((0x20, false)),
        other if other.len() == 1 => {
            let ch = other.chars().next().unwrap_or(' ');
            if ch.is_ascii_alphanumeric() {
                Some((ch.to_ascii_uppercase() as u16, false))
            } else {
                None
            }
        }
        other if other.starts_with('f') && other.len() > 1 => {
            let n: u16 = other[1..].parse().unwrap_or(0);
            if (1..=12).contains(&n) {
                Some((0x6F + n, false))
            } else {
                None
            }
        }
        _ => None,
    };
    pair.ok_or_else(|| {
        format!("Unknown key \"{name}\". Use enter, escape, tab, arrows, or a letter.")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_point_uses_origin_and_scale() {
        let frame = ScreenFrame {
            scale: 2.0,
            origin_x: 100.0,
            origin_y: -40.0,
            width: 10.0,
            height: 8.0,
            window_id: String::new(),
        };
        assert_eq!(image_point(&frame, 3.0, 4.0).unwrap(), (106.0, -32.0));
        assert!(image_point(&frame, 11.0, 1.0).is_err());
        assert!(image_point(&ScreenFrame::default(), 1.0, 1.0).is_err());
    }

    #[test]
    fn named_keys_cover_letters_and_arrows() {
        assert_eq!(key_code("enter").unwrap(), (0x0D, false));
        assert_eq!(key_code("Left").unwrap(), (0x25, true));
        assert_eq!(key_code("a").unwrap(), (b'A' as u16, false));
        assert_eq!(key_code("f5").unwrap(), (0x74, false));
        assert!(key_code("not-a-key").is_err());
    }

    #[test]
    fn offscreen_windows_are_not_on_the_virtual_screen() {
        assert!(!intersects_screen(
            -20011, -20002, 1372, 1363, 0, 0, 1920, 1080
        ));
        assert!(intersects_screen(-100, 10, 400, 300, 0, 0, 1920, 1080));
        assert!(intersects_screen(100, 100, 800, 600, 0, 0, 1920, 1080));
    }
}
