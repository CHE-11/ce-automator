//! Watches the user's own mouse and keyboard while a desktop demonstration is recording.
//! Events are observed and passed on. Nothing is swallowed, so Windows shortcuts keep working.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

use tauri::AppHandle;
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, HC_ACTION, HHOOK, KBDLLHOOKSTRUCT,
    LLKHF_INJECTED, LLKHF_LOWER_IL_INJECTED, LLKHF_UP, MSG, MSLLHOOKSTRUCT, PM_NOREMOVE,
    PeekMessageW, PostThreadMessageW, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx,
    WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_QUIT,
    WM_RBUTTONDOWN, WM_SYSKEYDOWN,
};

use super::flows::{self, FlowStep};

static APP: OnceLock<AppHandle> = OnceLock::new();
static STOP: AtomicBool = AtomicBool::new(false);
static THREAD: AtomicU32 = AtomicU32::new(0);
static KEYBOARD: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static MOUSE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn typed() -> &'static Mutex<String> {
    static TYPED: OnceLock<Mutex<String>> = OnceLock::new();
    TYPED.get_or_init(|| Mutex::new(String::new()))
}

pub fn start(app: AppHandle) -> Result<(), String> {
    if THREAD.load(Ordering::Acquire) != 0 {
        return Ok(());
    }
    let _ = APP.set(app);
    STOP.store(false, Ordering::Release);
    std::thread::Builder::new()
        .name("desktop-teach".into())
        .spawn(|| unsafe { hook_loop() })
        .map_err(|error| error.to_string())?;
    Ok(())
}

pub fn stop() {
    STOP.store(true, Ordering::Release);
    flush();
    let thread = THREAD.swap(0, Ordering::AcqRel);
    if thread != 0 {
        unsafe {
            let _ = PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn flush() {
    let text = typed().lock().expect("teach keys").split_off(0);
    if text.is_empty() {
        return;
    }
    push(FlowStep {
        kind: "desktopType".into(),
        text,
        ..flows::new_step()
    });
}

unsafe fn hook_loop() {
    let mut message = MSG::default();
    let _ = unsafe { PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE) };
    THREAD.store(
        unsafe { windows::Win32::System::Threading::GetCurrentThreadId() },
        Ordering::Release,
    );
    let keyboard = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), None, 0) };
    let mouse = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), None, 0) };
    match (keyboard, mouse) {
        (Ok(keyboard), Ok(mouse)) => {
            KEYBOARD.store(keyboard.0 as usize, Ordering::Release);
            MOUSE.store(mouse.0 as usize, Ordering::Release);
        }
        _ => {
            THREAD.store(0, Ordering::Release);
            return;
        }
    }
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.as_bool() {
        let _ = unsafe { TranslateMessage(&message) };
        unsafe { DispatchMessageW(&message) };
    }
    unhook(KEYBOARD.swap(0, Ordering::AcqRel));
    unhook(MOUSE.swap(0, Ordering::AcqRel));
    THREAD.store(0, Ordering::Release);
}

fn unhook(address: usize) {
    if address != 0 {
        let hook = HHOOK(address as *mut core::ffi::c_void);
        unsafe {
            let _ = UnhookWindowsHookEx(hook);
        }
    }
}

unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && !STOP.load(Ordering::Relaxed) && lparam.0 != 0 {
        let info = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        let injected = (info.flags & (LLMHF_INJECTED | LLMHF_LOWER_IL_INJECTED)) != 0;
        if !injected {
            let message = wparam.0 as u32;
            let (button, clicks) = if message == WM_LBUTTONDOWN {
                ("", 1u8)
            } else if message == WM_LBUTTONDBLCLK {
                ("", 2)
            } else if message == WM_RBUTTONDOWN {
                ("right", 1)
            } else {
                ("", 0)
            };
            if clicks > 0 {
                flush();
                let title = super::desktop::window_at(info.pt.x, info.pt.y)
                    .map(|window| window.title)
                    .unwrap_or_default();
                push(FlowStep {
                    kind: "desktopClick".into(),
                    text: button.into(),
                    note: title,
                    clicks,
                    x: Some(info.pt.x as f64),
                    y: Some(info.pt.y as f64),
                    ..flows::new_step()
                });
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && !STOP.load(Ordering::Relaxed) && lparam.0 != 0 {
        let message = wparam.0 as u32;
        let down = message == WM_KEYDOWN || message == WM_SYSKEYDOWN;
        if down {
            let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
            let injected = (info.flags.0 & (LLKHF_INJECTED.0 | LLKHF_LOWER_IL_INJECTED.0)) != 0;
            let up = (info.flags.0 & LLKHF_UP.0) != 0;
            if !injected && !up {
                note_key(info.vkCode);
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

fn note_key(vk: u32) {
    match vk {
        0x10 | 0x11 | 0x12 | 0x5B | 0x5C | 0xA0 | 0xA1 | 0xA2 | 0xA3 | 0xA4 | 0xA5 => {}
        0x08 => {
            typed().lock().expect("teach keys").pop();
        }
        0x0D | 0x09 | 0x1B => {
            flush();
            let name = if vk == 0x0D {
                "Enter"
            } else if vk == 0x09 {
                "Tab"
            } else {
                "Escape"
            };
            push(FlowStep {
                kind: "press".into(),
                keys: name.into(),
                ..flows::new_step()
            });
        }
        0x20 => typed().lock().expect("teach keys").push(' '),
        0x30..=0x39 => typed()
            .lock()
            .expect("teach keys")
            .push(char::from_u32(vk).unwrap_or('?')),
        0x41..=0x5A => {
            let shift = unsafe { (GetAsyncKeyState(0x10) as u16) & 0x8000 != 0 };
            let letter = char::from_u32(vk).unwrap_or('?');
            typed().lock().expect("teach keys").push(if shift {
                letter
            } else {
                letter.to_ascii_lowercase()
            });
        }
        _ => {}
    }
}

fn push(step: FlowStep) {
    if let Some(app) = APP.get() {
        super::recorder::note_desktop(app, step);
    }
}

/// `MSLLHOOKSTRUCT.flags` injected bits. The windows crate does not name both of them.
const LLMHF_INJECTED: u32 = 0x01;
const LLMHF_LOWER_IL_INJECTED: u32 = 0x02;
