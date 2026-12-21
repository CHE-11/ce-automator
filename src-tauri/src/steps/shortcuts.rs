use std::sync::Mutex;
use windows::Win32::UI::{
    Input::KeyboardAndMouse::{HOT_KEY_MODIFIERS, RegisterHotKey},
    WindowsAndMessaging::*,
};
static ACTIVE: Mutex<Option<((u32, u32), u32)>> = Mutex::new(None);

fn parse(key: &str) -> Option<(u32, u32)> {
    let mut mods = 0;
    let mut parts = key.split('+');
    let last = parts.next_back()?.to_ascii_uppercase();
    for part in parts {
        mods |= match part.to_ascii_lowercase().as_str() {
            "ctrl" => 2,
            "shift" => 4,
            "win" => 8,
            "alt" => 1,
            _ => return None,
        };
    }
    if mods & 11 == 0 {
        return None;
    }
    let vk = match last.as_str() {
        "SPACE" => 32,
        _ if last.len() == 1 && last.as_bytes()[0].is_ascii_alphanumeric() => {
            last.as_bytes()[0] as u32
        }
        _ => {
            111 + last
                .strip_prefix('F')?
                .parse::<u32>()
                .ok()
                .filter(|n| (1..=24).contains(n))?
        }
    };
    Some((mods, vk))
}
pub fn usable_hotkey(key: &str) -> Option<String> {
    parse(key).map(|_| key.into())
}
pub fn owns(key: &str) -> bool {
    parse(key).is_some_and(|k| ACTIVE.lock().unwrap().is_some_and(|a| a.0 == k))
}
pub fn register(app: &tauri::AppHandle, file: &super::StepsFile) -> Result<(), String> {
    let mut active = ACTIVE.lock().unwrap();
    let mut next = None;
    if file.enabled {
        let pair = parse(&file.hotkey).ok_or("Invalid Steps shortcut")?;
        if active.is_some_and(|a| a.0 == pair) {
            return Ok(());
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let app = app.clone();
        std::thread::spawn(move || unsafe {
            let mut msg = MSG::default();
            let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
            if RegisterHotKey(None, 1, HOT_KEY_MODIFIERS(pair.0 | 0x4000), pair.1).is_err() {
                return;
            }
            if tx
                .send(windows::Win32::System::Threading::GetCurrentThreadId())
                .is_err()
            {
                return;
            }
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                if msg.message == WM_HOTKEY {
                    super::hotkey(&app)
                }
            }
        });
        next = Some((
            pair,
            rx.recv().map_err(|_| "Steps shortcut is already in use")?,
        ));
    }
    if let Some((_, id)) = active.take() {
        unsafe {
            let _ = PostThreadMessageW(id, WM_QUIT, Default::default(), Default::default());
        }
    }
    *active = next;
    Ok(())
}
pub fn foreground_is_ours() -> bool {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
        pid == std::process::id()
    }
}
pub fn label(ctrl: bool, alt: bool, shift: bool, win: bool, vk: u16) -> String {
    let mut result = String::new();
    for (on, key) in [
        (ctrl, "Ctrl+"),
        (alt, "Alt+"),
        (shift, "Shift+"),
        (win, "Win+"),
    ] {
        if on {
            result.push_str(key)
        }
    }
    match vk {
        48..=57 | 65..=90 => result.push(vk as u8 as char),
        112..=135 => result.push_str(&format!("F{}", vk - 111)),
        _ => result.push_str(match vk {
            8 => "Backspace",
            9 => "Tab",
            13 => "Enter",
            27 => "Esc",
            32 => "Space",
            37 => "Left",
            38 => "Up",
            39 => "Right",
            40 => "Down",
            46 => "Delete",
            _ => "",
        }),
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validate_shortcuts() {
        assert_eq!(parse("Ctrl+Shift+Win+S"), Some((14, 83)));
        assert_eq!(parse("Alt+F2"), Some((1, 113)));
        assert_eq!(parse("Shift+A"), None);
        assert_eq!(parse("Ctrl+F25"), None);
    }
}
