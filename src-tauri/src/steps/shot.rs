//! Screenshots for steps: grab a monitor or a window, save it with a thumbnail, and paint click
//! highlights, step badges, and annotations onto an exported copy. Saved screenshots stay clean,
//! so a step can be renumbered or redacted later.

use std::fs;
use std::path::Path;

use image::ImageEncoder;
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, DEFAULT_CHARSET, DT_CALCRECT, DT_CENTER,
    DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK, DeleteObject, DrawTextW,
    GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
    OUT_DEFAULT_PRECIS, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsIconic};
use windows::core::w;

use crate::screen_capture::{Rect, Surface, virtual_screen};

pub const THUMB_LONG_SIDE: u32 = 480;

/// Screen pixels in BGRA, top-down.
pub struct Shot {
    pub rect: Rect,
    pub bgra: Vec<u8>,
}

impl Shot {
    pub fn width(&self) -> u32 {
        self.rect.width.max(0) as u32
    }

    pub fn height(&self) -> u32 {
        self.rect.height.max(0) as u32
    }
}

/// The whole monitor under a point, taskbar included.
pub fn monitor_rect(x: i32, y: i32) -> Rect {
    unsafe {
        let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(monitor, &mut info).as_bool() {
            crate::screen_capture::rect_of(info.rcMonitor)
        } else {
            virtual_screen()
        }
    }
}

/// The monitor chosen in the start bar, taskbar included. `monitor` is an `HMONITOR`.
pub fn monitor_bounds(monitor: isize) -> Option<Rect> {
    if monitor == 0 {
        return None;
    }
    unsafe {
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(HMONITOR(monitor as *mut core::ffi::c_void), &mut info).as_bool() {
            return None;
        }
        let rect = crate::screen_capture::rect_of(info.rcMonitor);
        (rect.width > 0 && rect.height > 0).then_some(rect)
    }
}

pub fn monitor_contains(monitor: isize, x: i32, y: i32) -> bool {
    monitor_bounds(monitor).is_some_and(|rect| {
        x >= rect.left && y >= rect.top && x < rect.left + rect.width && y < rect.top + rect.height
    })
}

/// The visible frame of a window, without the invisible resize border.
pub fn window_rect(hwnd: isize) -> Option<Rect> {
    let hwnd = HWND(hwnd as *mut core::ffi::c_void);
    unsafe {
        if hwnd.0.is_null() || IsIconic(hwnd).as_bool() {
            return None;
        }
        let mut rect = RECT::default();
        let framed = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut rect as *mut RECT as *mut core::ffi::c_void,
            std::mem::size_of::<RECT>() as u32,
        )
        .is_ok();
        if !framed && GetWindowRect(hwnd, &mut rect).is_err() {
            return None;
        }
        let rect = crate::screen_capture::rect_of(rect);
        (rect.width >= 32 && rect.height >= 32).then_some(rect)
    }
}

/// PrintWindow renders the entire window, including the non-client border.
/// Never substitute desktop pixels if an application cannot be captured.
pub fn grab_window(id: isize) -> Option<Shot> {
    let hwnd = HWND(id as *mut core::ffi::c_void);
    let mut bounds = RECT::default();
    unsafe {
        if hwnd.0.is_null()
            || IsIconic(hwnd).as_bool()
            || windows::Win32::UI::WindowsAndMessaging::IsHungAppWindow(hwnd).as_bool()
        {
            return None;
        }
        GetWindowRect(hwnd, &mut bounds).ok()?;
    }
    let rect = crate::screen_capture::rect_of(bounds);
    if rect.width < 16 || rect.height < 16 {
        return None;
    }
    let mut surface = Surface::new(rect.width, rect.height)?;
    if !surface.render_window(hwnd) {
        return None;
    }
    Some(Shot {
        rect,
        bgra: surface.bytes().to_vec(),
    })
}

/// Copies the part of `rect` that is on a screen.
pub fn grab(rect: Rect) -> Option<Shot> {
    let screen = virtual_screen();
    let left = rect.left.max(screen.left);
    let top = rect.top.max(screen.top);
    let right = (rect.left + rect.width).min(screen.left + screen.width);
    let bottom = (rect.top + rect.height).min(screen.top + screen.height);
    if right - left < 16 || bottom - top < 16 {
        return None;
    }
    let rect = Rect {
        left,
        top,
        width: right - left,
        height: bottom - top,
    };
    let mut surface = Surface::new(rect.width, rect.height)?;
    if !surface.grab(rect.left, rect.top) {
        return None;
    }
    Some(Shot {
        rect,
        bgra: surface.bytes().to_vec(),
    })
}

/// Writes the screenshot and a small JPEG thumbnail beside it.
pub fn save(
    shot: &Shot,
    dir: &Path,
    image_name: &str,
    thumb_name: &str,
    format: &str,
    quality: u8,
) -> Result<(), String> {
    let (width, height) = (shot.width(), shot.height());
    let rgb = bgra_to_rgb(&shot.bgra);
    let bytes = encode(&rgb, width, height, format, quality)?;
    fs::write(dir.join(image_name), bytes)
        .map_err(|error| format!("Couldn't save the screenshot. {error}"))?;
    let thumb = thumbnail(&rgb, width, height)?;
    fs::write(dir.join(thumb_name), thumb)
        .map_err(|error| format!("Couldn't save the thumbnail. {error}"))
}

pub fn thumbnail(rgb: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let picture = image::RgbImage::from_raw(width, height, rgb.to_vec())
        .ok_or("The screenshot is the wrong size.")?;
    let long = width.max(height).max(1);
    let scale = (THUMB_LONG_SIDE as f64 / long as f64).min(1.0);
    let small = image::imageops::thumbnail(
        &picture,
        ((width as f64 * scale).round() as u32).max(1),
        ((height as f64 * scale).round() as u32).max(1),
    );
    encode(small.as_raw(), small.width(), small.height(), "jpeg", 78)
}

pub fn encode(
    rgb: &[u8],
    width: u32,
    height: u32,
    format: &str,
    quality: u8,
) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let written = if format == "jpeg" {
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality.clamp(1, 100))
            .write_image(rgb, width, height, image::ExtendedColorType::Rgb8)
    } else {
        image::codecs::png::PngEncoder::new_with_quality(
            &mut out,
            image::codecs::png::CompressionType::Fast,
            image::codecs::png::FilterType::Adaptive,
        )
        .write_image(rgb, width, height, image::ExtendedColorType::Rgb8)
    };
    written.map_err(|error| format!("Couldn't encode the screenshot. {error}"))?;
    Ok(out)
}

pub fn bgra_to_rgb(bgra: &[u8]) -> Vec<u8> {
    let mut rgb = Vec::with_capacity(bgra.len() / 4 * 3);
    for pixel in bgra.chunks_exact(4) {
        rgb.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
    }
    rgb
}

/// `#rrggbb` as `[r, g, b]`.
pub fn color_of(value: &str, fallback: [u8; 3]) -> [u8; 3] {
    if !super::is_hex_color(value) {
        return fallback;
    }
    let channel = |at: usize| u8::from_str_radix(&value[at..at + 2], 16).unwrap_or(0);
    [channel(1), channel(3), channel(5)]
}

/// A screenshot copy to draw on. Pixel work is done in Rust; text goes through GDI.
pub struct Canvas {
    surface: Surface,
    pub width: i32,
    pub height: i32,
}

impl Canvas {
    pub fn from_rgb(rgb: &[u8], width: u32, height: u32) -> Option<Self> {
        let mut surface = Surface::new(width as i32, height as i32)?;
        let bytes = surface.bytes_mut();
        if rgb.len() < (width * height * 3) as usize {
            return None;
        }
        for (pixel, source) in bytes.chunks_exact_mut(4).zip(rgb.chunks_exact(3)) {
            pixel[0] = source[2];
            pixel[1] = source[1];
            pixel[2] = source[0];
            pixel[3] = 255;
        }
        Some(Self {
            surface,
            width: width as i32,
            height: height as i32,
        })
    }

    pub fn to_rgb(&self) -> Vec<u8> {
        bgra_to_rgb(self.surface.bytes())
    }

    /// Line and ring widths grow with the picture so a 4K screenshot is not drawn with hairlines.
    pub fn scale(&self) -> f32 {
        (self.width.max(self.height) as f32 / 1600.0).max(0.75)
    }

    fn blend(&mut self, x: i32, y: i32, rgb: [u8; 3], alpha: f32) {
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            return;
        }
        let index = ((y * self.width + x) * 4) as usize;
        let pixel = &mut self.surface.bytes_mut()[index..index + 4];
        let alpha = alpha.clamp(0.0, 1.0);
        let mix = |under: u8, over: u8| {
            (under as f32 * (1.0 - alpha) + over as f32 * alpha).round() as u8
        };
        pixel[0] = mix(pixel[0], rgb[2]);
        pixel[1] = mix(pixel[1], rgb[1]);
        pixel[2] = mix(pixel[2], rgb[0]);
        pixel[3] = 255;
    }

    pub fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, rgb: [u8; 3], alpha: f32) {
        self.ring(cx, cy, radius, 0.0, rgb, alpha);
    }

    /// An antialiased ring between two radii. An inner radius of 0 fills the circle.
    pub fn ring(&mut self, cx: f32, cy: f32, outer: f32, inner: f32, rgb: [u8; 3], alpha: f32) {
        let x0 = (cx - outer - 1.0).floor() as i32;
        let x1 = (cx + outer + 1.0).ceil() as i32;
        let y0 = (cy - outer - 1.0).floor() as i32;
        let y1 = (cy + outer + 1.0).ceil() as i32;
        for y in y0.max(0)..=y1.min(self.height - 1) {
            for x in x0.max(0)..=x1.min(self.width - 1) {
                let distance =
                    ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
                let outside = (distance - outer + 0.5).clamp(0.0, 1.0);
                let inside = if inner > 0.0 {
                    (inner - distance + 0.5).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let cover = (1.0 - outside) * (1.0 - inside);
                if cover > 0.0 {
                    self.blend(x, y, rgb, alpha * cover);
                }
            }
        }
    }

    pub fn fill_rect(
        &mut self,
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
        rgb: [u8; 3],
        alpha: f32,
    ) {
        for y in top.max(0)..bottom.min(self.height) {
            for x in left.max(0)..right.min(self.width) {
                self.blend(x, y, rgb, alpha);
            }
        }
    }

    pub fn rect_outline(
        &mut self,
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
        thickness: i32,
        rgb: [u8; 3],
    ) {
        let t = thickness.max(1);
        self.fill_rect(left, top, right, top + t, rgb, 1.0);
        self.fill_rect(left, bottom - t, right, bottom, rgb, 1.0);
        self.fill_rect(left, top, left + t, bottom, rgb, 1.0);
        self.fill_rect(right - t, top, right, bottom, rgb, 1.0);
    }

    /// A round-capped line, stamped as discs along its length.
    pub fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, thickness: f32, rgb: [u8; 3]) {
        let length = ((x1 - x0).powi(2) + (y1 - y0).powi(2)).sqrt();
        let radius = (thickness / 2.0).max(0.75);
        let steps = (length / (radius * 0.5).max(0.5)).ceil().max(1.0) as i32;
        for step in 0..=steps {
            let t = step as f32 / steps as f32;
            self.fill_circle(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t, radius, rgb, 1.0);
        }
    }

    pub fn arrow(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, thickness: f32, rgb: [u8; 3]) {
        self.line(x0, y0, x1, y1, thickness, rgb);
        let angle = (y1 - y0).atan2(x1 - x0);
        let head = (thickness * 5.0).max(14.0);
        for side in [-0.5f32, 0.5] {
            let wing = angle + std::f32::consts::PI + side;
            self.line(
                x1,
                y1,
                x1 + head * wing.cos(),
                y1 + head * wing.sin(),
                thickness,
                rgb,
            );
        }
    }

    /// Big blocks of one color. Unlike a soft blur, text under it cannot be read back.
    pub fn pixelate(&mut self, left: i32, top: i32, right: i32, bottom: i32) {
        let left = left.clamp(0, self.width);
        let right = right.clamp(0, self.width);
        let top = top.clamp(0, self.height);
        let bottom = bottom.clamp(0, self.height);
        let block = ((self.width.max(self.height) as f32 / 90.0).round() as i32).max(10);
        let width = self.width;
        let bytes = self.surface.bytes_mut();
        let mut y = top;
        while y < bottom {
            let mut x = left;
            while x < right {
                let (x2, y2) = ((x + block).min(right), (y + block).min(bottom));
                let mut sum = [0u32; 3];
                let mut count = 0u32;
                for yy in y..y2 {
                    for xx in x..x2 {
                        let index = ((yy * width + xx) * 4) as usize;
                        sum[0] += bytes[index] as u32;
                        sum[1] += bytes[index + 1] as u32;
                        sum[2] += bytes[index + 2] as u32;
                        count += 1;
                    }
                }
                if count > 0 {
                    let average = [sum[0] / count, sum[1] / count, sum[2] / count];
                    for yy in y..y2 {
                        for xx in x..x2 {
                            let index = ((yy * width + xx) * 4) as usize;
                            bytes[index] = average[0] as u8;
                            bytes[index + 1] = average[1] as u8;
                            bytes[index + 2] = average[2] as u8;
                        }
                    }
                }
                x += block;
            }
            y += block;
        }
    }

    /// A filled circle with a number in it, for the step badge.
    pub fn badge(&mut self, cx: f32, cy: f32, radius: f32, number: usize, rgb: [u8; 3]) {
        self.fill_circle(cx, cy + radius * 0.08, radius + 2.0, [0, 0, 0], 0.35);
        self.fill_circle(cx, cy, radius + 1.5, [255, 255, 255], 1.0);
        self.fill_circle(cx, cy, radius - 1.0, rgb, 1.0);
        let text = number.to_string();
        let size = if text.len() > 2 {
            radius * 0.95
        } else {
            radius * 1.2
        };
        let rect = RECT {
            left: (cx - radius) as i32,
            top: (cy - radius) as i32,
            right: (cx + radius) as i32,
            bottom: (cy + radius) as i32,
        };
        self.text(
            &text,
            rect,
            size,
            700,
            [255, 255, 255],
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
    }

    /// A text callout with a dark box behind it, kept inside the picture.
    pub fn label(&mut self, x: i32, y: i32, text: &str, size: f32, rgb: [u8; 3]) {
        if text.trim().is_empty() {
            return;
        }
        let padding = (size * 0.45).round() as i32;
        let max_width = (self.width / 2).max(200);
        let measured = self.measure(text, size, max_width);
        let box_w = measured.0 + padding * 2;
        let box_h = measured.1 + padding * 2;
        let left = x.clamp(0, (self.width - box_w).max(0));
        let top = y.clamp(0, (self.height - box_h).max(0));
        self.fill_rect(left, top, left + box_w, top + box_h, [17, 17, 20], 0.86);
        self.fill_rect(
            left,
            top,
            left + (padding / 3).max(3),
            top + box_h,
            rgb,
            1.0,
        );
        let rect = RECT {
            left: left + padding,
            top: top + padding,
            right: left + box_w - padding + 2,
            bottom: top + box_h - padding + 2,
        };
        self.text(
            text,
            rect,
            size,
            600,
            [250, 250, 250],
            DT_LEFT | DT_WORDBREAK,
        );
    }

    /// A caption band along the bottom edge, for a video frame.
    pub fn banner(&mut self, text: &str, size: f32, accent: [u8; 3]) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        let padding = (size * 0.55).round() as i32;
        let max_width = (self.width - padding * 2).max(40);
        let measured = self.measure(text, size, max_width);
        let height = (measured.1 + padding * 2).clamp(padding * 2, self.height);
        let top = self.height - height;
        self.fill_rect(0, top, self.width, self.height, [17, 17, 20], 0.9);
        let stripe = (size * 0.28).round().max(4.0) as i32;
        self.fill_rect(0, top, stripe, self.height, accent, 1.0);
        let rect = RECT {
            left: padding,
            top: top + padding / 2,
            right: self.width - padding,
            bottom: self.height - padding / 4,
        };
        self.text(
            text,
            rect,
            size,
            600,
            [250, 250, 250],
            DT_LEFT | DT_WORDBREAK,
        );
    }

    fn measure(&self, text: &str, size: f32, max_width: i32) -> (i32, i32) {
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: max_width,
            bottom: 0,
        };
        unsafe {
            let font = font(size, 600);
            let previous = SelectObject(self.surface.dc, font.into());
            DrawTextW(
                self.surface.dc,
                &mut wide,
                &mut rect,
                DT_CALCRECT | DT_LEFT | DT_WORDBREAK | DT_NOPREFIX,
            );
            SelectObject(self.surface.dc, previous);
            let _ = DeleteObject(font.into());
        }
        (rect.right - rect.left, rect.bottom - rect.top)
    }

    fn text(
        &mut self,
        text: &str,
        mut rect: RECT,
        size: f32,
        weight: i32,
        rgb: [u8; 3],
        format: windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT,
    ) {
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let font = font(size, weight);
            let previous = SelectObject(self.surface.dc, font.into());
            SetBkMode(self.surface.dc, TRANSPARENT);
            SetTextColor(
                self.surface.dc,
                COLORREF(rgb[0] as u32 | (rgb[1] as u32) << 8 | (rgb[2] as u32) << 16),
            );
            DrawTextW(self.surface.dc, &mut wide, &mut rect, format | DT_NOPREFIX);
            SelectObject(self.surface.dc, previous);
            let _ = DeleteObject(font.into());
        }
    }
}

fn font(size: f32, weight: i32) -> windows::Win32::Graphics::Gdi::HFONT {
    unsafe {
        CreateFontW(
            -(size.round() as i32).max(8),
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            0,
            w!("Segoe UI"),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{bgra_to_rgb, color_of};

    #[test]
    fn redaction_only_changes_the_selected_pixels_on_the_copy() {
        let original: Vec<_> = (0..400)
            .flat_map(|i| [if i % 2 == 0 { 0u8 } else { 200 }, 20, 30])
            .collect();
        let mut canvas = super::Canvas::from_rgb(&original, 20, 20).unwrap();
        canvas.pixelate(0, 0, 10, 10);
        let copy = canvas.to_rgb();
        assert_eq!(&copy[..6], &[100, 20, 30, 100, 20, 30]);
        assert_eq!(&original[..6], &[0, 20, 30, 200, 20, 30]);
        assert_eq!(&copy[600..], &original[600..]);
    }

    #[test]
    fn colors_parse_or_fall_back() {
        assert_eq!(color_of("#ff8000", [0, 0, 0]), [255, 128, 0]);
        assert_eq!(color_of("orange", [1, 2, 3]), [1, 2, 3]);
    }

    #[test]
    fn bgra_turns_into_rgb() {
        assert_eq!(
            bgra_to_rgb(&[1, 2, 3, 255, 4, 5, 6, 0]),
            vec![3, 2, 1, 6, 5, 4]
        );
    }
}
