//! Audio regions use seconds. Note and controller events use quarter notes.
//! A sorted tempo map translates between the two without stepping sample by sample.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Tempo {
    pub beat: f64,
    pub bpm: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Clock {
    pub bpm: f64,
    pub meter: [u8; 2],
    pub changes: Vec<Tempo>,
}

impl Default for Clock {
    fn default() -> Self {
        Self {
            bpm: 120.,
            meter: [4, 4],
            changes: Vec::new(),
        }
    }
}
impl Clock {
    pub fn bar(&self) -> f64 {
        self.meter[0] as f64 * 4. / self.meter[1] as f64
    }
    pub fn seconds(&self, beat: f64) -> f64 {
        self.convert(beat, false)
    }
    pub fn beat(&self, seconds: f64) -> f64 {
        self.convert(seconds, true)
    }
    fn convert(&self, x: f64, inverse: bool) -> f64 {
        let (mut beat, mut sec, mut period) = (0., 0., 60. / self.bpm);
        for t in &self.changes {
            let next = sec + (t.beat - beat) * period;
            if x <= if inverse { next } else { t.beat } {
                break;
            }
            (beat, sec, period) = (t.beat, next, 60. / t.bpm);
        }
        if inverse {
            beat + (x - sec) / period
        } else {
            sec + (x - beat) * period
        }
    }
    pub fn snap(&self, time: f64, step_beats: f64) -> f64 {
        if step_beats > 0. {
            self.seconds((self.beat(time) / step_beats).round() * step_beats)
        } else {
            time
        }
    }
    pub fn valid(&self) -> bool {
        let range = 1.0..=2000.;
        range.contains(&self.bpm)
            && (1..=64).contains(&self.meter[0])
            && self.meter[1].is_power_of_two()
            && self.meter[1] <= 64
            && self.changes.len() <= 4096
            && self
                .changes
                .iter()
                .all(|p| p.beat.is_finite() && p.beat > 0. && range.contains(&p.bpm))
            && self.changes.windows(2).all(|w| w[0].beat < w[1].beat)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn meter_and_tempo_boundaries() {
        let c = Clock {
            meter: [6, 8],
            changes: vec![Tempo { beat: 6., bpm: 60. }],
            ..Default::default()
        };
        assert!(c.valid());
        assert_eq!(c.bar(), 3.);
        assert_eq!(c.seconds(7.), 4.);
        for b in [-1., 0., 5.9, 6., 6.01, 7.5] {
            assert!((c.beat(c.seconds(b)) - b).abs() < 1e-10);
        }
        assert_eq!(c.snap(3.32, 0.25), 3.25);
    }
}
