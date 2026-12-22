//! Streaming 10 ms windows at 16 kHz. Never retain a recording.
use crate::performance::Preferences;
#[derive(Default)]
pub struct Detector {
    floor: f64,
    power: f64,
    samples: usize,
    hits: usize,
    voiced: usize,
    quiet: usize,
    active: bool,
    pub level: u16,
}
impl Detector {
    pub fn push(&mut self, pcm: &[i16], prefs: Preferences) -> bool {
        let mut onset = false;
        let base = prefs.sensitivity.clamp(150, 2500);
        for &x in pcm {
            self.power += f64::from(x).powi(2);
            self.samples += 1;
            self.hits += usize::from(x.unsigned_abs() >= base / 2);
            if self.samples != 160 {
                continue;
            }
            let rms = (self.power / 160.).sqrt();
            self.level = rms as u16;
            let threshold = if prefs.adaptive {
                f64::from(base).max(self.floor * 2.5)
            } else {
                f64::from(base)
            };
            if rms >= threshold && self.hits >= 12 {
                self.voiced += 10;
                self.quiet = 0;
                if !self.active && self.voiced >= usize::from(prefs.onset_ms.clamp(30, 300)) {
                    self.active = true;
                    onset = true;
                }
            } else {
                self.quiet += 10;
                if self.quiet >= 20 {
                    self.voiced = 0;
                }
                if self.quiet >= 150 {
                    self.active = false;
                }
                if !self.active {
                    self.floor += 0.08 * (rms - self.floor);
                }
            }
            self.power = 0.;
            self.samples = 0;
            self.hits = 0;
        }
        onset
    }
    pub fn start_utterance(&mut self) {
        self.active = true;
        self.quiet = 0;
        self.voiced = 0;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn onset_is_packet_independent_and_rearms_only_after_pause() {
        let p = Preferences::default();
        for size in [1, 37, 160, 320, 1024] {
            let mut d = Detector::default();
            let mut noise = [180; 3200];
            noise[500] = i16::MAX;
            assert!(!d.push(&noise, p));
            assert_eq!(
                [2200; 3200].chunks(size).filter(|s| d.push(s, p)).count(),
                1
            );
            assert!(!d.push(&[0; 2400], p));
            assert!(!d.push(&[2200; 959], p));
            assert!(d.push(&[2200], p));
        }
    }
}
