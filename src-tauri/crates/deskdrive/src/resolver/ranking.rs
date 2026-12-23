use super::*;
pub fn normalize(text: &str) -> String {
    text.split('\t')
        .next()
        .unwrap_or("")
        .trim()
        .trim_end_matches("...")
        .trim_end_matches('\u{2026}')
        .split_whitespace()
        .map(|s| {
            s.trim_matches(|c: char| matches!(c, ',' | '.' | ':' | '!' | '?'))
                .trim_start_matches('&')
        })
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}
pub fn choose(mut candidates: Vec<TargetCandidate>) -> Result<TargetCandidate, Failure> {
    candidates.sort_by_key(|c| std::cmp::Reverse(c.quality));
    let best = candidates.first().ok_or(Failure::Unresolved)?;
    if candidates.iter().skip(1).any(|c| {
        c.bounds != best.bounds
            && (c.quality == best.quality
                || c.method != best.method && !best.bounds.contains(c.physical.0, c.physical.1))
    }) {
        return Err(Failure::Ambiguous);
    }
    Ok(candidates.remove(0))
}
