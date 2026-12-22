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

type Location = (NormPoint, Rect);
struct Request {
    source: std::sync::Weak<image::RgbaImage>,
    window: WindowInfo,
    bounds: Rect,
    query: String,
    generation: u64,
    ttl: Duration,
    deadline: Instant,
    reply: oneshot::Sender<Option<Location>>,
}

struct Cached {
    source: std::sync::Weak<image::RgbaImage>,
    window: WindowInfo,
    bounds: Rect,
    generation: u64,
    query: String,
    element: IUIAutomationElement,
    at: Instant,
    rect: Rect,
}

pub(crate) async fn locate(o: &Observation, query: &str, generation: u64) -> Option<Location> {
    let p = crate::performance::current()?;
    if !p.automation || query.trim().is_empty() || query.len() > 256 {
        return None;
    }
    let window = o.active_window.clone()?;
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
    let budget = Duration::from_millis(180);
    worker
        .try_send(Request {
            source: std::sync::Arc::downgrade(&o.frame),
            window,
            bounds: o.bounds,
            query: query.trim().to_owned(),
            generation,
            ttl: Duration::from_millis(u64::from(p.cache_ms.min(2000))),
            deadline: start + budget,
            reply,
        })
        .ok()?;
    let found = tokio::time::timeout(budget, rx).await.ok()?.ok()?;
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
                let answer = resolve(&api, &request, &mut cache);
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
    label.trim_end().eq_ignore_ascii_case(query).then_some(2)
}

fn resolve(api: &IUIAutomation, req: &Request, cache: &mut Option<Cached>) -> Option<Location> {
    // SAFETY: all interfaces are owned by this worker, and the foreground
    // handle is borrowed only for the duration of the query.
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() || format!("{:p}", hwnd.0) != req.window.id {
            return None;
        }
        let validate = |element: &IUIAutomationElement| -> Option<(u8, Location)> {
            if !element.CurrentIsEnabled().ok()?.as_bool()
                || element.CurrentIsOffscreen().ok()?.as_bool()
                || element.CurrentIsPassword().ok()?.as_bool()
            {
                return None;
            }
            let name = element.CurrentName().ok()?.to_string();
            let id = element.CurrentAutomationId().ok()?.to_string();
            // A provider must see the actionable label for local review.
            let score = rank(&name, &id, &req.query)?;
            let rect = element.CurrentBoundingRectangle().ok()?;
            let width = u32::try_from(rect.right.checked_sub(rect.left)?).ok()?;
            let height = u32::try_from(rect.bottom.checked_sub(rect.top)?).ok()?;
            if width == 0 || height == 0 {
                return None;
            }
            let x = rect.left.checked_add_unsigned(width / 2)?;
            let y = rect.top.checked_add_unsigned(height / 2)?;
            let hit = api.ElementFromPoint(POINT { x, y }).ok()?;
            if !api.CompareElements(element, &hit).ok()?.as_bool() || GetForegroundWindow() != hwnd
            {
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
        if let Some(c) = cache.take() {
            let reason = if c.generation != req.generation {
                "UIA generation changed"
            } else if c.window != req.window || c.bounds != req.bounds {
                "UIA window changed"
            } else if c.query != req.query {
                "UIA query changed"
            } else if c.at.elapsed() >= req.ttl {
                "UIA expired"
            } else if !c.source.ptr_eq(&req.source) {
                "UIA frame changed"
            } else if let Some((3, location)) = validate(&c.element)
                && location.1 == c.rect
            {
                crate::performance::count("UIA cache");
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
        let condition = api.CreateTrueCondition().ok()?;
        let elements = root.FindAll(TreeScope_Descendants, &condition).ok()?;
        let count = elements.Length().ok()?;
        if count > 600 {
            return None;
        }
        let mut found = None;
        let mut best = 0;
        for i in 0..count {
            if Instant::now() >= req.deadline || req.reply.is_closed() {
                return None;
            }
            let e = elements.GetElement(i).ok()?;
            if ![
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
            .contains(&e.CurrentControlType().ok()?)
            {
                continue;
            }
            if let Some((score, loc)) = validate(&e) {
                if score > best {
                    best = score;
                    found = Some((loc, e));
                } else if score == best {
                    found = None;
                }
            }
        }
        let ((_, rect), element) = found?;
        let (score, location) = validate(&element)?;
        if score != best || location.1 != rect {
            return None;
        }
        if best == 3 && !req.ttl.is_zero() {
            *cache = Some(Cached {
                window: req.window.clone(),
                bounds: req.bounds,
                query: req.query.clone(),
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

#[test]
fn menu_ranking_preserves_action_words() {
    assert!(rank("Open", "", "Open") > rank("Open…\tCtrl+O", "", "Open"));
    assert_eq!(rank("Open...", "", "Open"), Some(2));
    assert_eq!(rank("Delete all", "Delete", "Delete"), None);
    assert_eq!(rank("Don't save", "Save", "Save"), None);
}

#[cfg(test)]
mod native_test;
