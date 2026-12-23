//! Read-only targeting. No desktop backend, input primitive or model-supplied
//! provenance is accepted here. Only the control owner can dispatch a result.
mod benchmark;
mod diagnostics;
mod grounding;
mod native;
pub mod ocr;
pub(crate) mod outcome;
pub mod ranking;
mod types;
pub mod validation;
use crate::{
    desktop::{NormPoint, Observation, Rect},
    models::{Ctx, Target},
};
use std::{
    sync::RwLock,
    time::{Duration, Instant},
};
pub use types::*;

static SETTINGS: RwLock<Option<Settings>> = RwLock::new(None);
pub fn configure(s: Settings) {
    *SETTINGS.write().unwrap() = Some(s)
}
pub fn settings() -> Settings {
    SETTINGS.read().unwrap().clone().unwrap_or_default()
}

pub fn describe(target: &Target, original: &str) -> Result<Description, Failure> {
    let d = match target {
        Target::Semantic(d) => *d.clone(),
        Target::Query(label) | Target::LabeledPoint { query: label, .. } => Description {
            label: label.clone(),
            ..Default::default()
        },
        Target::Point(_) => return Err(Failure::Unresolved),
    }
    .normalized(original);
    if !d.valid() || d.label.starts_with('{') {
        return Err(Failure::Blocked);
    }
    Ok(d)
}
pub fn user_click(text: &str, area: Rect) -> Option<NormPoint> {
    let text = text.trim().to_ascii_lowercase();
    let (x, y) = text.strip_prefix("click at ")?.split_once(',')?;
    NormPoint::from_pixel(area, x.trim().parse().ok()?, y.trim().parse().ok()?).ok()
}
pub(super) fn scope(o: &Observation, d: &Description) -> Result<Rect, Failure> {
    let r = o.bounds;
    let mut area = r;
    if let Some(b) = o.active_window.as_ref().and_then(|w| w.bounds) {
        let x = r.x.max(b.x);
        let y = r.y.max(b.y);
        let end =
            r.x.saturating_add_unsigned(r.width)
                .min(b.x.saturating_add_unsigned(b.width));
        let bottom =
            r.y.saturating_add_unsigned(r.height)
                .min(b.y.saturating_add_unsigned(b.height));
        if end <= x || bottom <= y {
            return Err(Failure::Blocked);
        }
        area = Rect {
            x,
            y,
            width: end.abs_diff(x),
            height: bottom.abs_diff(y),
        };
    }
    validation::region(area, &d.region)
}
async fn discover(
    o: &Observation,
    d: &Description,
    s: &Settings,
    generation: u64,
    activity: &(dyn Fn(&str) + Sync),
) -> Result<TargetCandidate, Failure> {
    let roi = scope(o, d)?;
    if d.label.is_empty() {
        crate::debug::event(
            "Targeting",
            "UI Automation and OCR skipped because no exact label could be extracted",
        );
    } else {
        if d.role != "editor text" {
            activity("Checking window controls");
            let start = Instant::now();
            let found = native::lookup(o, d, roi, generation, None).await;
            diagnostics::stage("UI Automation", start, &found);
            match found {
                Ok(c) => return Ok(c),
                Err(Failure::Unresolved | Failure::Unavailable) => (),
                Err(e) => return Err(e),
            }
        }
        if s.ocr {
            activity("Reading screen text");
            let start = Instant::now();
            match ocr::read(o).await {
                Ok(words) => {
                    let hits = if d.role == "editor text" {
                        ocr::editor_lines(&words, &d.label, roi)
                    } else {
                        ocr::phrases(&words, &d.label, roi)
                    };
                    diagnostics::stage(
                        "OCR",
                        start,
                        (
                            hits.len(),
                            hits.iter().take(8).map(|c| c.bounds).collect::<Vec<_>>(),
                        ),
                    );
                    if !hits.is_empty() {
                        let mut c = ranking::choose(hits)?;
                        let probe = native::lookup(o, d, roi, generation, Some(c.physical)).await;
                        diagnostics::stage("OCR hit test", start, &probe);
                        match probe {
                            Ok(_) if d.role == "editor text" => {
                                c.evidence = "OCR and exact writable editor line";
                            }
                            Ok(parent) => {
                                c.evidence = "exact phrase and accessible control";
                                c.bounds = parent.bounds;
                            }
                            Err(Failure::Unavailable)
                                if d.role != "editor text" && !d.text_field() =>
                            {
                                ()
                            }
                            Err(e) => return Err(e),
                        }
                        return Ok(c);
                    }
                }
                Err(e) => diagnostics::stage("OCR", start, e),
            }
        }
    }
    if d.role == "editor text" {
        return Err(Failure::Unresolved);
    }
    if s.endpoint.is_empty() || s.model.is_empty() {
        crate::debug::event(
            "Targeting",
            "Grounding skipped because no endpoint and model pair is configured",
        );
        return Err(Failure::Unresolved);
    }
    activity("Locating visual target");
    let start = Instant::now();
    let proposal = grounding::locate(s, o, d, roi).await;
    diagnostics::stage("Grounding", start, &proposal);
    let mut c = proposal?;
    // A vision prediction must also hit an independently identified actionable element.
    if d.role.is_empty() && d.label.is_empty() {
        return Err(Failure::Unresolved);
    }
    let hit = native::lookup(o, d, roi, generation, Some(c.physical)).await?;
    if !hit.bounds.contains(c.physical.0, c.physical.1) {
        return Err(Failure::Blocked);
    }
    c.bounds = hit.bounds;
    c.evidence = "visual location and accessible hit test";
    Ok(c)
}
pub async fn resolve(
    ctx: &Ctx,
    request: TargetRequest<'_>,
    activity: impl Fn(&str) + Sync,
) -> Result<ResolvedTarget, Failure> {
    let start = Instant::now();
    let o = request.observation;
    let d = &request.target;
    let s = settings();
    let task = async {
        if !d.valid() {
            return Err(Failure::Blocked);
        }
        let anchor = if !d.relation.is_empty() {
            let a = Description {
                label: d.anchor.clone(),
                role: if d.anchor.eq_ignore_ascii_case("current tab") {
                    "tab".into()
                } else {
                    String::new()
                },
                ..Default::default()
            };
            Some(discover(o, &a, &s, ctx.generation_id, &activity).await?)
        } else {
            None
        };
        let c = discover(o, d, &s, ctx.generation_id, &activity).await?;
        let (x, y) = c.physical;
        if !validation::contains(o.bounds, c.bounds)
            || !c.bounds.contains(x, y)
            || !scope(o, d)?.contains(x, y)
            || !native::visible(o, (x, y))
            || anchor.is_some_and(|a| !validation::relative(c.bounds, &d.relation, a.bounds))
        {
            return Err(Failure::Blocked);
        }
        let p = NormPoint::from_pixel(o.bounds, x, y).map_err(|_| Failure::Blocked)?;
        crate::debug::target(p, Some(c.bounds));
        let image = (
            p.x * f64::from(o.frame.width().saturating_sub(1)),
            p.y * f64::from(o.frame.height().saturating_sub(1)),
        );
        crate::debug::event(
            "Targeting",
            &format!(
                "image {image:?}, physical ({x}, {y}), evidence {}",
                c.evidence
            ),
        );
        Ok(ResolvedTarget {
            candidate: c,
            observation_id: o.observation_id,
            capture: o.source,
            bounds: o.bounds,
            window: o.active_window.as_ref().map(|w| w.id.clone()),
            expected_effect: d.expected_effect.clone(),
        })
    };
    crate::debug::event(
        "Targeting",
        &format!(
            "{} frame {} {:?} {:?} scale {:?} label {:?} role {:?} region {:?} relation {:?} anchor {:?} description {:?}",
            request.action,
            o.observation_id,
            o.source,
            o.bounds,
            o.monitors
                .iter()
                .map(|m| m.scale_factor)
                .collect::<Vec<_>>(),
            d.label,
            d.role,
            d.region,
            d.relation,
            d.anchor,
            d.description
        ),
    );
    let result = tokio::select! {
        biased;
        _=ctx.cancellation_token.cancelled()=>Err(Failure::Stale),
        _=tokio::time::sleep_until(ctx.deadline)=>Err(Failure::Stale),
        r=tokio::time::timeout(Duration::from_secs(5),task)=>r.unwrap_or(Err(Failure::Unavailable))
    };
    diagnostics::stage("Resolution", start, result.as_ref().map(|r| &r.candidate));
    result
}

#[cfg(windows)]
pub fn automation_available() -> bool {
    // Runtime pool threads may already be initialized for a different COM apartment.
    // Probe in a fresh MTA just like the dedicated accessibility worker.
    std::thread::Builder::new()
        .name("DeskDrive accessibility probe".into())
        .spawn(probe_automation)
        .ok()
        .and_then(|thread| thread.join().ok())
        .unwrap_or(false)
}

#[cfg(windows)]
fn probe_automation() -> bool {
    use windows::Win32::{System::Com::*, UI::Accessibility::*};
    // SAFETY: pair COM initialization on this dedicated worker with release here.
    unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            return false;
        }
        let result =
            CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
                .is_ok();
        CoUninitialize();
        result
    }
}
#[cfg(not(windows))]
pub fn automation_available() -> bool {
    false
}

#[cfg(all(test, windows))]
#[test]
#[ignore = "requires Windows UI Automation"]
fn native_automation_status_is_independent_of_the_callers_apartment() {
    use windows::Win32::System::Com::*;
    // SAFETY: only the fixture thread enters the STA and every success is paired.
    std::thread::spawn(|| unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        let results = [
            automation_available(),
            automation_available(),
            automation_available(),
        ];
        CoUninitialize();
        assert_eq!(results, [true; 3]);
    })
    .join()
    .unwrap();
}
