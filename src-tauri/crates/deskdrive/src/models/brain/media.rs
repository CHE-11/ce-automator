use std::sync::Arc;

use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, RgbaImage, codecs::jpeg::JpegEncoder, imageops::FilterType};
use serde_json::{Value, json};

use super::displays::Display;
use crate::{control::ResultMsg, models::ModelError};

/// Per-stream reuse only. A different capture, even at the same size,
/// invalidates the entry. Never extend the lifetime of raw screen pixels.
#[derive(Default)]
pub struct Encoder(std::sync::Mutex<Option<Cached>>);
struct Cached {
    source: std::sync::Weak<RgbaImage>,
    limit: u32,
    images: Vec<(Option<Display>, String)>,
}
impl Encoder {
    pub async fn images(
        &self,
        frame: Arc<RgbaImage>,
        displays: &[Display],
        limit: u32,
    ) -> Result<Vec<String>, ModelError> {
        if displays.is_empty() {
            return Ok(vec![self.encode(frame, limit, None).await?]);
        }
        // Bound working memory to one monitor's RGB buffer at a time.
        let mut images = Vec::with_capacity(displays.len());
        for &display in displays {
            images.push(self.encode(frame.clone(), limit, Some(display)).await?);
        }
        Ok(images)
    }

    pub async fn encode(
        &self,
        frame: Arc<RgbaImage>,
        default_limit: u32,
        display: Option<Display>,
    ) -> Result<String, ModelError> {
        let start = std::time::Instant::now();
        let prefs = crate::performance::current();
        let limit = match prefs.map(|p| p.resolution) {
            Some(0) => u32::MAX,
            Some(n @ (768 | 1024 | 1536)) => u32::from(n),
            _ => default_limit,
        };
        let reuse = prefs.is_none_or(|p| p.reuse);
        let source = Arc::downgrade(&frame);
        if reuse
            && let Some(hit) = self.0.lock().unwrap().as_ref()
            && hit.limit == limit
            && hit.source.ptr_eq(&source)
            && let Some((_, cached)) = hit.images.iter().find(|(key, _)| *key == display)
        {
            let data = cached.clone();
            crate::debug::time("Reused JPEG", start.elapsed());
            return Ok(data);
        }
        let data = jpeg(frame, limit, display).await?;
        crate::debug::time("Encode JPEG", start.elapsed());
        if reuse && source.strong_count() > 0 {
            let mut cache = self.0.lock().unwrap();
            if let Some(hit) = cache.as_mut()
                && hit.limit == limit
                && hit.source.ptr_eq(&source)
            {
                hit.images.push((display, data.clone()));
            } else {
                *cache = Some(Cached {
                    source,
                    limit,
                    images: vec![(display, data.clone())],
                });
            }
        }
        Ok(data)
    }
}
// For exact 2:1 reductions each output pixel covers four source pixels.
// Average those directly into JPEG's RGB layout, avoiding a full-frame
// clone and the floating-point intermediate of the general resampler.
fn half_rgb(frame: &RgbaImage) -> image::RgbImage {
    let stride = frame.width() as usize * 4;
    let mut out = image::RgbImage::new(frame.width() / 2, frame.height() / 2);
    let mut dst = out.as_chunks_mut::<3>().0.iter_mut();
    for rows in frame.chunks_exact(stride * 2) {
        let (top, bottom) = rows.split_at(stride);
        for (a, b) in top.as_chunks::<8>().0.iter().zip(bottom.as_chunks::<8>().0) {
            let pixel = dst.next().unwrap();
            for c in 0..3 {
                let top = u16::from(a[c]) + u16::from(a[c + 4]);
                let bottom = u16::from(b[c]) + u16::from(b[c + 4]);
                pixel[c] = ((top + bottom + 2) / 4) as u8;
            }
        }
    }
    out
}

#[test]
fn half_size_preserves_rows_and_averages_rgb_without_alpha() {
    let frame = RgbaImage::from_fn(4, 4, |x, y| {
        image::Rgba([(x * 50) as u8, (y * 30) as u8, 120, x as u8])
    });
    let out = half_rgb(&frame);
    assert_eq!(out.dimensions(), (2, 2));
    assert_eq!(out.get_pixel(0, 0).0, [25, 15, 120]);
    assert_eq!(out.get_pixel(1, 1).0, [125, 75, 120]);
}

/// Encode off the async executor, preserving aspect ratio without upscaling.
pub(crate) async fn jpeg(
    frame: Arc<RgbaImage>,
    limit: u32,
    display: Option<Display>,
) -> Result<String, ModelError> {
    tokio::task::spawn_blocking(move || {
        if frame.width() == 0 || frame.height() == 0 {
            return Err(ModelError::Protocol("Empty screen capture".into()));
        }
        let edge = frame.width().max(frame.height());
        let rgb = if let Some(d) = display {
            let mut rgb = d.crop_rgb(&frame);
            if rgb.width().max(rgb.height()) > limit {
                rgb = DynamicImage::ImageRgb8(rgb)
                    .resize(limit, limit, FilterType::Triangle)
                    .into_rgb8();
            }
            d.mark(&mut rgb);
            rgb
        } else if edge == limit.saturating_mul(2)
            && frame.width().is_multiple_of(2)
            && frame.height().is_multiple_of(2)
        {
            half_rgb(&frame)
        } else {
            let image = DynamicImage::ImageRgba8(Arc::unwrap_or_clone(frame));
            if edge > limit {
                image.resize(limit, limit, FilterType::Triangle).into_rgb8()
            } else {
                image.into_rgb8()
            }
        };
        let mut bytes = Vec::new();
        JpegEncoder::new_with_quality(&mut bytes, 85)
            .encode_image(&rgb)
            .map_err(|_| ModelError::Protocol("Cannot encode screen capture".into()))?;
        Ok(STANDARD.encode(bytes))
    })
    .await
    .map_err(|_| ModelError::Unavailable("Image encoder".into()))?
}

#[cfg(test)]
#[tokio::test]
async fn repeated_frame_cost() {
    let frame = Arc::new(RgbaImage::from_fn(800, 450, |x, y| {
        image::Rgba([x as u8, y as u8, 80, 255])
    }));
    let cache = Encoder::default();
    let mut hits = vec![];
    let mut times = vec![];
    let mut last = None;
    for _ in 0..7 {
        let start = std::time::Instant::now();
        let encoded = jpeg(frame.clone(), 512, None).await.unwrap();
        times.push(start.elapsed().as_micros());
        let start = std::time::Instant::now();
        let cached = cache.encode(frame.clone(), 512, None).await.unwrap();
        hits.push(start.elapsed().as_micros());
        assert_eq!(cached, encoded);
        if let Some(previous) = last {
            assert_eq!(previous, encoded);
        }
        last = Some(encoded);
    }
    hits.sort_unstable();
    use std::io::Write;
    let _ = writeln!(
        std::io::stderr(),
        "JPEG reuse median {} us, p95 {} us",
        hits[3],
        hits[6]
    );
    let small = cache.encode(frame.clone(), 256, None).await.unwrap();
    assert_ne!(small, last.unwrap());
    assert_ne!(
        cache
            .encode(Arc::new(RgbaImage::new(800, 450)), 256, None)
            .await
            .unwrap(),
        small
    );
    times.sort_unstable();
    let _ = writeln!(
        std::io::stderr(),
        "Repeated 800x450 to 512 JPEG median {} us, p95 {} us",
        times[3],
        times[6]
    );
}

pub fn tool_result(result: ResultMsg) -> Value {
    match result {
        ResultMsg::Executed { receipt, timings } => json!({
            "status":"executed", "observation_id":receipt.observation_id,
            "queued_ms":timings.queued.as_millis(), "grounding_ms":timings.grounding.map(|t| t.as_millis()),
            "execution_ms":timings.execution.as_millis()
        }),
        ResultMsg::Verified(evidence) => json!({
            "status":"verified", "observation_id":evidence.observation_id,
            "verdict":evidence.verdict, "elapsed_ms":evidence.elapsed.as_millis()
        }),
        ResultMsg::Failed(reason) => json!({"status":"failed", "reason":reason}),
        ResultMsg::Nack {
            reason,
            current_generation,
            current_revision,
        } => json!({
            "status":"nack", "reason":reason, "current_generation":current_generation,
            "current_revision":current_revision
        }),
    }
}
