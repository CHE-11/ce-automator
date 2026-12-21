//! Remote `http` and `https` page views. The React chrome, popups, and `ce://` tabs stay
//! Tauri webviews. The default engine is WebView2 and delegates to the existing page
//! view. `page-engine-cef` is a comparison build: those remote tabs are CEF child windows
//! instead. Servo is not linked here.

mod webview2;

#[cfg(feature = "page-engine-cef")]
mod cef;

use std::sync::OnceLock;
use std::time::Instant;

use tauri::AppHandle;
use url::Url;

/// Physical pixels in the browser window's client area. `parked` is the off-screen slot
/// at `(-10000, -10000)` so an unpainted page does not cover the chrome.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageBounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub parked: bool,
}

const HOSTED_PREFIX: &str = "cef-";

static STARTED: OnceLock<Instant> = OnceLock::new();

pub trait PageEngine {
    fn open(&self, app: &AppHandle, id: u32, label: &str, url: Url) -> Result<(), String>;
    fn close(&self, app: &AppHandle, id: u32);
    fn navigate(&self, app: &AppHandle, id: u32, url: &Url) -> Result<(), String>;
    fn back(&self, app: &AppHandle, id: u32);
    fn forward(&self, app: &AppHandle, id: u32);
    fn reload(&self, app: &AppHandle, id: u32) -> Result<(), String>;
    fn stop(&self, app: &AppHandle, id: u32);
    fn zoom(&self, app: &AppHandle, id: u32, factor: f64) -> Result<(), String>;
    fn focus(&self, app: &AppHandle, id: u32);
    fn place(&self, app: &AppHandle, id: u32, bounds: PageBounds);
}

fn engine() -> &'static dyn PageEngine {
    #[cfg(feature = "page-engine-cef")]
    {
        return &cef::ENGINE;
    }
    #[cfg(not(feature = "page-engine-cef"))]
    {
        &webview2::ENGINE
    }
}

/// Called before Tauri starts. CEF subprocesses exit inside here.
pub fn bootstrap() {
    let _ = STARTED.set(Instant::now());
    #[cfg(feature = "page-engine-cef")]
    cef::bootstrap();
}

pub fn attach(app: &AppHandle) {
    #[cfg(feature = "page-engine-cef")]
    cef::attach(app);
    #[cfg(not(feature = "page-engine-cef"))]
    let _ = app;
}

pub fn kind() -> &'static str {
    if hosts_remote() { "cef" } else { "webview2" }
}

/// Remote tabs in this build are hosted by CEF instead of a Tauri webview.
pub fn hosts_remote() -> bool {
    cfg!(feature = "page-engine-cef")
}

pub fn is_remote_url(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
}

pub fn is_remote_str(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

pub fn tab_is_remote(app: &AppHandle, id: u32) -> bool {
    crate::tabs::tab_page_url(app, id).is_some_and(|url| is_remote_str(&url))
}

pub fn hosted_label(id: u32) -> String {
    format!("{HOSTED_PREFIX}{id}")
}

pub fn is_hosted_label(label: &str) -> bool {
    label.starts_with(HOSTED_PREFIX)
}

pub fn id_from_label(label: &str) -> Option<u32> {
    label
        .strip_prefix(HOSTED_PREFIX)
        .or_else(|| label.strip_prefix("tab-"))
        .and_then(|id| id.parse().ok())
}

pub fn owns(app: &AppHandle, id: u32) -> bool {
    hosts_remote() && crate::tabs::page_label(app, id).is_some_and(|label| is_hosted_label(&label))
}

pub fn unsupported(feature: &str) -> String {
    format!("{feature} is not available on the {} page engine", kind())
}

pub fn reject_hosted(app: &AppHandle, id: u32, feature: &str) -> Result<(), String> {
    if owns(app, id) {
        Err(unsupported(feature))
    } else {
        Ok(())
    }
}

pub fn open(app: &AppHandle, id: u32, label: &str, url: Url) -> Result<(), String> {
    bench_event("tab-open", url.as_str());
    engine().open(app, id, label, url)
}

pub fn close(app: &AppHandle, id: u32) {
    engine().close(app, id);
}

pub fn navigate(app: &AppHandle, id: u32, url: &Url) -> Result<(), String> {
    engine().navigate(app, id, url)
}

pub fn back(app: &AppHandle, id: u32) {
    engine().back(app, id);
}

pub fn forward(app: &AppHandle, id: u32) {
    engine().forward(app, id);
}

pub fn reload(app: &AppHandle, id: u32) -> Result<(), String> {
    engine().reload(app, id)
}

pub fn stop(app: &AppHandle, id: u32) {
    engine().stop(app, id);
}

pub fn zoom(app: &AppHandle, id: u32, factor: f64) -> Result<(), String> {
    engine().zoom(app, id, factor)
}

pub fn focus(app: &AppHandle, id: u32) {
    engine().focus(app, id);
}

pub fn place(app: &AppHandle, id: u32, bounds: PageBounds) {
    engine().place(app, id, bounds);
}

pub fn bench_navigation(engine_name: &str, url: &str) {
    if std::env::var_os("CE_ENGINE_BENCH").is_none() {
        return;
    }
    let ms = STARTED
        .get()
        .map(|start| start.elapsed().as_millis())
        .unwrap_or(0);
    eprintln!(
        "engine-bench: event=nav-finished engine={engine_name} url={url} since_start_ms={ms}"
    );
}

fn bench_event(event: &str, url: &str) {
    if std::env::var_os("CE_ENGINE_BENCH").is_none() {
        return;
    }
    let ms = STARTED
        .get()
        .map(|start| start.elapsed().as_millis())
        .unwrap_or(0);
    eprintln!(
        "engine-bench: event={event} engine={} url={url} since_start_ms={ms}",
        kind()
    );
}

#[cfg(test)]
mod tests {
    use super::{hosted_label, id_from_label, is_hosted_label, is_remote_str};

    #[test]
    fn remote_urls_are_http_and_https() {
        assert!(is_remote_str("https://example.com/path"));
        assert!(is_remote_str("http://example.com"));
        assert!(!is_remote_str("ce://newtab"));
        assert!(!is_remote_str("chrome-extension://abc/page.html"));
        assert!(!is_remote_str("about:blank"));
    }

    #[test]
    fn hosted_labels_round_trip() {
        let label = hosted_label(42);
        assert!(is_hosted_label(&label));
        assert_eq!(id_from_label(&label), Some(42));
        assert_eq!(id_from_label("tab-7"), Some(7));
        assert_eq!(id_from_label("ui"), None);
    }
}
