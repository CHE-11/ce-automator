use super::*;
use crate::audio::MicrophoneControl;

#[test]
#[ignore = "opens the native input menu on an interactive Windows desktop"]
fn native_microphone_dropdown_cancel() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static DISMISSED: AtomicBool = AtomicBool::new(false);
    unsafe extern "system" fn dismiss(_: HWND, _: u32, _: usize, _: u32) {
        // EndMenu only cancels the menu on this test's own UI thread.
        DISMISSED.store(unsafe { EndMenu() } != 0, Ordering::Release);
    }
    let (_, control) = crate::audio::interactive_audio();
    let choices = MicrophoneControl::choices().unwrap();
    println!("Detected {} microphone inputs", choices.len());
    assert!(choices.iter().all(|(id, _)| !id.is_empty()));
    // SAFETY: the callback has static lifetime and the timer is removed
    // on the same thread as soon as the modal menu returns.
    unsafe {
        let timer = SetTimer(null_mut(), 0, 1200, Some(dismiss));
        assert_ne!(timer, 0);
        show(control.clone(), (360, 100));
        KillTimer(null_mut(), timer);
    }
    assert!(DISMISSED.load(Ordering::Acquire));
    assert!(control.selected().is_none());
}

// The modal Windows menu has its own thread so the HUD can still paint,
// acknowledge capture requests and handle an emergency stop.
pub(super) fn show(control: MicrophoneControl, (x, y): (i32, i32)) {
    let Ok(_pixels) = PhysicalPixels::enter() else {
        return;
    };
    let inputs = MicrophoneControl::choices().unwrap_or_default();
    let selected = control.selected();
    let mut entries = vec![(None, "System default".to_owned())];
    entries.extend(inputs.into_iter().map(|(id, name)| (Some(id), name)));
    // SAFETY: the hidden menu owner and menu are created, used and destroyed
    // on this thread. AppendMenuW copies the UTF-16 strings synchronously.
    unsafe {
        let owner = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            w!("STATIC"),
            w!("DeskDrive microphone"),
            WS_POPUP,
            x,
            y,
            1,
            1,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        if owner.is_null() {
            return;
        }
        let menu = CreatePopupMenu();
        if menu.is_null() {
            DestroyWindow(owner);
            return;
        }
        AppendMenuW(menu, MF_GRAYED, 0, w!("Microphone · This session"));
        for (index, (id, label)) in entries.iter().enumerate() {
            let checked = if *id == selected { MF_CHECKED } else { 0 };
            let text: Vec<u16> = label.replace('&', "&&").encode_utf16().chain([0]).collect();
            AppendMenuW(menu, MF_STRING | checked, index + 1, text.as_ptr());
            if index == 0 {
                AppendMenuW(menu, MF_SEPARATOR, 0, null());
            }
        }
        if entries.len() == 1 {
            AppendMenuW(menu, MF_GRAYED, 0, w!("No input devices found"));
        } else if !entries.iter().any(|(id, _)| *id == selected) {
            AppendMenuW(menu, MF_GRAYED, 0, w!("Selected input unavailable"));
        }
        let previous = GetForegroundWindow();
        SetForegroundWindow(owner);
        let command = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_CENTERALIGN | TPM_NONOTIFY,
            x,
            y,
            0,
            owner,
            null(),
        );
        if GetForegroundWindow() == owner && !previous.is_null() {
            SetForegroundWindow(previous);
        }
        DestroyMenu(menu);
        DestroyWindow(owner);
        if command > 0
            && let Some((id, _)) = entries.get(command as usize - 1)
        {
            control.select(id.clone());
        }
    }
}
