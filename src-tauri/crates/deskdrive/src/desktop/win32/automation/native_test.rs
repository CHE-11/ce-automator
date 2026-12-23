use super::{PhysicalPixels, locate};
use crate::desktop::{Observation, WindowInfo};
use std::{ptr::null_mut, sync::Arc, time::Duration};
use windows_sys::{
    Win32::{
        Foundation::{HWND, RECT},
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    },
    core::w,
};

struct Window(HWND);

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: only the creating thread owns this test window and its children.
        unsafe { DestroyWindow(self.0) };
    }
}

#[tokio::test]
#[ignore = "requires an interactive Windows desktop"]
async fn native_control_round_trip() {
    use crate::performance;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
    performance::Preferences {
        cache_ms: 2000,
        ..Default::default()
    }
    .apply();
    performance::reset();
    let _dpi = PhysicalPixels::enter().unwrap();
    // SAFETY: built-in classes and static strings, on the single test thread.
    let (window, button, bounds, expected) = unsafe {
        let window = Window(CreateWindowExW(
            0,
            w!("STATIC"),
            w!("DeskDrive targeting test"),
            WS_OVERLAPPEDWINDOW,
            120,
            120,
            460,
            270,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
        ));
        assert!(!window.0.is_null());
        let mut button = null_mut();
        for (index, label) in [w!("Sample"), w!("Duplicate"), w!("Duplicate")]
            .into_iter()
            .enumerate()
        {
            let child = CreateWindowExW(
                0,
                w!("BUTTON"),
                label,
                WS_CHILD | WS_VISIBLE,
                40,
                15 + index as i32 * 50,
                200,
                40,
                window.0,
                null_mut(),
                null_mut(),
                null_mut(),
            );
            assert!(!child.is_null());
            if index == 0 {
                button = child;
            }
        }
        ShowWindow(window.0, SW_SHOW);
        SetForegroundWindow(window.0);
        let rect = |hwnd| {
            let mut r = RECT::default();
            assert_ne!(GetWindowRect(hwnd, &mut r), 0);
            super::super::rect(r)
        };
        let bounds = rect(window.0);
        println!("Window DPI {}", GetDpiForWindow(window.0));
        (window, button, bounds, rect(button))
    };
    let mut view = Observation {
        observation_id: 1,
        captured_at: tokio::time::Instant::now(),
        bounds,
        frame: Arc::new(image::RgbaImage::new(1, 1)),
        active_window: Some(WindowInfo {
            id: format!("{:p}", window.0),
            title: "DeskDrive targeting test".into(),
            app: None,
            bounds: Some(bounds),
        }),
        source: Default::default(),
        monitors: vec![],
        pointer: None,
    };
    let checks = async {
        // The editor can retain focus when spawning a task. Allow the
        // interactive runner to activate the fixture without sending input.
        for _ in 0..300 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            if unsafe { GetForegroundWindow() } == window.0 {
                break;
            }
        }
        assert_eq!(
            unsafe { GetForegroundWindow() },
            window.0,
            "Test window needs focus"
        );
        // First use includes cold COM initialization, which can exceed the
        // interactive lookup budget. Measure the warm path independently.
        for attempt in 1..=5 {
            let start = std::time::Instant::now();
            let result = locate(&view, "Sample", 1).await;
            println!(
                "Probe {attempt} {:?} {result:?} {:?}",
                start.elapsed(),
                performance::report().counters
            );
            if result.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        performance::reset();
        for _ in 0..3 {
            let (point, rect) = locate(&view, "Sample", 2).await.expect("visible button");
            assert_eq!(rect, expected);
            assert_eq!(point.to_pixel(bounds).unwrap(), (rect.x + 100, rect.y + 20));
        }
        assert_eq!(performance::report().counters["UIA cache"], 2);
        view.frame = Arc::new(image::RgbaImage::new(1, 1));
        assert!(locate(&view, "Sample", 2).await.is_some());
        assert_eq!(performance::report().counters["UIA frame changed"], 1);
        // SAFETY: this is our child button on its owner thread.
        unsafe { EnableWindow(button, 0) };
        assert!(locate(&view, "Sample", 2).await.is_none());
        assert!(locate(&view, "Duplicate", 2).await.is_none());

        // Keep all input directed to an in-process, disposable control. Never
        // inject desktop input or open an existing document in a test.
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
        const EM_SETSEL: u32 = 0x00B1;
        const EM_REPLACESEL: u32 = 0x00C2;
        const PARAGRAPH: &str = "I will be late tonight, but don't wait up for me.";
        let edit = unsafe {
            let edit = CreateWindowExW(
                0,
                w!("EDIT"),
                w!("Existing paragraph"),
                WS_CHILD | WS_VISIBLE | ES_MULTILINE as u32,
                12,
                160,
                402,
                56,
                window.0,
                null_mut(),
                null_mut(),
                null_mut(),
            );
            assert!(!edit.is_null());
            SetFocus(edit);
            edit
        };
        assert!(super::editor_focused(&view, 3).await);
        assert_eq!(super::contains_text(&view, 3, PARAGRAPH).await, Some(false));
        let paragraph: Vec<_> = format!("\r\n{PARAGRAPH}\0").encode_utf16().collect();
        let mut result = [0u16; 160];
        let count = unsafe {
            let end = GetWindowTextLengthW(edit);
            SendMessageW(edit, EM_SETSEL, end as usize, end as isize);
            SendMessageW(edit, EM_REPLACESEL, 0, paragraph.as_ptr() as isize);
            GetWindowTextW(edit, result.as_mut_ptr(), result.len() as i32)
        };
        assert_eq!(
            String::from_utf16_lossy(&result[..count as usize]),
            format!("Existing paragraph\r\n{PARAGRAPH}")
        );
        assert_eq!(super::contains_text(&view, 3, PARAGRAPH).await, Some(true));
        unsafe {
            SetFocus(window.0);
        }
        assert!(!super::editor_focused(&view, 3).await);
        assert_eq!(super::contains_text(&view, 3, PARAGRAPH).await, None);
        println!(
            "Native targeting counters {:?}",
            performance::report().counters
        );
    };
    let pump = async {
        loop {
            // UI Automation calls back into the thread owning these controls.
            let mut msg = MSG::default();
            unsafe {
                while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            if unsafe { GetForegroundWindow() } == window.0 {
                tokio::task::yield_now().await;
            } else {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
    };
    tokio::select! {
        () = checks => (),
        () = pump => unreachable!(),
    }
}

// Exercise the provider filter even on a build host with no interactive
// foreground desktop. This does not relax the resolver's foreground check.
#[tokio::test]
#[ignore = "requires Windows UI Automation"]
async fn native_tree_role_filter() {
    check_role_filter(false).await;
}

#[tokio::test]
#[ignore = "requires Windows UI Automation"]
async fn native_description_field() {
    check_role_filter(true).await;
}

async fn check_role_filter(field: bool) {
    use windows::Win32::{System::Com::*, UI::Accessibility::*};
    // SAFETY: all handles belong to this disposable test window.
    let window = unsafe {
        let window = Window(CreateWindowExW(
            0,
            w!("STATIC"),
            w!("Resolver fixture"),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            500,
            200,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
        ));
        assert!(!window.0.is_null());
        for i in 0..605 {
            let (class, name) = if field && i == 604 {
                (w!("EDIT"), w!(""))
            } else if field && i == 603 {
                (w!("STATIC"), w!("Description:"))
            } else if i == 604 {
                (w!("BUTTON"), w!("Try again"))
            } else {
                (w!("STATIC"), w!("Note"))
            };
            let child = CreateWindowExW(
                0,
                class,
                name,
                WS_CHILD | WS_VISIBLE,
                if field && i == 604 { 125 } else { 0 },
                if field && i >= 603 { 108 } else { 0 },
                110,
                24,
                window.0,
                null_mut(),
                null_mut(),
                null_mut(),
            );
            assert!(!child.is_null());
        }
        ShowWindow(window.0, SW_SHOWNOACTIVATE);
        window
    };
    let handle = window.0 as isize;
    let worker = tokio::task::spawn_blocking(move || {
        // SAFETY: COM objects are confined to this initialized MTA worker.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
            let result = (|| {
                let api = CoCreateInstance::<_, IUIAutomation>(
                    &CUIAutomation,
                    None,
                    CLSCTX_INPROC_SERVER,
                )
                .ok()?;
                let root = api
                    .ElementFromHandle(windows::Win32::Foundation::HWND(handle as _))
                    .ok()?;
                let start = std::time::Instant::now();
                let role = if field { "text field" } else { "button" };
                let hits = super::controls(&api, &root, role)?;
                if field {
                    assert!(matches!(&hits, super::Controls::Classic(_)));
                }
                let count = hits.len()?;
                // The frame can expose its own Minimize, Maximize and Close controls.
                let mut matches = 0;
                for index in 0..count {
                    let control = hits.get(index)?;
                    let name = control.CurrentName().ok()?.to_string();
                    let query = if field { "description" } else { "Try again" };
                    if super::rank(&name, "", query).is_some() {
                        matches += 1
                    }
                }
                println!(
                    "UIA {role} search across 605 children {:?}",
                    start.elapsed()
                );
                Some(matches)
            })();
            CoUninitialize();
            result
        }
    });
    let pump = async {
        loop {
            // SAFETY: pump messages on the window's owning thread.
            unsafe {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            tokio::task::yield_now().await;
        }
    };
    tokio::select! {
        result=worker=>assert_eq!(result.unwrap(),Some(1)),
        ()=pump=>unreachable!(),
    }
}
