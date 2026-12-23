use super::*;
use crate::desktop::{Observation, Rect};

#[derive(Clone, Debug)]
pub struct Word {
    pub text: String,
    pub line: u32,
    pub bounds: Rect,
}

// OCR may omit Markdown markers or merge them with a list number.
// Use the words only to propose a point. UIA must match the full literal line.
pub(super) fn editor_lines(words: &[Word], label: &str, region: Rect) -> Vec<TargetCandidate> {
    let label = label.trim_start_matches('#').trim_start();
    let mut parts = label.split_whitespace();
    let first = parts.next().unwrap_or_default();
    let rest = parts.collect::<Vec<_>>().join(" ");
    let needle = if !rest.is_empty()
        && first
            .strip_suffix('.')
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    {
        &rest
    } else {
        label
    };
    phrases(words, needle, region)
}

pub fn phrases(words: &[Word], label: &str, region: Rect) -> Vec<TargetCandidate> {
    let label = ranking::normalize(label);
    if label.is_empty() {
        return vec![];
    }
    let mut hits = Vec::new();
    for (i, first) in words.iter().enumerate() {
        let mut text = String::new();
        let mut r = first.bounds;
        for word in &words[i..] {
            if word.line != first.line
                || word
                    .bounds
                    .x
                    .saturating_sub(r.x.saturating_add_unsigned(r.width))
                    > r.height.saturating_mul(2) as i32
            {
                break;
            }
            if !text.is_empty() {
                text.push(' ')
            }
            text.push_str(&ranking::normalize(&word.text));
            if !label.starts_with(&text) {
                break;
            }
            let end =
                r.x.saturating_add_unsigned(r.width)
                    .max(word.bounds.x.saturating_add_unsigned(word.bounds.width));
            let bottom =
                r.y.saturating_add_unsigned(r.height)
                    .max(word.bounds.y.saturating_add_unsigned(word.bounds.height));
            r.x = r.x.min(word.bounds.x);
            r.y = r.y.min(word.bounds.y);
            r.width = end.abs_diff(r.x);
            r.height = bottom.abs_diff(r.y);
            if text == label {
                let physical = validation::center(r);
                if region.contains(physical.0, physical.1) {
                    hits.push(TargetCandidate {
                        physical,
                        bounds: r,
                        method: "OCR",
                        quality: 2,
                        evidence: "exact phrase",
                    });
                }
                break;
            }
        }
    }
    hits
}

#[cfg(windows)]
pub fn available() -> bool {
    windows::Media::Ocr::OcrEngine::TryCreateFromUserProfileLanguages().is_ok()
}
#[cfg(not(windows))]
pub fn available() -> bool {
    false
}

#[cfg(windows)]
fn recognize(o: &Observation) -> windows::core::Result<Vec<Word>> {
    use windows::{
        Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap},
        Media::Ocr::OcrEngine,
        Storage::Streams::DataWriter,
    };
    let engine = OcrEngine::TryCreateFromUserProfileLanguages()?;
    let (w, h) = o.frame.dimensions();
    let max = OcrEngine::MaxImageDimension()?;
    let scale = (max as f64 / w.max(h) as f64).min(1.);
    let (w, h) = (
        ((w as f64 * scale).round() as u32).max(1),
        ((h as f64 * scale).round() as u32).max(1),
    );
    let mut pixels = if (w, h) == o.frame.dimensions() {
        o.frame.as_raw().clone()
    } else {
        image::imageops::resize(
            o.frame.as_ref(),
            w,
            h,
            image::imageops::FilterType::Triangle,
        )
        .into_raw()
    };
    for p in pixels.chunks_exact_mut(4) {
        p.swap(0, 2);
        p[3] = 255;
    }
    let writer = DataWriter::new()?;
    writer.WriteBytes(&pixels)?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &writer.DetachBuffer()?,
        BitmapPixelFormat::Bgra8,
        w as i32,
        h as i32,
    )?;
    let lines = engine.RecognizeAsync(&bitmap)?.join()?.Lines()?;
    let mut out = Vec::new();
    let sx = o.bounds.width as f64 / w as f64;
    let sy = o.bounds.height as f64 / h as f64;
    for line in 0..lines.Size()? {
        let words = lines.GetAt(line)?.Words()?;
        for index in 0..words.Size()? {
            let word = words.GetAt(index)?;
            let b = word.BoundingRect()?;
            out.push(Word {
                line,
                text: word.Text()?.to_string(),
                bounds: Rect {
                    x: o.bounds.x.saturating_add((b.X as f64 * sx).round() as i32),
                    y: o.bounds.y.saturating_add((b.Y as f64 * sy).round() as i32),
                    width: (b.Width as f64 * sx).round() as u32,
                    height: (b.Height as f64 * sy).round() as u32,
                },
            });
        }
    }
    Ok(out)
}

#[cfg(windows)]
pub(crate) async fn read(o: &Observation) -> Result<std::sync::Arc<Vec<Word>>, Failure> {
    use std::sync::{Arc, Mutex, Weak};
    type Cache = (Weak<image::RgbaImage>, Rect, Arc<Vec<Word>>);
    static CACHE: Mutex<Option<Cache>> = Mutex::new(None);
    static BUSY: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    if let Some((source, bounds, words)) = &*CACHE.lock().unwrap()
        && *bounds == o.bounds
        && source.ptr_eq(&Arc::downgrade(&o.frame))
    {
        return Ok(words.clone());
    }
    let permit = BUSY.try_acquire().map_err(|_| Failure::Unavailable)?;
    let frame = o.clone();
    let job = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        recognize(&frame)
            .map(Arc::new)
            .map_err(|_| Failure::Unavailable)
    });
    let words = tokio::time::timeout(std::time::Duration::from_millis(1000), job)
        .await
        .map_err(|_| Failure::Unavailable)?
        .map_err(|_| Failure::Unavailable)??;
    *CACHE.lock().unwrap() = Some((Arc::downgrade(&o.frame), o.bounds, words.clone()));
    Ok(words)
}
#[cfg(not(windows))]
pub(crate) async fn read(_: &Observation) -> Result<std::sync::Arc<Vec<Word>>, Failure> {
    Err(Failure::Unavailable)
}

#[test]
fn markdown_editor_ocr_candidates_require_adjacent_unique_words() {
    let area = Rect {
        x: 605,
        y: 176,
        width: 1249,
        height: 759,
    };
    let word = |text: &str, line: u32, x: i32| Word {
        text: text.into(),
        line,
        bounds: Rect {
            x,
            y: 240 + line as i32 * 20,
            width: 60,
            height: 16,
        },
    };
    let label = "# 1. Overall comparison";
    let mut words = vec![
        word("#1.", 1, 670),
        word("Overall", 1, 736),
        word("comparison", 1, 802),
    ];
    let hits = editor_lines(&words, label, area);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].bounds.x, 736);
    assert!(phrases(&words, label, area).is_empty());
    words.extend([word("Overall", 2, 736), word("comparison", 2, 802)]);
    assert!(matches!(
        ranking::choose(editor_lines(&words, label, area)),
        Err(Failure::Ambiguous)
    ));
    words[2].line = 3;
    words[4].bounds.x = 1200;
    assert!(editor_lines(&words, label, area).is_empty());
}
