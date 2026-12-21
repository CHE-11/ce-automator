use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use base64::Engine;
use image::codecs::jpeg::JpegEncoder;
use image::{ExtendedColorType, ImageEncoder, ImageFormat};
use tauri::AppHandle;

use crate::{tabs, webview2};

/// Fits a 16:10 card on a high-density display. The switcher draws each card at about 180 CSS pixels.
const WIDTH: u32 = 960;
const HEIGHT: u32 = 600;
const JPEG_QUALITY: u8 = 90;
const FAILURE: &str = "Couldn't capture the tab.";

/// JPEG data URLs by tab id. Kept in memory only.
fn cache() -> &'static Mutex<HashMap<u32, String>> {
    static CACHE: OnceLock<Mutex<HashMap<u32, String>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn get(id: u32) -> Option<String> {
    cache().lock().expect("thumbnails").get(&id).cloned()
}

pub fn forget(id: u32) {
    pending().lock().expect("thumbnail queue").ids.retain(|item| *item != id);
    cache().lock().expect("thumbnails").remove(&id);
}

/// Captures what the tab draws now. Waits on the main thread, so call it from a worker thread.
pub fn capture(app: &AppHandle, id: u32) -> Option<String> {
    if !tabs::capturable(app, id) {
        return None;
    }
    let webview = tabs::page_view(app, id)?;
    let params = serde_json::json!({
        "format": "jpeg",
        "quality": JPEG_QUALITY,
        "fromSurface": true,
    })
    .to_string();
    let response = webview2::call_cdp_json(
        &webview,
        "Page.captureScreenshot",
        &params,
        Duration::from_secs(2),
        FAILURE,
    )
    .ok()?;
    let data = response.get("data")?.as_str()?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .ok()?;
    let url = shrink(&bytes)?;
    // Navigation, sleep and closing can all race the screenshot and JPEG resize.
    if !tabs::capturable(app, id) {
        return None;
    }
    cache().lock().expect("thumbnails").insert(id, url.clone());
    Some(url)
}

/// JPEG bytes from the page, kept sharp enough for the tab switcher, as a data URL.
fn shrink(bytes: &[u8]) -> Option<String> {
    let image = image::load_from_memory_with_format(bytes, ImageFormat::Jpeg).ok()?;
    let small = if image.width() <= WIDTH && image.height() <= HEIGHT {
        image.to_rgb8()
    } else {
        image
            .resize(WIDTH, HEIGHT, image::imageops::FilterType::Lanczos3)
            .to_rgb8()
    };
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY)
        .write_image(
            small.as_raw(),
            small.width(),
            small.height(),
            ExtendedColorType::Rgb8,
        )
        .ok()?;
    Some(format!(
        "data:image/jpeg;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(out)
    ))
}

const CAPTURE_DELAY: Duration = Duration::from_millis(250);

#[derive(Default)]
struct Pending {
    ids: VecDeque<u32>,
    running: bool,
    last_request: Option<Instant>,
}

impl Pending {
    fn enqueue(&mut self, id: u32) -> bool {
        self.last_request = Some(Instant::now());
        self.ids.retain(|item| *item != id);
        self.ids.push_front(id);
        // Older entries can still be captured on demand when the switcher opens.
        self.ids.truncate(8);
        !std::mem::replace(&mut self.running, true)
    }

    fn remaining_delay(&self, now: Instant) -> Duration {
        self.last_request.map_or(Duration::ZERO, |last| {
            CAPTURE_DELAY.saturating_sub(now.saturating_duration_since(last))
        })
    }

    fn next(&mut self) -> Option<u32> {
        let id = self.ids.pop_front();
        self.running = id.is_some();
        id
    }
}

fn pending() -> &'static Mutex<Pending> {
    static PENDING: OnceLock<Mutex<Pending>> = OnceLock::new();
    PENDING.get_or_init(Mutex::default)
}

/// Limit speculative screenshots to one worker. Wait for the switch to settle
/// before asking the compositor for pixels or starting an expensive resize.
pub fn capture_later(app: &AppHandle, id: u32) {
    if !pending().lock().expect("thumbnail queue").enqueue(id) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || loop {
        let mut queue = pending().lock().expect("thumbnail queue");
        let delay = queue.remaining_delay(Instant::now());
        if !delay.is_zero() {
            drop(queue);
            std::thread::sleep(delay);
            continue;
        }
        let Some(id) = queue.next() else {
            break;
        };
        drop(queue);
        capture(&app, id);
        std::thread::sleep(CAPTURE_DELAY);
    });
}

/// A fresh capture when the tab can draw one, otherwise the last one taken.
pub fn thumbnail(app: &AppHandle, id: u32) -> Option<String> {
    capture(app, id).or_else(|| get(id))
}

#[cfg(test)]
mod tests {
    use super::shrink;
    #[test]
    fn rapid_switches_share_a_bounded_worker_and_keep_recent_tabs() {
        let mut pending = super::Pending::default();
        assert!(pending.enqueue(1));
        for id in 2..=20 {
            assert!(!pending.enqueue(id));
        }
        assert!(!pending.enqueue(17));
        let last = pending.last_request.unwrap();
        assert_eq!(pending.remaining_delay(last), super::CAPTURE_DELAY);
        assert!(pending.remaining_delay(last + super::CAPTURE_DELAY).is_zero());
        assert_eq!(pending.ids.len(), 8);
        assert_eq!(pending.next(), Some(17));
        assert_eq!(pending.next(), Some(20));
        while pending.next().is_some() {}
        assert!(pending.enqueue(21));
    }
    use base64::Engine;
    use image::{ImageFormat, RgbImage};
    use std::io::Cursor;

    #[test]
    fn a_large_capture_shrinks_to_a_jpeg_data_url() {
        let mut bytes = Vec::new();
        RgbImage::new(1600, 900)
            .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Jpeg)
            .expect("encode");
        let image = decode(&shrink(&bytes).expect("thumbnail"));
        assert_eq!((image.width(), image.height()), (960, 540));
    }

    #[test]
    fn a_small_capture_is_not_enlarged() {
        let mut bytes = Vec::new();
        RgbImage::new(200, 120)
            .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Jpeg)
            .expect("encode");
        let image = decode(&shrink(&bytes).expect("thumbnail"));
        assert_eq!((image.width(), image.height()), (200, 120));
    }

    fn decode(url: &str) -> image::DynamicImage {
        assert!(url.starts_with("data:image/jpeg;base64,"));
        let encoded = url.split_once(',').expect("comma").1;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .expect("decode");
        image::load_from_memory_with_format(&bytes, ImageFormat::Jpeg).expect("jpeg")
    }
}
