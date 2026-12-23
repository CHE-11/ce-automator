//! Only the worker owns COM objects. A stalled provider cannot accumulate
//! workers or inject input. The owner decides whether to use a result.
use super::PhysicalPixels;
use crate::desktop::{NormPoint, Observation, Rect, WindowInfo};
use std::{
    sync::{OnceLock, mpsc},
    time::{Duration, Instant},
};
use tokio::sync::oneshot;
use windows::Win32::{
    Foundation::POINT,
    System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    },
    UI::{Accessibility::*, WindowsAndMessaging::GetForegroundWindow},
};

use crate::resolver::{Description, Failure, ranking::normalize};
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Search {
    pub target: Description,
    pub region: Rect,
    pub probe: Option<(i32, i32)>,
}
type Location = (NormPoint, Rect);
struct Request {
    source: std::sync::Weak<image::RgbaImage>,
    window: WindowInfo,
    bounds: Rect,
    query: String,
    generation: u64,
    exact_only: bool,
    focus_only: bool,
    ttl: Duration,
    deadline: Instant,
    search: Option<Search>,
    reply: oneshot::Sender<Result<(Location, bool), Failure>>,
}

struct Cached {
    source: std::sync::Weak<image::RgbaImage>,
    window: WindowInfo,
    bounds: Rect,
    generation: u64,
    query: String,
    search: Option<Search>,
    element: IUIAutomationElement,
    at: Instant,
    rect: Rect,
}

pub(crate) async fn locate(o: &Observation, query: &str, generation: u64) -> Option<Location> {
    lookup(o, query, generation, false).await
}

pub(crate) async fn lookup(
    o: &Observation,
    query: &str,
    generation: u64,
    exact_only: bool,
) -> Option<Location> {
    if query.trim().is_empty() || query.len() > 256 {
        return None;
    }
    request(o, query, generation, exact_only, false)
        .await
        .map(|(location, _)| location)
}

pub(crate) async fn editor_focused(o: &Observation, generation: u64) -> bool {
    let start = Instant::now();
    let valid = request(o, "", generation, false, true).await.is_some();
    crate::debug::time("Editor focus", start.elapsed());
    valid
}

/// Only the match result leaves the COM worker. An unavailable search is
/// distinct from knowing that the requested literal is absent.
pub(crate) async fn contains_text(o: &Observation, generation: u64, text: &str) -> Option<bool> {
    if text.trim().is_empty() || text.len() > 16_384 {
        return None;
    }
    request(o, text, generation, false, true)
        .await
        .map(|(_, matched)| matched)
}

async fn request(
    o: &Observation,
    query: &str,
    generation: u64,
    exact_only: bool,
    focus_only: bool,
) -> Option<(Location, bool)> {
    search(o, query, generation, exact_only, focus_only, None)
        .await
        .ok()
}
pub(crate) async fn search(
    o: &Observation,
    query: &str,
    generation: u64,
    exact_only: bool,
    focus_only: bool,
    search: Option<Search>,
) -> Result<(Location, bool), Failure> {
    let p = crate::performance::current().unwrap_or_default();
    if !p.automation && search.as_ref().is_none_or(|s| s.probe.is_none()) {
        return Err(Failure::Unavailable);
    }
    let window = o.active_window.clone().ok_or(Failure::Unavailable)?;
    static WORKER: OnceLock<mpsc::SyncSender<Request>> = OnceLock::new();
    let worker = WORKER.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel(1);
        let _ = std::thread::Builder::new()
            .name("DeskDrive accessibility".into())
            .spawn(move || run(rx));
        tx
    });
    let (reply, rx) = oneshot::channel();
    let start = Instant::now();
    let budget = Duration::from_millis(crate::resolver::settings().automation_ms.clamp(50, 1500));
    worker
        .try_send(Request {
            source: std::sync::Arc::downgrade(&o.frame),
            window,
            bounds: o.bounds,
            query: if focus_only {
                query.to_owned()
            } else {
                query.trim().to_owned()
            },
            generation,
            exact_only,
            focus_only,
            ttl: Duration::from_millis(u64::from(p.cache_ms.min(2000))),
            deadline: start + budget,
            search,
            reply,
        })
        .map_err(|_| Failure::Unavailable)?;
    let found = tokio::time::timeout(budget, rx)
        .await
        .map_err(|_| {
            crate::debug::event("Targeting", "UIA deadline expired");
            Failure::Unavailable
        })?
        .map_err(|_| Failure::Unavailable)?;
    crate::debug::time("UI automation", start.elapsed());
    found
}

fn run(rx: mpsc::Receiver<Request>) {
    let Ok(_pixels) = PhysicalPixels::enter() else {
        return;
    };
    // SAFETY: COM is initialized and released on this one dedicated MTA thread.
    unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            return;
        }
        if let Ok(api) =
            CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
        {
            let mut cache = None;
            while let Ok(request) = rx.recv() {
                if request.reply.is_closed() || Instant::now() >= request.deadline {
                    continue;
                }
                let mut matched = false;
                let mut reason = Failure::Unresolved;
                let answer = resolve(&api, &request, &mut cache, &mut matched, &mut reason)
                    .map(|location| (location, matched))
                    .ok_or(reason);
                let _ = request.reply.send(answer);
            }
        }
        CoUninitialize();
    }
}

fn rank(name: &str, id: &str, query: &str) -> Option<u8> {
    let name = name.trim();
    if name.eq_ignore_ascii_case(query) {
        return Some(3);
    }
    if name.is_empty() {
        return (id == query).then_some(1);
    }
    // Ignore menu presentation only. Never drop words such as "all" or "not".
    let label = name.split('\t').next()?.trim_end();
    let label = label
        .strip_suffix("...")
        .or_else(|| label.strip_suffix('…'))
        .unwrap_or(label);
    (normalize(label) == normalize(query)).then_some(2)
}

enum Controls {
    Provider(IUIAutomationElementArray),
    Classic(Vec<IUIAutomationElement>),
}
impl Controls {
    fn len(&self) -> Option<i32> {
        match self {
            // SAFETY: this list lives on the COM worker that requested it.
            Self::Provider(list) => unsafe { list.Length().ok() },
            Self::Classic(items) => Some(items.len() as i32),
        }
    }
    fn get(&self, i: i32) -> Option<IUIAutomationElement> {
        match self {
            // SAFETY: the caller bounds the index using len().
            Self::Provider(list) => unsafe { list.GetElement(i).ok() },
            Self::Classic(items) => items.get(i as usize).cloned(),
        }
    }
}

// Legacy dialogs often have hundreds of text-only HWNDs. Use cheap class
// metadata to skip those only when every child is a known leaf control.
// WebViews, custom controls and containers must use the provider tree.
fn classic_controls(
    class_name: &str,
    api: &IUIAutomation,
    root: &IUIAutomationElement,
) -> Option<Controls> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GW_CHILD, GW_HWNDNEXT, GetClassNameW, GetWindow,
    };
    // SAFETY: borrowed window handles are used only for read-only discovery.
    unsafe {
        let parent = root.CurrentNativeWindowHandle().ok()?.0;
        if parent.is_null() {
            return None;
        }
        let mut child = GetWindow(parent, GW_CHILD);
        let mut handles = Vec::new();
        for _ in 0..4096 {
            if child.is_null() {
                if handles.is_empty() {
                    return None;
                }
                let elements = handles
                    .into_iter()
                    .map(|hwnd| api.ElementFromHandle(hwnd).ok())
                    .collect::<Option<Vec<_>>>()?;
                return Some(Controls::Classic(elements));
            }
            if !GetWindow(child, GW_CHILD).is_null() {
                return None;
            }
            let mut buffer = [0u16; 32];
            let len = GetClassNameW(child, buffer.as_mut_ptr(), buffer.len() as i32);
            let class = String::from_utf16_lossy(&buffer[..len as usize]);
            match class.to_ascii_lowercase().as_str() {
                name if name == class_name => {
                    if handles.len() >= 64 {
                        return None;
                    }
                    handles.push(windows::Win32::Foundation::HWND(child));
                }
                "static" | "edit" | "button" => (),
                _ => return None,
            }
            child = GetWindow(child, GW_HWNDNEXT);
        }
    }
    None
}

fn controls(api: &IUIAutomation, root: &IUIAutomationElement, role: &str) -> Option<Controls> {
    let class_name = match role {
        "button" => Some("button"),
        "text field" | "input" => Some("edit"),
        _ => None,
    };
    if let Some(name) = class_name
        && let Some(list) = classic_controls(name, api, root)
    {
        return Some(list);
    }
    // SAFETY: the worker owns all COM interfaces for this search.
    unsafe {
        // Filter by control type inside the provider before enumerating large trees.
        let kind = match role {
            "button" => Some(UIA_ButtonControlTypeId),
            "tab" => Some(UIA_TabItemControlTypeId),
            "link" => Some(UIA_HyperlinkControlTypeId),
            "checkbox" => Some(UIA_CheckBoxControlTypeId),
            "text field" | "input" => Some(UIA_EditControlTypeId),
            _ => None,
        };
        let condition = if let Some(kind) = kind {
            api.CreatePropertyCondition(
                UIA_ControlTypePropertyId,
                &windows::Win32::System::Variant::VARIANT::from(kind.0),
            )
            .ok()?
        } else {
            api.CreateTrueCondition().ok()?
        };
        let condition = if matches!(role, "text field" | "input") {
            let combo = api
                .CreatePropertyCondition(
                    UIA_ControlTypePropertyId,
                    &windows::Win32::System::Variant::VARIANT::from(UIA_ComboBoxControlTypeId.0),
                )
                .ok()?;
            api.CreateOrCondition(&condition, &combo).ok()?
        } else {
            condition
        };
        root.FindAll(TreeScope_Descendants, &condition)
            .ok()
            .map(Controls::Provider)
    }
}

fn resolve(
    api: &IUIAutomation,
    req: &Request,
    cache: &mut Option<Cached>,
    matched: &mut bool,
    reason: &mut Failure,
) -> Option<Location> {
    // SAFETY: all interfaces are owned by this worker, and the foreground
    // handle is borrowed only for the duration of the query.
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() || format!("{:p}", hwnd.0) != req.window.id {
            *reason = Failure::Stale;
            return None;
        }
        let writable = |element: &IUIAutomationElement| -> Option<bool> {
            let kind = element.CurrentControlType().ok()?;
            Some(
                if let Ok(pattern) =
                    element.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                {
                    !pattern.CurrentIsReadOnly().ok()?.as_bool()
                } else {
                    // A document exposing only TextPattern can also be a read-only web page.
                    let editor = kind == UIA_EditControlTypeId
                        || (kind == UIA_DocumentControlTypeId
                            && element
                                .CurrentClassName()
                                .ok()?
                                .to_string()
                                .to_ascii_lowercase()
                                .starts_with("richedit"));
                    editor
                        && element
                            .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
                            .is_ok()
                },
            )
        };
        let editor_line = req
            .search
            .as_ref()
            .is_some_and(|s| s.target.role == "editor text");
        let matches_line = |range: IUIAutomationTextRange| -> Option<bool> {
            range.ExpandToEnclosingUnit(TextUnit_Line).ok()?;
            let text = range.GetText(1024).ok()?;
            Some(text.to_string().trim() == req.query.trim())
        };
        if req.focus_only {
            // Reject password, disabled, read-only and offscreen controls before searching.
            let element = api.GetFocusedElement().ok()?;
            let kind = element.CurrentControlType().ok()?;
            if !element.CurrentHasKeyboardFocus().ok()?.as_bool()
                || !element.CurrentIsEnabled().ok()?.as_bool()
                || element.CurrentIsPassword().ok()?.as_bool()
                || element.CurrentIsOffscreen().ok()?.as_bool()
            {
                return None;
            }
            let writable = writable(&element)?;
            if !writable || GetForegroundWindow() != hwnd {
                return None;
            }
            let b = element.CurrentBoundingRectangle().ok()?;
            let x = b.left.max(req.bounds.x);
            let y = b.top.max(req.bounds.y);
            if x >= b.right || y >= b.bottom {
                return None;
            }
            let point = NormPoint::from_pixel(req.bounds, x, y).ok()?;
            if !req.query.is_empty() {
                let literal = req.query.replace("\r\n", "\n");
                let windows_literal = literal.replace('\n', "\r\n");
                // Standard Win32 EDIT controls can expose ValuePattern but no
                // searchable TextPattern. Compare locally and drop the BSTR here.
                if editor_line {
                    let pattern = element
                        .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
                        .ok()?;
                    let selection = pattern.GetSelection().ok()?;
                    if selection.Length().ok()? != 1 {
                        return None;
                    }
                    let caret = selection.GetElement(0).ok()?;
                    if !caret.GetText(1).ok()?.is_empty() {
                        return None;
                    }
                    *matched = matches_line(caret)?;
                } else if kind == UIA_EditControlTypeId
                    && element
                        .CurrentClassName()
                        .ok()?
                        .to_string()
                        .eq_ignore_ascii_case("edit")
                    && let Ok(value) =
                        element.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                {
                    let buffer = value.CurrentValue().ok()?;
                    let needle: Vec<u16> = windows_literal.encode_utf16().collect();
                    *matched = buffer.windows(needle.len()).any(|part| part == needle);
                } else {
                    let pattern = element
                        .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
                        .ok()?;
                    let range = pattern.DocumentRange().ok()?;
                    let text = windows::core::BSTR::from(literal.as_str());
                    *matched = range.FindText(&text, false, false).is_ok()
                        || (windows_literal != literal
                            && range
                                .FindText(
                                    &windows::core::BSTR::from(windows_literal.as_str()),
                                    false,
                                    false,
                                )
                                .is_ok());
                }
                if GetForegroundWindow() != hwnd
                    || !element.CurrentHasKeyboardFocus().ok()?.as_bool()
                {
                    return None;
                }
            }
            return Some((point, req.bounds));
        }
        let walker = api.ControlViewWalker().ok()?;
        let role = req.search.as_ref().map_or("", |s| s.target.role.as_str());
        let compatible = |kind| match role {
            "button" => kind == UIA_ButtonControlTypeId,
            "tab" => kind == UIA_TabItemControlTypeId,
            "editor text" => kind == UIA_EditControlTypeId || kind == UIA_DocumentControlTypeId,
            "input" | "text field" => {
                kind == UIA_EditControlTypeId || kind == UIA_ComboBoxControlTypeId
            }
            "link" => kind == UIA_HyperlinkControlTypeId,
            "menu" | "menu item" => {
                kind == UIA_MenuItemControlTypeId || kind == UIA_MenuControlTypeId
            }
            "checkbox" => kind == UIA_CheckBoxControlTypeId,
            _ => [
                UIA_ButtonControlTypeId,
                UIA_MenuItemControlTypeId,
                UIA_EditControlTypeId,
                UIA_CheckBoxControlTypeId,
                UIA_TabItemControlTypeId,
                UIA_ListItemControlTypeId,
                UIA_HyperlinkControlTypeId,
                UIA_RadioButtonControlTypeId,
                UIA_ComboBoxControlTypeId,
            ]
            .contains(&kind),
        };
        let safe = |e: &IUIAutomationElement| -> Option<bool> {
            Some(
                e.CurrentIsEnabled().ok()?.as_bool()
                    && !e.CurrentIsOffscreen().ok()?.as_bool()
                    && !e.CurrentIsPassword().ok()?.as_bool(),
            )
        };
        let state = |element: &IUIAutomationElement| -> Option<bool> {
            match role {
                "tab" => Some(
                    element
                        .GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(
                            UIA_SelectionItemPatternId,
                        )
                        .ok()?
                        .CurrentIsSelected()
                        .ok()?
                        .as_bool(),
                ),
                "checkbox" => Some(
                    element
                        .GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
                        .ok()?
                        .CurrentToggleState()
                        .ok()?
                        == ToggleState_On,
                ),
                "input" | "text field" => Some(element.CurrentHasKeyboardFocus().ok()?.as_bool()),
                "menu" | "menu item" => Some(
                    element
                        .GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(
                            UIA_ExpandCollapsePatternId,
                        )
                        .ok()?
                        .CurrentExpandCollapseState()
                        .ok()?
                        == ExpandCollapseState_Expanded,
                ),
                _ => None,
            }
        };
        let probe = req.search.as_ref().and_then(|s| s.probe);
        let validate = |element: &IUIAutomationElement| -> Option<(u8, Location)> {
            let kind = element.CurrentControlType().ok()?;
            if !compatible(kind) || !safe(element)? {
                return None;
            }
            let mut name = element.CurrentName().ok()?.to_string();
            if req.search.as_ref().is_some_and(|s| s.target.text_field()) {
                // A static caption can be adjacent to the input. Use its UIA
                // association, never a guessed offset from the OCR rectangle.
                if name.trim().is_empty()
                    && let Ok(label) = element.CurrentLabeledBy()
                {
                    if !safe(&label)? {
                        return None;
                    }
                    name = label.CurrentName().ok()?.to_string();
                }
                if !req.query.is_empty() && rank(&name, "", &req.query).is_none() {
                    return None;
                }
                if !writable(element)? {
                    return None;
                }
            }
            let score = if role == "tab" && req.query.eq_ignore_ascii_case("current tab") {
                if !state(element)? {
                    return None;
                }
                3
            } else if editor_line {
                let (x, y) = probe?;
                if !writable(element)? {
                    return None;
                }
                let pattern = element
                    .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
                    .ok()?;
                if !matches_line(pattern.RangeFromPoint(POINT { x, y }).ok()?)? {
                    return None;
                }
                3
            } else if probe.is_some() {
                if !name.trim().is_empty()
                    && !req.query.is_empty()
                    && rank(&name, "", &req.query).is_none()
                {
                    return None;
                }
                3
            } else {
                let name = name.trim_end_matches(" (Ctrl+T)");
                if req.query.eq_ignore_ascii_case("New tab")
                    && role != "tab"
                    && kind != UIA_ButtonControlTypeId
                {
                    return None;
                }
                let score = rank(name, "", &req.query)
                    .or_else(|| {
                        if kind == UIA_TabItemControlTypeId {
                            tab_rank(name, "", &req.query)
                        } else {
                            None
                        }
                    })
                    .or_else(|| {
                        if !name.is_empty() {
                            return None;
                        }
                        let child = walker.GetFirstChildElement(element).ok()?;
                        if walker.GetNextSiblingElement(&child).is_ok() {
                            return None;
                        }
                        rank(&child.CurrentName().ok()?.to_string(), "", &req.query)
                    })?;
                if req.exact_only && score != 3 {
                    return None;
                }
                score
            };
            let rect = element.CurrentBoundingRectangle().ok()?;
            let width = u32::try_from(rect.right.checked_sub(rect.left)?).ok()?;
            let height = u32::try_from(rect.bottom.checked_sub(rect.top)?).ok()?;
            if width == 0 || height == 0 {
                return None;
            }
            let (x, y) = probe.unwrap_or((
                rect.left.checked_add_unsigned(width / 2)?,
                rect.top.checked_add_unsigned(height / 2)?,
            ));
            if req
                .search
                .as_ref()
                .is_some_and(|s| !s.region.contains(x, y))
            {
                return None;
            }
            let mut hit = api.ElementFromPoint(POINT { x, y }).ok()?;
            let mut same = false;
            for _ in 0..5 {
                if !safe(&hit)? {
                    return None;
                }
                if api.CompareElements(element, &hit).ok()?.as_bool() {
                    same = true;
                    break;
                }
                hit = walker.GetParentElement(&hit).ok()?;
            }
            if !same || GetForegroundWindow() != hwnd {
                return None;
            }
            let point = NormPoint::from_pixel(req.bounds, x, y).ok()?;
            let rect = Rect {
                x: rect.left,
                y: rect.top,
                width,
                height,
            };
            Some((score, (point, rect)))
        };
        if let Some((x, y)) = probe {
            *reason = Failure::Blocked;
            let mut hit = api.ElementFromPoint(POINT { x, y }).ok()?;
            for _ in 0..5 {
                if !safe(&hit)? {
                    return None;
                }
                if compatible(hit.CurrentControlType().ok()?) {
                    return validate(&hit).map(|(_, loc)| loc);
                }
                if [
                    UIA_MenuItemControlTypeId,
                    UIA_ButtonControlTypeId,
                    UIA_EditControlTypeId,
                    UIA_CheckBoxControlTypeId,
                    UIA_TabItemControlTypeId,
                    UIA_HyperlinkControlTypeId,
                ]
                .contains(&hit.CurrentControlType().ok()?)
                {
                    return None;
                }
                let Ok(parent) = walker.GetParentElement(&hit) else {
                    break;
                };
                hit = parent;
            }
            *reason = Failure::Unavailable;
            return None;
        }
        if !req.exact_only
            && let Some(c) = cache.take()
        {
            let reason = if c.generation != req.generation {
                "UIA generation changed"
            } else if c.window != req.window || c.bounds != req.bounds {
                "UIA window changed"
            } else if c.query != req.query || c.search != req.search {
                "UIA query changed"
            } else if c.at.elapsed() >= req.ttl {
                "UIA expired"
            } else if !c.source.ptr_eq(&req.source) {
                "UIA frame changed"
            } else if let Some((3, location)) = validate(&c.element)
                && location.1 == c.rect
            {
                crate::performance::count("UIA cache");
                *matched = state(&c.element).unwrap_or(false);
                *cache = Some(c);
                return Some(location);
            } else {
                "UIA validation failed"
            };
            crate::performance::count(reason);
            crate::performance::count("Control invalidated");
        }
        crate::performance::count("UIA search");
        let root = api.ElementFromHandle(hwnd).ok()?;
        let elements = controls(api, &root, role)?;
        let count = elements.len()?;
        if count > 20_000 {
            *reason = Failure::Unavailable;
            crate::debug::event("Targeting", "UIA search limit exceeded");
            return None;
        }
        let mut found = None;
        let mut best = 0;
        for i in 0..count {
            if Instant::now() >= req.deadline || req.reply.is_closed() {
                *reason = Failure::Unavailable;
                return None;
            }
            let e = elements.get(i)?;
            if let Some((score, loc)) = validate(&e) {
                if score > best {
                    best = score;
                    found = Some((loc, e));
                } else if score == best {
                    found = None;
                }
            }
        }
        if best > 0 && found.is_none() {
            *reason = Failure::Ambiguous;
        }
        let ((_, rect), element) = found?;
        let (score, location) = validate(&element)?;
        if score != best || location.1 != rect {
            return None;
        }
        *matched = state(&element).unwrap_or(false);
        if best == 3 && !req.ttl.is_zero() {
            *cache = Some(Cached {
                window: req.window.clone(),
                bounds: req.bounds,
                query: req.query.clone(),
                search: req.search.clone(),
                generation: req.generation,
                source: req.source.clone(),
                at: Instant::now(),
                rect,
                element,
            });
        }
        Some(location)
    }
}

fn tab_rank(name: &str, id: &str, query: &str) -> Option<u8> {
    rank(name, id, query).or_else(|| {
        let (label, role) = query.rsplit_once(' ')?;
        (role.eq_ignore_ascii_case("tab")
            && !label.trim().is_empty()
            && name.trim().eq_ignore_ascii_case(label))
        .then_some(2)
    })
}

#[test]
fn tab_roles_only_match_complete_labels() {
    assert_eq!(tab_rank("Styles", "", "Styles tab"), Some(2));
    assert_eq!(tab_rank("Styles tab", "", "Styles tab"), Some(3));
    assert_eq!(tab_rank("Page Styles", "", "Styles tab"), None);
}

#[test]
fn menu_ranking_preserves_action_words() {
    assert!(rank("Open", "", "Open") > rank("Open…\tCtrl+O", "", "Open"));
    assert_eq!(rank("Open...", "", "Open"), Some(2));
    assert_eq!(rank("Delete all", "Delete", "Delete"), None);
    assert_eq!(rank("Don't save", "Save", "Save"), None);
}

#[cfg(test)]
mod native_test;
