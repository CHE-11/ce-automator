//! Bounded, process-relative measurements for Passage. No URLs or page data.
use std::collections::BTreeMap;
use std::sync::{LazyLock, Mutex};
use std::time::Instant;

/// A synthetic session is only ever available to an explicitly launched guest.
pub fn guest_workload() -> Option<usize> {
    if !crate::guest::active() {
        return None;
    }
    std::env::var("CE_BENCH_TABS").ok()?.parse().ok()
        .filter(|count| matches!(*count, 0 | 5 | 25 | 50 | 100))
}

static START: LazyLock<Instant> = LazyLock::new(Instant::now);
static METRICS: Mutex<BTreeMap<&'static str, Metric>> = Mutex::new(BTreeMap::new());

#[derive(Default, serde::Serialize)]
struct Metric {
    count: u64,
    first_us: u64,
    total_us: u64,
    max_us: u64,
}

pub fn mark(name: &'static str) {
    record(name, 0);
}

fn record(name: &'static str, elapsed: u64) {
    let now = START.elapsed().as_micros() as u64;
    let mut metrics = METRICS.lock().unwrap_or_else(|e| e.into_inner());
    let metric = metrics.entry(name).or_insert_with(|| Metric {
        first_us: now,
        ..Default::default()
    });
    metric.count += 1;
    metric.total_us += elapsed;
    metric.max_us = metric.max_us.max(elapsed);
}

pub fn snapshot() -> serde_json::Value {
    serde_json::json!(&*METRICS.lock().unwrap_or_else(|e| e.into_inner()))
}

pub struct Span(pub &'static str, pub Instant);

impl Drop for Span {
    fn drop(&mut self) {
        record(self.0, self.1.elapsed().as_micros() as u64);
    }
}
