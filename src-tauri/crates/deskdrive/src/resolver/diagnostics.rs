use std::time::Instant;
pub fn stage(name: &'static str, start: Instant, detail: impl std::fmt::Debug) {
    crate::performance::sample(name, start.elapsed());
    if !crate::debug::enabled() {
        return;
    }
    crate::debug::event(
        "Targeting",
        &format!("{name} ({:?}) {detail:?}", start.elapsed()),
    );
}
