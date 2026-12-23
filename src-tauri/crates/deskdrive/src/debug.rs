//! Volatile diagnostics. Installed only for the interactive Windows session.
use crate::desktop::{Observation, Rect};
use serde_json::Value;
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

#[derive(Clone)]
pub enum Media {
    Frame(Arc<image::RgbaImage>),
    Encoded(Arc<str>),
    Audio(Arc<Vec<i16>>, u32),
    Expired,
}
impl Media {
    fn size(&self) -> usize {
        match self {
            Self::Frame(f) => f.len(),
            Self::Encoded(s) => s.len(),
            Self::Audio(a, _) => a.len() * 2,
            Self::Expired => 0,
        }
    }
}
type Pixel = (i32, i32);
#[derive(Clone)]
pub struct Entry {
    pub id: u64,
    pub turn: u64,
    pub request: u64,
    pub at: Duration,
    pub kind: &'static str,
    pub text: Arc<String>,
    pub model: Arc<str>,
    pub media: Option<Media>,
    pub elapsed: Option<Duration>,
    pub observation: u64,
    pub bounds: Option<Rect>,
    pub points: Option<(Pixel, Option<Pixel>)>,
    pub target: Option<(crate::desktop::NormPoint, Option<Rect>)>,
}
struct History {
    revision: u64,
    start: Instant,
    turn_start: Instant,
    turn: u64,
    request: u64,
    next: u64,
    model: Arc<str>,
    rows: VecDeque<Entry>,
    bytes: usize,
    limit: usize,
    outbound_only: bool,
    turns: u64,
    observation: u64,
    bounds: Option<Rect>,
    first: bool,
    sent: Option<Instant>,
    speech_end: Option<Instant>,
    speech_start: Option<u64>,
}
impl Default for History {
    fn default() -> Self {
        Self {
            revision: 0,
            start: Instant::now(),
            turn_start: Instant::now(),
            turn: 0,
            request: 0,
            next: 0,
            model: "".into(),
            rows: Default::default(),
            bytes: 0,
            limit: 128 << 20,
            outbound_only: false,
            turns: 50,
            observation: 0,
            bounds: None,
            first: false,
            sent: None,
            speech_end: None,
            speech_start: None,
        }
    }
}
impl History {
    fn trim(&mut self) {
        while self.rows.len() > 2048
            || self
                .rows
                .front()
                .is_some_and(|e| self.turn - e.turn >= self.turns)
        {
            let row = self.rows.pop_front().unwrap();
            self.bytes -= row.media.as_ref().map_or(0, Media::size);
        }
        if self.bytes > self.limit {
            for e in &mut self.rows {
                if let Some(m) = &mut e.media {
                    self.bytes -= m.size();
                    *m = Media::Expired;
                    if self.bytes <= self.limit {
                        break;
                    }
                }
            }
        }
    }
    fn add(
        &mut self,
        kind: &'static str,
        text: &str,
        media: Option<Media>,
        elapsed: Option<Duration>,
    ) {
        self.next += 1;
        let media = if self.limit == 0 { None } else { media };
        self.bytes += media.as_ref().map_or(0, Media::size);
        self.rows.push_back(Entry {
            id: self.next,
            turn: self.turn,
            request: self.request,
            at: self.start.elapsed(),
            kind,
            text: Arc::new(clean(text)),
            model: self.model.clone(),
            media,
            elapsed,
            observation: self.observation,
            bounds: self.bounds,
            points: None,
            target: None,
        });
        self.trim();
    }
    fn delta(&mut self, kind: &'static str, text: &str) {
        if !self.first && kind == "Assistant" {
            self.first = true;
            if let Some(t) = self.sent {
                self.add(
                    "First text",
                    "Request to first text",
                    None,
                    Some(t.elapsed()),
                );
            }
            self.add(
                "Response",
                "Turn to first text",
                None,
                Some(self.turn_start.elapsed()),
            );
        }
        if let Some(row) = self
            .rows
            .iter_mut()
            .rev()
            .take_while(|e| {
                e.turn == self.turn
                    && !matches!(e.kind, "Tool" | "Finished" | "Request" | "Interrupted")
            })
            .find(|e| e.kind == kind)
            && row.text.len() + text.len() < 65536
        {
            let s = Arc::make_mut(&mut row.text);
            s.push_str(text);
            if s.contains("sk-")
                || s.contains("Bearer ")
                || s.contains("AIza")
                || s.contains("api_key=")
                || s.contains("?key=")
            {
                *s = clean(s);
            }
        } else {
            self.add(kind, text, None, None)
        }
    }
}
fn clean(text: &str) -> String {
    let mut end = text.len().min(65536);
    while !text.is_char_boundary(end) {
        end -= 1
    }
    let mut s = redact(&text[..end]);
    if end < text.len() {
        s.push_str("\n[Preview truncated at 64 KiB]");
    }
    s
}

fn redact(text: &str) -> String {
    let mut s = text.to_owned();
    let mut lower = s.to_ascii_lowercase();
    for prefix in [
        "sk-", "aiza", "bearer ", "api_key=", "?key=", "&key=", "token=",
    ] {
        let mut offset = 0;
        let mut out = String::new();
        for (i, _) in lower.match_indices(prefix) {
            if i < offset
                || (prefix == "sk-" && i > 0 && lower.as_bytes()[i - 1].is_ascii_alphanumeric())
            {
                continue;
            }
            let start = i + prefix.len();
            out.push_str(&s[offset..i]);
            offset = start
                + s[start..]
                    .find([' ', '\n', '\r', '"', '&', ','])
                    .unwrap_or(s.len() - start);
            out.push_str("[redacted]");
        }
        if offset > 0 {
            out.push_str(&s[offset..]);
            s = out;
            lower = s.to_ascii_lowercase();
        }
    }
    s
}
static HISTORY: OnceLock<Mutex<History>> = OnceLock::new();
type Wake = Arc<dyn Fn() + Send + Sync>;
static REPAINT: Mutex<Option<Wake>> = Mutex::new(None);
pub fn repaint_with(callback: Option<Wake>) {
    *REPAINT.lock().unwrap() = callback;
}
#[cfg(windows)]
pub(crate) static DEBUG_HWND: std::sync::atomic::AtomicIsize =
    std::sync::atomic::AtomicIsize::new(0);
#[cfg(windows)]
pub fn detach_window() {
    DEBUG_HWND.store(0, Ordering::Release);
    repaint_with(None);
}
static ACTIVE: AtomicBool = AtomicBool::new(false);
pub static SETTINGS_PENDING: AtomicBool = AtomicBool::new(false);
pub static LIVE: AtomicBool = AtomicBool::new(false);
#[cfg(windows)]
pub fn protect_image(title: &str) -> bool {
    crate::desktop::win32::protect_image(title)
}
#[cfg(windows)]
pub fn exclude_debug(hwnd: isize) -> bool {
    DEBUG_HWND.store(hwnd, Ordering::Release);
    crate::desktop::win32::exclude_from_capture(hwnd as _)
}
pub fn enabled() -> bool {
    ACTIVE.load(Ordering::Acquire)
}
fn lock() -> std::sync::MutexGuard<'static, History> {
    HISTORY
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}
pub fn configure(enabled: bool, turns: u64, mb: usize) {
    configure_media(enabled, turns, mb, false);
}

pub fn configure_sent_media(enabled: bool) {
    // Keep the same budget when stopped so the last requests remain inspectable.
    configure_media(enabled, 10, 32, true);
}

fn configure_media(enabled: bool, turns: u64, mb: usize, outbound_only: bool) {
    let mut h = lock();
    h.outbound_only = outbound_only;
    h.turns = turns.clamp(1, 200);
    // A zero media budget keeps only text and frame descriptions.
    h.limit = mb.min(512) << 20;
    h.trim();
    h.revision += 1;
    ACTIVE.store(enabled, Ordering::Release);
}
pub fn clear() {
    let mut h = lock();
    h.revision += 1;
    h.rows.clear();
    h.bytes = 0;
    h.bounds = None;
    h.observation = 0;
    h.model = "".into();
    h.sent = None;
    h.speech_end = None;
    h.speech_start = None;
    h.first = false;
}
pub fn snapshot() -> Vec<Entry> {
    lock().rows.iter().cloned().collect()
}

pub fn sent_image(id: u64) -> Option<Arc<str>> {
    let h = lock();
    let row = h.rows.iter().rev().take(100).find(|row| row.id == id)?;
    match &row.media {
        Some(Media::Encoded(data)) => Some(data.clone()),
        _ => None,
    }
}

pub fn sent_audio(id: u64) -> Option<Vec<u8>> {
    let (pcm, rate) = {
        let h = lock();
        let row = h.rows.iter().rev().take(100).find(|row| row.id == id)?;
        match &row.media {
            Some(Media::Audio(pcm, rate)) if matches!(row.kind, "Voice" | "Speech input") => {
                (pcm.clone(), *rate)
            }
            _ => return None,
        }
    };
    let mut wav = Vec::with_capacity(44 + pcm.len() * 2);
    crate::models::speech::append_wav(&mut wav, &pcm, rate);
    Some(wav)
}

// Streaming deltas can modify earlier rows without changing the last entry ID.
pub fn recent_since(revision: Option<u64>) -> Option<(u64, bool, Vec<Entry>)> {
    let h = lock();
    if revision == Some(h.revision) {
        return None;
    }
    let rows = h.rows.iter().rev().take(100).cloned().collect();
    Some((h.revision, enabled(), rows))
}

fn record(f: impl FnOnce(&mut History)) {
    if enabled() {
        let mut h = lock();
        if enabled() {
            f(&mut h);
            h.revision += 1;
            drop(h);
            let wake = REPAINT.lock().unwrap().clone();
            if let Some(wake) = wake {
                wake()
            }
        }
    }
}
pub fn speech_end(silence: Duration) {
    crate::performance::sample("Endpoint", silence);
    record(|h| {
        let now = Instant::now();
        h.speech_end = now.checked_sub(silence);
        h.add("Endpoint", "Trailing silence", None, Some(silence));
    })
}
pub fn speech_start() {
    crate::performance::onset();
    record(|h| {
        h.speech_start = Some(h.next + 1);
        h.speech_end = None;
    })
}
pub fn turn(text: &str) {
    crate::performance::turn();
    record(|h| {
        h.turn += 1;
        h.first = false;
        h.turn_start = h.speech_end.take().unwrap_or_else(Instant::now);
        if let Some(start) = h.speech_start.take() {
            for e in h.rows.iter_mut().rev().take_while(|e| e.id >= start) {
                if matches!(
                    e.kind,
                    "Speech input" | "Transcribing" | "Partial" | "Endpoint" | "Transcription"
                ) {
                    e.turn = h.turn;
                }
            }
        }
        h.sent = None;
        h.observation = 0;
        h.bounds = None;
        h.add("You", text, None, None)
    });
}
pub fn event(kind: &'static str, text: &str) {
    record(|h| h.add(kind, text, None, None))
}
pub fn time(kind: &'static str, d: Duration) {
    crate::performance::sample(kind, d);
    record(|h| h.add(kind, "", None, Some(d)))
}
pub fn delta(kind: &'static str, text: &str) {
    record(|h| h.delta(kind, text))
}
pub fn audio(kind: &'static str, pcm: &[i16], rate: u32) {
    record(|h| {
        if h.limit == 0 || (h.outbound_only && !matches!(kind, "Voice" | "Speech input")) {
            return;
        }
        if let Some(row) = h
            .rows
            .iter_mut()
            .rev()
            .take_while(|e| e.turn == h.turn)
            .find(|e| {
                e.kind == kind
                    && (kind != "Speech input" || h.speech_start.is_none_or(|start| e.id >= start))
            })
            && let Some(Media::Audio(a, previous_rate)) = &mut row.media
            && *previous_rate == rate
            && a.len() < rate as usize * 30
        {
            Arc::make_mut(a).extend_from_slice(pcm);
            h.bytes += pcm.len() * 2;
            h.trim();
        } else {
            h.add(
                kind,
                "PCM mono",
                Some(Media::Audio(Arc::new(pcm.to_vec()), rate)),
                None,
            )
        }
    })
}
pub fn capture(o: &Observation, d: Duration) {
    crate::performance::sample("Capture", d);
    record(|h| {
        h.observation = o.observation_id;
        h.bounds = Some(o.bounds);
        h.add(
            "Capture",
            &format!(
                "{} × {} RGBA  {:?}  {:?}  {:?}",
                o.frame.width(),
                o.frame.height(),
                o.bounds,
                o.source,
                o.monitors
            ),
            (!h.outbound_only).then(|| Media::Frame(o.frame.clone())),
            Some(d),
        )
    })
}
pub fn motion(target: (i32, i32), actual: Option<(i32, i32)>) {
    record(|h| {
        if h.rows
            .back()
            .is_some_and(|e| e.kind == "Pointer" && e.observation == h.observation)
        {
            h.rows.pop_back();
        }
        h.add(
            "Pointer",
            &format!("Desktop {target:?}   Observed {actual:?}"),
            None,
            None,
        );
        h.rows.back_mut().unwrap().points = Some((target, actual));
    })
}
fn sanitize(v: &Value, images: &mut Vec<Arc<str>>) -> Value {
    sanitize_strings(v, images, clean)
}
fn sanitize_strings(v: &Value, images: &mut Vec<Arc<str>>, filter: fn(&str) -> String) -> Value {
    match v {
        Value::Object(o) => Value::Object(
            o.iter()
                .map(|(k, v)| {
                    let key = k.to_ascii_lowercase();
                    (
                        k.clone(),
                        if matches!(
                            key.as_str(),
                            "token" | "key" | "cookie" | "set-cookie" | "refresh_token"
                        ) || [
                            "authorization",
                            "sessionresumption",
                            "session_resumption",
                            "apikey",
                            "api_key",
                            "api-key",
                            "password",
                            "secret",
                            "access_token",
                            "headers",
                            "signature",
                            "reasoning_content",
                            "thoughtsignature",
                            "encrypted_content",
                            "credential",
                        ]
                        .iter()
                        .any(|s| key.contains(s))
                        {
                            "[redacted]".into()
                        } else {
                            sanitize_strings(v, images, filter)
                        },
                    )
                })
                .collect(),
        ),
        Value::Array(a) => Value::Array(
            a.iter()
                .map(|v| sanitize_strings(v, images, filter))
                .collect(),
        ),
        Value::String(s)
            if s.starts_with("data:image/")
                || s.starts_with("/9j/")
                || s.starts_with("iVBORw0KGgo") =>
        {
            images.push(s.as_str().into());
            "[attached image]".into()
        }
        Value::String(s) if s.starts_with("[DeskDrive history]") => "[conversation omitted]".into(),
        Value::String(s) => filter(s).into(),
        _ => v.clone(),
    }
}
/// Keep late errors with the originating request, even if another model ran meanwhile.
pub(crate) struct ErrorContext {
    turn: u64,
    request: u64,
    observation: u64,
    model: Arc<str>,
    credentials: Vec<reqwest::header::HeaderValue>,
}

impl ErrorContext {
    pub(crate) fn new(headers: &reqwest::header::HeaderMap) -> Option<Self> {
        if !enabled() {
            return None;
        }
        let h = lock();
        Some(Self {
            turn: h.turn,
            request: h.request,
            observation: h.observation,
            model: h.model.clone(),
            credentials: headers
                .values()
                .filter(|v| v.is_sensitive())
                .cloned()
                .collect(),
        })
    }

    pub(crate) fn report(&self, status: &str, body: &str, parsed: Option<&Value>) {
        if !enabled() {
            return;
        }
        let mut text = match parsed {
            Some(value) => {
                let safe = sanitize_strings(value, &mut Vec::new(), redact);
                let detail = safe
                    .pointer("/error/message")
                    .or_else(|| safe.pointer("/response/error/message"))
                    .or_else(|| safe.get("message"))
                    .or_else(|| safe.get("error"))
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                format!("{status}\n{detail}\n\n{safe:#}")
            }
            None if body.trim().is_empty() => format!("{status}\nEmpty response body"),
            None => format!("{status}\n{}", redact(body)),
        };
        // A provider may echo the configured secret even outside a named key field.
        for value in &self.credentials {
            if let Ok(raw) = value.to_str() {
                let secret = raw.strip_prefix("Bearer ").unwrap_or(raw);
                if !secret.is_empty() {
                    text = text.replace(secret, "[redacted]");
                }
            }
        }
        record(|h| {
            if h.turn.saturating_sub(self.turn) >= h.turns {
                return;
            }
            // Split long diagnostics at UTF-8 boundaries instead of losing a
            // provider message that happens to follow a large JSON field.
            let mut remaining = text.as_str();
            while !remaining.is_empty() {
                let mut end = remaining.len().min(65536);
                while !remaining.is_char_boundary(end) {
                    end -= 1;
                }
                let (part, rest) = remaining.split_at(end);
                h.add("Provider error", part, None, None);
                let row = h.rows.back_mut().unwrap();
                row.turn = self.turn;
                row.request = self.request;
                row.observation = self.observation;
                row.model = self.model.clone();
                remaining = rest;
            }
        });
    }
}

pub fn request(provider: &str, body: &Value) {
    screen_request(provider, body, None);
}

pub(crate) fn screen_request(provider: &str, body: &Value, monitor: Option<(usize, usize)>) {
    if provider != "Vision"
        && (body.get("setup").is_none() || body.pointer("/setup/tools").is_some())
        && body.pointer("/realtimeInput/video").is_none()
        && body.pointer("/realtimeInput/audio").is_none()
        && !body["audio"].is_string()
    {
        crate::performance::request();
    }
    if !enabled() || body.pointer("/realtimeInput/audio").is_some() || body["audio"].is_string() {
        return;
    }
    let mut images = vec![];
    let sanitized = sanitize(body, &mut images);
    let text = serde_json::to_string_pretty(&sanitized).unwrap_or_default();
    let model = body
        .get("model")
        .or_else(|| body.pointer("/setup/model"))
        .and_then(Value::as_str);
    record(|h| {
        let previous = h.model.clone();
        if let Some(m) = model {
            h.model = format!("{provider} {}", clean(m)).into()
        }
        h.request += 1;
        if provider != "Vision" && h.sent.is_none() && h.turn > 0 {
            h.add(
                "Preparation",
                "Turn to request",
                None,
                Some(h.turn_start.elapsed()),
            )
        }
        h.add("Request", &format!("{provider}\n{text}"), None, None);
        let count = images.len();
        for (i, s) in images.into_iter().enumerate() {
            let prefix = monitor
                .or_else(|| {
                    (count > 1 && (body.get("messages").is_some() || provider == "Responses"))
                        .then_some((i + 1, count))
                })
                .map(|(number, total)| format!("Monitor {number} of {total} · "))
                .unwrap_or_default();
            h.add(
                "Sent image",
                &format!("{prefix}{} bytes · base64", s.len()),
                Some(Media::Encoded(s)),
                None,
            )
        }
        if provider != "Vision" {
            h.sent = Some(Instant::now());
        } else {
            h.model = previous;
        }
    })
}
pub fn target(p: crate::desktop::NormPoint, bbox: Option<Rect>) {
    record(|h| {
        h.add("Model point", &format!("{p:?}  {bbox:?}"), None, None);
        h.rows.back_mut().unwrap().target = Some((p, bbox));
    })
}
pub fn frame_sent(id: u64) {
    record(|h| {
        h.observation = id;
        h.bounds = h
            .rows
            .iter()
            .rev()
            .find(|e| e.kind == "Capture" && e.observation == id)
            .and_then(|e| e.bounds);
    })
}
pub fn region(id: u64, bounds: Rect) {
    record(|h| {
        h.observation = id;
        h.bounds = Some(bounds)
    })
}
pub fn action(id: u64, bounds: Rect, p: &crate::desktop::Primitive) {
    record(|h| {
        h.observation = id;
        h.bounds = Some(bounds);
        match p {
            crate::desktop::Primitive::Text(_) => h.add("Action", "Type text", None, None),
            crate::desktop::Primitive::Key { .. } => h.add("Action", "Key chord", None, None),
            _ => h.add("Action", &format!("{p:?}"), None, None),
        }
    })
}
pub fn vision_response(v: &Value) {
    if enabled() {
        let line = sanitize(v, &mut vec![]).to_string();
        record(|h| {
            h.add("Provider response", &line, None, None);
            if let Some(model) = h
                .rows
                .iter()
                .rev()
                .find(|e| e.kind == "Request" && e.request == h.request)
                .map(|e| e.model.clone())
            {
                h.rows.back_mut().unwrap().model = model;
            }
        })
    }
}
pub fn response(v: &Value) {
    if !enabled() {
        return;
    }
    let compact = sanitize(v, &mut vec![]);
    let line = compact.to_string();
    record(|h| {
        if let Some(row) = h
            .rows
            .iter_mut()
            .rev()
            .take_while(|e| e.request == h.request && e.turn == h.turn)
            .find(|e| e.kind == "Provider response")
            && row.text.len() + line.len() < 65536
        {
            let text = Arc::make_mut(&mut row.text);
            text.push('\n');
            text.push_str(&line);
        } else {
            h.add("Provider response", &line, None, None)
        }
    });
}
pub fn usage(v: &Value) {
    if enabled()
        && let Some(u) = v
            .get("usage")
            .or_else(|| v.pointer("/response/usage"))
            .or_else(|| v.get("usageMetadata"))
    {
        event("Usage", &u.to_string())
    }
}
pub fn action_complete() {
    crate::performance::action();
    record(|h| h.add("Turn to action", "", None, Some(h.turn_start.elapsed())))
}
pub fn finish() {
    record(|h| {
        let has = |kind| {
            h.rows
                .iter()
                .rev()
                .take_while(|e| e.turn == h.turn)
                .any(|e| e.kind == kind)
        };
        let status = if has("Assistant") {
            "Text received"
        } else if has("Assistant audio") {
            "Audio · no transcript"
        } else if has("Tool") {
            "Tool only"
        } else {
            "No output"
        };
        h.add("Finished", status, None, Some(h.turn_start.elapsed()));
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn text_feed_tracks_stream_edits_and_clear() {
        configure(true, 10, 0);
        request(
            "Test",
            &serde_json::json!({"input":"data:image/png;base64,abc"}),
        );
        response(&serde_json::json!({"delta":"one"}));
        let (revision, active, rows) = recent_since(None).unwrap();
        assert!(active && rows.iter().all(|row| row.media.is_none()));
        assert!(rows.iter().any(|row| row.kind == "Sent image"));
        assert!(recent_since(Some(revision)).is_none());
        response(&serde_json::json!({"delta":"two"}));
        let (next, _, updated) = recent_since(Some(revision)).unwrap();
        assert_eq!(updated[0].id, rows[0].id);
        assert!(updated[0].text.contains("one") && updated[0].text.contains("two"));
        clear();
        assert!(recent_since(Some(next)).unwrap().2.is_empty());
        configure_sent_media(true);
        audio("Voice", &[123], 16000);
        audio("Voice", &[-1], 16000);
        audio("Speech input", &[42], 24000);
        audio("Assistant audio", &[111], 24000);
        request(
            "WebSocket",
            &serde_json::json!({"realtimeInput":{"video":{"data":"/9j/abc"}}}),
        );
        let rows = recent_since(None).unwrap().2;
        assert!(!rows.iter().any(|row| row.kind == "Assistant audio"));
        let voice = rows.iter().find(|row| row.kind == "Voice").unwrap().id;
        let speech = rows
            .iter()
            .find(|row| row.kind == "Speech input")
            .unwrap()
            .id;
        assert_eq!(
            &sent_audio(speech).unwrap()[24..28],
            &24000u32.to_le_bytes()
        );
        let id = rows.iter().find(|row| row.kind == "Sent image").unwrap().id;
        configure_sent_media(false);
        assert_eq!(sent_image(id).as_deref(), Some("/9j/abc"));
        assert_eq!(&sent_audio(voice).unwrap()[44..], &[123, 0, 255, 255]);
        clear();
        assert!(sent_audio(voice).is_none());
        assert!(sent_image(id).is_none());
        configure(false, 50, 128);
    }
    #[test]
    fn history_merges_streams_and_expires_media_first() {
        let mut h = History {
            limit: 4,
            ..Default::default()
        };
        h.delta("Assistant", "nice ");
        h.delta("Assistant", "work");
        assert_eq!(h.rows.back().unwrap().text.as_str(), "nice work");
        for s in ["abc", "def"] {
            h.add("Sent image", "", Some(Media::Encoded(s.into())), None)
        }
        assert!(matches!(
            h.rows[h.rows.len() - 2].media,
            Some(Media::Expired)
        ));
        assert_eq!(h.bytes, 3);
        h.turn = 50;
        h.trim();
        assert!(h.rows.is_empty());
    }
    #[test]
    fn payload_separates_images_and_redacts_secrets() {
        let mut m = vec![];
        let s = sanitize(
            &serde_json::json!({"api_key":"never","input":["sk-123","data:image/png;base64,abc"]}),
            &mut m,
        )
        .to_string();
        assert!(!s.contains("never") && !s.contains("123") && !s.contains("abc"));
        assert_eq!(m.len(), 1);
    }
}
