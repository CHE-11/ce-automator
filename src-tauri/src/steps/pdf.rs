//! Prints the same HTML export to a PDF. PDF view is one long page of that web page. PDF print
//! is US Letter. WebView2 does the layout, so the PDF matches the page.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use serde::Deserialize;
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_PRINT_ORIENTATION_PORTRAIT, ICoreWebView2_7, ICoreWebView2Environment6,
};
use webview2_com::{CoTaskMemPWSTR, ExecuteScriptCompletedHandler, PrintToPdfCompletedHandler};
use windows_core::Interface;

const LABEL: &str = "steps-pdf";

const MEASURE: &str = r#"
(() => {
  const root = document.documentElement;
  const body = document.body || root;
  return {
    w: Math.max(root.scrollWidth, body.scrollWidth),
    h: Math.max(root.scrollHeight, body.scrollHeight)
  };
})()
"#;

#[derive(Deserialize)]
struct Measure {
    w: f64,
    h: f64,
}

pub fn print_html(
    app: &tauri::AppHandle,
    html: &Path,
    pdf: &Path,
    view: bool,
) -> Result<(), String> {
    if let Some(open) = app.get_webview_window(LABEL) {
        let _ = open.destroy();
    }
    let url = url_of(html)?;
    let pdf = pdf.to_path_buf();
    let (done_tx, done_rx) = mpsc::channel();
    let once = Arc::new(AtomicBool::new(false));
    let window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::External(url))
        .title("Exporting steps")
        .inner_size(1100.0, 900.0)
        .position(-20000.0, -20000.0)
        .decorations(false)
        .shadow(false)
        .skip_taskbar(true)
        .resizable(false)
        .focused(false)
        .visible(true)
        .disable_drag_drop_handler()
        .data_directory(std::env::temp_dir().join("ce-automator-steps-pdf"))
        .on_page_load(move |window, payload| {
            if payload.event() != tauri::webview::PageLoadEvent::Finished {
                return;
            }
            if once.swap(true, Ordering::SeqCst) {
                return;
            }
            let pdf = pdf.clone();
            let done = done_tx.clone();
            if let Err(error) = window.with_webview(move |webview| {
                if let Err(error) = start_print(&webview, pdf, view, done.clone()) {
                    let _ = done.send(Err(error));
                }
            }) {
                let _ = done_tx.send(Err(format!("Couldn't open the page for the PDF. {error}")));
            }
        })
        .build()
        .map_err(|error| format!("Couldn't open a page to make the PDF. {error}"))?;
    let outcome = done_rx
        .recv_timeout(Duration::from_secs(120))
        .unwrap_or_else(|_| Err("The PDF took too long to export.".into()));
    let _ = window.destroy();
    outcome
}

fn url_of(path: &Path) -> Result<tauri::Url, String> {
    tauri::Url::from_file_path(path).map_err(|_| "Couldn't open the page for the PDF.".to_string())
}

fn start_print(
    webview: &tauri::webview::PlatformWebview,
    pdf: PathBuf,
    view: bool,
    done: mpsc::Sender<Result<(), String>>,
) -> Result<(), String> {
    let core = unsafe { webview.controller().CoreWebView2() }
        .map_err(|error| format!("Couldn't open the page. {error}"))?;
    let environment = webview.environment();
    let script = CoTaskMemPWSTR::from(MEASURE);
    let printing = core.clone();
    let handler = ExecuteScriptCompletedHandler::create(Box::new(move |result, json| {
        if let Err(error) = result {
            let _ = done.send(Err(format!("Couldn't read the page. {error}")));
            return Ok(());
        }
        save_pdf(
            &printing,
            &environment,
            &pdf,
            view,
            page_inches(&json),
            done,
        );
        Ok(())
    }));
    unsafe { core.ExecuteScript(*script.as_ref().as_pcwstr(), &handler) }
        .map_err(|error| format!("Couldn't read the page. {error}"))
}

fn page_inches(json: &str) -> (f64, f64) {
    let Some(size) = serde_json::from_str::<Measure>(json).ok() else {
        return (11.5, 48.0);
    };
    if !size.w.is_finite() || !size.h.is_finite() {
        return (11.5, 48.0);
    }
    let width = (size.w / 96.0).clamp(8.0, 16.0);
    // A PDF page cannot be taller than 200 inches. A longer recording continues on another page
    // of the same width, still not cut into letter sheets.
    let height = (size.h / 96.0 + 0.4).clamp(6.0, 200.0);
    (width, height)
}

fn save_pdf(
    core: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2,
    environment: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment,
    pdf: &Path,
    view: bool,
    page: (f64, f64),
    done: mpsc::Sender<Result<(), String>>,
) {
    let fail = |done: mpsc::Sender<Result<(), String>>, message: String| {
        let _ = done.send(Err(message));
    };
    let environment = match environment.cast::<ICoreWebView2Environment6>() {
        Ok(environment) => environment,
        Err(error) => {
            fail(done, format!("Couldn't make the PDF. {error}"));
            return;
        }
    };
    let core = match core.cast::<ICoreWebView2_7>() {
        Ok(core) => core,
        Err(error) => {
            fail(done, format!("Couldn't make the PDF. {error}"));
            return;
        }
    };
    let settings = match unsafe { environment.CreatePrintSettings() } {
        Ok(settings) => settings,
        Err(error) => {
            fail(done, format!("Couldn't make the PDF. {error}"));
            return;
        }
    };
    let prepared = unsafe {
        settings
            .SetOrientation(COREWEBVIEW2_PRINT_ORIENTATION_PORTRAIT)
            .and_then(|_| settings.SetScaleFactor(1.0))
            .and_then(|_| settings.SetShouldPrintBackgrounds(true))
            .and_then(|_| settings.SetShouldPrintHeaderAndFooter(false))
            .and_then(|_| settings.SetShouldPrintSelectionOnly(false))
            .and_then(|_| {
                if view {
                    settings
                        .SetPageWidth(page.0)
                        .and_then(|_| settings.SetPageHeight(page.1))
                        .and_then(|_| settings.SetMarginTop(0.0))
                        .and_then(|_| settings.SetMarginBottom(0.0))
                        .and_then(|_| settings.SetMarginLeft(0.0))
                        .and_then(|_| settings.SetMarginRight(0.0))
                } else {
                    settings
                        .SetPageWidth(8.5)
                        .and_then(|_| settings.SetPageHeight(11.0))
                        .and_then(|_| settings.SetMarginTop(0.5))
                        .and_then(|_| settings.SetMarginBottom(0.5))
                        .and_then(|_| settings.SetMarginLeft(0.5))
                        .and_then(|_| settings.SetMarginRight(0.5))
                }
            })
    };
    if let Err(error) = prepared {
        fail(done, format!("Couldn't make the PDF. {error}"));
        return;
    }
    let wide = CoTaskMemPWSTR::from(pdf.to_string_lossy().as_ref());
    let finished = done.clone();
    let handler = PrintToPdfCompletedHandler::create(Box::new(move |result, saved| {
        if let Err(error) = result {
            let _ = finished.send(Err(format!("Couldn't write the PDF. {error}")));
            return Ok(());
        }
        if !saved {
            let _ = finished.send(Err("Couldn't write the PDF.".into()));
            return Ok(());
        }
        let _ = finished.send(Ok(()));
        Ok(())
    }));
    if let Err(error) = unsafe { core.PrintToPdf(*wide.as_ref().as_pcwstr(), &settings, &handler) }
    {
        fail(done, format!("Couldn't write the PDF. {error}"));
    }
}
