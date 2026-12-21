//! An MP4 of the recording. Each step stays on screen for as long as it did while recording,
//! with its highlights and annotations drawn on, and a caption underneath.

use std::path::Path;

use super::describe::{self, Summary};
use super::encode::{SLIDE_FPS, SLIDE_HNS, Writer};
use super::export::{self, ExportRequest, Painted};
use super::library::{self, Session, Step};
use super::output_size;
use super::shot::{self, Canvas};

pub fn write(
    path: &Path,
    session: &Session,
    summary: &Summary,
    title: &str,
    request: &ExportRequest,
) -> Result<(), String> {
    if session.steps.is_empty() {
        return Err("This session has no steps to put in a video.".into());
    }
    let encoded = encode(path, session, summary, title, request);
    if encoded.is_err() {
        let _ = std::fs::remove_file(path);
    }
    encoded
}

fn encode(
    path: &Path,
    session: &Session,
    summary: &Summary,
    title: &str,
    request: &ExportRequest,
) -> Result<(), String> {
    let dir = library::session_dir(&session.id)?;
    let color = shot::color_of(&session.highlight_color, [249, 115, 22]);
    let mut width = 1280u32;
    let mut height = 720u32;
    for step in &session.steps {
        if step.width > 16 && step.height > 16 {
            width = width.max(step.width);
            height = height.max(step.height);
        }
    }
    let (width, height) = output_size(width, height, 1920);
    let writer = Writer::open_silent(path, width, height)
        .map_err(|error| format!("Couldn't export the video. {error}"))?;
    let (width, height) = writer.size();
    let mut time = 0i64;
    let intro = format!(
        "{}\n{} {} · {}",
        clip(title, 180),
        summary.step_count,
        if summary.step_count == 1 {
            "step"
        } else {
            "steps"
        },
        describe::duration(summary.duration_ms)
    );
    emit(
        &writer,
        &frame(None, &intro, width, height, color)?,
        1_600,
        &mut time,
    )?;
    for (index, step) in session.steps.iter().enumerate() {
        let painted = export::paint(&dir, step, index + 1, color, request.highlight);
        let caption = caption(step, index + 1, request.notes);
        let next = session.steps.get(index + 1).map(|step| step.at);
        emit(
            &writer,
            &frame(painted.as_ref(), &caption, width, height, color)?,
            hold_ms(step.at, next),
            &mut time,
        )?;
    }
    if let Some(system) = session.system.as_ref() {
        emit(
            &writer,
            &frame(None, &system_line(system), width, height, color)?,
            2_000,
            &mut time,
        )?;
    }
    writer
        .finish()
        .map_err(|error| format!("Couldn't export the video. {error}"))
}

fn emit(writer: &Writer, frame: &[u8], ms: u64, time: &mut i64) -> Result<(), String> {
    let count = samples(ms);
    for _ in 0..count {
        writer
            .video(frame, *time, SLIDE_HNS)
            .map_err(|error| format!("Couldn't export the video. {error}"))?;
        *time += SLIDE_HNS;
    }
    Ok(())
}

/// How long a step stays up: the gap until the next step, long enough to read and not so long
/// that a pause becomes a frozen minute.
fn hold_ms(at: u64, next: Option<u64>) -> u64 {
    let end = next.unwrap_or(at.saturating_add(2_500));
    end.saturating_sub(at).clamp(800, 8_000)
}

fn samples(ms: u64) -> i64 {
    ((ms.saturating_mul(u64::from(SLIDE_FPS)) + 999) / 1_000).max(1) as i64
}

fn caption(step: &Step, number: usize, notes: bool) -> String {
    let mut text = format!(
        "{number}. {}  ·  {}",
        clip(&step.description, 220),
        clock(step.at)
    );
    if notes {
        let note = step.note.trim();
        if !note.is_empty() {
            text.push('\n');
            text.push_str(&clip(note, 180));
        }
    }
    text
}

fn system_line(system: &super::system::SystemInfo) -> String {
    let mut text = if system.os.is_empty() {
        "Recorded on this computer".to_string()
    } else {
        format!("Recorded on {}", system.os)
    };
    if !system.monitors.is_empty() {
        let screens = system
            .monitors
            .iter()
            .map(|monitor| format!("{}×{}", monitor.width, monitor.height))
            .collect::<Vec<_>>()
            .join(", ");
        text.push_str(" · ");
        text.push_str(&screens);
    }
    text
}

fn clock(ms: u64) -> String {
    let seconds = ms / 1000;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

fn clip(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        return flat;
    }
    let mut end = flat.chars().take(max.saturating_sub(1)).collect::<String>();
    end.push('…');
    end
}

fn frame(
    image: Option<&Painted>,
    caption: &str,
    width: u32,
    height: u32,
    accent: [u8; 3],
) -> Result<Vec<u8>, String> {
    let pixels = (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(3);
    let mut rgb = Vec::with_capacity(pixels);
    for _ in 0..width.saturating_mul(height) {
        rgb.extend_from_slice(&[0x18, 0x18, 0x1b]);
    }
    let band = ((height as f32) * 0.16).clamp(88.0, 180.0) as u32;
    let area_h = height.saturating_sub(band).max(1);
    if let Some(image) = image.filter(|image| image.width > 1 && image.height > 1) {
        let (fitted, fit_w, fit_h) = fit(&image.rgb, image.width, image.height, width, area_h);
        blit(
            &mut rgb,
            width,
            &fitted,
            fit_w,
            fit_h,
            width.saturating_sub(fit_w) / 2,
            area_h.saturating_sub(fit_h) / 2,
        );
    }
    let mut canvas =
        Canvas::from_rgb(&rgb, width, height).ok_or("Couldn't draw the video frame.")?;
    let size = (height as f32 / 42.0).clamp(18.0, 32.0);
    canvas.banner(caption, size, accent);
    Ok(rgb_to_bgra(&canvas.to_rgb()))
}

fn fit(rgb: &[u8], width: u32, height: u32, max_w: u32, max_h: u32) -> (Vec<u8>, u32, u32) {
    let needed = (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(3);
    if width == 0 || height == 0 || max_w == 0 || max_h == 0 || rgb.len() < needed {
        return (Vec::new(), 0, 0);
    }
    let scale = (f64::from(max_w) / f64::from(width)).min(f64::from(max_h) / f64::from(height));
    let fit_w = ((f64::from(width) * scale).round() as u32).clamp(1, max_w);
    let fit_h = ((f64::from(height) * scale).round() as u32).clamp(1, max_h);
    if fit_w == width && fit_h == height {
        return (rgb[..needed].to_vec(), width, height);
    }
    let Some(image) = image::RgbImage::from_raw(width, height, rgb[..needed].to_vec()) else {
        return (Vec::new(), 0, 0);
    };
    let scaled =
        image::imageops::resize(&image, fit_w, fit_h, image::imageops::FilterType::Triangle);
    let (out_w, out_h) = (scaled.width(), scaled.height());
    (scaled.into_raw(), out_w, out_h)
}

fn blit(dest: &mut [u8], dest_w: u32, src: &[u8], src_w: u32, src_h: u32, x: u32, y: u32) {
    if src_w == 0 || src_h == 0 {
        return;
    }
    let row = (src_w as usize).saturating_mul(3);
    for line in 0..src_h {
        let src_at = (line as usize).saturating_mul(row);
        let dest_at = (((y + line) as usize) * (dest_w as usize) + x as usize).saturating_mul(3);
        if src_at + row <= src.len() && dest_at + row <= dest.len() {
            dest[dest_at..dest_at + row].copy_from_slice(&src[src_at..src_at + row]);
        }
    }
}

fn rgb_to_bgra(rgb: &[u8]) -> Vec<u8> {
    let mut bgra = Vec::with_capacity(rgb.len() / 3 * 4);
    for pixel in rgb.chunks_exact(3) {
        bgra.extend_from_slice(&[pixel[2], pixel[1], pixel[0], 255]);
    }
    bgra
}

#[cfg(test)]
mod tests {
    use super::{hold_ms, samples};

    #[test]
    fn a_step_stays_up_for_the_gap_until_the_next_one() {
        assert_eq!(hold_ms(1_000, Some(2_500)), 1_500);
        assert_eq!(hold_ms(1_000, Some(1_100)), 800);
        assert_eq!(hold_ms(0, Some(30_000)), 8_000);
        assert_eq!(hold_ms(4_000, None), 2_500);
    }

    #[test]
    fn each_second_of_hold_is_four_frames() {
        assert_eq!(samples(1_000), 4);
        assert_eq!(samples(800), 4);
    }
}
