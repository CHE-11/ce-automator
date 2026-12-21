//! UI Automation for one window. The agent reads controls by ref and uses a screenshot
//! only when a target is not in this tree.
//!
//! COM pointers stay on the agent thread. A run stores the plain control list and finds
//! the element again by its runtime id.

use std::cell::RefCell;

use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::Ole::{
    SafeArrayDestroy, SafeArrayGetElement, SafeArrayGetLBound, SafeArrayGetUBound,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationExpandCollapsePattern,
    IUIAutomationInvokePattern, IUIAutomationSelectionItemPattern, IUIAutomationTextPattern,
    IUIAutomationTextRange, IUIAutomationTogglePattern, IUIAutomationTreeWalker,
    IUIAutomationValuePattern, UIA_ExpandCollapsePatternId, UIA_InvokePatternId,
    UIA_SelectionItemPatternId, UIA_TextPatternId, UIA_TogglePatternId, UIA_ValuePatternId,
};
use windows::core::{BSTR, IUnknown};

use crate::automation::{clip, desktop, desktop::DesktopWindow};

const MAX_CONTROLS: usize = 250;
const MAX_OFFSCREEN: usize = 40;
const MAX_VISITS: usize = 800;
const MAX_DEPTH: u8 = 24;

/// One control from the latest `read_screen`.
#[derive(Clone, Debug)]
pub struct DesktopControl {
    pub id: String,
    pub runtime_id: Vec<i32>,
    pub role: String,
    pub name: String,
    pub value: String,
    pub password: bool,
    pub offscreen: bool,
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    pub window_id: String,
}

/// The text tree returned to the model, and the controls that back its refs.
pub struct ScreenTree {
    pub controls: Vec<DesktopControl>,
    pub text: String,
}

/// Where a control action landed, in screen pixels.
pub struct ControlHit {
    pub x: f64,
    pub y: f64,
    pub how: &'static str,
}

pub fn read_window(window: &DesktopWindow) -> Result<ScreenTree, String> {
    let hwnd = desktop::parse_hwnd(&window.id)?;
    let automation = automation()?;
    let root = unsafe { automation.ElementFromHandle(hwnd) }
        .map_err(|_| "Couldn't read that window.".to_string())?;
    let walker = unsafe { automation.ControlViewWalker() }
        .map_err(|_| "Couldn't read that window.".to_string())?;
    let mut walk = Walk {
        controls: Vec::new(),
        visits: 0,
        offscreen: 0,
        next_id: 1,
        excerpt: String::new(),
        window_id: window.id.clone(),
    };
    walk_children(&walker, &root, &mut walk);
    let text = format_tree(
        &window.title,
        &window.exe,
        &window.id,
        &walk.controls,
        &walk.excerpt,
    );
    Ok(ScreenTree {
        controls: walk.controls,
        text,
    })
}

pub fn click_control(
    window: &DesktopWindow,
    control: &DesktopControl,
) -> Result<ControlHit, String> {
    let element = find_control(window, control)?;
    let (left, top, width, height) =
        bounds(&element).unwrap_or((control.left, control.top, control.width, control.height));
    let x = left as f64 + width as f64 / 2.0;
    let y = top as f64 + height as f64 / 2.0;
    let how = unsafe {
        if let Ok(pattern) =
            element.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
            && pattern.Invoke().is_ok()
        {
            Some("Invoked")
        } else if let Ok(pattern) =
            element.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
            && pattern.Toggle().is_ok()
        {
            Some("Toggled")
        } else if let Ok(pattern) = element
            .GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
            && pattern.Select().is_ok()
        {
            Some("Selected")
        } else if let Ok(pattern) = element
            .GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId)
            && pattern.Expand().is_ok()
        {
            Some("Expanded")
        } else {
            None
        }
    };
    if let Some(how) = how {
        return Ok(ControlHit { x, y, how });
    }
    if width <= 0 || height <= 0 || !window.contains(x, y) {
        return Err("That control is outside the chosen window.".into());
    }
    desktop::click(x, y)?;
    Ok(ControlHit {
        x,
        y,
        how: "Clicked",
    })
}

/// Sets the control's value, or focuses it and types. Passwords are never set through the value pattern.
pub fn type_control(
    window: &DesktopWindow,
    control: &DesktopControl,
    text: &str,
) -> Result<&'static str, String> {
    let _ = desktop::focus(window);
    let element = find_control(window, control)?;
    if !control.password {
        let wrote = unsafe {
            element
                .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                .ok()
                .and_then(|pattern| {
                    let value = BSTR::from(text);
                    pattern.SetValue(&value).ok()
                })
                .is_some()
        };
        if wrote {
            return Ok("Set the value.");
        }
    }
    unsafe { element.SetFocus() }.map_err(|_| "Couldn't focus that control.".to_string())?;
    desktop::type_text(text)?;
    Ok("Typed.")
}

pub fn format_tree(
    title: &str,
    exe: &str,
    window_id: &str,
    controls: &[DesktopControl],
    excerpt: &str,
) -> String {
    let mut out = format!(
        "Window id={window_id} title=\"{}\"",
        title.replace('"', "'")
    );
    if !exe.is_empty() {
        out.push_str(&format!(" ({exe})"));
    }
    out.push('\n');
    if controls.is_empty() {
        out.push_str("No controls.\n");
    }
    for control in controls {
        out.push_str(&format_control(control));
        out.push('\n');
    }
    let excerpt = excerpt.trim();
    if !excerpt.is_empty() {
        out.push_str("\nText:\n");
        out.push_str(excerpt);
    }
    out
}

pub fn lookup<'a>(controls: &'a [DesktopControl], raw: &str) -> Result<&'a DesktopControl, String> {
    let id = ref_id(raw).ok_or_else(stale)?;
    controls
        .iter()
        .find(|control| control.id == id)
        .ok_or_else(stale)
}

fn stale() -> String {
    "That control is gone. Call read_screen again.".into()
}

fn ref_id(raw: &str) -> Option<String> {
    let text = raw.trim().trim_matches(['[', ']']).trim();
    let digits = text
        .strip_prefix('d')
        .or_else(|| text.strip_prefix('D'))
        .unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some(format!("d{digits}"))
}

fn format_control(control: &DesktopControl) -> String {
    let mut line = format!("[{}] {}", control.id, control.role);
    if !control.name.is_empty() {
        line.push(' ');
        line.push_str(&quoted(&control.name));
    }
    if !control.password && !control.value.is_empty() {
        line.push_str(" value=");
        line.push_str(&quoted(&control.value));
    }
    if control.offscreen {
        line.push_str(" offscreen");
    }
    line
}

fn quoted(text: &str) -> String {
    let clean: String = text
        .chars()
        .map(|ch| {
            if ch == '"' || ch == '\n' || ch == '\r' {
                ' '
            } else {
                ch
            }
        })
        .collect();
    format!("\"{}\"", clip(clean.trim(), 80))
}

struct Walk {
    controls: Vec<DesktopControl>,
    visits: usize,
    offscreen: usize,
    next_id: u32,
    excerpt: String,
    window_id: String,
}

fn walk_children(walker: &IUIAutomationTreeWalker, root: &IUIAutomationElement, walk: &mut Walk) {
    let mut pending = children(walker, root)
        .into_iter()
        .rev()
        .map(|element| (element, 1u8))
        .collect::<Vec<_>>();
    while let Some((node, depth)) = pending.pop() {
        walk.visits += 1;
        if walk.visits > MAX_VISITS || walk.controls.len() >= MAX_CONTROLS {
            break;
        }
        consider(&node, walk);
        if depth < MAX_DEPTH && walk.controls.len() < MAX_CONTROLS && walk.visits < MAX_VISITS {
            for child in children(walker, &node).into_iter().rev() {
                pending.push((child, depth + 1));
            }
        }
    }
}

fn consider(element: &IUIAutomationElement, walk: &mut Walk) {
    let role = role_name(control_type(element));
    let name = clip(element_name(element).trim(), 200);
    if !want(&role, &name) {
        return;
    }
    let offscreen = unsafe { element.CurrentIsOffscreen() }
        .map(|value| value.as_bool())
        .unwrap_or(false);
    if offscreen {
        if walk.offscreen >= MAX_OFFSCREEN {
            return;
        }
        walk.offscreen += 1;
    }
    let password = unsafe { element.CurrentIsPassword() }
        .map(|value| value.as_bool())
        .unwrap_or(false);
    let (left, top, width, height) = bounds(element).unwrap_or((0, 0, 0, 0));
    let value = if password {
        String::new()
    } else {
        value_of(element)
    };
    if walk.excerpt.is_empty()
        && !password
        && !offscreen
        && matches!(role.as_str(), "document" | "edit")
    {
        if let Some(text) = text_of(element) {
            walk.excerpt = clip(&text, 1500);
        }
    }
    walk.controls.push(DesktopControl {
        id: format!("d{}", walk.next_id),
        runtime_id: runtime_id(element),
        role,
        name,
        value,
        password,
        offscreen,
        left,
        top,
        width,
        height,
        window_id: walk.window_id.clone(),
    });
    walk.next_id += 1;
}

fn find_control(
    window: &DesktopWindow,
    control: &DesktopControl,
) -> Result<IUIAutomationElement, String> {
    let hwnd = desktop::parse_hwnd(&window.id)?;
    let automation = automation()?;
    let root = unsafe { automation.ElementFromHandle(hwnd) }
        .map_err(|_| "Couldn't read that window.".to_string())?;
    let walker = unsafe { automation.ControlViewWalker() }
        .map_err(|_| "Couldn't read that window.".to_string())?;
    let mut pending = vec![root];
    let mut visits = 0usize;
    while let Some(node) = pending.pop() {
        visits += 1;
        if visits > MAX_VISITS {
            break;
        }
        if same_control(control, &node) {
            return Ok(node);
        }
        for child in children(&walker, &node).into_iter().rev() {
            pending.push(child);
        }
    }
    Err(stale())
}

fn same_control(control: &DesktopControl, element: &IUIAutomationElement) -> bool {
    let id = runtime_id(element);
    if !control.runtime_id.is_empty() && id == control.runtime_id {
        return true;
    }
    if !control.runtime_id.is_empty() {
        return false;
    }
    let (left, top, _, _) = bounds(element).unwrap_or((i32::MIN, i32::MIN, 0, 0));
    left == control.left && top == control.top && element_name(element) == control.name
}

fn children(
    walker: &IUIAutomationTreeWalker,
    element: &IUIAutomationElement,
) -> Vec<IUIAutomationElement> {
    let mut found = Vec::new();
    let mut child = unsafe { walker.GetFirstChildElement(element) }.ok();
    while let Some(current) = child {
        found.push(current.clone());
        child = unsafe { walker.GetNextSiblingElement(&current) }.ok();
        if found.len() > 400 {
            break;
        }
    }
    found
}

fn automation() -> Result<IUIAutomation, String> {
    thread_local! {
        static CELL: RefCell<Option<IUIAutomation>> = const { RefCell::new(None) };
    }
    CELL.with(|cell| {
        if let Some(existing) = cell.borrow().as_ref() {
            return Ok(existing.clone());
        }
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let created: IUIAutomation =
                CoCreateInstance(&CUIAutomation, None::<&IUnknown>, CLSCTX_INPROC_SERVER)
                    .map_err(|_| "Couldn't start UI Automation.".to_string())?;
            *cell.borrow_mut() = Some(created.clone());
            Ok(created)
        }
    })
}

fn runtime_id(element: &IUIAutomationElement) -> Vec<i32> {
    unsafe {
        let Ok(array) = element.GetRuntimeId() else {
            return Vec::new();
        };
        if array.is_null() {
            return Vec::new();
        }
        let lower = SafeArrayGetLBound(array, 1).unwrap_or(0);
        let upper = SafeArrayGetUBound(array, 1).unwrap_or(-1);
        let mut ids = Vec::new();
        for index in lower..=upper {
            let mut value = 0i32;
            if SafeArrayGetElement(array, &index, &mut value as *mut i32 as *mut _).is_ok() {
                ids.push(value);
            }
        }
        let _ = SafeArrayDestroy(array);
        ids
    }
}

fn control_type(element: &IUIAutomationElement) -> i32 {
    unsafe { element.CurrentControlType() }
        .map(|kind| kind.0)
        .unwrap_or(0)
}

fn element_name(element: &IUIAutomationElement) -> String {
    unsafe { element.CurrentName() }
        .map(|value| value.to_string())
        .unwrap_or_default()
}

fn bounds(element: &IUIAutomationElement) -> Option<(i32, i32, i32, i32)> {
    let rect = unsafe { element.CurrentBoundingRectangle() }.ok()?;
    let width = rect.right.saturating_sub(rect.left);
    let height = rect.bottom.saturating_sub(rect.top);
    if width <= 0 || height <= 0 {
        return None;
    }
    Some((rect.left, rect.top, width, height))
}

fn value_of(element: &IUIAutomationElement) -> String {
    let Ok(pattern) =
        (unsafe { element.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) })
    else {
        return String::new();
    };
    let Ok(value) = (unsafe { pattern.CurrentValue() }) else {
        return String::new();
    };
    clip(value.to_string().trim(), 120)
}

fn text_of(element: &IUIAutomationElement) -> Option<String> {
    unsafe {
        let pattern = element
            .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
            .ok()?;
        let range: IUIAutomationTextRange = pattern.DocumentRange().ok()?;
        let text = range.GetText(1500).ok()?;
        let text = text.to_string();
        let text = text.trim();
        if text.is_empty() {
            None
        } else {
            Some(text.to_string())
        }
    }
}

fn want(role: &str, name: &str) -> bool {
    match role {
        "button" | "checkbox" | "combo" | "edit" | "link" | "list item" | "list" | "menu"
        | "menu item" | "radio" | "slider" | "spinner" | "tab" | "tab item" | "tree item"
        | "data item" | "document" | "split button" | "title bar" => true,
        "text" | "toolbar" | "tree" | "data grid" | "table" => !name.is_empty(),
        _ => false,
    }
}

fn role_name(kind: i32) -> String {
    match kind {
        50000 => "button",
        50002 => "checkbox",
        50003 => "combo",
        50004 => "edit",
        50005 => "link",
        50007 => "list item",
        50008 => "list",
        50009 => "menu",
        50011 => "menu item",
        50013 => "radio",
        50015 => "slider",
        50016 => "spinner",
        50018 => "tab",
        50019 => "tab item",
        50020 => "text",
        50021 => "toolbar",
        50023 => "tree",
        50024 => "tree item",
        50028 => "data grid",
        50029 => "data item",
        50030 => "document",
        50031 => "split button",
        50032 => "window",
        50033 => "pane",
        50036 => "table",
        50037 => "title bar",
        _ => "control",
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn control(id: &str, role: &str, name: &str, value: &str, password: bool) -> DesktopControl {
        DesktopControl {
            id: id.into(),
            runtime_id: vec![1],
            role: role.into(),
            name: name.into(),
            value: value.into(),
            password,
            offscreen: false,
            left: 0,
            top: 0,
            width: 10,
            height: 10,
            window_id: "5".into(),
        }
    }

    #[test]
    fn tree_hides_passwords_and_rejects_unknown_refs() {
        let controls = vec![
            control("d1", "button", "Save", "", false),
            control("d2", "edit", "Password", "secret", true),
        ];
        let text = format_tree("Notepad", "notepad.exe", "5", &controls, "");
        assert!(text.contains("[d1] button \"Save\""));
        assert!(text.contains("[d2] edit \"Password\""));
        assert!(!text.contains("secret"));
        assert!(lookup(&controls, "d9").is_err());
        assert_eq!(lookup(&controls, "d1").unwrap().name, "Save");
        assert_eq!(lookup(&controls, "[1]").unwrap().id, "d1");
    }
}
