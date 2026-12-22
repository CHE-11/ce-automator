//! Content-free, bounded timings for the interactive desktop process.
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Mutex, RwLock},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Preferences {
    pub interrupt: bool,
    pub sensitivity: u16,
    pub onset_ms: u16,
    pub endpoint_ms: u16,
    pub adaptive: bool,
    pub commands: bool,
    pub pace_ms: u16,
    pub glide_ms: u16,
    pub automation: bool,
    pub validate_clicks: bool,
    pub cache_ms: u16,
    pub reuse: bool,
    pub sequence: u8,
    pub resolution: u16,
    pub region: u8,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            interrupt: true,
            sensitivity: 600,
            onset_ms: 60,
            endpoint_ms: 0,
            adaptive: true,
            commands: true,
            pace_ms: 0,
            glide_ms: 0,
            automation: cfg!(windows),
            validate_clicks: cfg!(windows),
            cache_ms: 500,
            reuse: true,
            sequence: 4,
            resolution: 0,
            region: 0,
        }
    }
}

// Library and headless consumers retain their original behavior until configured.
static ACTIVE: RwLock<Option<Preferences>> = RwLock::new(None);
pub fn current() -> Option<Preferences> {
    *ACTIVE.read().unwrap()
}

impl Preferences {
    pub fn validate(self) -> Result<(), &'static str> {
        if !(150..=2500).contains(&self.sensitivity)
            || !(30..=300).contains(&self.onset_ms)
            || (self.endpoint_ms != 0 && !(150..=1200).contains(&self.endpoint_ms))
            || self.pace_ms > 500
            || self.glide_ms > 200
            || self.cache_ms > 2000
            || !(1..=8).contains(&self.sequence)
            || self.region > 3
            || !matches!(self.resolution, 0 | 768 | 1024 | 1536)
        {
            return Err(
                "Performance option outside the supported range. Restore performance defaults.",
            );
        }
        Ok(())
    }
    pub fn apply(self) {
        *ACTIVE.write().unwrap() = Some(self);
    }

    pub fn speed(&mut self, level: &str) {
        (self.pace_ms, self.glide_ms, self.sequence, self.reuse) = match level {
            "Precision" => (140, 100, 1, false),
            "Fast" => (0, 0, 8, true),
            _ => (40, 40, 4, true),
        };
    }

    pub fn endpoint(self, default_ms: usize, samples: usize) -> usize {
        let ms = if self.endpoint_ms == 0 {
            default_ms
        } else {
            let ms = usize::from(self.endpoint_ms.clamp(150, 1200));
            if self.adaptive && samples > 32000 {
                ms.max(450)
            } else {
                ms
            }
        };
        ms * 16
    }
}

#[derive(Default)]
struct Session {
    times: BTreeMap<&'static str, VecDeque<Duration>>,
    onset: Option<Instant>,
    last_dispatch: Option<Instant>,
    voice_turn: Option<Instant>,
    request: Option<Instant>,
    first_action: Option<Instant>,
    actions: VecDeque<Instant>,
    requests: u64,
    counters: BTreeMap<&'static str, u64>,
}
static SESSION: Mutex<Option<Session>> = Mutex::new(None);
fn with(f: impl FnOnce(&mut Session)) {
    let mut state = SESSION.lock().unwrap();
    f(state.get_or_insert_with(Session::default));
}
impl Session {
    fn add(&mut self, name: &'static str, elapsed: Duration) {
        let row = self.times.entry(name).or_default();
        if row.len() == 128 {
            row.pop_front();
        }
        row.push_back(elapsed);
    }
}
pub(crate) fn sample(name: &'static str, elapsed: Duration) {
    with(|s| s.add(name, elapsed));
}
pub(crate) fn onset() {
    with(|s| {
        s.onset = Some(Instant::now());
        s.voice_turn = s.onset;
        *s.counters.entry("Speech starts").or_default() += 1;
    });
}
pub(crate) fn transcript() {
    with(|s| {
        if let Some(t) = s.onset.take() {
            s.add("Speech to transcript", t.elapsed());
        }
    });
}
pub(crate) fn turn() {
    with(|s| {
        s.first_action = Some(Instant::now());
        s.request = None;
    });
}
pub(crate) fn request() {
    with(|s| {
        s.requests += 1;
        s.request = Some(Instant::now());
    });
}
pub(crate) fn response() {
    with(|s| {
        if let Some(t) = s.request.take() {
            s.add("Provider first response", t.elapsed());
        }
    });
}
pub(crate) fn dispatch() {
    with(|s| s.last_dispatch = Some(Instant::now()));
}
pub(crate) fn cancellation() {
    with(|s| {
        if let Some(t) = s.last_dispatch.take() {
            s.add("Last dispatch to cancellation", t.elapsed());
        }
    });
}
pub(crate) fn action() {
    with(|s| {
        if let Some(t) = s.first_action.take() {
            s.add("First action", t.elapsed());
            if let Some(voice) = s.voice_turn.take() {
                s.add("Voice onset to action", voice.elapsed());
            }
        }
        if s.actions.len() >= 256 {
            s.actions.pop_front();
        }
        s.actions.push_back(Instant::now());
    });
}
pub(crate) fn count(name: &'static str) {
    with(|s| *s.counters.entry(name).or_default() += 1);
}
pub fn reset() {
    *SESSION.lock().unwrap() = None;
}
#[derive(Default)]
pub struct Report {
    pub requests: u64,
    pub counters: BTreeMap<&'static str, u64>,
    pub actions_per_second: usize,
    pub rows: Vec<(&'static str, [Duration; 3])>,
}
pub fn report() -> Report {
    let mut report = Report::default();
    let mut data = BTreeMap::new();
    with(|s| {
        data = s.times.clone();
        report.requests = s.requests;
        report.counters = s.counters.clone();
        report.actions_per_second = s
            .actions
            .iter()
            .rev()
            .take_while(|t| t.elapsed() < Duration::from_secs(1))
            .count();
    });
    for (stage, row) in data {
        let last = *row.back().unwrap();
        let mut values = Vec::from(row);
        values.sort_unstable();
        let percentile = |p: usize| values[(values.len() * p).div_ceil(100) - 1];
        report
            .rows
            .push((stage, [last, percentile(50), percentile(95)]));
    }
    report.rows.sort_by_key(|(_, v)| std::cmp::Reverse(v[0]));
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn history_forgets_old_outliers() {
        let mut s = Session::default();
        for n in (1..=256).rev() {
            s.add("click", Duration::from_millis(n));
        }
        let row = &s.times["click"];
        assert_eq!(row.len(), 128);
        assert_eq!(row[0], Duration::from_millis(128));
    }
}
