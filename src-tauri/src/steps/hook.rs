//! Low-level mouse and keyboard hooks for a steps recording. The callbacks copy the event to the
//! worker and pass it on. They never swallow input, and they skip input this app injected.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, GetKeyState};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, KBDLLHOOKSTRUCT, LLKHF_EXTENDED, MSG,
    MSLLHOOKSTRUCT, PostThreadMessageW, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx,
    WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN,
    WM_MBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEWHEEL, WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP,
    WM_SYSKEYDOWN,
};

use super::worker::{Button, Event, Key, Mods};

/// `dwExtraInfo` values that other modules of this app put on the input they send.
const OUR_MARKS: std::ops::RangeInclusive<usize> = 0xCE70_0E00..=0xCE70_0EFF;

static SINK: Mutex<Option<Sender<Event>>> = Mutex::new(None);
static THREAD: AtomicU32 = AtomicU32::new(0);

pub fn start(sink: Sender<Event>, capture_keyboard: bool) -> Result<(), String> {
    stop();
    *SINK
        .lock()
        .map_err(|_| "The input hook is busy.".to_string())? = Some(sink);
    let (ready, started) = mpsc::channel();
    thread::Builder::new()
        .name("steps-hook".into())
        .spawn(move || run(ready, capture_keyboard))
        .map_err(|error| format!("Couldn't watch the mouse and keyboard. {error}"))?;
    match started.recv_timeout(Duration::from_secs(3)) {
        Ok(result) => result,
        Err(_) => Err("Couldn't watch the mouse and keyboard.".into()),
    }
}

pub fn stop() {
    if let Ok(mut sink) = SINK.lock() {
        *sink = None;
    }
    let thread = THREAD.swap(0, Ordering::SeqCst);
    if thread != 0 {
        unsafe {
            let _ = PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}

fn send(event: Event) {
    if let Ok(sink) = SINK.lock() {
        if let Some(sink) = sink.as_ref() {
            let _ = sink.send(event);
        }
    }
}

fn run(ready: Sender<Result<(), String>>, capture_keyboard: bool) {
    unsafe {
        let mouse = match SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), None, 0) {
            Ok(hook) => hook,
            Err(error) => {
                let _ = ready.send(Err(format!("Couldn't watch the mouse. {error}")));
                return;
            }
        };
        let keyboard = if capture_keyboard {
            match SetWindowsHookExW(WH_KEYBOARD_LL, Some(key_proc), None, 0) {
                Ok(hook) => Some(hook),
                Err(error) => {
                    let _ = UnhookWindowsHookEx(mouse);
                    let _ = ready.send(Err(format!("Keyboard recording unavailable: {error}")));
                    return;
                }
            }
        } else {
            None
        };
        THREAD.store(GetCurrentThreadId(), Ordering::SeqCst);
        let _ = ready.send(Ok(()));
        let mut message = MSG::default();
        loop {
            let status = GetMessageW(&mut message, None, 0, 0);
            if status.0 == 0 || status.0 == -1 {
                break;
            }
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        if let Some(keyboard) = keyboard {
            let _ = UnhookWindowsHookEx(keyboard);
        }
        let _ = UnhookWindowsHookEx(mouse);
    }
}

unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let info = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        if !OUR_MARKS.contains(&info.dwExtraInfo) {
            let x = info.pt.x;
            let y = info.pt.y;
            let wheel = (info.mouseData >> 16) as u16 as i16 as i32;
            let event = match wparam.0 as u32 {
                WM_LBUTTONDOWN => Some(Event::Down {
                    button: Button::Left,
                    x,
                    y,
                }),
                WM_LBUTTONUP => Some(Event::Up {
                    button: Button::Left,
                    x,
                    y,
                }),
                WM_RBUTTONDOWN => Some(Event::Down {
                    button: Button::Right,
                    x,
                    y,
                }),
                WM_RBUTTONUP => Some(Event::Up {
                    button: Button::Right,
                    x,
                    y,
                }),
                WM_MBUTTONDOWN => Some(Event::Down {
                    button: Button::Middle,
                    x,
                    y,
                }),
                WM_MBUTTONUP => Some(Event::Up {
                    button: Button::Middle,
                    x,
                    y,
                }),
                WM_MOUSEWHEEL => Some(Event::Wheel {
                    delta: wheel,
                    horizontal: false,
                    x,
                    y,
                }),
                WM_MOUSEHWHEEL => Some(Event::Wheel {
                    delta: wheel,
                    horizontal: true,
                    x,
                    y,
                }),
                _ => None,
            };
            if let Some(event) = event {
                send(event);
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" fn key_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let message = wparam.0 as u32;
        if (message == WM_KEYDOWN || message == WM_SYSKEYDOWN)
            && !OUR_MARKS.contains(&info.dwExtraInfo)
            && !super::shortcuts::foreground_is_ours()
        {
            send(Event::Key(Key {
                vk: info.vkCode as u16,
                scan: info.scanCode,
                extended: info.flags.contains(LLKHF_EXTENDED),
                mods: modifiers(),
            }));
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

fn modifiers() -> Mods {
    Mods {
        ctrl: down(&[0x11, 0xA2, 0xA3]),
        alt: down(&[0x12, 0xA4, 0xA5]),
        shift: down(&[0x10, 0xA0, 0xA1]),
        win: down(&[0x5B, 0x5C]),
        alt_gr: down(&[0xA5]),
        caps: unsafe { GetKeyState(0x14) } & 1 != 0,
    }
}

fn down(keys: &[i32]) -> bool {
    keys.iter()
        .any(|vk| unsafe { GetAsyncKeyState(*vk) } as u16 & 0x8000 != 0)
}
