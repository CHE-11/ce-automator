//! Windows notification area icon, owned by the HUD thread.

use super::*;
use image::{Rgba, RgbaImage, imageops};
use std::sync::OnceLock;
use windows_sys::Win32::{
    Graphics::Gdi::{CreateBitmap, DeleteObject},
    UI::Shell::{
        NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
        Shell_NotifyIconW,
    },
};

pub(super) fn taskbar_created() -> u32 {
    static MESSAGE: OnceLock<u32> = OnceLock::new();
    *MESSAGE.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) })
}

pub(super) const CALLBACK: u32 = WM_APP + 31;
pub(super) fn menu(hwnd: HWND) {
    unsafe {
        let popup = CreatePopupMenu();
        if popup.is_null() {
            return;
        }
        AppendMenuW(popup, MF_STRING, 1, w!("Open Live Debug"));
        let mut p = POINT::default();
        GetCursorPos(&mut p);
        SetForegroundWindow(hwnd);
        if TrackPopupMenu(
            popup,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            p.x,
            p.y,
            0,
            hwnd,
            null(),
        ) == 1
        {
            crate::debug::LIVE.store(true, std::sync::atomic::Ordering::Release);
        }
        DestroyMenu(popup);
        PostMessageW(hwnd, WM_NULL, 0, 0);
    }
}
const SIZE: i32 = 32;

fn artwork(listening: bool) -> io::Result<RgbaImage> {
    // Take just the triangular mark from the project's horizontal wordmark.
    let logo = image::load_from_memory(include_bytes!("../../../assets/deskdrive-logo-light.png"))
        .map_err(io::Error::other)?;
    let mut mark = logo.crop_imm(20, 26, 148, 148).into_rgba8();
    if listening {
        for (x, y, pixel) in mark.enumerate_pixels_mut() {
            let d = (x as i32 - 113).pow(2) + (y as i32 - 113).pow(2);
            if d <= 34 * 34 {
                *pixel = if d <= 28 * 28 {
                    Rgba([245, 22, 39, 255])
                } else {
                    Rgba([255, 255, 255, 255])
                };
            }
        }
    }
    // Premultiply before downsampling so transparent edges stay smooth.
    for pixel in mark.pixels_mut() {
        let alpha = u16::from(pixel[3]);
        for channel in &mut pixel.0[..3] {
            *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
        }
    }
    Ok(imageops::resize(
        &mark,
        SIZE as u32,
        SIZE as u32,
        imageops::FilterType::Triangle,
    ))
}

struct Icon(HICON);

impl Icon {
    fn new(listening: bool) -> io::Result<Self> {
        let mut pixels = artwork(listening)?;
        for pixel in pixels.pixels_mut() {
            pixel.0.swap(0, 2); // GDI takes BGRA.
        }
        let mask = [0u8; (SIZE * SIZE / 8) as usize];
        // CreateIconIndirect copies both bitmaps. Release the originals even on failure.
        unsafe {
            let color = CreateBitmap(SIZE, SIZE, 1, 32, pixels.as_ptr().cast());
            if color.is_null() {
                return Err(io::Error::last_os_error());
            }
            let mono = CreateBitmap(SIZE, SIZE, 1, 1, mask.as_ptr().cast());
            if mono.is_null() {
                let error = io::Error::last_os_error();
                DeleteObject(color);
                return Err(error);
            }
            let icon = CreateIconIndirect(&ICONINFO {
                fIcon: 1,
                hbmColor: color,
                hbmMask: mono,
                ..Default::default()
            });
            let error = icon.is_null().then(io::Error::last_os_error);
            DeleteObject(color);
            DeleteObject(mono);
            match error {
                Some(error) => Err(error),
                None => Ok(Self(icon)),
            }
        }
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        unsafe { DestroyIcon(self.0) };
    }
}

#[derive(Default)]
pub(super) struct Tray {
    status: Option<&'static str>,
    data: NOTIFYICONDATAW,
    icons: [Option<Icon>; 2],
}

impl Tray {
    pub(super) fn update(&mut self, hwnd: HWND, state: &PillState) {
        if *state == PillState::Terminated {
            self.remove();
            return;
        }
        if self.status == Some(state.status()) {
            return;
        }
        let listening = *state == PillState::Listening;
        let slot = &mut self.icons[usize::from(listening)];
        if slot.is_none() {
            match Icon::new(listening) {
                Ok(icon) => *slot = Some(icon),
                Err(error) => {
                    tracing::warn!(%error, "Cannot create DeskDrive tray icon");
                    return;
                }
            }
        }
        let mut tip = [0; 128];
        let tooltip = format!("DeskDrive — {}", state.status());
        for (unit, ch) in tip.iter_mut().zip(tooltip.encode_utf16()) {
            *unit = ch;
        }
        self.data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_TIP | NIF_MESSAGE,
            uCallbackMessage: CALLBACK,
            hIcon: slot.as_ref().unwrap().0,
            szTip: tip,
            ..Default::default()
        };
        let operation = if self.status.is_some() {
            NIM_MODIFY
        } else {
            NIM_ADD
        };
        if unsafe { Shell_NotifyIconW(operation, &self.data) } != 0 {
            self.status = Some(state.status());
        } else {
            self.remove();
            tracing::warn!("Cannot update DeskDrive tray icon");
        }
    }

    fn remove(&mut self) {
        if self.status.take().is_some() {
            unsafe { Shell_NotifyIconW(NIM_DELETE, &self.data) };
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.remove();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires an interactive Windows notification area"]
    fn tray_tracks_session_without_starting_audio() {
        let mut windows = Windows::new().unwrap();
        windows.update_tray(&PillState::Ready);
        let normal = windows.tray.data.hIcon;
        assert_eq!(windows.tray.status, Some(PillState::Ready.status()));
        windows.update_tray(&PillState::Listening);
        let listening = windows.tray.data.hIcon;
        assert_ne!(normal, listening);
        assert_eq!(windows.tray.status, Some(PillState::Listening.status()));
        for state in [PillState::Running, PillState::Paused] {
            windows.update_tray(&state);
            let current = windows.tray.data.hIcon;
            assert_eq!(normal, current);
            assert_eq!(windows.tray.status, Some(state.status()));
        }
        windows.update_tray(&PillState::Terminated);
        assert!(windows.tray.status.is_none());
    }

    #[test]
    fn listening_badge_is_red_and_preserves_the_logo() {
        let idle = artwork(false).unwrap();
        let active = artwork(true).unwrap();
        assert_eq!(active.get_pixel(24, 24).0, [245, 22, 39, 255]);
        assert_ne!(idle.get_pixel(24, 24), active.get_pixel(24, 24));
        assert_eq!(idle.get_pixel(16, 16), active.get_pixel(16, 16));
        assert_eq!(idle.get_pixel(16, 16)[3], 255);
        assert_eq!(active.get_pixel(0, 0)[3], 0);
        for listening in [true, false] {
            Icon::new(listening).unwrap();
        }
    }
}
