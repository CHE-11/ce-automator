//! CEF page views for the `page-engine-cef` test build.
//!
//! Windows CEF here runs without a renderer sandbox. Since Chromium M138 the sandbox
//! broker can only be created by a binary built with Chromium's toolchain, and CEF's
//! `bootstrap.exe` loads the application as a DLL, which this Tauri executable is not.
//! `SandboxPolicy::Required` in Tauri 3's `tauri-runtime-cef` refuses to start for the
//! same reason. This feature is not the `pnpm tauri dev` default. Do not use it as a
//! daily browser for arbitrary sites.
//!
//! The cache is `%LOCALAPPDATA%\com.ce.automator\cef`, a sibling of the WebView2 `profile`
//! folder. A second WebView2 environment on that profile hangs, and CEF cannot read it.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex, OnceLock};

use cef::args::Args;
use cef::rc::Rc;
use cef::{
    App, Browser, BrowserSettings, CefString, Client, DisplayHandler, Errorcode, Frame, ImplApp,
    ImplBrowser, ImplBrowserHost, ImplClient, ImplDisplayHandler, ImplFrame, ImplLifeSpanHandler,
    ImplLoadHandler, ImplTask, LifeSpanHandler, LoadHandler, Rect, Settings, Task, ThreadId,
    WindowInfo, WrapApp, WrapClient, WrapDisplayHandler, WrapLifeSpanHandler, WrapLoadHandler,
    WrapTask, browser_host_create_browser, currently_on, execute_process, initialize, post_task,
    wrap_app, wrap_client, wrap_display_handler, wrap_life_span_handler, wrap_load_handler,
    wrap_task,
};
use tauri::{AppHandle, Manager};
use url::Url;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    SWP_NOACTIVATE, SWP_NOZORDER, SWP_SHOWWINDOW, SetWindowPos,
};

use super::{PageBounds, PageEngine};

pub struct CefEngine;

pub static ENGINE: CefEngine = CefEngine;

static READY: AtomicBool = AtomicBool::new(false);
static APP: OnceLock<AppHandle> = OnceLock::new();
static WINDOWS: LazyLock<Mutex<HashMap<u32, isize>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static PENDING: LazyLock<Mutex<HashMap<u32, String>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
/// Tabs whose browser has been created. `PAGES` is local to the CEF UI thread, so the
/// Tauri thread cannot use it to decide between a load and a queued URL.
static LIVE: LazyLock<Mutex<HashSet<u32>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
/// Tabs closed before `on_after_created`. The browser is closed as soon as it exists.
static DROPPED: LazyLock<Mutex<HashSet<u32>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

thread_local! {
    static PAGES: RefCell<HashMap<u32, Browser>> = RefCell::new(HashMap::new());
}

const LOAD: u8 = 1;
const BACK: u8 = 2;
const FORWARD: u8 = 3;
const RELOAD: u8 = 4;
const STOP: u8 = 5;
const ZOOM: u8 = 6;
const FOCUS: u8 = 7;
const CLOSE: u8 = 8;

pub fn attach(app: &AppHandle) {
    let _ = APP.set(app.clone());
}

pub fn bootstrap() {
    // Windows renderer sandbox is off. Comparison build only, not `pnpm tauri dev`.
    eprintln!(
        "page-engine-cef: Windows renderer sandbox is off. This is a comparison build, not the default browser."
    );
    let args = Box::leak(Box::new(Args::new()));
    // CEF subprocesses are relaunched with `--type=renderer` (and similar). They must
    // exit from `execute_process` and never start Tauri.
    let subprocess = std::env::args().any(|arg| arg == "--type" || arg.starts_with("--type="));
    let app = Box::leak(Box::new(CefHost::new()));
    let code = execute_process(Some(args.as_main_args()), Some(app), std::ptr::null_mut());
    if subprocess {
        std::process::exit(if code >= 0 { code } else { 1 });
    }
    if code >= 0 {
        std::process::exit(code);
    }

    let root = cache_root();
    let cache = root.join("cache");
    let _ = std::fs::create_dir_all(&cache);
    let settings = Settings {
        no_sandbox: 1,
        multi_threaded_message_loop: 1,
        persist_session_cookies: 1,
        root_cache_path: CefString::from(root.to_string_lossy().as_ref()),
        cache_path: CefString::from(cache.to_string_lossy().as_ref()),
        ..Settings::default()
    };
    let started = initialize(
        Some(args.as_main_args()),
        Some(&settings),
        Some(app),
        std::ptr::null_mut(),
    );
    if started == 1 {
        READY.store(true, Ordering::SeqCst);
    } else {
        eprintln!("cef: initialize failed ({started})");
    }
}

fn cache_root() -> PathBuf {
    let local = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    // Sibling of the WebView2 profile directory. Never open `...\profile`.
    local.join("com.ce.automator").join("cef")
}

wrap_app! {
    struct CefHost;
    impl App {}
}

wrap_display_handler! {
    struct PageDisplay {
        tab: u32,
    }
    impl DisplayHandler {
        fn on_address_change(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            url: Option<&CefString>,
        ) {
            let url = cef_text(url);
            if url.is_empty() {
                return;
            }
            let tab = self.tab;
            on_main(move |app| crate::tabs::note_engine_load(app, tab, &url, true, false));
        }

        fn on_title_change(&self, _browser: Option<&mut Browser>, title: Option<&CefString>) {
            let title = cef_text(title);
            let tab = self.tab;
            on_main(move |app| crate::tabs::note_engine_title(app, tab, &title));
        }

        fn on_loading_progress_change(&self, _browser: Option<&mut Browser>, progress: f64) {
            let tab = self.tab;
            let progress = (progress.clamp(0.0, 1.0) * 100.0).round() as u8;
            on_main(move |app| crate::tabs::note_engine_progress(app, tab, progress));
        }
    }
}

wrap_load_handler! {
    struct PageLoad {
        tab: u32,
    }
    impl LoadHandler {
        fn on_loading_state_change(
            &self,
            _browser: Option<&mut Browser>,
            is_loading: i32,
            can_go_back: i32,
            can_go_forward: i32,
        ) {
            let tab = self.tab;
            let loading = is_loading != 0;
            on_main(move |app| {
                crate::tabs::note_engine_history(app, tab, can_go_back != 0, can_go_forward != 0);
                if loading {
                    crate::tabs::note_engine_loading(app, tab, true);
                }
            });
        }

        fn on_load_end(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            _http_status_code: i32,
        ) {
            if frame.as_ref().is_some_and(|frame| !frame_is_main(frame)) {
                return;
            }
            let tab = self.tab;
            on_main(move |app| {
                let url = crate::tabs::tab_page_url(app, tab).unwrap_or_default();
                crate::tabs::note_engine_load(app, tab, &url, false, true);
                crate::engine::bench_navigation("cef", &url);
            });
        }

        fn on_load_error(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            error_code: Errorcode,
            error_text: Option<&CefString>,
            failed_url: Option<&CefString>,
        ) {
            if frame.as_ref().is_some_and(|frame| !frame_is_main(frame)) {
                return;
            }
            // A cancelled navigation is not a failure the chrome should replace the page with.
            if error_code == Errorcode::ABORTED {
                return;
            }
            let tab = self.tab;
            let code = error_code.get_raw().to_string();
            let detail = cef_text(error_text);
            let url = cef_text(failed_url);
            on_main(move |app| {
                crate::tabs::note_engine_failure(app, tab, &url, &code, &detail);
            });
        }
    }
}

wrap_life_span_handler! {
    struct PageLife {
        tab: u32,
    }
    impl LifeSpanHandler {
        fn on_after_created(&self, browser: Option<&mut Browser>) {
            let Some(browser) = browser else {
                return;
            };
            let dropped = DROPPED.lock().ok().is_some_and(|dropped| dropped.contains(&self.tab));
            if dropped {
                if let Some(host) = browser.host() {
                    host.close_browser(1);
                }
                return;
            }
            remember_window(self.tab, browser);
            let owned = browser.clone();
            let tab = self.tab;
            PAGES.with(|pages| {
                pages.borrow_mut().insert(tab, owned);
            });
            if let Ok(mut live) = LIVE.lock() {
                live.insert(tab);
            }
            if let Some(url) = take_pending(tab) {
                load_on_ui(tab, &url);
            }
        }

        fn do_close(&self, _browser: Option<&mut Browser>) -> i32 {
            0
        }

        fn on_before_close(&self, _browser: Option<&mut Browser>) {
            let tab = self.tab;
            PAGES.with(|pages| {
                pages.borrow_mut().remove(&tab);
            });
            if let Ok(mut windows) = WINDOWS.lock() {
                windows.remove(&tab);
            }
            if let Ok(mut live) = LIVE.lock() {
                live.remove(&tab);
            }
        }
    }
}

wrap_client! {
    struct PageClient {
        tab: u32,
    }
    impl Client {
        fn display_handler(&self) -> Option<cef::DisplayHandler> {
            Some(PageDisplay::new(self.tab))
        }

        fn load_handler(&self) -> Option<cef::LoadHandler> {
            Some(PageLoad::new(self.tab))
        }

        fn life_span_handler(&self) -> Option<cef::LifeSpanHandler> {
            Some(PageLife::new(self.tab))
        }
    }
}

wrap_task! {
    struct UiCall {
        tab: u32,
        action: u8,
        url: String,
        zoom: f64,
    }
    impl Task {
        fn execute(&self) {
            dispatch(self.tab, self.action, &self.url, self.zoom);
        }
    }
}

fn frame_is_main(frame: &Frame) -> bool {
    frame.is_main() != 0
}

fn cef_text(value: Option<&CefString>) -> String {
    value.map(|value| value.to_string()).unwrap_or_default()
}

fn remember_window(tab: u32, browser: &mut Browser) {
    let Some(host) = browser.host() else {
        return;
    };
    let handle = host.window_handle();
    let raw = handle.0 as isize;
    if raw == 0 {
        return;
    }
    if let Ok(mut windows) = WINDOWS.lock() {
        windows.insert(tab, raw);
    }
}

fn take_pending(tab: u32) -> Option<String> {
    PENDING
        .lock()
        .ok()
        .and_then(|mut pending| pending.remove(&tab))
}

fn on_main(work: impl FnOnce(&AppHandle) + Send + 'static) {
    let Some(app) = APP.get().cloned() else {
        return;
    };
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || work(&handle));
}

fn post_ui(tab: u32, action: u8, url: String, zoom: f64) {
    if currently_on(ThreadId::UI) == 1 {
        dispatch(tab, action, &url, zoom);
        return;
    }
    let mut task = UiCall::new(tab, action, url, zoom);
    // `post_task` add-refs. Dropping `task` releases our reference; CEF keeps its own.
    let _ = post_task(ThreadId::UI, Some(&mut task));
}

fn dispatch(tab: u32, action: u8, url: &str, zoom: f64) {
    match action {
        LOAD => load_on_ui(tab, url),
        BACK => history_on_ui(tab, true),
        FORWARD => history_on_ui(tab, false),
        RELOAD => reload_on_ui(tab),
        STOP => stop_on_ui(tab),
        ZOOM => zoom_on_ui(tab, zoom),
        FOCUS => focus_on_ui(tab),
        CLOSE => close_on_ui(tab),
        _ => {}
    }
}

fn with_page(tab: u32, visit: impl FnOnce(&mut Browser)) {
    PAGES.with(|pages| {
        let mut pages = pages.borrow_mut();
        if let Some(browser) = pages.get_mut(&tab) {
            visit(browser);
        }
    });
}

fn load_on_ui(tab: u32, url: &str) {
    let url = CefString::from(url);
    with_page(tab, |browser| {
        if let Some(frame) = browser.main_frame() {
            frame.load_url(Some(&url));
        }
    });
}

fn history_on_ui(tab: u32, back: bool) {
    with_page(tab, |browser| {
        if back {
            browser.go_back();
        } else {
            browser.go_forward();
        }
    });
}

fn reload_on_ui(tab: u32) {
    with_page(tab, |browser| browser.reload());
}

fn stop_on_ui(tab: u32) {
    with_page(tab, |browser| browser.stop_load());
}

fn zoom_on_ui(tab: u32, factor: f64) {
    if !factor.is_finite() || factor <= 0.0 {
        return;
    }
    let level = factor.ln() / 1.2_f64.ln();
    with_page(tab, |browser| {
        if let Some(host) = browser.host() {
            host.set_zoom_level(level);
        }
    });
}

fn focus_on_ui(tab: u32) {
    with_page(tab, |browser| {
        if let Some(host) = browser.host() {
            host.set_focus(1);
        }
    });
    if let Some(raw) = WINDOWS
        .lock()
        .ok()
        .and_then(|windows| windows.get(&tab).copied())
    {
        unsafe {
            let _ = SetFocus(Some(HWND(raw as *mut std::ffi::c_void)));
        }
    }
}

fn close_on_ui(tab: u32) {
    with_page(tab, |browser| {
        if let Some(host) = browser.host() {
            host.close_browser(1);
        }
    });
    PAGES.with(|pages| {
        pages.borrow_mut().remove(&tab);
    });
    if let Ok(mut windows) = WINDOWS.lock() {
        windows.remove(&tab);
    }
    if let Ok(mut live) = LIVE.lock() {
        live.remove(&tab);
    }
}

fn parent_handle(app: &AppHandle, id: u32) -> Result<cef::sys::cef_window_handle_t, String> {
    let label = crate::tabs::tab_window_label(app, id).ok_or("That tab is no longer open.")?;
    let window = app
        .get_window(&label)
        .ok_or("The browser window is missing.")?;
    let hwnd = window.hwnd().map_err(|error| error.to_string())?;
    Ok(cef::sys::HWND(hwnd.0.cast()))
}

impl PageEngine for CefEngine {
    fn open(&self, app: &AppHandle, id: u32, _label: &str, url: Url) -> Result<(), String> {
        if !READY.load(Ordering::SeqCst) {
            return Err("CEF did not start.".into());
        }
        if let Ok(mut dropped) = DROPPED.lock() {
            dropped.remove(&id);
        }
        let parent = parent_handle(app, id)?;
        let bounds = Rect {
            x: -10000,
            y: -10000,
            width: 800,
            height: 600,
        };
        let info = WindowInfo::default().set_as_child(parent, &bounds);
        let mut client = PageClient::new(id);
        let address = CefString::from(url.as_str());
        let started = browser_host_create_browser(
            Some(&info),
            Some(&mut client),
            Some(&address),
            Some(&BrowserSettings::default()),
            None,
            None,
        );
        // `browser_host_create_browser` add-refs the client. Dropping it here leaves CEF's ref.
        drop(client);
        if started != 1 {
            return Err("CEF could not open this page.".into());
        }
        Ok(())
    }

    fn close(&self, _app: &AppHandle, id: u32) {
        if let Ok(mut dropped) = DROPPED.lock() {
            dropped.insert(id);
        }
        let _ = PENDING.lock().map(|mut pending| pending.remove(&id));
        let live = LIVE.lock().ok().is_some_and(|live| live.contains(&id));
        if live {
            post_ui(id, CLOSE, String::new(), 1.0);
        }
    }

    fn navigate(&self, _app: &AppHandle, id: u32, url: &Url) -> Result<(), String> {
        if !READY.load(Ordering::SeqCst) {
            return Err("CEF did not start.".into());
        }
        let address = url.to_string();
        let known = LIVE.lock().ok().is_some_and(|live| live.contains(&id));
        if known {
            post_ui(id, LOAD, address, 1.0);
        } else if let Ok(mut pending) = PENDING.lock() {
            pending.insert(id, address);
        }
        Ok(())
    }

    fn back(&self, _app: &AppHandle, id: u32) {
        post_ui(id, BACK, String::new(), 1.0);
    }

    fn forward(&self, _app: &AppHandle, id: u32) {
        post_ui(id, FORWARD, String::new(), 1.0);
    }

    fn reload(&self, _app: &AppHandle, id: u32) -> Result<(), String> {
        post_ui(id, RELOAD, String::new(), 1.0);
        Ok(())
    }

    fn stop(&self, _app: &AppHandle, id: u32) {
        post_ui(id, STOP, String::new(), 1.0);
    }

    fn zoom(&self, _app: &AppHandle, id: u32, factor: f64) -> Result<(), String> {
        post_ui(id, ZOOM, String::new(), factor);
        Ok(())
    }

    fn focus(&self, _app: &AppHandle, id: u32) {
        post_ui(id, FOCUS, String::new(), 1.0);
    }

    fn place(&self, _app: &AppHandle, id: u32, bounds: PageBounds) {
        let Some(raw) = WINDOWS
            .lock()
            .ok()
            .and_then(|windows| windows.get(&id).copied())
        else {
            return;
        };
        let hwnd = HWND(raw as *mut std::ffi::c_void);
        let flags = if bounds.parked {
            SWP_NOACTIVATE | SWP_NOZORDER
        } else {
            SWP_NOZORDER | SWP_SHOWWINDOW
        };
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                None,
                bounds.x,
                bounds.y,
                bounds.width as i32,
                bounds.height as i32,
                flags,
            );
        }
    }
}
