//! Last resort when the browser itself stops answering.
//!
//! Every control in the browser UI runs on the main thread, so once that thread is stuck the
//! window can't be closed from inside the app. The hang watchdog calls `offer` from its own
//! thread, and a native dialog on yet another thread asks whether to end the app. Ending it
//! also ends this app's WebView2 processes, so none are left running under the generic
//! "Microsoft Edge WebView2" name in Task Manager.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use tauri::AppHandle;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::UI::Controls::{
    TASKDIALOG_BUTTON, TASKDIALOG_NOTIFICATIONS, TASKDIALOGCONFIG, TASKDIALOGCONFIG_0,
    TD_WARNING_ICON, TDF_ALLOW_DIALOG_CANCELLATION, TDF_CALLBACK_TIMER, TDF_USE_COMMAND_LINKS,
    TDM_CLICK_BUTTON, TDN_CREATED, TDN_TIMER,
};
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_TOPMOST, IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO,
    MessageBoxW, PostMessageW, SWP_NOMOVE, SWP_NOSIZE, SetForegroundWindow, SetWindowPos,
};
use windows_core::{BOOL, HRESULT, HSTRING, PCWSTR, s, w};

use crate::status;

/// After saying "Keep waiting", a hang that goes on this long asks again.
const ASK_AGAIN: Duration = Duration::from_secs(30);
/// Closing the browser should take a second or two. Past this it is stuck in shutdown.
const EXIT_DEADLINE: Duration = Duration::from_secs(20);
const WEBVIEW_EXE: &str = "msedgewebview2.exe";
const CLOSE_BUTTON: i32 = 100;
const WAIT_BUTTON: i32 = 101;

static TITLE: OnceLock<String> = OnceLock::new();
static ASKING: AtomicBool = AtomicBool::new(false);
static RECOVERED: AtomicBool = AtomicBool::new(true);
static WAITED_AT: Mutex<Option<Instant>> = Mutex::new(None);
static EXITING: AtomicBool = AtomicBool::new(false);

/// Remembers the window title, so the dialog can name this profile without loading anything
/// while the main thread is stuck.
pub fn init(app: &AppHandle) {
    let _ = TITLE.set(crate::profiles::window_title(app));
}

/// The main thread answered again. An open dialog closes itself.
pub fn recovered() {
    RECOVERED.store(true, Ordering::SeqCst);
    if let Ok(mut waited) = WAITED_AT.lock() {
        *waited = None;
    }
}

/// The main thread has been stuck for a while: ask whether to end the browser. Called from
/// the watchdog thread on every tick of a hang, so it only opens one dialog at a time.
pub fn offer() {
    if unsafe { IsDebuggerPresent() } != 0 {
        return;
    }
    let waited_recently = WAITED_AT
        .lock()
        .ok()
        .and_then(|waited| *waited)
        .is_some_and(|at| at.elapsed() < ASK_AGAIN);
    if waited_recently || ASKING.swap(true, Ordering::SeqCst) {
        return;
    }
    RECOVERED.store(false, Ordering::SeqCst);
    let spawned = std::thread::Builder::new()
        .name("freeze-prompt".into())
        .spawn(|| {
            let close = ask();
            ASKING.store(false, Ordering::SeqCst);
            if RECOVERED.load(Ordering::SeqCst) {
                return;
            }
            if close {
                quit_now("closed from the not-responding dialog");
            }
            if let Ok(mut waited) = WAITED_AT.lock() {
                *waited = Some(Instant::now());
            }
        });
    if spawned.is_err() {
        ASKING.store(false, Ordering::SeqCst);
    }
}

/// The app is on its way out. If it is still running after `EXIT_DEADLINE`, something in
/// shutdown is stuck, so end it the hard way rather than leave a window that won't close.
pub fn arm_exit_deadline() {
    if EXITING.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("exit-deadline".into())
        .spawn(|| {
            std::thread::sleep(EXIT_DEADLINE);
            quit_now("still running long after it was closed");
        });
}

/// Ends this app's WebView2 processes, then this process. Other programs the browser opened
/// keep running.
pub fn quit_now(reason: &str) -> ! {
    eprintln!("force quit: {reason}");
    for (pid, exe) in status::child_processes() {
        if exe.eq_ignore_ascii_case(WEBVIEW_EXE) {
            status::terminate(pid);
        }
    }
    unsafe { TerminateProcess(GetCurrentProcess(), 1) };
    std::process::abort()
}

fn title() -> &'static str {
    TITLE.get().map(String::as_str).unwrap_or("ce-automator")
}

/// True when the user chose to close the browser.
fn ask() -> bool {
    let caption = HSTRING::from(title());
    let heading = HSTRING::from(format!("{} isn't responding", title()));
    let content = HSTRING::from(
        "A page or the browser itself stopped answering. Open tabs are already saved, so \
         closing now only loses what you typed in the last moment.",
    );
    let close = HSTRING::from(format!(
        "Close {}\nEnds the browser and its page processes right away.",
        title()
    ));
    let wait = HSTRING::from("Keep waiting\nAsks again if it is still stuck in 30 seconds.");
    match task_dialog(&caption, &heading, &content, &close, &wait) {
        Some(button) => button == CLOSE_BUTTON,
        None => message_box(&caption, &heading),
    }
}

type TaskDialogIndirect =
    unsafe extern "system" fn(*const TASKDIALOGCONFIG, *mut i32, *mut i32, *mut BOOL) -> HRESULT;

/// The pressed button, or `None` when comctl32 v6 is not loaded and the plain box must do.
fn task_dialog(
    caption: &HSTRING,
    heading: &HSTRING,
    content: &HSTRING,
    close: &HSTRING,
    wait: &HSTRING,
) -> Option<i32> {
    let module = unsafe { LoadLibraryW(w!("comctl32.dll")) }.ok()?;
    let proc = unsafe { GetProcAddress(module, s!("TaskDialogIndirect")) }?;
    let show: TaskDialogIndirect = unsafe { std::mem::transmute(proc) };
    let buttons = [
        TASKDIALOG_BUTTON {
            nButtonID: CLOSE_BUTTON,
            pszButtonText: PCWSTR(close.as_ptr()),
        },
        TASKDIALOG_BUTTON {
            nButtonID: WAIT_BUTTON,
            pszButtonText: PCWSTR(wait.as_ptr()),
        },
    ];
    let config = TASKDIALOGCONFIG {
        cbSize: std::mem::size_of::<TASKDIALOGCONFIG>() as u32,
        dwFlags: TDF_USE_COMMAND_LINKS | TDF_ALLOW_DIALOG_CANCELLATION | TDF_CALLBACK_TIMER,
        pszWindowTitle: PCWSTR(caption.as_ptr()),
        Anonymous1: TASKDIALOGCONFIG_0 {
            pszMainIcon: TD_WARNING_ICON,
        },
        pszMainInstruction: PCWSTR(heading.as_ptr()),
        pszContent: PCWSTR(content.as_ptr()),
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        nDefaultButton: WAIT_BUTTON,
        pfCallback: Some(dialog_event),
        ..Default::default()
    };
    let mut pressed = 0;
    let result = unsafe {
        show(
            &config,
            &mut pressed,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    result.is_ok().then_some(pressed)
}

unsafe extern "system" fn dialog_event(
    hwnd: HWND,
    event: TASKDIALOG_NOTIFICATIONS,
    _wparam: WPARAM,
    _lparam: LPARAM,
    _data: isize,
) -> HRESULT {
    // The browser window is frozen, so nothing else brings this dialog forward.
    if event == TDN_CREATED {
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE,
            );
            let _ = SetForegroundWindow(hwnd);
        }
    } else if event == TDN_TIMER && RECOVERED.load(Ordering::SeqCst) {
        unsafe {
            let _ = PostMessageW(
                Some(hwnd),
                TDM_CLICK_BUTTON.0 as u32,
                WPARAM(WAIT_BUTTON as usize),
                LPARAM(0),
            );
        }
    }
    HRESULT(0)
}

fn message_box(caption: &HSTRING, heading: &HSTRING) -> bool {
    let text = HSTRING::from(format!(
        "{heading}.\n\nYes closes it now. No keeps waiting.",
        heading = heading.to_string_lossy()
    ));
    let answer = unsafe {
        MessageBoxW(
            None,
            &text,
            caption,
            MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING | MB_TOPMOST | MB_SETFOREGROUND,
        )
    };
    answer == IDYES
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn IsDebuggerPresent() -> i32;
    fn GetCurrentProcess() -> *mut std::ffi::c_void;
    fn TerminateProcess(process: *mut std::ffi::c_void, exit_code: u32) -> i32;
}
