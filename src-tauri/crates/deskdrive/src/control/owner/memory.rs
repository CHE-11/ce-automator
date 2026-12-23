//! Conversation state lives for one controller. It contains no frames, audio,
//! provider handles, tool arguments or executable commands.
use super::*;
use crate::models::HistoryTurn;

const TURNS: usize = 20;
const OUTCOMES: usize = 10;
const CONTEXT_BYTES: usize = 16_000;

#[derive(Default)]
pub(super) struct ConversationMemory {
    turns: VecDeque<HistoryTurn>,
    prompt: String,
    answer: String,
    partial: String,
    steps: VecDeque<(&'static str, &'static str)>,
    typed: VecDeque<u64>,
    uncertain_entries: VecDeque<u64>,
    unresolved: bool,
    destination: Option<String>,
    // Window identity is local. The model sees only a revalidated application hint.
    last_target: Option<(String, String)>,
    blocked: bool,
    pending: Option<&'static str>,
    started: Option<std::time::Instant>,
}

fn bounded(s: &str, max: usize) -> String {
    if max < 3 {
        return String::new();
    }
    if s.len() <= max {
        return s.to_owned();
    }
    let mut end = max.saturating_sub(3);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &s[..end])
}

fn safe(s: &str) -> String {
    let lower = s.to_ascii_lowercase();
    if [
        "password",
        "passcode",
        "secret key",
        "api key",
        "api_key",
        "access token",
        "bearer ",
        "sk-",
        "private key",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
    {
        return "[sensitive turn omitted]".into();
    }
    bounded(s, CONTEXT_BYTES)
}

impl ConversationMemory {
    pub fn prompt(&mut self, text: &str, finished: bool) {
        if finished {
            self.prompt = safe(text);
            self.partial.clear();
        } else {
            // LiveTranscript supplies a cumulative draft, including corrections.
            self.partial = safe(text);
        }
    }

    pub fn reply(&mut self, part: &str) {
        if part.is_empty() {
            return;
        }
        if !self.answer.is_empty() && part.starts_with(&self.answer) {
            self.answer = bounded(part, CONTEXT_BYTES);
        } else if self.answer.len() < CONTEXT_BYTES {
            self.answer
                .push_str(&bounded(part, CONTEXT_BYTES - self.answer.len()));
        }
    }

    pub fn request(
        &mut self,
        update: &Update,
        window: Option<&crate::desktop::WindowInfo>,
    ) -> Result<(), &'static str> {
        let app = window.map(|w| w.id.clone());
        let entry = match update {
            Update::Ready(Action::Text(text)) => Some(text),
            Update::SemanticAction { intent, target, .. }
                if intent.eq_ignore_ascii_case("clipboard_paste") =>
            {
                Some(target)
            }
            _ => None,
        };
        if (entry.is_some() || matches!(update, Update::Ready(Action::Key { .. })))
            && (self.blocked
                || self
                    .destination
                    .as_ref()
                    .is_some_and(|prior| Some(prior) != app.as_ref()))
        {
            return Err(
                "Destination changed or click failed. Confirm the editor again before typing.",
            );
        }
        if let Some(text) = entry {
            use std::hash::{DefaultHasher, Hash, Hasher};
            let mut hash = DefaultHasher::new();
            text.hash(&mut hash);
            let fingerprint = hash.finish();
            if self.typed.contains(&fingerprint) || self.uncertain_entries.contains(&fingerprint) {
                crate::performance::count("Duplicate text blocked");
                return Err(
                    "This text was already attempted. Inspect the document and ask before repeating it.",
                );
            }
            if self.typed.len() >= OUTCOMES {
                self.typed.pop_front();
            }
            self.typed.push_back(fingerprint);
        }
        let kind = match update {
            Update::Ready(Action::Click { .. }) => "click",
            Update::Ready(Action::Text(_)) => "type",
            Update::Ready(Action::Key { .. }) => "key",
            Update::Ready(Action::Inspect { .. }) => "inspect",
            Update::SemanticAction { intent, .. } if intent.eq_ignore_ascii_case("click") => {
                "click"
            }
            Update::SemanticAction { intent, .. }
                if intent.eq_ignore_ascii_case("clipboard_paste") =>
            {
                "type"
            }
            _ => "action",
        };
        if kind == "click" {
            self.destination = app;
            self.blocked = true;
        }
        self.pending = Some(kind);
        self.started = Some(std::time::Instant::now());
        Ok(())
    }

    pub fn outcome(
        &mut self,
        result: &Result<ResultMsg, ControlError>,
        window: Option<&crate::desktop::WindowInfo>,
    ) {
        let Some(kind) = self.pending.take() else {
            return;
        };
        let status = match result {
            Ok(ResultMsg::Verified(Evidence {
                verdict: Verdict::Confirmed { .. },
                ..
            })) => "verified",
            Ok(ResultMsg::Verified(Evidence {
                verdict: Verdict::Contradicted { .. },
                ..
            })) => "contradicted",
            Ok(ResultMsg::Verified(_)) => "uncertain",
            Ok(ResultMsg::Executed { .. }) if kind == "inspect" => "inspected without input",
            Ok(ResultMsg::Executed { .. }) => "dispatched without verification",
            Ok(ResultMsg::Nack { .. }) => "rejected",
            _ => "failed or incomplete",
        };
        if kind == "click" {
            let after = window.map(|w| w.id.clone());
            self.blocked = status != "verified" || self.destination != after;
            self.destination = after;
        }
        if matches!(kind, "type" | "click") {
            self.last_target = window
                .filter(|_| status == "verified" && !self.blocked)
                .and_then(|w| Some((w.id.clone(), bounded(&safe(w.app.as_deref()?), 96))));
        }
        if kind != "inspect" {
            self.unresolved = status != "verified" || self.blocked;
        }
        if let Some(start) = self.started.take() {
            crate::debug::time("Tool to outcome", start.elapsed());
        }
        if self.steps.len() == OUTCOMES {
            self.steps.pop_front();
        }
        self.steps.push_back((kind, status));
    }

    pub fn needs_clarification(&mut self) {
        self.unresolved = true;
    }

    pub fn can_confirm(&self) -> bool {
        !self.unresolved
            && !self.blocked
            && self.pending.is_none()
            && !self.answer.trim().is_empty()
    }

    pub fn has_context(&self) -> bool {
        !self.turns.is_empty()
    }

    pub fn finish(&mut self, interrupted: bool) {
        let question = if self.prompt.is_empty() {
            &self.partial
        } else {
            &self.prompt
        };
        if !question.trim().is_empty() {
            let mut status = self
                .steps
                .iter()
                .map(|(k, v)| format!("{k} {v}"))
                .collect::<Vec<_>>()
                .join(", ");
            if interrupted || self.pending.is_some() {
                status.push_str(" (interrupted or incomplete - never replay)");
            }
            let mut turn = HistoryTurn {
                user: question.clone(),
                assistant: safe(&self.answer),
                status,
            };
            if turn.user.starts_with("[sensitive") {
                turn.assistant.clear();
            }
            if self.turns.len() == TURNS {
                self.turns.pop_front();
            }
            self.turns.push_back(turn);
        }
        let turns = std::mem::take(&mut self.turns);
        // Keep only fingerprints across an interruption. A reconnect or "continue"
        // cannot silently repeat text whose receipt was lost.
        let mut uncertain_entries = std::mem::take(&mut self.uncertain_entries);
        if interrupted || self.unresolved || self.pending.is_some() {
            for fingerprint in self.typed.drain(..) {
                if uncertain_entries.len() == OUTCOMES {
                    uncertain_entries.pop_front();
                }
                uncertain_entries.push_back(fingerprint);
            }
        }
        let last_target = if interrupted && self.pending.is_some() {
            None
        } else {
            self.last_target.take()
        };
        *self = Self {
            turns,
            uncertain_entries,
            last_target,
            ..Default::default()
        };
    }

    pub fn context(
        &mut self,
        observation: Option<&Observation>,
    ) -> crate::models::ConversationContext {
        let current = observation.and_then(|o| o.active_window.as_ref());
        if !matches!((&self.last_target,current),(Some((id,app)),Some(w)) if w.id==*id && w.app.as_ref()==Some(app))
        {
            self.last_target = None;
        }
        let mut history = self.snapshot(CONTEXT_BYTES);
        if let Some((_, app)) = &self.last_target
            && !history.is_empty()
        {
            let hint = format!(
                " Last verified application still active: {app}. Recheck the editor before typing."
            );
            if serde_json::to_vec(&history)
                .is_ok_and(|s| s.len() + hint.len() + 128 <= CONTEXT_BYTES)
            {
                history.last_mut().unwrap().status.push_str(&hint);
            }
        }
        crate::models::ConversationContext::new(observation, history)
    }

    pub fn snapshot(&self, budget: usize) -> Vec<HistoryTurn> {
        let mut remaining = budget.min(CONTEXT_BYTES).saturating_sub(2);
        let mut snapshot = Vec::new();
        let mut actions = OUTCOMES;
        for turn in self.turns.iter().rev() {
            if remaining < 128 {
                break;
            }
            let mut item = turn.clone();
            let cost = |v: &HistoryTurn| serde_json::to_vec(v).map_or(usize::MAX, |s| s.len() + 1);
            if item.status.is_empty() || actions == 0 {
                item.status = if item.status.contains("interrupted") {
                    "incomplete".into()
                } else {
                    String::new()
                };
            } else {
                let parts: Vec<_> = item.status.rsplit(", ").take(actions).collect();
                actions = actions.saturating_sub(parts.len());
                item.status = parts.into_iter().rev().collect::<Vec<_>>().join(", ");
            }
            // Compact older exchanges using literal excerpts. Never invent a summary.
            if snapshot.len() >= 6 || cost(&item) > remaining {
                item.assistant = bounded(&item.assistant, (remaining / 5).min(320));
                if cost(&item) > remaining {
                    item.assistant.clear();
                }
                if cost(&item) > remaining || snapshot.len() >= 6 {
                    item.user = bounded(
                        &item.user,
                        if snapshot.is_empty() {
                            remaining.saturating_sub(768)
                        } else {
                            (remaining / 2).min(400)
                        },
                    );
                }
            }
            while cost(&item) > remaining && !item.user.is_empty() {
                item.user = bounded(&item.user, item.user.len() / 2);
            }
            if cost(&item) > remaining || item.user.is_empty() {
                break;
            }
            remaining -= cost(&item);
            snapshot.push(item);
        }
        snapshot.reverse();
        snapshot
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_turns_keep_final_words_and_discard_sensitive_content() {
        let mut m = ConversationMemory::default();
        for n in 0..24 {
            m.prompt(&format!("draft {n}"), false);
            m.prompt(&format!("final {n}"), true);
            m.reply("one ");
            m.reply("two");
            m.finish(false);
        }
        assert_eq!(m.turns.len(), 20);
        let v = m.snapshot(CONTEXT_BYTES);
        assert_eq!(v.last().unwrap().user, "final 23");
        assert_eq!(v.last().unwrap().assistant, "one two");
        m.prompt("my password is private", true);
        m.reply("private");
        m.finish(false);
        assert!(
            !serde_json::to_string(&m.snapshot(2000))
                .unwrap()
                .contains("private")
        );
        m.prompt(&"字".repeat(4000), true);
        m.finish(true);
        assert!(serde_json::to_vec(&m.snapshot(1800)).unwrap().len() <= 1800);
    }

    #[test]
    fn measured_context_cost_is_bounded_for_long_sessions() {
        let mut m = ConversationMemory::default();
        let measure = |memory: &ConversationMemory| {
            let now = std::time::Instant::now();
            for _ in 0..100 {
                let context =
                    crate::models::ConversationContext::new(None, memory.snapshot(CONTEXT_BYTES));
                std::hint::black_box(context.background());
            }
            now.elapsed() / 100
        };
        let empty = measure(&m);
        for _ in 0..50 {
            m.prompt(&"dictated line ".repeat(85), true);
            m.reply(&"answered ".repeat(100));
            m.finish(false);
        }
        let full = measure(&m);
        let size = serde_json::to_vec(&m.snapshot(CONTEXT_BYTES))
            .unwrap()
            .len();
        eprintln!(
            "Context snapshot and Gemini history, empty {empty:?}, bounded {full:?}, {size} bytes"
        );
        assert!(size <= CONTEXT_BYTES && size > 8000);
    }

    #[test]
    fn failed_click_blocks_typing_and_uncertain_text_is_not_replayed() {
        let mut m = ConversationMemory::default();
        let click = Update::Ready(Action::Click {
            target: Target::Point(NormPoint { x: 0.35, y: 0.35 }),
            button: MouseButton::Left,
            count: 1,
        });
        let text = Update::Ready(Action::Text(
            "\nI will be late tonight, but don't wait up for me.".into(),
        ));
        m.request(&click, None).unwrap();
        m.outcome(&Ok(ResultMsg::Failed("missing".into())), None);
        assert!(m.request(&text, None).is_err());
        m.request(&click, None).unwrap();
        m.outcome(
            &Ok(ResultMsg::Verified(Evidence {
                observation_id: 1,
                verdict: Verdict::Confirmed {
                    reason: "focused".into(),
                },
                elapsed: Duration::ZERO,
            })),
            None,
        );
        m.request(&text, None).unwrap();
        m.outcome(&Ok(ResultMsg::Failed("uncertain".into())), None);
        assert!(m.request(&text, None).is_err());
        m.finish(true);
        m.prompt("Continue", true);
        assert!(m.request(&text, None).is_err());
    }
}
