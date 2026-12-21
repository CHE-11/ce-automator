//! The computer a session was recorded on, for the report: Windows version, screens, and the
//! version of this app. Nothing that names the person or the machine.

use serde::{Deserialize, Serialize};
use tauri::AppHandle;
use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;
use windows::core::BOOL;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SystemInfo {
    /// For example `Windows 11 Pro 24H2 (build 26100.2605)`.
    pub os: String,
    pub app_version: String,
    pub monitors: Vec<MonitorInfo>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MonitorInfo {
    pub width: i32,
    pub height: i32,
    /// Display scale in percent.
    pub scale: u32,
    pub primary: bool,
}

pub fn collect(app: &AppHandle) -> SystemInfo {
    SystemInfo {
        os: windows_version(),
        app_version: app.package_info().version.to_string(),
        monitors: monitors(),
    }
}

fn windows_version() -> String {
    use winreg::RegKey;
    use winreg::enums::HKEY_LOCAL_MACHINE;
    let Ok(key) = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
    else {
        return "Windows".into();
    };
    let product: String = key
        .get_value("ProductName")
        .unwrap_or_else(|_| "Windows".into());
    let display: String = key.get_value("DisplayVersion").unwrap_or_default();
    let build: String = key.get_value("CurrentBuild").unwrap_or_default();
    let revision: u32 = key.get_value("UBR").unwrap_or(0);
    os_label(&product, &display, &build, revision)
}

/// Windows 11 still says "Windows 10" in `ProductName`; the build number tells them apart.
fn os_label(product: &str, display: &str, build: &str, revision: u32) -> String {
    let number: u32 = build.parse().unwrap_or(0);
    let product = if number >= 22000 {
        product.replacen("Windows 10", "Windows 11", 1)
    } else {
        product.to_string()
    };
    let mut label = product;
    if !display.is_empty() {
        label.push(' ');
        label.push_str(display);
    }
    if !build.is_empty() {
        if revision > 0 {
            label.push_str(&format!(" (build {build}.{revision})"));
        } else {
            label.push_str(&format!(" (build {build})"));
        }
    }
    label
}

fn monitors() -> Vec<MonitorInfo> {
    let mut found: Vec<MonitorInfo> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(collect_monitor),
            LPARAM(&mut found as *mut Vec<MonitorInfo> as isize),
        );
    }
    found.sort_by_key(|monitor| !monitor.primary);
    found
}

unsafe extern "system" fn collect_monitor(
    monitor: HMONITOR,
    _: HDC,
    _: *mut RECT,
    data: LPARAM,
) -> BOOL {
    let found = unsafe { &mut *(data.0 as *mut Vec<MonitorInfo>) };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        if GetMonitorInfoW(monitor, &mut info).as_bool() {
            let mut dpi_x = 96u32;
            let mut dpi_y = 96u32;
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
            found.push(MonitorInfo {
                width: info.rcMonitor.right - info.rcMonitor.left,
                height: info.rcMonitor.bottom - info.rcMonitor.top,
                scale: (dpi_x.max(96) * 100 + 48) / 96,
                primary: info.dwFlags & MONITORINFOF_PRIMARY != 0,
            });
        }
    }
    BOOL(1)
}

#[cfg(test)]
mod tests {
    use super::os_label;

    #[test]
    fn windows_11_is_named_from_its_build() {
        assert_eq!(
            os_label("Windows 10 Pro", "24H2", "26100", 2605),
            "Windows 11 Pro 24H2 (build 26100.2605)"
        );
        assert_eq!(
            os_label("Windows 10 Home", "22H2", "19045", 0),
            "Windows 10 Home 22H2 (build 19045)"
        );
    }
}
