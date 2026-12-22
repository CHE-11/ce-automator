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
