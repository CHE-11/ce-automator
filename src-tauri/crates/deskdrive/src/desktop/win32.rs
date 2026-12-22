//! Physical-pixel Win32 desktop. No window handles cross thread boundaries.

pub(crate) mod automation;
pub(crate) mod gdi;
mod input;

use std::{
    io,
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, RECT},
        Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW},
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON},
            WindowsAndMessaging::*,
        },
    },
    core::{PCWSTR, w},
};

use super::*;
use gdi::{Dib, PhysicalPixels};
pub(crate) use input::is_own_input;

pub(crate) const PILL_PROPERTY: PCWSTR = w!("DeskDrive.Pill");
// Back-to-back VK_PACKET bursts drop or repeat characters in Win11 Notepad; 5 ms still fails, 10 ms holds, 15 ms adds margin.
const TEXT_CHAR_GAP: std::time::Duration = std::time::Duration::from_millis(15);

#[derive(Clone)]
pub struct Win32Desktop {
    core: Arc<DesktopCore>,
    display: Arc<std::sync::Mutex<DisplayChoice>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum DisplayChoice {
    #[default]
    Settings,
    All,
    Current,
    Window(isize, u32),
    Area(Rect),
}

const IMAGE_PROPERTY: PCWSTR = w!("DeskDrive.DebugImage");

// egui's immediate viewport callback exposes no native handle. Identify
// the image viewport by its process-specific title on its owning thread.
pub(crate) fn protect_image(title: &str) -> bool {
    let title: Vec<_> = title.encode_utf16().chain([0]).collect();
    unsafe {
        let hwnd = FindWindowW(null(), title.as_ptr());
        let mut pid = 0;
        if hwnd.is_null()
            || GetWindowThreadProcessId(hwnd, &mut pid) == 0
            || pid != std::process::id()
        {
            return false;
        }
        !GetPropW(hwnd, IMAGE_PROPERTY).is_null()
            || (exclude_from_capture(hwnd) && SetPropW(hwnd, IMAGE_PROPERTY, hwnd) != 0)
    }
}

// A capture-excluded window can still receive real input. Never deliver
// DeskDrive clicks or scrolls to the inspector covering a model target.
fn protect_debug_window() -> Result<(), DesktopError> {
    let debug = crate::debug::DEBUG_HWND.load(std::sync::atomic::Ordering::Acquire);
    if debug != 0 {
        let _pixels = PhysicalPixels::enter().map_err(backend)?;
        let mut point = POINT::default();
        unsafe {
            if GetPhysicalCursorPos(&mut point) == 0 {
                return Err(backend(io::Error::last_os_error()));
            }
            let root = GetAncestor(WindowFromPoint(point), GA_ROOT);
            if root as isize == debug || !GetPropW(root, IMAGE_PROPERTY).is_null() {
                return Err(DesktopError::InvalidInput(
                    "Live Debug covers the target. Move the window and retry.".into(),
                ));
            }
        }
    }
    Ok(())
}
fn backend(error: io::Error) -> DesktopError {
    DesktopError::Backend(error.to_string())
}

impl Win32Desktop {
    pub fn new() -> Result<Self, DesktopError> {
        let desktop = Self {
            core: Arc::default(),
            display: Default::default(),
        };
        desktop.monitors()?;
        // Probe the actual input desktop. A service may have display metrics
        // but no permission to read pixels from the interactive session.
        Dib::capture(Rect {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        })
        .map_err(|error| DesktopError::Unavailable(error.to_string()))?;
        Ok(desktop)
    }

    pub(crate) fn choice(&self) -> DisplayChoice {
        *self.display.lock().unwrap()
    }

    pub(crate) fn choose(&self, choice: DisplayChoice) {
        let mut selected = self.display.lock().unwrap();
        *selected = choice;
        self.core.invalidate_scope();
    }

    pub fn reset_capture_choice(&self) {
        self.choose(DisplayChoice::Settings);
    }

    pub(crate) fn preview(&self) -> Option<Rect> {
        let monitors = self.monitors().ok()?;
        let bounds = CoordinateMapper::new(monitors.clone())
            .ok()?
            .bounds(None)
            .ok()?;
        self.capture_bounds(&monitors, bounds).ok()
    }
}

fn rect(raw: RECT) -> Rect {
    Rect {
        x: raw.left,
        y: raw.top,
        width: raw.right.abs_diff(raw.left),
        height: raw.bottom.abs_diff(raw.top),
    }
}

unsafe extern "system" fn collect_monitor(
    monitor: HMONITOR,
    _: HDC,
    _: *mut RECT,
    data: LPARAM,
) -> i32 {
    // EnumDisplayMonitors invokes the callback synchronously.
    unsafe { &mut *(data as *mut Vec<HMONITOR>) }.push(monitor);
    1
}

fn monitor_info(monitor: HMONITOR) -> Result<MonitorInfo, DesktopError> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if unsafe { GetMonitorInfoW(monitor, (&raw mut info).cast()) } == 0 {
        return Err(backend(io::Error::last_os_error()));
    }
    let (mut dpi, mut vertical) = (0, 0);
    let result = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut vertical) };
    if result < 0 || dpi == 0 {
        return Err(DesktopError::Backend(format!(
            "GetDpiForMonitor: {result:#x}"
        )));
    }
    let device = info
        .szDevice
        .split(|&ch| ch == 0)
        .next()
        .unwrap_or_default();
    Ok(MonitorInfo {
        id: String::from_utf16_lossy(device),
        bounds: rect(info.monitorInfo.rcMonitor),
        scale_factor: f64::from(dpi) / 96.0,
        primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
    })
}

pub(crate) fn exclude_from_capture(hwnd: HWND) -> bool {
    let mut actual = WDA_NONE;
    unsafe {
        SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) != 0
            && GetWindowDisplayAffinity(hwnd, &mut actual) != 0
            && actual == WDA_EXCLUDEFROMCAPTURE
    }
}

fn probe_exclusion() -> bool {
    unsafe {
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            w!("STATIC"),
            null(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            null_mut(),
            null_mut(),
            null_mut(),
            null(),
        );
        if hwnd.is_null() {
            return false;
        }
        let excluded = exclude_from_capture(hwnd);
        DestroyWindow(hwnd);
        excluded
    }
}

impl Driver for Win32Desktop {
    fn capture_bounds(&self, monitors: &[MonitorInfo], bounds: Rect) -> Result<Rect, DesktopError> {
        use DisplayChoice::*;
        let _pixels = PhysicalPixels::enter().map_err(backend)?;
        match self.choice() {
            Settings => driver::area(
                self,
                monitors,
                bounds,
                crate::performance::current().map_or(0, |p| p.region),
            ),
            All => Ok(bounds),
            Current => driver::area(self, monitors, bounds, 1),
            Area(rect) => driver::clip(rect, bounds),
            Window(id, pid) => unsafe {
                let hwnd = id as HWND;
                let mut owner = 0;
                let mut raw = RECT::default();
                if GetWindowThreadProcessId(hwnd, &mut owner) == 0
                    || owner != pid
                    || IsWindowVisible(hwnd) == 0
                    || IsIconic(hwnd) != 0
                    || GetWindowRect(hwnd, &mut raw) == 0
                {
                    return Err(DesktopError::Unavailable(
                        "Selected window unavailable".into(),
                    ));
                }
                driver::clip(rect(raw), bounds)
            },
        }
    }

    fn target_current(&self) -> bool {
        match self.choice() {
            DisplayChoice::Window(id, pid) => unsafe {
                let hwnd = GetForegroundWindow();
                let mut owner = 0;
                hwnd as isize == id
                    && GetWindowThreadProcessId(hwnd, &mut owner) != 0
                    && owner == pid
            },
            _ => true,
        }
    }

    const CHECK_CLICK: bool = true;

    fn core(&self) -> &DesktopCore {
        &self.core
    }

    fn monitors(&self) -> Result<Vec<MonitorInfo>, DesktopError> {
        let _pixels = PhysicalPixels::enter().map_err(backend)?;
        let mut handles: Vec<HMONITOR> = Vec::new();
        let ok = unsafe {
            EnumDisplayMonitors(
                null_mut(),
                null(),
                Some(collect_monitor),
                (&raw mut handles) as LPARAM,
            )
        };
        if ok == 0 || handles.is_empty() {
            return Err(DesktopError::Unavailable(format!(
                "EnumDisplayMonitors: {}",
                io::Error::last_os_error()
            )));
        }
        let mut monitors = handles
            .into_iter()
            .map(monitor_info)
            .collect::<Result<Vec<_>, _>>()?;
        // A change in enumeration order alone does not invalidate a frame.
        monitors.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(monitors)
    }

    fn capture(&self, bounds: Rect) -> Result<RgbaImage, DesktopError> {
        Dib::capture(bounds).map_err(backend)
    }

    fn active_window(&self) -> Result<Option<WindowInfo>, DesktopError> {
        let _pixels = PhysicalPixels::enter().map_err(backend)?;
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.is_null() {
                return Ok(None);
            }
            let mut title = vec![0; GetWindowTextLengthW(hwnd) as usize + 1];
            let length = GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32);
            let mut class = [0; 256];
            let class_len = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32);
            let mut bounds = RECT::default();
            Ok(Some(WindowInfo {
                id: format!("{hwnd:p}"),
                title: String::from_utf16_lossy(&title[..length as usize]),
                app: (class_len > 0)
                    .then(|| String::from_utf16_lossy(&class[..class_len as usize])),
                bounds: (GetWindowRect(hwnd, &mut bounds) != 0).then(|| rect(bounds)),
            }))
        }
    }

    fn pointer(&self) -> Result<Option<(i32, i32, bool, bool)>, DesktopError> {
        let mut point = POINT::default();
        unsafe {
            if GetPhysicalCursorPos(&mut point) == 0 {
                return Err(backend(io::Error::last_os_error()));
            }
            Ok(Some((
                point.x,
                point.y,
                GetAsyncKeyState(VK_LBUTTON.into()) < 0,
                GetAsyncKeyState(VK_RBUTTON.into()) < 0,
            )))
        }
    }

    fn move_to(&self, x: i32, y: i32) -> Result<(), DesktopError> {
        input::move_to(x, y)
    }

    fn button(&self, button: MouseButton, pressed: bool) -> Result<(), DesktopError> {
        if pressed {
            protect_debug_window()?;
        }
        input::button(button, pressed)
    }

    fn wheel(&self, delta: i32) -> Result<(), DesktopError> {
        protect_debug_window()?;
        input::wheel(delta)
    }

    fn key(&self, key: &str, pressed: bool) -> Result<(), DesktopError> {
        input::key(key, pressed)
    }

    async fn type_text(&self, text: &str) -> Result<(), DesktopError> {
        for (index, ch) in text.chars().enumerate() {
            if index > 0 {
                tokio::time::sleep(TEXT_CHAR_GAP).await;
            }
            input::type_char(ch)?;
        }
        Ok(())
    }

    fn input_events(&self) -> BoxStream<'static, Result<InputEvent, DesktopError>> {
        input::events()
    }

    fn caps(&self) -> Capabilities {
        Capabilities {
            capture: true,
            capture_exclusion: probe_exclusion(),
            input_injection: true,
            physical_input_monitoring: input::Hooks::install().is_ok(),
        }
    }
}
