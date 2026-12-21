//! WebView2 page engine. Every method delegates to the existing Tauri child webview.

use tauri::AppHandle;
use url::Url;

use super::{PageBounds, PageEngine};

pub struct WebView2Engine;

pub static ENGINE: WebView2Engine = WebView2Engine;

impl PageEngine for WebView2Engine {
    fn open(&self, app: &AppHandle, id: u32, label: &str, url: Url) -> Result<(), String> {
        crate::tabs::build_page_view(app, id, label, url).map(|_| ())
    }

    fn close(&self, _app: &AppHandle, _id: u32) {
        // `retire_webview` closes the Tauri child. Closing it here as well would
        // drop the view before the caller has finished moving the next tab on screen.
    }

    fn navigate(&self, app: &AppHandle, id: u32, url: &Url) -> Result<(), String> {
        crate::tabs::navigate_webview(app, id, url.clone())
    }

    fn back(&self, app: &AppHandle, id: u32) {
        crate::tabs::history_move(app, id, true);
    }

    fn forward(&self, app: &AppHandle, id: u32) {
        crate::tabs::history_move(app, id, false);
    }

    fn reload(&self, app: &AppHandle, id: u32) -> Result<(), String> {
        crate::tabs::reload_webview(app, id)
    }

    fn stop(&self, app: &AppHandle, id: u32) {
        crate::tabs::stop_page(app, id);
    }

    fn zoom(&self, app: &AppHandle, id: u32, factor: f64) -> Result<(), String> {
        let Some(webview) = crate::tabs::page_view(app, id) else {
            return Ok(());
        };
        webview.set_zoom(factor).map_err(|error| error.to_string())
    }

    fn focus(&self, app: &AppHandle, id: u32) {
        if let Some(webview) = crate::tabs::page_view(app, id) {
            let _ = webview.set_focus();
        }
    }

    fn place(&self, app: &AppHandle, id: u32, bounds: PageBounds) {
        let Some(webview) = crate::tabs::page_view(app, id) else {
            return;
        };
        crate::tabs::apply_page_bounds(app, &webview, bounds, "remote_write");
        // Moving a controller offscreen leaves document.visibilityState "visible".
        // Hide Teams without suspending it. Always restore on display, even if the
        // hidden tab navigated to a different origin in the meantime.
        if !bounds.parked || crate::tabs::tab_page_url(app, id).is_some_and(|url| crate::tabs::teams_page(&url)) {
            let _ = webview.with_webview(move |platform| unsafe {
                let _ = platform.controller().SetIsVisible(!bounds.parked);
            });
        }
    }
}
