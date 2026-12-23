use super::*;
use crate::desktop::Rect;
pub fn center(r: Rect) -> (i32, i32) {
    (
        r.x.saturating_add_unsigned(r.width / 2),
        r.y.saturating_add_unsigned(r.height / 2),
    )
}
pub fn contains(r: Rect, c: Rect) -> bool {
    c.width > 0
        && c.height > 0
        && r.contains(c.x, c.y)
        && i64::from(c.x) + i64::from(c.width) <= i64::from(r.x) + i64::from(r.width)
        && i64::from(c.y) + i64::from(c.height) <= i64::from(r.y) + i64::from(r.height)
}
pub fn region(mut r: Rect, hint: &str) -> Result<Rect, Failure> {
    let original = r;
    for word in hint.to_lowercase().split_whitespace() {
        match word {
            "left" => r.width = original.width.div_ceil(2),
            "right" => {
                r.width = original.width.div_ceil(2);
                r.x = original.x.saturating_add_unsigned(original.width / 2)
            }
            "top" => r.height = original.height.div_ceil(2),
            "bottom" => {
                r.height = original.height.div_ceil(2);
                r.y = original.y.saturating_add_unsigned(original.height / 2)
            }
            "toolbar" => r.height = r.height.div_ceil(4),
            "pane" | "side" | "of" | "the" | "window" | "screen" | "panel" => (),
            _ => return Err(Failure::Blocked),
        }
    }
    Ok(r)
}
pub fn relative(target: Rect, relation: &str, anchor: Rect) -> bool {
    let (x, y) = center(target);
    let (a, b) = center(anchor);
    match relation {
        "below" => y > b && x.abs_diff(a) <= anchor.width.max(target.width) / 2,
        "beside" => {
            y.abs_diff(b) <= anchor.height.max(target.height) / 2
                && x.abs_diff(a) <= anchor.width.saturating_add(target.width).saturating_add(64)
                && !anchor.contains(x, y)
        }
        "inside" => contains(anchor, target),
        _ => false,
    }
}

pub fn may_relocate(before: &Observation, after: &Observation) -> bool {
    before.source == after.source
        && before.monitors == after.monitors
        && before
            .active_window
            .as_ref()
            .zip(after.active_window.as_ref())
            .is_some_and(|(a, b)| {
                !a.id.is_empty() && a.id == b.id && a.app == b.app && a.bounds != b.bounds
            })
}
