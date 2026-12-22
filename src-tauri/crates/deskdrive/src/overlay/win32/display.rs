use super::*;

#[test]
fn display_drag_handles_reverse_direction_and_negative_origins() {
    let area = rectangle((70, 80), (-230, -20)).unwrap();
    assert_eq!(
        (area.x, area.y, area.width, area.height),
        (-230, -20, 300, 100)
    );
    assert_eq!(rectangle((-230, -20), (70, 80)), Some(area));
    assert!(rectangle((30, 40), (31, 41)).is_none());
}

#[test]
#[ignore = "requires an interactive Windows desktop"]
fn native_display_picker() {
    use std::sync::atomic::AtomicBool;
    static CANCELLED: AtomicBool = AtomicBool::new(false);
    unsafe extern "system" fn cancel(_: HWND, _: u32, _: usize, _: u32) {
        CANCELLED.store(unsafe { EndMenu() } != 0, Ordering::Release);
    }
    let _pixels = PhysicalPixels::enter().unwrap();
    let desktop = Arc::new(Win32Desktop::new().unwrap());
    let mut picker = Picker::new(desktop.clone());
    desktop.choose(DisplayChoice::All);
    assert_eq!(desktop.preview(), Some(gdi::workspace().unwrap()));
    let area = rectangle((100, 100), (400, 280)).unwrap();
    desktop.choose(DisplayChoice::Area(area));
    assert_eq!(desktop.preview(), Some(area));
    // Register the layer class without connecting any provider or opening audio.
    let _windows = Windows::new().unwrap();
    picker.visible.store(true, Ordering::Release);
    picker.refresh();
    assert_eq!(picker.outline.last, Some(area));
    assert_eq!(picker.outline.edges.len(), 4);
    picker.hide();
    assert!(picker.outline.edges.is_empty());
    unsafe {
        let timer = SetTimer(null_mut(), 0, 800, Some(cancel));
        assert_ne!(timer, 0);
        menu(desktop.clone(), picker.visible.clone(), (350, 90));
        KillTimer(null_mut(), timer);
    }
    assert!(CANCELLED.load(Ordering::Acquire));
    assert_eq!(desktop.choice(), DisplayChoice::Area(area));
    desktop.choose(DisplayChoice::Window(0, 0));
    assert!(desktop.preview().is_none());
}
use crate::desktop::{Win32Desktop, win32::DisplayChoice};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON, VK_RBUTTON,
};

pub(super) struct Picker {
    desktop: Arc<Win32Desktop>,
    visible: Arc<AtomicBool>,
    menu: Option<std::thread::JoinHandle<()>>,
    outline: Outline,
    next: Instant,
}

impl Picker {
    pub(super) fn new(desktop: Arc<Win32Desktop>) -> Self {
        Self {
            desktop,
            visible: Default::default(),
            menu: None,
            outline: Outline::default(),
            next: Instant::now(),
        }
    }

    pub(super) fn open(&mut self, at: (i32, i32)) {
        if self.menu.as_ref().is_some_and(|m| !m.is_finished()) {
            return;
        }
        let desktop = self.desktop.clone();
        let visible = self.visible.clone();
        self.menu = Some(std::thread::spawn(move || menu(desktop, visible, at)));
    }

    pub(super) fn hide(&mut self) {
        self.outline = Outline::default();
    }

    pub(super) fn refresh(&mut self) {
        if Instant::now() < self.next {
            return;
        }
        self.next = Instant::now() + Duration::from_millis(150);
        if self.visible.load(Ordering::Acquire)
            && self.menu.as_ref().is_none_or(|m| m.is_finished())
            && let Some(bounds) = self.desktop.preview()
            && self.outline.draw(bounds).is_some()
        {
            return;
        }
        self.hide();
    }
}

// Four click-through strips avoid repainting an entire ultrawide bitmap.
#[derive(Default)]
struct Outline {
    edges: Vec<Layer>,
    last: Option<Rect>,
}

impl Outline {
    fn draw(&mut self, bounds: Rect) -> Option<()> {
        if self.last == Some(bounds) {
            return Some(());
        }
        let Rect {
            x,
            y,
            width,
            height,
        } = bounds;
        let t = 3.min(width).min(height);
        let top = Rect {
            height: t,
            ..bounds
        };
        let left = Rect { width: t, ..bounds };
        let strips = [
            top,
            Rect {
                y: y.saturating_add_unsigned(height - t),
                ..top
            },
            left,
            Rect {
                x: x.saturating_add_unsigned(width - t),
                ..left
            },
        ];
        for (i, strip) in strips.into_iter().enumerate() {
            if self.edges.len() == i {
                let edge = Layer::new(WS_EX_TRANSPARENT).ok()?;
                if !exclude_from_capture(edge.0) {
                    return None;
                }
                self.edges.push(edge);
            }
            let mut pixels = Pixmap::new(strip.width, strip.height)?;
            pixels.fill(tiny_skia::Color::from_rgba8(63, 221, 205, 255));
            let edge = &self.edges[i];
            edge.draw(&pixels, strip).ok()?;
            unsafe { ShowWindow(edge.0, SW_SHOWNOACTIVATE) };
        }
        self.last = Some(bounds);
        Some(())
    }
}

type Entry = (DisplayChoice, String);

unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> i32 {
    // EnumWindows calls synchronously with the list borrowed by menu().
    unsafe {
        let mut pid = 0;
        if IsWindowVisible(hwnd) != 0
            && IsIconic(hwnd) == 0
            && GetWindowThreadProcessId(hwnd, &mut pid) != 0
            && pid != std::process::id()
            && GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW == 0
        {
            let mut name = [0; 256];
            let n = GetWindowTextW(hwnd, name.as_mut_ptr(), 256);
            if n > 0 {
                let title = String::from_utf16_lossy(&name[..n as usize]).replace('&', "&&");
                (&mut *(data as *mut Vec<Entry>))
                    .push((DisplayChoice::Window(hwnd as isize, pid), title));
            }
        }
    }
    1
}

fn menu(desktop: Arc<Win32Desktop>, visible: Arc<AtomicBool>, (x, y): (i32, i32)) {
    let Ok(_pixels) = PhysicalPixels::enter() else {
        return;
    };
    let mut windows = Vec::<Entry>::new();
    let selected = desktop.choice();
    let checked = |yes| if yes { MF_CHECKED } else { 0 };
    // All native resources belong to this menu thread. DestroyMenu owns
    // the attached submenu, and the Layer guard releases the popup owner.
    unsafe {
        EnumWindows(Some(collect), (&raw mut windows) as LPARAM);
        let Ok(owner) = Layer::new(0) else { return };
        let popup = CreatePopupMenu();
        if popup.is_null() {
            return;
        }
        let sub = CreatePopupMenu();
        if sub.is_null() {
            DestroyMenu(popup);
            return;
        }
        for (i, (id, title)) in windows.iter().enumerate() {
            let text: Vec<u16> = title.encode_utf16().chain([0]).collect();
            AppendMenuW(sub, checked(*id == selected), 100 + i, text.as_ptr());
        }
        if windows.is_empty() {
            AppendMenuW(sub, MF_GRAYED, 0, w!("No visible windows"));
        }
        let default = crate::performance::current().map_or(0, |p| p.region);
        let active = |choice, region| {
            selected == choice || (selected == DisplayChoice::Settings && default == region)
        };
        AppendMenuW(
            popup,
            checked(active(DisplayChoice::All, 0)),
            1,
            w!("All Screen"),
        );
        AppendMenuW(
            popup,
            checked(active(DisplayChoice::Current, 1)),
            2,
            w!("Current Screen"),
        );
        AppendMenuW(
            popup,
            MF_POPUP | checked(matches!(selected, DisplayChoice::Window(..))),
            sub as usize,
            w!("Selected Window"),
        );
        AppendMenuW(
            popup,
            checked(matches!(selected, DisplayChoice::Area(_))),
            3,
            w!("Selected Area"),
        );
        AppendMenuW(popup, MF_SEPARATOR, 0, null());
        AppendMenuW(
            popup,
            checked(visible.load(Ordering::Acquire)),
            4,
            w!("Show outline"),
        );
        let previous = GetForegroundWindow();
        SetForegroundWindow(owner.0);
        let command = TrackPopupMenu(
            popup,
            TPM_RETURNCMD | TPM_CENTERALIGN | TPM_NONOTIFY,
            x,
            y,
            0,
            owner.0,
            null(),
        );
        DestroyMenu(popup);
        if GetForegroundWindow() == owner.0 && !previous.is_null() {
            SetForegroundWindow(previous);
        }
        let choice = match command {
            1 => DisplayChoice::All,
            2 => DisplayChoice::Current,
            3 => {
                let Some(rect) = drag_area() else { return };
                DisplayChoice::Area(rect)
            }
            4 => {
                visible.fetch_xor(true, Ordering::AcqRel);
                return;
            }
            n if n >= 100 => {
                let Some(&(choice, _)) = windows.get((n - 100) as usize) else {
                    return;
                };
                if let DisplayChoice::Window(hwnd, _) = choice {
                    SetForegroundWindow(hwnd as HWND);
                }
                choice
            }
            _ => return,
        };
        desktop.choose(choice);
        visible.store(true, Ordering::Release);
    }
}

fn rectangle(a: (i32, i32), b: (i32, i32)) -> Option<Rect> {
    let width = a.0.abs_diff(b.0);
    let height = a.1.abs_diff(b.1);
    (width >= 4 && height >= 4).then_some(Rect {
        x: a.0.min(b.0),
        y: a.1.min(b.1),
        width,
        height,
    })
}

fn drag_area() -> Option<Rect> {
    // SS_NOTIFY keeps STATIC from passing hit tests to the window below.
    const SS_BLACKRECT: u32 = 4;
    const SS_NOTIFY: u32 = 0x100;
    let bounds = gdi::workspace().ok()?;
    // A dimmed input surface consumes the drag so it cannot select or
    // move content in the underlying application.
    unsafe {
        let shade = Layer(CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            w!("STATIC"),
            null(),
            WS_POPUP | SS_BLACKRECT | SS_NOTIFY,
            bounds.x,
            bounds.y,
            bounds.width as i32,
            bounds.height as i32,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        ));
        if shade.0.is_null()
            || !exclude_from_capture(shade.0)
            || SetLayeredWindowAttributes(shade.0, 0, 65, LWA_ALPHA) == 0
        {
            return None;
        }
        ShowWindow(shade.0, SW_SHOWNOACTIVATE);
        let mut outline = Outline::default();
        let mut start = None;
        let mut ready = false;
        let deadline = Instant::now() + Duration::from_secs(60);
        let down = |key: u16| GetAsyncKeyState(i32::from(key)) < 0;
        while Instant::now() < deadline {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&msg);
            }
            if down(VK_ESCAPE) || down(VK_RBUTTON) {
                return None;
            }
            SetCursor(LoadCursorW(null_mut(), IDC_CROSS));
            let mut pos = POINT::default();
            if GetCursorPos(&mut pos) == 0 {
                return None;
            }
            let point = (pos.x, pos.y);
            if !down(VK_LBUTTON) {
                if let Some(a) = start {
                    return rectangle(a, point);
                }
                ready = true;
            } else if ready {
                let origin = *start.get_or_insert(point);
                if let Some(rect) = rectangle(origin, point) {
                    outline.draw(rect)?;
                } else {
                    outline = Outline::default();
                }
            }
            std::thread::sleep(Duration::from_millis(12));
        }
    }
    None
}
