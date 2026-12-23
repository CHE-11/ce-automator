//! Destructive proposals are held before any motor or native action runs.
use super::*;

const REPEAT_ACTION_LIMIT: usize = 4;
const REPEAT_CLICK_TOLERANCE: f64 = 0.008 + 1e-9;

#[derive(Default)]
pub(super) struct RepeatGuard {
    last: Option<Update>,
    streak: usize,
}

impl RepeatGuard {
    pub(super) fn blocks(&mut self, update: &Update) -> bool {
        if self
            .last
            .as_ref()
            .is_some_and(|last| identical(last, update))
        {
            crate::performance::count("Repeated desktop action");
            self.streak = self.streak.saturating_add(1);
        } else {
            self.streak = 1;
        }
        self.last = Some(update.clone());
        self.streak >= REPEAT_ACTION_LIMIT
    }

    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }
}

fn identical(a: &Update, b: &Update) -> bool {
    match (a, b) {
        (
            Update::Ready(Action::Click {
                target: Target::Point(a) | Target::LabeledPoint { point: a, .. },
                button: a_button,
                count: a_count,
            }),
            Update::Ready(Action::Click {
                target: Target::Point(b) | Target::LabeledPoint { point: b, .. },
                button: b_button,
                count: b_count,
            }),
        ) => {
            a_button == b_button
                && a_count == b_count
                && (a.x - b.x).abs() <= REPEAT_CLICK_TOLERANCE
                && (a.y - b.y).abs() <= REPEAT_CLICK_TOLERANCE
        }
        _ => a == b,
    }
}

fn shell(text: &str) -> bool {
    text.to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '-')
        .any(|word| {
            matches!(
                word,
                "rm" | "rmdir"
                    | "del"
                    | "erase"
                    | "shred"
                    | "unlink"
                    | "mkfs"
                    | "dd"
                    | "wipefs"
                    | "truncate"
                    | "chmod"
                    | "chown"
                    | "chgrp"
                    | "setfacl"
                    | "remove-item"
                    | "diskpart"
                    | "icacls"
                    | "revoke"
                    | "grant"
            )
        })
}

pub(super) fn destructive(label: &str) -> bool {
    label
        .to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|word| {
            matches!(
                word,
                "delete"
                    | "remove"
                    | "trash"
                    | "erase"
                    | "send"
                    | "submit"
                    | "purchase"
                    | "buy"
                    | "pay"
                    | "checkout"
                    | "publish"
                    | "grant"
                    | "revoke"
                    | "permissions"
                    | "permission"
                    | "approve"
                    | "allow"
            )
        })
}

/// Whether an update acts on the desktop (moves or clicks the pointer, presses
/// keys, types, opens or focuses things) as opposed to looking at it, drawing on
/// the HUD or stopping. Matched exhaustively, so a new kind of update has to be
/// placed on one side or the other.
pub(super) fn acts_on_desktop(update: &Update) -> bool {
    match update {
        Update::SemanticAction { .. } => true,
        Update::Ready(action) => match action {
            Action::Move { .. }
            | Action::Click { .. }
            | Action::Drag { .. }
            | Action::Scroll { .. }
            | Action::Key { .. }
            | Action::Text(_) => true,
            Action::Inspect { .. }
            | Action::Wait(_)
            | Action::Stop
            | Action::Circle { .. }
            | Action::Box { .. }
            | Action::Arrow { .. }
            | Action::Label { .. }
            | Action::Clear => false,
        },
        Update::Begin(_) | Update::Delta(_) | Update::Cancelled(_) | Update::SceneDelta { .. } => {
            false
        }
    }
}

pub(super) fn classify(update: &Update, review_id: u64, timeout: Duration) -> Gate {
    let review = match update {
        Update::Ready(Action::Key { chord }) => {
            if chord.is_empty() || chord.iter().any(|k| k.trim().is_empty()) {
                return Gate::Block("Empty key chord".into());
            }
            let chord = chord.join("+").to_ascii_lowercase();
            chord.split(['+', ' ']).any(|key| {
                matches!(key, "delete" | "del" | "backspace")
                    || (matches!(key, "enter" | "return") && chord.contains('+'))
            })
        }
        Update::Ready(Action::Text(text)) => shell(text),
        Update::Ready(
            Action::Click {
                target: Target::Semantic(d),
                ..
            }
            | Action::Drag {
                to: Target::Semantic(d),
                ..
            },
        ) => {
            destructive(&d.label) || destructive(&d.description) || destructive(&d.expected_effect)
        }
        Update::Ready(
            Action::Click {
                target: Target::Query(label) | Target::LabeledPoint { query: label, .. },
                ..
            }
            | Action::Drag {
                to: Target::Query(label),
                ..
            },
        ) => destructive(label),
        Update::SemanticAction {
            intent,
            target,
            expected_effect,
        } => {
            destructive(intent)
                || shell(target)
                || destructive(target)
                || destructive(expected_effect)
        }
        _ => false,
    };
    if review {
        Gate::Review {
            review_id,
            deadline: Instant::now() + timeout,
        }
    } else {
        Gate::Allow
    }
}

pub(super) fn summary(update: &Update) -> String {
    let detail = match update {
        Update::Ready(Action::Key { chord }) => chord.join("+"),
        Update::Ready(Action::Text(text)) => format!("Type {text}"),
        Update::Ready(
            Action::Click {
                target: Target::Semantic(d),
                ..
            }
            | Action::Drag {
                to: Target::Semantic(d),
                ..
            },
        ) => format!("{} {} {}", d.label, d.description, d.region),
        Update::Ready(Action::Click {
            target: Target::Query(label) | Target::LabeledPoint { query: label, .. },
            ..
        }) => format!("Click {label}"),
        Update::Ready(Action::Drag {
            to: Target::Query(label),
            ..
        }) => format!("Drag to {label}"),
        Update::SemanticAction {
            expected_effect, ..
        } if destructive(expected_effect) => expected_effect.clone(),
        Update::SemanticAction { intent, target, .. } => format!("{intent} {target}"),
        _ => crate::ui_copy::STATUS_REVIEWING.to_owned(),
    };
    detail.split_whitespace().collect::<Vec<_>>().join(" ")
}

const MAX_CHANNEL_DRIFT: u8 = 8;

pub(super) fn same_context(before: &Observation, after: &Observation) -> bool {
    before.source == after.source
        && before.bounds == after.bounds
        && before.monitors == after.monitors
        && before
            .active_window
            .as_ref()
            .map(|w| (&w.id, &w.app, w.bounds))
            == after
                .active_window
                .as_ref()
                .map(|w| (&w.id, &w.app, w.bounds))
        && before.frame.dimensions() == after.frame.dimensions()
}

// A delayed, standalone point click can tolerate animation elsewhere. Compare
// the same neighborhood as the driver, here in captured image coordinates.
// The driver still checks the live target again immediately before dispatch.
pub(super) fn recheck_click(before: &Observation, after: &Observation, point: NormPoint) -> Gate {
    if !same_context(before, after) {
        return Gate::Block(crate::ui_copy::ERR_CLICK_CONTEXT.into());
    }
    if before.active_window.is_none() {
        return recheck(before, after);
    }
    let (width, height) = before.frame.dimensions();
    let frame = Rect {
        x: 0,
        y: 0,
        width,
        height,
    };
    let Ok(pixel) = point.to_pixel(frame) else {
        return Gate::Block("Invalid click coordinates".into());
    };
    let patch = crate::desktop::click_patch(frame, pixel);
    let (x, y) = (patch.x as u32, patch.y as u32);
    for py in y..y + patch.height {
        for px in x..x + patch.width {
            let old = before.frame.get_pixel(px, py);
            let new = after.frame.get_pixel(px, py);
            if (0..4).any(|c| old[c].abs_diff(new[c]) > MAX_CHANNEL_DRIFT) {
                return Gate::Block(crate::ui_copy::ERR_CLICK_TARGET.into());
            }
        }
    }
    Gate::Allow
}

// The frozen observation has no element identity. Require the same focus,
// display layout and image, allowing only small per-channel capture noise.
// The human pointer can move independently of the target during confirmation.
pub(super) fn recheck(before: &Observation, after: &Observation) -> Gate {
    if !same_context(before, after)
        || (before.frame != after.frame
            && before
                .frame
                .as_raw()
                .iter()
                .zip(after.frame.as_raw())
                .any(|(a, b)| a.abs_diff(*b) > MAX_CHANNEL_DRIFT))
    {
        Gate::Block(crate::ui_copy::ERR_DRIFT_CANCELLED.into())
    } else {
        Gate::Allow
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn click(x: f64, y: f64, button: MouseButton, count: u8) -> Update {
        Update::Ready(Action::Click {
            target: Target::Point(NormPoint { x, y }),
            button,
            count,
        })
    }

    #[test]
    fn dual_click_preserves_review_and_repeat_protection() {
        let update = Update::Ready(Action::Click {
            target: Target::LabeledPoint {
                query: "Delete".into(),
                point: NormPoint { x: 0.5, y: 0.5 },
            },
            button: MouseButton::Left,
            count: 1,
        });
        assert!(matches!(
            classify(&update, 1, Duration::ZERO),
            Gate::Review { .. }
        ));
        assert_eq!(summary(&update), "Click Delete");
        assert!(identical(&update, &click(0.5, 0.5, MouseButton::Left, 1)));
    }

    #[test]
    fn neighboring_point_clicks_keep_the_streak_even_after_a_block() {
        let mut guard = RepeatGuard::default();
        for step in 0..5 {
            let offset = f64::from(step) * 0.004;
            let update = click(0.25 + offset, 0.5 - offset, MouseButton::Left, 1);
            assert_eq!(guard.blocks(&update), step >= 3);
        }

        let mut boundary = RepeatGuard::default();
        for step in 0..4 {
            let x = if step < 3 { 0.25 } else { 0.258 };
            assert_eq!(
                boundary.blocks(&click(x, 0.5, MouseButton::Left, 1)),
                step == 3
            );
        }
    }

    #[test]
    fn either_axis_button_or_count_can_break_a_point_click_streak() {
        let original = click(0.25, 0.5, MouseButton::Left, 1);
        for different in [
            click(0.259, 0.5, MouseButton::Left, 1),
            click(0.25, 0.509, MouseButton::Left, 1),
            click(0.25, 0.5, MouseButton::Right, 1),
            click(0.25, 0.5, MouseButton::Left, 2),
        ] {
            let mut guard = RepeatGuard::default();
            for _ in 0..3 {
                assert!(!guard.blocks(&original));
            }
            assert!(!guard.blocks(&different));
            assert!(!guard.blocks(&original));
        }
    }
}
