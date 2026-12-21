//! Live document extraction for automation and capture, and printing saved downloads.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, mpsc};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, LogicalPosition, LogicalSize, Manager, Webview, WebviewUrl};
use url::Url;

use crate::{files, tabs, webview2};

const READ_FAILURE: &str = "Couldn't read this page.";

static NEXT_HOST: AtomicU32 = AtomicU32::new(1);
/// The webview behind an open print dialog, and the temp file to delete with it.
/// A saved download is not deleted. Closed when the next print starts.
static DIALOG_HOST: Mutex<Option<(String, Option<PathBuf>)>> = Mutex::new(None);

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct ExtractedPage {
    pub title: String,
    pub url: String,
    pub html: String,
    pub lang: String,
    pub byline: String,
    pub site_name: String,
    pub published: String,
    /// JSON-LD, `__NEXT_DATA__` and hydration state the page shipped. Scripts are not in `html`.
    pub embedded_data: Vec<String>,
}

/// Copies the live document into standalone HTML: no scripts, absolute URLs, lazy images
/// resolved, and styles that only exist in the CSSOM written out as text.
const EXTRACT_SCRIPT: &str = r##"(async () => {
  const base = document.baseURI;
  const absolute = (value) => {
    try { return new URL(value, base).href; } catch { return value; }
  };
  const absoluteSrcset = (value) => value.split(",").map((part) => {
    const bits = part.trim().split(/\s+/);
    if (!bits[0]) return "";
    bits[0] = absolute(bits[0]);
    return bits.join(" ");
  }).filter(Boolean).join(", ");
  const liveStyles = Array.from(document.querySelectorAll("style"));
  const liveCanvases = Array.from(document.querySelectorAll("canvas"));
  const liveImages = Array.from(document.querySelectorAll("img"));
  const clone = document.documentElement.cloneNode(true);

  const EMBEDDED_LIMIT = 4 * 1024 * 1024;
  const embeddedData = [];
  const keepEmbedded = (text) => {
    if (typeof text === "string" && text.trim() && text.length <= EMBEDDED_LIMIT) embeddedData.push(text);
  };
  document.querySelectorAll("script[type='application/ld+json'], script#__NEXT_DATA__").forEach((script) => {
    keepEmbedded(script.textContent || "");
  });
  for (const name of ["__preloadedData", "__APOLLO_STATE__", "__INITIAL_STATE__", "__NUXT__"]) {
    try {
      const value = window[name];
      if (value && typeof value === "object") keepEmbedded(JSON.stringify(value));
    } catch {}
  }

  clone.querySelectorAll("style").forEach((style, index) => {
    const live = liveStyles[index];
    if (!live || style.textContent.trim()) return;
    try {
      const rules = live.sheet ? Array.from(live.sheet.cssRules).map((rule) => rule.cssText) : [];
      style.textContent = rules.join("\n");
    } catch {}
  });
  clone.querySelectorAll("canvas").forEach((canvas, index) => {
    const live = liveCanvases[index];
    if (!live) return;
    try {
      const image = document.createElement("img");
      image.src = live.toDataURL("image/png");
      image.width = live.width;
      image.height = live.height;
      image.setAttribute("style", live.getAttribute("style") || "");
      image.className = live.className;
      canvas.replaceWith(image);
    } catch {}
  });
  clone.querySelectorAll("img").forEach((image, index) => {
    const live = liveImages[index];
    const lazy = image.getAttribute("data-src") || image.getAttribute("data-lazy-src")
      || image.getAttribute("data-original") || image.getAttribute("data-url");
    const current = live && live.currentSrc && !live.currentSrc.startsWith("data:") ? live.currentSrc : "";
    const src = image.getAttribute("src") || "";
    if (current) {
      image.setAttribute("src", current);
    } else if (lazy && (!src || src.startsWith("data:") || /blank|placeholder|lazy|spacer/i.test(src))) {
      image.setAttribute("src", lazy);
    }
    const lazySet = image.getAttribute("data-srcset") || image.getAttribute("data-lazy-srcset");
    if (lazySet && !image.getAttribute("srcset")) image.setAttribute("srcset", lazySet);
    image.removeAttribute("loading");
    image.removeAttribute("decoding");
  });
  clone.querySelectorAll("source[data-srcset]").forEach((source) => {
    if (!source.getAttribute("srcset")) source.setAttribute("srcset", source.getAttribute("data-srcset"));
  });

  clone.querySelectorAll("script, noscript, base, link[rel~='preload'], link[rel~='modulepreload'], link[rel~='prefetch'], link[rel~='dns-prefetch'], link[rel~='preconnect'], meta[http-equiv]").forEach((node) => node.remove());
  clone.querySelectorAll("input[type='password' i], input[autocomplete*='password' i]").forEach((node) => node.removeAttribute("value"));
  clone.querySelectorAll("*").forEach((node) => {
    for (const attribute of Array.from(node.attributes)) {
      const name = attribute.name.toLowerCase();
      if (name.startsWith("on")) {
        node.removeAttribute(attribute.name);
      } else if (name === "src" || name === "href" || name === "poster" || name === "action" || name === "data") {
        if (/^\s*javascript:/i.test(attribute.value)) {
          node.removeAttribute(attribute.name);
        } else if (attribute.value && !attribute.value.startsWith("#") && !/^(data|blob|about|mailto|tel):/i.test(attribute.value)) {
          node.setAttribute(attribute.name, absolute(attribute.value));
        }
      } else if (name === "srcset") {
        node.setAttribute(attribute.name, absoluteSrcset(attribute.value));
      }
    }
  });

  let head = clone.querySelector("head");
  if (!head) {
    head = document.createElement("head");
    clone.insertBefore(head, clone.firstChild);
  }
  const baseElement = document.createElement("base");
  baseElement.setAttribute("href", base);
  head.insertBefore(baseElement, head.firstChild);
  if (document.adoptedStyleSheets && document.adoptedStyleSheets.length) {
    const adopted = document.createElement("style");
    try {
      adopted.textContent = document.adoptedStyleSheets
        .map((sheet) => Array.from(sheet.cssRules).map((rule) => rule.cssText).join("\n"))
        .join("\n");
      head.appendChild(adopted);
    } catch {}
  }

  const meta = (selector) => {
    const element = document.querySelector(selector);
    return element ? (element.getAttribute("content") || "").trim() : "";
  };
  const readBlob = async (url) => {
    try {
      const blob = await fetch(url).then((response) => response.blob());
      return await new Promise((resolve) => {
        const reader = new FileReader();
        reader.onload = () => resolve(typeof reader.result === "string" ? reader.result : "");
        reader.onerror = () => resolve("");
        reader.readAsDataURL(blob);
      });
    } catch {
      return "";
    }
  };
  await Promise.all(Array.from(clone.querySelectorAll("[src], [poster]")).map(async (node) => {
    for (const name of ["src", "poster"]) {
      const value = node.getAttribute(name) || "";
      if (!value.startsWith("blob:")) continue;
      const data = await readBlob(value);
      if (data) node.setAttribute(name, data);
    }
  }));
  return {
    title: (meta("meta[property='og:title']") || document.title || "").trim(),
    url: location.href,
    html: "<!DOCTYPE html>\n" + clone.outerHTML,
    lang: document.documentElement.lang || "",
    byline: meta("meta[name='author']") || meta("meta[property='article:author']"),
    siteName: meta("meta[property='og:site_name']") || location.hostname,
    published: meta("meta[property='article:published_time']") || meta("meta[name='date']"),
    embeddedData,
  };
})()"##;

/// Waits for images and web fonts in the print host so the PDF does not catch them half loaded.
const SETTLE_SCRIPT: &str = r#"(async () => {
  const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  const pending = Array.from(document.images).filter((image) => !image.complete);
  await Promise.race([
    Promise.all([
      ...pending.map((image) => new Promise((resolve) => {
        image.addEventListener("load", resolve, { once: true });
        image.addEventListener("error", resolve, { once: true });
      })),
      document.fonts ? document.fonts.ready : Promise.resolve(),
    ]),
    sleep(10000),
  ]);
  await sleep(150);
  return true;
})()"#;

pub fn extract_page(app: &AppHandle, id: u32) -> Result<ExtractedPage, String> {
    let webview =
        tabs::page_view(app, id).ok_or("That tab is closed or its page is not loaded.")?;
    let value = webview2::evaluate(
        &webview,
        EXTRACT_SCRIPT,
        Duration::from_secs(30),
        READ_FAILURE,
    )?;
    serde_json::from_value(value).map_err(|error| format!("{READ_FAILURE} {error}"))
}

const DIALOG_FAILURE: &str = "Couldn't open the print dialog.";

/// Opens the Windows print dialog for a file this browser can show.
/// Other documents go to the app Windows has registered to print them.
pub fn print_saved_file(app: &AppHandle, path: &Path) -> Result<(), String> {
    if !path.is_file() {
        return Err("That file is no longer on disk.".into());
    }
    if renders_for_print(path) {
        print_file_dialog(app, path)
    } else {
        files::print_document(path)
    }
}

fn print_file_dialog(app: &AppHandle, path: &Path) -> Result<(), String> {
    close_dialog_host(app);
    let url = Url::from_file_path(path)
        .map_err(|_| format!("{DIALOG_FAILURE} That file path can't be opened."))?;
    let webview = spawn_host(app, url, DIALOG_FAILURE)?;
    if path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
    {
        std::thread::sleep(Duration::from_millis(400));
    }
    if let Ok(mut host) = DIALOG_HOST.lock() {
        *host = Some((webview.label().to_string(), None));
    }
    let shown = webview2::show_print_dialog(&webview);
    if shown.is_err() {
        close_dialog_host(app);
    }
    shown
}

fn renders_for_print(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.to_ascii_lowercase())
            .as_deref(),
        Some(
            "pdf"
                | "html"
                | "htm"
                | "xhtml"
                | "svg"
                | "xml"
                | "png"
                | "jpg"
                | "jpeg"
                | "gif"
                | "webp"
                | "bmp"
                | "txt"
                | "md"
                | "markdown"
                | "log"
                | "csv"
                | "json"
        )
    )
}

pub fn open_file(path: &str) -> Result<(), String> {
    files::open_with_default(Path::new(path))
}

pub fn show_file(path: &str) -> Result<(), String> {
    files::reveal_path(Path::new(path))
}

fn close_dialog_host(app: &AppHandle) {
    let previous = DIALOG_HOST.lock().ok().and_then(|mut host| host.take());
    if let Some((label, file)) = previous {
        if let Some(webview) = app.get_webview(&label) {
            let _ = webview.close();
        }
        if let Some(file) = file {
            let _ = std::fs::remove_file(file);
        }
    }
}

/// Loads `html` in a webview parked off the window and waits until it has finished loading.
fn spawn_host(app: &AppHandle, url: Url, failure: &str) -> Result<Webview, String> {
    let window = app
        .get_window(&tabs::focused_window(app))
        .or_else(|| app.get_window(tabs::WINDOW))
        .ok_or("The browser window is missing.")?;
    let number = NEXT_HOST.fetch_add(1, Ordering::Relaxed);
    let label = format!("print-host-{number}");
    let (tx, rx) = mpsc::channel::<()>();
    let loaded = Mutex::new(Some(tx));
    let builder = tabs::base_builder(app, &label, WebviewUrl::External(url))
        .focused(false)
        .on_page_load(move |_, payload| {
            if matches!(payload.event(), PageLoadEvent::Finished) {
                if let Some(tx) = loaded.lock().ok().and_then(|mut sender| sender.take()) {
                    let _ = tx.send(());
                }
            }
        });
    let webview = window
        .add_child(
            builder,
            LogicalPosition::new(-20000.0, -20000.0),
            LogicalSize::new(1024.0, 1400.0),
        )
        .map_err(|error| format!("{failure} {error}"))?;
    if rx.recv_timeout(Duration::from_secs(45)).is_err() {
        let _ = webview.close();
        return Err(format!("{failure} The page took too long to load."));
    }
    let _ = webview2::evaluate(&webview, SETTLE_SCRIPT, Duration::from_secs(15), failure);
    Ok(webview)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::renders_for_print;
    #[test]
    fn files_the_browser_can_show_print_in_the_dialog() {
        assert!(renders_for_print(Path::new("notes.PDF")));
        assert!(renders_for_print(Path::new(r"C:\Downloads\photo.png")));
        assert!(renders_for_print(Path::new("page.html")));
        assert!(!renders_for_print(Path::new("report.docx")));
        assert!(!renders_for_print(Path::new("archive.zip")));
    }

}
