use super::*;
use crate::models::Verdict;

/// Positive outcomes require evidence tied to the requested action. Failure
/// to read a state is inconclusive and never implies the opposite state.
pub async fn verify(
    before: &Observation,
    after: &Observation,
    d: &Description,
    generation: u64,
) -> Option<Verdict> {
    let old = before.active_window.as_ref()?;
    let new = after.active_window.as_ref()?;
    if old.id != new.id
        || old.app != new.app
        || before.source != after.source
        || after.observation_id == before.observation_id
    {
        return None;
    }
    let label = ranking::normalize(&d.label);
    let confirmed = |e: &str| Some(Verdict::Confirmed { reason: e.into() });
    if d.role != "editor text"
        && label == "new tab"
        && old.title != new.title
        && new
            .title
            .to_lowercase()
            .split(['-', '|', '\u{2014}'])
            .next()
            .is_some_and(|s| s.trim() == "new tab")
    {
        return confirmed("New tab view appeared in the intended browser");
    }
    #[cfg(windows)]
    if matches!(
        d.role.as_str(),
        "tab" | "checkbox" | "editor text" | "text field" | "input" | "menu" | "menu item"
    ) {
        use crate::desktop::win32::automation::{Search, search};
        let lookup = Search {
            target: d.clone(),
            region: scope(after, d).ok()?,
            probe: None,
        };
        let (_, active) = search(
            after,
            &d.label,
            generation,
            false,
            d.role == "editor text",
            Some(lookup),
        )
        .await
        .ok()?;
        if active {
            return match d.role.as_str() {
                "editor text" => confirmed("Caret verified on the requested editor line"),
                "tab" => confirmed("The requested tab is selected"),
                "text field" | "input" => confirmed("The requested editor has keyboard focus"),
                "checkbox"
                    if d.expected_effect
                        .to_lowercase()
                        .split_whitespace()
                        .any(|s| matches!(s, "enabled" | "checked" | "on")) =>
                {
                    confirmed("The requested checkbox is checked")
                }
                "menu" | "menu item" => confirmed("The requested menu expanded"),
                _ => None,
            };
        }
    }
    if d.role != "editor text"
        && label == "try again"
        && settings().ocr
        && before.bounds == after.bounds
    {
        let prior = ocr::read(before).await.ok()?;
        let retry = ranking::choose(ocr::phrases(&prior, &d.label, scope(before, d).ok()?)).ok()?;
        let (x, y) = retry.physical;
        let patch = Rect {
            x: x.saturating_sub(180),
            y: y.saturating_sub(90),
            width: 360,
            height: 180,
        };
        let current = ocr::read(after).await.ok()?;
        if ocr::phrases(&current, &d.label, patch).is_empty()
            && ["Retrying", "Loading", "Connecting", "Trying again"]
                .iter()
                .any(|s| {
                    ocr::phrases(&prior, s, patch).is_empty()
                        && !ocr::phrases(&current, s, patch).is_empty()
                })
        {
            return confirmed("Retry progress appeared at the requested control");
        }
    }
    None
}
