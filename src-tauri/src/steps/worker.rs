//! Turns raw input into steps. A press is photographed as soon as it arrives, before the program
//! reacts to it, then held briefly so a second press can make it a double-click. Typed characters
//! collect into one step per field and stay in memory until that step is written.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetDoubleClickTime, GetKeyboardLayout, ToUnicodeEx,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, GetWindowThreadProcessId, IsIconic, IsWindow, SM_CXDOUBLECLK, SM_CXDRAG,
};

use super::describe;
use super::library::{self, Frame, Point, Session, SessionEntry, Step};
use super::shot::{self, Shot};
use super::uia::{self, Element, Window};
use super::{Control, StepsFile};

const TYPING_IDLE: Duration = Duration::from_secs(2);
const SCROLL_IDLE: Duration = Duration::from_millis(900);
const REPEAT_WINDOW: Duration = Duration::from_millis(1800);
const FOCUS_SETTLE: Duration = Duration::from_millis(900);
const CLICK_CAUSED_FOCUS: Duration = Duration::from_millis(1500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    pub alt_gr: bool,
    pub caps: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Key {
    pub vk: u16,
    pub scan: u32,
    pub extended: bool,
    pub mods: Mods,
}

/// The screen or window chosen before recording. Empty follows the pointer, which is what the
/// shortcut does.
#[derive(Clone, Copy, Debug, Default)]
pub struct Aim {
    /// An `HMONITOR`, or 0.
    pub monitor: isize,
    /// A top-level `HWND`, or 0.
    pub window: isize,
}

pub fn aim_from(scope: &str, target: &str) -> Result<Aim, String> {
    if target.is_empty() {
        return Ok(Aim::default());
    }
    let id = target
        .parse::<isize>()
        .map_err(|_| "Choose a screen or a window.".to_string())?;
    if scope == "window" {
        let hwnd = HWND(id as *mut core::ffi::c_void);
        if id == 0 || !unsafe { IsWindow(Some(hwnd)).as_bool() } {
            return Err("That window is no longer open.".into());
        }
        if unsafe { IsIconic(hwnd).as_bool() } {
            return Err("Restore that window, then start recording.".into());
        }
        return Ok(Aim {
            monitor: 0,
            window: id,
        });
    }
    if shot::monitor_bounds(id).is_none() {
        return Err("Choose a screen to record.".into());
    }
    Ok(Aim {
        monitor: id,
        window: 0,
    })
}

pub enum Event {
    Down {
        button: Button,
        x: i32,
        y: i32,
    },
    Up {
        button: Button,
        x: i32,
        y: i32,
    },
    Wheel {
        delta: i32,
        horizontal: bool,
        x: i32,
        y: i32,
    },
    Key(Key),
    Comment(String),
    Screenshot,
    Stop(Sender<Result<SessionEntry, String>>),
}

struct PendingClick {
    button: Button,
    x: i32,
    y: i32,
    pressed: Instant,
    at: u64,
    shot: Option<Shot>,
    window: Option<Window>,
    element: Option<Element>,
    released: Option<(i32, i32, Instant)>,
    double: bool,
}

/// Never store keystrokes when UI Automation cannot classify the focused field.
fn hide_typing(masked: bool, field: Option<&Element>) -> bool {
    masked || field.is_none_or(|element| element.password)
}

struct Typing {
    text: String,
    masked: bool,
    window: Option<Window>,
    element: Option<Element>,
    last: Instant,
    at: u64,
}

struct Scrolling {
    notches: i32,
    remainder: i32,
    horizontal: bool,
    x: i32,
    y: i32,
    window: Option<Window>,
    element: Option<Element>,
    last: Instant,
    at: u64,
}

struct Job {
    shot: Shot,
    image: String,
    thumb: String,
}

pub struct Context {
    app: AppHandle,
    control: Arc<Control>,
    settings: StepsFile,
    dir: PathBuf,
    session: Session,
    aim: Aim,
    counter: u32,
    pending: Option<PendingClick>,
    typing: Option<Typing>,
    scroll: Option<Scrolling>,
    last_keys: Option<(String, isize, Instant)>,
    foreground: isize,
    focus_ready: Instant,
    last_click: Option<(isize, Instant)>,
    last_publish: Instant,
    writer: Option<(mpsc::SyncSender<Job>, JoinHandle<()>)>,
    limit_hit: bool,
}

impl Context {
    pub fn new(
        app: AppHandle,
        control: Arc<Control>,
        settings: StepsFile,
        dir: PathBuf,
        session: Session,
        aim: Aim,
    ) -> Self {
        Self {
            app,
            control,
            settings,
            dir,
            session,
            aim,
            counter: 0,
            pending: None,
            typing: None,
            scroll: None,
            last_keys: None,
            foreground: 0,
            focus_ready: Instant::now() + FOCUS_SETTLE,
            last_click: None,
            last_publish: Instant::now(),
            writer: None,
            limit_hit: false,
        }
    }
}

pub fn run(mut context: Context, events: Receiver<Event>) {
    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    context.start_writer();
    context.foreground = uia::foreground_hwnd();
    loop {
        match events.recv_timeout(Duration::from_millis(120)) {
            Ok(Event::Stop(reply)) => {
                context.flush_all(None);
                let _ = reply.send(context.finish());
                break;
            }
            Ok(event) => context.handle(event),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                context.flush_all(None);
                let _ = context.finish();
                break;
            }
        }
        context.tick();
    }
    if com {
        unsafe { CoUninitialize() };
    }
}

fn double_click_ms() -> u128 {
    u128::from(unsafe { GetDoubleClickTime() }.clamp(200, 900))
}

fn double_click_slop() -> i32 {
    unsafe { GetSystemMetrics(SM_CXDOUBLECLK) }.max(4)
}

fn drag_slop() -> i32 {
    unsafe { GetSystemMetrics(SM_CXDRAG) }.max(4) * 2
}

impl Context {
    fn paused(&self) -> bool {
        self.control.paused.load(Ordering::Relaxed)
    }

    fn masked(&self) -> bool {
        self.control.masked.load(Ordering::Relaxed)
    }

    fn excluded(&self, window: Option<&Window>) -> bool {
        window.is_some_and(|window| self.settings.excludes(&window.exe))
    }

    fn start_writer(&mut self) {
        // Each uncompressed 4K frame occupies about 32 MiB. Bound the encoding backlog.
        let (sender, jobs) = mpsc::sync_channel::<Job>(2);
        let dir = self.dir.clone();
        let format = self.session.image_format.clone();
        let quality = self.settings.jpeg_quality;
        let app = self.app.clone();
        let handle = thread::Builder::new()
            .name("steps-writer".into())
            .spawn(move || {
                for job in jobs {
                    if let Err(error) =
                        shot::save(&job.shot, &dir, &job.image, &job.thumb, &format, quality)
                    {
                        let _ = app.emit("steps-error", error);
                    }
                }
            });
        if let Ok(handle) = handle {
            self.writer = Some((sender, handle));
        }
    }

    fn handle(&mut self, event: Event) {
        if self.paused() || self.limit_hit {
            return;
        }
        match event {
            Event::Down { button, x, y } => self.on_down(button, x, y),
            Event::Up { button, x, y } => self.on_up(button, x, y),
            Event::Wheel {
                delta,
                horizontal,
                x,
                y,
            } => self.on_wheel(delta, horizontal, x, y),
            Event::Key(key) => self.on_key(key),
            Event::Comment(text) => self.on_comment(text),
            Event::Screenshot => self.on_screenshot(),
            Event::Stop(_) => {}
        }
    }

    fn capture(&self, x: i32, y: i32, window: Option<&Window>) -> Option<Shot> {
        if self.paused() || self.excluded(window) {
            return None;
        }
        if self.aim.window != 0 {
            return shot::grab_window(self.aim.window);
        }
        if self.aim.monitor != 0 {
            return shot::monitor_bounds(self.aim.monitor).and_then(shot::grab);
        }
        if self.session.scope == "window" {
            return shot::grab_window(window?.hwnd);
        }
        shot::grab(shot::monitor_rect(x, y))
    }

    fn off_point(&self, x: i32, y: i32) -> bool {
        if self.aim.window != 0 {
            return !uia::window_at(x, y).is_some_and(|window| window.belongs_to(self.aim.window));
        }
        if self.aim.monitor != 0 {
            return !shot::monitor_contains(self.aim.monitor, x, y);
        }
        false
    }

    fn off_window(&self, window: Option<&Window>) -> bool {
        if self.aim.window != 0 {
            return !window.is_some_and(|window| window.belongs_to(self.aim.window));
        }
        if self.aim.monitor != 0 {
            let Some(window) = window else {
                return true;
            };
            let Some(rect) = shot::window_rect(window.hwnd) else {
                return true;
            };
            return !shot::monitor_contains(
                self.aim.monitor,
                rect.left + rect.width / 2,
                rect.top + rect.height / 2,
            );
        }
        false
    }

    fn on_down(&mut self, button: Button, x: i32, y: i32) {
        if self.paused() {
            return;
        }
        if let Some(pending) = self.pending.as_mut() {
            if pending.button == button
                && button == Button::Left
                && !pending.double
                && pending
                    .released
                    .is_some_and(|(_, _, at)| at.elapsed().as_millis() <= double_click_ms())
                && (pending.x - x).abs() <= double_click_slop()
                && (pending.y - y).abs() <= double_click_slop()
            {
                pending.double = true;
                pending.released = None;
                return;
            }
        }
        let window = uia::window_at(x, y);
        if window.as_ref().is_some_and(Window::is_ours) {
            return;
        }
        if self.excluded(window.as_ref()) {
            self.discard_typing();
            self.flush_all(None);
            return;
        }
        if self.off_point(x, y) {
            self.flush_all(None);
            return;
        }
        let shot = self.capture(x, y, window.as_ref());
        self.flush_all(shot.as_ref());
        let element = uia::element_at(x, y);
        if let Some(window) = window.as_ref() {
            self.last_click = Some((window.hwnd, Instant::now()));
        }
        self.pending = Some(PendingClick {
            button,
            x,
            y,
            pressed: Instant::now(),
            at: self.control.elapsed_ms(),
            shot,
            window,
            element,
            released: None,
            double: false,
        });
    }

    fn on_up(&mut self, button: Button, x: i32, y: i32) {
        let Some(pending) = self.pending.as_mut() else {
            return;
        };
        if pending.button != button {
            return;
        }
        if pending.double {
            self.commit_click(None);
            return;
        }
        let dragged = (pending.x - x).abs() > drag_slop() || (pending.y - y).abs() > drag_slop();
        if dragged && button == Button::Left {
            self.commit_click(Some((x, y)));
            return;
        }
        if button != Button::Left {
            self.commit_click(None);
            return;
        }
        pending.released = Some((x, y, Instant::now()));
    }

    fn commit_click(&mut self, drag_to: Option<(i32, i32)>) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        let kind = match (pending.button, pending.double, drag_to.is_some()) {
            (_, _, true) => "drag",
            (Button::Left, true, _) => "doubleClick",
            (Button::Left, false, _) => "click",
            (Button::Right, _, _) => "rightClick",
            (Button::Middle, _, _) => "middleClick",
        };
        let mut step = Step {
            kind: kind.into(),
            at: pending.at,
            ..Step::default()
        };
        fill_window(&mut step, pending.window.as_ref());
        if let Some(shot) = pending.shot.as_ref() {
            step.click = point_in(shot, pending.x, pending.y);
            if let Some((x, y)) = drag_to {
                step.drag_to = point_in(shot, x, y);
            }
            step.target = pending
                .element
                .as_ref()
                .and_then(|element| frame_in(shot, element, Some((pending.x, pending.y))));
        }
        step.element = pending.element;
        self.push(step, pending.shot);
    }

    fn on_wheel(&mut self, delta: i32, horizontal: bool, x: i32, y: i32) {
        if self.paused() || delta == 0 {
            return;
        }
        let window = uia::window_at(x, y);
        if window.as_ref().is_some_and(Window::is_ours) || self.excluded(window.as_ref()) {
            return;
        }
        if self.off_point(x, y) {
            self.flush_scroll();
            return;
        }
        let same = self.scroll.as_ref().is_some_and(|scroll| {
            scroll.horizontal == horizontal
                && scroll.window.as_ref().map(|w| w.hwnd) == window.as_ref().map(|w| w.hwnd)
                && (scroll.notches + scroll.remainder).signum() == delta.signum()
        });
        if !same {
            self.commit_pending();
            self.flush_typing(None);
            self.flush_scroll();
            let element = uia::element_at(x, y);
            self.scroll = Some(Scrolling {
                notches: 0,
                remainder: 0,
                horizontal,
                x,
                y,
                window,
                element,
                last: Instant::now(),
                at: self.control.elapsed_ms(),
            });
        }
        if let Some(scroll) = self.scroll.as_mut() {
            // Precision touchpads send small deltas. 120 is one notch.
            scroll.remainder += delta;
            scroll.notches += scroll.remainder / 120;
            scroll.remainder %= 120;
            scroll.last = Instant::now();
        }
    }

    fn flush_scroll(&mut self) {
        let Some(scroll) = self.scroll.take() else {
            return;
        };
        let notches = if scroll.notches == 0 {
            scroll.remainder.signum()
        } else {
            scroll.notches
        };
        let shot = self.capture(scroll.x, scroll.y, scroll.window.as_ref());
        let mut step = Step {
            kind: "scroll".into(),
            at: scroll.at,
            scroll: notches,
            horizontal: scroll.horizontal,
            ..Step::default()
        };
        fill_window(&mut step, scroll.window.as_ref());
        if let Some(shot) = shot.as_ref() {
            step.click = point_in(shot, scroll.x, scroll.y);
        }
        step.element = scroll.element;
        self.push(step, shot);
    }

    fn on_key(&mut self, key: Key) {
        if self.paused() || !self.settings.capture_keyboard {
            return;
        }
        if is_modifier(key.vk) {
            return;
        }
        let window = uia::foreground();
        if window.as_ref().is_some_and(Window::is_ours) {
            return;
        }
        if self.excluded(window.as_ref()) {
            self.discard_typing();
            return;
        }
        if self.off_window(window.as_ref()) {
            self.flush_typing(None);
            return;
        }
        let mods = key.mods;
        let text = if mods.win || (mods.ctrl && !mods.alt_gr) || (mods.alt && !mods.alt_gr) {
            None
        } else {
            translate(&key, window.as_ref())
        };
        if let Some(text) = text {
            self.type_text(&text, window);
            return;
        }
        let ctrl = mods.ctrl && !mods.alt_gr;
        let alt = mods.alt && !mods.alt_gr;
        let mut label = super::shortcuts::label(ctrl, alt, mods.shift, mods.win, key.vk);
        if label.ends_with('+') || label.is_empty() {
            let Some(name) = extra_key_name(key.vk) else {
                return;
            };
            label = format!("{label}{name}");
        }
        if super::shortcuts::owns(&label)
            || label == "Alt+Tab"
            || label == "Alt+Shift+Tab"
            || label.starts_with("Win+Tab")
        {
            return;
        }
        let plain = !ctrl && !alt && !mods.win;
        if plain && key.vk == 0x08 {
            if let Some(typing) = self.typing.as_mut() {
                typing.text.pop();
                typing.last = Instant::now();
                return;
            }
        }
        if plain && (key.vk == 0x0D || key.vk == 0x09) && self.typing.is_some() {
            let name = if key.vk == 0x0D { "Enter" } else { "Tab" };
            let ending = if mods.shift && key.vk == 0x09 {
                "Shift+Tab"
            } else {
                name
            };
            self.flush_typing_with(None, ending);
            return;
        }
        self.commit_pending();
        self.flush_typing(None);
        self.flush_scroll();
        self.press_keys(label, window);
    }

    fn type_text(&mut self, text: &str, window: Option<Window>) {
        let hwnd = window.as_ref().map(|w| w.hwnd);
        if self
            .typing
            .as_ref()
            .is_some_and(|typing| typing.window.as_ref().map(|w| w.hwnd) != hwnd)
        {
            self.flush_typing(None);
        }
        if self.typing.is_none() {
            self.commit_pending();
            self.flush_scroll();
            self.last_keys = None;
            let element = uia::focused();
            self.typing = Some(Typing {
                text: String::new(),
                masked: hide_typing(self.masked(), element.as_ref()),
                window,
                element,
                last: Instant::now(),
                at: self.control.elapsed_ms(),
            });
        }
        if let Some(typing) = self.typing.as_mut() {
            if !typing.masked && typing.text.chars().count() < 2000 {
                typing.text.push_str(text);
            }
            if self.control.masked.load(Ordering::Relaxed) {
                typing.masked = true;
                typing.text.clear();
            }
            typing.last = Instant::now();
        }
    }

    fn discard_typing(&mut self) {
        self.typing = None;
    }

    fn flush_typing(&mut self, shot: Option<&Shot>) {
        self.flush_typing_inner(shot, "");
    }

    fn flush_typing_with(&mut self, shot: Option<&Shot>, ending: &str) {
        self.flush_typing_inner(shot, ending);
    }

    fn flush_typing_inner(&mut self, shot: Option<&Shot>, ending: &str) {
        let Some(mut typing) = self.typing.take() else {
            return;
        };
        if self.masked() {
            typing.masked = true;
            typing.text.clear();
        }
        if typing.text.trim().is_empty() && !typing.masked {
            if !ending.is_empty() {
                self.press_keys(ending.to_string(), typing.window);
            }
            return;
        }
        let shot = match shot {
            Some(shot) => Some(Shot {
                rect: shot.rect,
                bgra: shot.bgra.clone(),
            }),
            None => {
                let (x, y) = crate::screen_capture::cursor();
                self.capture(x, y, typing.window.as_ref())
            }
        };
        let mut step = Step {
            kind: "type".into(),
            at: typing.at,
            masked: typing.masked,
            text: if typing.masked {
                String::new()
            } else {
                typing.text
            },
            keys: ending.to_string(),
            ..Step::default()
        };
        fill_window(&mut step, typing.window.as_ref());
        if let (Some(shot), Some(element)) = (shot.as_ref(), typing.element.as_ref()) {
            step.target = frame_in(shot, element, None);
        }
        step.element = typing.element;
        self.push(step, shot);
    }

    fn press_keys(&mut self, label: String, window: Option<Window>) {
        let hwnd = window.as_ref().map(|w| w.hwnd).unwrap_or(0);
        if let Some((last, last_hwnd, at)) = self.last_keys.as_ref() {
            if *last == label && *last_hwnd == hwnd && at.elapsed() <= REPEAT_WINDOW {
                if let Some(step) = self.session.steps.last_mut() {
                    if step.kind == "keys" && step.keys == label {
                        step.count = step.count.max(1) + 1;
                        if !step.edited {
                            step.description = describe::describe(step);
                        }
                        let step = step.clone();
                        self.last_keys = Some((label, hwnd, Instant::now()));
                        self.saved(&step);
                        return;
                    }
                }
            }
        }
        let (x, y) = crate::screen_capture::cursor();
        let shot = self.capture(x, y, window.as_ref());
        let mut step = Step {
            kind: "keys".into(),
            at: self.control.elapsed_ms(),
            keys: label.clone(),
            count: 1,
            ..Step::default()
        };
        fill_window(&mut step, window.as_ref());
        self.last_keys = Some((label, hwnd, Instant::now()));
        self.push(step, shot);
    }

    fn on_comment(&mut self, text: String) {
        self.flush_all(None);
        let window = if self.aim.window != 0 {
            uia::by_handle(self.aim.window)
        } else {
            uia::foreground().filter(|window| !window.is_ours())
        };
        if self.excluded(window.as_ref()) {
            return;
        }
        let (x, y) = crate::screen_capture::cursor();
        let shot = self.capture(x, y, window.as_ref());
        let mut step = Step {
            kind: "comment".into(),
            at: self.control.elapsed_ms(),
            text,
            ..Step::default()
        };
        fill_window(&mut step, window.as_ref());
        self.push(step, shot);
    }

    fn on_screenshot(&mut self) {
        self.flush_all(None);
        let window = if self.aim.window != 0 {
            uia::by_handle(self.aim.window)
        } else {
            uia::foreground().filter(|window| !window.is_ours())
        };
        if self.excluded(window.as_ref()) {
            return;
        }
        let (x, y) = crate::screen_capture::cursor();
        let shot = self.capture(x, y, window.as_ref());
        let mut step = Step {
            kind: "screenshot".into(),
            at: self.control.elapsed_ms(),
            ..Step::default()
        };
        fill_window(&mut step, window.as_ref());
        self.push(step, shot);
    }

    fn commit_pending(&mut self) {
        if self.pending.is_some() {
            self.commit_click(None);
        }
    }

    fn flush_all(&mut self, shot: Option<&Shot>) {
        self.commit_pending();
        self.flush_typing(shot);
        self.flush_scroll();
    }

    fn tick(&mut self) {
        let waited = self.pending.as_ref().is_some_and(|pending| {
            pending
                .released
                .is_some_and(|(_, _, at)| at.elapsed().as_millis() > double_click_ms())
                || pending.pressed.elapsed() > Duration::from_secs(8)
        });
        if waited {
            self.commit_click(None);
        }
        if self
            .typing
            .as_ref()
            .is_some_and(|typing| typing.last.elapsed() > TYPING_IDLE)
        {
            self.flush_typing(None);
        }
        if self
            .scroll
            .as_ref()
            .is_some_and(|scroll| scroll.last.elapsed() > SCROLL_IDLE)
        {
            self.flush_scroll();
        }
        self.watch_focus();
        if self.last_publish.elapsed() > Duration::from_secs(1) {
            super::publish(&self.app, &self.control);
            self.last_publish = Instant::now();
        }
    }

    /// A window that comes forward without a click on it, through Alt+Tab, the taskbar, or a
    /// program opening it, gets its own step.
    fn watch_focus(&mut self) {
        let hwnd = uia::foreground_hwnd();
        if hwnd == self.foreground || hwnd == 0 {
            return;
        }
        self.foreground = hwnd;
        if Instant::now() < self.focus_ready || self.paused() {
            return;
        }
        if self
            .last_click
            .is_some_and(|(clicked, at)| clicked == hwnd && at.elapsed() < CLICK_CAUSED_FOCUS)
        {
            return;
        }
        let Some(window) = uia::foreground() else {
            return;
        };
        if window.is_ours()
            || window.is_shell()
            || window.title.is_empty()
            || !uia::is_visible(hwnd)
        {
            return;
        }
        if self.excluded(Some(&window)) {
            self.discard_typing();
            return;
        }
        if self.off_window(Some(&window)) {
            return;
        }
        self.flush_all(None);
        let rect = shot::window_rect(window.hwnd);
        let (x, y) = rect
            .map(|rect| (rect.left + rect.width / 2, rect.top + rect.height / 2))
            .unwrap_or_else(crate::screen_capture::cursor);
        let shot = self.capture(x, y, Some(&window));
        let mut step = Step {
            kind: "focus".into(),
            at: self.control.elapsed_ms(),
            ..Step::default()
        };
        fill_window(&mut step, Some(&window));
        if let (Some(shot), Some(rect)) = (shot.as_ref(), rect) {
            if self.session.scope != "window" {
                step.target = frame_of(
                    shot,
                    rect.left,
                    rect.top,
                    rect.left + rect.width,
                    rect.top + rect.height,
                );
            }
        }
        self.push(step, shot);
    }

    fn push(&mut self, mut step: Step, shot: Option<Shot>) {
        if self.limit_hit {
            return;
        }
        self.counter += 1;
        step.id = format!("s{}", self.counter);
        step.timestamp = library::now_ms();
        if let Some(shot) = shot {
            let extension = if self.session.image_format == "jpeg" {
                "jpg"
            } else {
                "png"
            };
            step.image = format!("step-{:03}.{extension}", self.counter);
            step.thumb = format!("thumb-{:03}.jpg", self.counter);
            step.width = shot.width();
            step.height = shot.height();
            if let Some((writer, _)) = self.writer.as_ref() {
                let _ = writer.send(Job {
                    shot,
                    image: step.image.clone(),
                    thumb: step.thumb.clone(),
                });
            }
        }
        step.description = describe::describe(&step);
        if step.kind != "keys" {
            self.last_keys = None;
        }
        self.session.steps.push(step.clone());
        self.saved(&step);
        if self.session.steps.len() as u32 >= self.control.max_steps && !self.limit_hit {
            self.limit_hit = true;
            let app = self.app.clone();
            thread::spawn(move || {
                let _ = super::stop_and_open(&app);
            });
        }
    }

    /// The step list on disk follows every change, so a crash keeps what was recorded.
    fn saved(&mut self, step: &Step) {
        if let Err(error) = library::save_session(&self.dir, &self.session) {
            let _ = self.app.emit("steps-error", error);
        }
        self.control
            .steps
            .store(self.session.steps.len() as u32, Ordering::Relaxed);
        if let Ok(mut last) = self.control.last.lock() {
            *last = step.description.clone();
        }
        let _ = self.app.emit("steps-step", step);
        super::publish(&self.app, &self.control);
        self.last_publish = Instant::now();
    }

    fn finish(&mut self) -> Result<SessionEntry, String> {
        if let Some((writer, handle)) = self.writer.take() {
            drop(writer);
            let _ = handle.join();
        }
        if self.session.steps.is_empty() {
            let _ = std::fs::remove_dir_all(&self.dir);
            return Err("No steps were recorded.".into());
        }
        self.session.ended_at = library::now_ms();
        self.session.duration_ms = self.control.elapsed_ms();
        if self.session.title.trim().is_empty() {
            self.session.title = describe::title_for(&self.session);
            self.session.title_edited = false;
        }
        library::save_session(&self.dir, &self.session)?;
        let entry = library::entry_of(&self.session);
        library::upsert(entry.clone());
        Ok(entry)
    }
}

fn fill_window(step: &mut Step, window: Option<&Window>) {
    if let Some(window) = window {
        step.app = window.app.clone();
        step.exe = window.exe.clone();
        step.window = window.title.clone();
    }
}

fn point_in(shot: &Shot, x: i32, y: i32) -> Option<Point> {
    let rect = shot.rect;
    if rect.width <= 0 || rect.height <= 0 {
        return None;
    }
    let fx = (x - rect.left) as f32 / rect.width as f32;
    let fy = (y - rect.top) as f32 / rect.height as f32;
    ((0.0..=1.0).contains(&fx) && (0.0..=1.0).contains(&fy)).then_some(Point { x: fx, y: fy })
}

fn frame_of(shot: &Shot, left: i32, top: i32, right: i32, bottom: i32) -> Option<Frame> {
    let rect = shot.rect;
    let left = left.max(rect.left);
    let top = top.max(rect.top);
    let right = right.min(rect.left + rect.width);
    let bottom = bottom.min(rect.top + rect.height);
    if right - left < 4 || bottom - top < 4 {
        return None;
    }
    let frame = Frame {
        x: (left - rect.left) as f32 / rect.width as f32,
        y: (top - rect.top) as f32 / rect.height as f32,
        width: (right - left) as f32 / rect.width as f32,
        height: (bottom - top) as f32 / rect.height as f32,
    };
    // A box around most of the picture points at nothing.
    (frame.width * frame.height <= 0.6).then_some(frame)
}

/// The control's box, when it still holds the spot that was clicked.
fn frame_in(shot: &Shot, element: &Element, point: Option<(i32, i32)>) -> Option<Frame> {
    let bounds = element.bounds?;
    if let Some((x, y)) = point {
        let slack = 6;
        if x < bounds.left - slack
            || x > bounds.right + slack
            || y < bounds.top - slack
            || y > bounds.bottom + slack
        {
            return None;
        }
    }
    frame_of(shot, bounds.left, bounds.top, bounds.right, bounds.bottom)
}

fn is_modifier(vk: u16) -> bool {
    matches!(
        vk,
        0x10 | 0x11 | 0x12 | 0x14 | 0x5B | 0x5C | 0x90 | 0x91 | 0xA0..=0xA5
    )
}

/// The character a key makes in the window's keyboard layout, without disturbing dead keys.
fn translate(key: &Key, window: Option<&Window>) -> Option<String> {
    let mut state = [0u8; 256];
    if key.mods.shift {
        state[0x10] = 0x80;
    }
    if key.mods.caps {
        state[0x14] = 0x01;
    }
    if key.mods.alt_gr {
        state[0x11] = 0x80;
        state[0x12] = 0x80;
        state[0xA5] = 0x80;
    }
    let thread = window
        .map(|window| unsafe {
            GetWindowThreadProcessId(
                windows::Win32::Foundation::HWND(window.hwnd as *mut core::ffi::c_void),
                None,
            )
        })
        .unwrap_or(0);
    let layout = unsafe { GetKeyboardLayout(thread) };
    let mut buffer = [0u16; 8];
    let scan = key.scan | if key.extended { 0xE000 } else { 0 };
    let count = unsafe {
        ToUnicodeEx(
            u32::from(key.vk),
            scan,
            &state,
            &mut buffer,
            0x4,
            Some(layout),
        )
    };
    if count <= 0 {
        return None;
    }
    let text = String::from_utf16_lossy(&buffer[..count as usize]);
    let text: String = text.chars().filter(|c| !c.is_control()).collect();
    (!text.is_empty()).then_some(text)
}

/// Names for keys the shared hotkey table does not know.
fn extra_key_name(vk: u16) -> Option<&'static str> {
    Some(match vk {
        0x2C => "PrintScreen",
        0x13 => "Pause",
        0x5D => "Menu",
        0x6A => "Numpad*",
        0x6B => "Numpad+",
        0x6D => "Numpad-",
        0x6E => "Numpad.",
        0x6F => "Numpad/",
        0xAD => "Mute",
        0xAE => "Volume Down",
        0xAF => "Volume Up",
        0xB0 => "Next Track",
        0xB1 => "Previous Track",
        0xB3 => "Play/Pause",
        0xA6 => "Browser Back",
        0xA7 => "Browser Forward",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::{frame_of, point_in};
    use crate::screen_capture::Rect;
    use crate::steps::shot::Shot;

    #[test]
    fn sensitive_and_unidentified_fields_remain_masked() {
        let mut field = super::Element::default();
        assert!(!super::hide_typing(false, Some(&field)));
        assert!(super::hide_typing(true, Some(&field)));
        field.password = true;
        assert!(super::hide_typing(false, Some(&field)));
        assert!(super::hide_typing(false, None));
    }

    fn shot() -> Shot {
        Shot {
            rect: Rect {
                left: 100,
                top: 50,
                width: 1000,
                height: 500,
            },
            bgra: Vec::new(),
        }
    }

    #[test]
    fn points_are_fractions_of_the_screenshot() {
        let point = point_in(&shot(), 600, 300).unwrap();
        assert!((point.x - 0.5).abs() < 1e-6);
        assert!((point.y - 0.5).abs() < 1e-6);
        assert!(point_in(&shot(), 0, 0).is_none());
    }

    #[test]
    fn a_box_over_the_whole_picture_is_dropped() {
        assert!(frame_of(&shot(), 100, 50, 1100, 550).is_none());
        let frame = frame_of(&shot(), 200, 100, 300, 150).unwrap();
        assert!((frame.width - 0.1).abs() < 1e-6);
    }
}
