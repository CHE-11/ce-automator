use super::*;
use crate::desktop::{Observation, Rect};

#[cfg(windows)]
pub async fn lookup(
    o: &Observation,
    d: &Description,
    region: Rect,
    generation: u64,
    probe: Option<(i32, i32)>,
) -> Result<TargetCandidate, Failure> {
    use crate::desktop::win32::automation::{Search, search};
    let ((point, bounds), _) = search(
        o,
        &d.label,
        generation,
        false,
        false,
        Some(Search {
            target: d.clone(),
            region,
            probe,
        }),
    )
    .await?;
    let physical = point.to_pixel(o.bounds).map_err(|_| Failure::Blocked)?;
    Ok(TargetCandidate {
        bounds,
        physical,
        method: "UI Automation",
        evidence: "name, role and hit test",
        quality: 3,
    })
}
#[cfg(not(windows))]
pub async fn lookup(
    _: &Observation,
    _: &Description,
    _: Rect,
    _: u64,
    _: Option<(i32, i32)>,
) -> Result<TargetCandidate, Failure> {
    Err(Failure::Unavailable)
}
#[cfg(windows)]
pub fn visible(o: &Observation, (x, y): (i32, i32)) -> bool {
    let Ok(_dpi) = crate::desktop::win32::gdi::PhysicalPixels::enter() else {
        return false;
    };
    use windows::Win32::{
        Foundation::POINT,
        UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, GetForegroundWindow, WindowFromPoint},
    };
    // SAFETY: borrowed HWNDs are only compared, never retained.
    unsafe {
        let root = GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT);
        !root.0.is_null()
            && root == GetForegroundWindow()
            && o.active_window
                .as_ref()
                .is_some_and(|w| w.id == format!("{:p}", root.0))
    }
}
#[cfg(not(windows))]
pub fn visible(_: &Observation, _: (i32, i32)) -> bool {
    false
}
