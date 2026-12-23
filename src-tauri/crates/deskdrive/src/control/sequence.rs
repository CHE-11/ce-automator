//! Follow-up steps never reuse coordinates from an older observation.
use super::*;
use crate::desktop::WindowInfo;
use std::collections::VecDeque;

pub(super) struct Sequence {
    pub remaining: VecDeque<(Envelope, Update)>,
    pub active: String,
    pub window: WindowInfo,
    pub bounds: Rect,
}

pub(super) fn valid(steps: &[(Envelope, Update)], limit: usize) -> bool {
    if steps.len() < 2 || steps.len() > limit.min(8) {
        return false;
    }
    let base = &steps[0].0;
    for (i, (e, u)) in steps.iter().enumerate() {
        if e.session_id != base.session_id
            || e.generation_id != base.generation_id
            || e.scene_revision != base.scene_revision
            || e.observation_id != base.observation_id
            || e.command_id.is_empty()
            || steps[..i]
                .iter()
                .any(|(old, _)| old.command_id == e.command_id)
            || matches!(gate::classify(u, 0, Duration::ZERO), Gate::Block(_))
        {
            return false;
        }
        // A click can move focus within the same window. Require a new
        // observation and a separate decision before entering text or keys.
        if matches!(u, Update::Ready(Action::Key { .. } | Action::Text(_)))
            && steps[..i]
                .iter()
                .any(|(_, prior)| matches!(prior, Update::Ready(Action::Click { .. })))
        {
            return false;
        }
        match u {
            Update::Ready(
                Action::Text(_)
                | Action::Key { .. }
                | Action::Click {
                    target: Target::Query(_),
                    ..
                }
                | Action::Move {
                    target: Target::Query(_),
                },
            ) => {}
            Update::Ready(Action::Click { .. } | Action::Move { .. } | Action::Scroll { .. })
                if i == 0 => {}
            _ => return false,
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refuses_old_coordinates_and_oversized_batches() {
        let step = |seq: u64, action| {
            (
                Envelope {
                    session_id: "s".into(),
                    generation_id: 1,
                    seq,
                    command_id: seq.to_string(),
                    observation_id: Some(4),
                    scene_revision: 1,
                },
                Update::Ready(action),
            )
        };
        let mut steps = vec![
            step(
                1,
                Action::Key {
                    chord: vec!["Ctrl".into(), "L".into()],
                },
            ),
            step(2, Action::Text("search".into())),
        ];
        assert!(valid(&steps, 2));
        assert!(!valid(&steps, 1));
        steps.push(step(
            3,
            Action::Move {
                target: Target::Point(NormPoint { x: 0.5, y: 0.5 }),
            },
        ));
        assert!(!valid(&steps, 8));
    }
}
