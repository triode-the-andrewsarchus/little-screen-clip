//! Audio regions use seconds. Note and controller events use quarter notes.
//! A sorted tempo map translates between the two without stepping sample by sample.
mod anchor;
pub use anchor::{Anchor, ClipTempo};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Tempo {
    pub beat: f64,
    pub bpm: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeterChange {
    pub beat: f64,
    pub meter: [u8; 2],
}

fn valid_meter(meter: [u8; 2]) -> bool {
    (1..=64).contains(&meter[0]) && meter[1].is_power_of_two() && meter[1] <= 64
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Clock {
    pub meters: Vec<MeterChange>,
    pub bpm: f64,
    pub meter: [u8; 2],
    pub changes: Vec<Tempo>,
}

impl Default for Clock {
    fn default() -> Self {
        Self {
            bpm: 120.,
            meter: [4, 4],
            meters: Vec::new(),
            changes: Vec::new(),
        }
    }
}
impl Clock {
    pub fn bar(&self) -> f64 {
        self.meter[0] as f64 * 4. / self.meter[1] as f64
    }
    pub fn bar_at(&self, beat: f64) -> (f64, f64) {
        let i = self.meters.partition_point(|m| m.beat <= beat);
        let (start, len) = if i == 0 {
            (0., self.bar())
        } else {
            let change = &self.meters[i - 1];
            (
                change.beat,
                change.meter[0] as f64 * 4. / change.meter[1] as f64,
            )
        };
        let lo = start + ((beat - start) / len).floor() * len;
        let hi = self
            .meters
            .get(i)
            .map_or(lo + len, |m| m.beat.min(lo + len));
        (lo, hi)
    }
    /// One-based bar and possibly fractional beat in the current meter.
    /// A signature change ends a partial bar at the exact change time.
    pub fn musical_position(&self, beat: f64) -> (i64, f64) {
        let mut first = 1;
        let mut from = 0.;
        let mut meter = self.meter;
        for change in self.meters.iter().take_while(|m| m.beat <= beat + 1e-9) {
            let bars = (change.beat - from) * meter[1] as f64 / (meter[0] as f64 * 4.);
            first += (bars - 1e-9).ceil() as i64;
            meter = change.meter;
            from = change.beat;
        }
        let n = (beat - from) * meter[1] as f64 / 4.;
        let offset = ((n + 1e-9) / meter[0] as f64).floor();
        (first + offset as i64, 1. + n - offset * meter[0] as f64)
    }
    /// A cursor for an ordered stream of MIDI or automation events. Walk
    /// tempo changes once instead of rescanning them for every message.
    pub(crate) fn ordered_seconds(&self) -> impl FnMut(f64) -> f64 + '_ {
        let mut changes = self.changes.iter().peekable();
        let (mut beat, mut sec, mut period) = (0., 0., 60. / self.bpm);
        move |at| {
            while let Some(t) = changes.next_if(|t| t.beat <= at) {
                sec += (t.beat - beat) * period;
                beat = t.beat;
                period = 60. / t.bpm;
            }
            sec + (at - beat) * period
        }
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
            && valid_meter(self.meter)
            && self.meters.len() <= 4096
            && self
                .meters
                .iter()
                .all(|m| m.beat.is_finite() && m.beat > 0. && valid_meter(m.meter))
            && self.meters.windows(2).all(|w| w[0].beat < w[1].beat)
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
    fn measures_reset_at_changes_and_include_preroll() {
        let mut c = Clock::default();
        c.meters.push(MeterChange {
            beat: 6.,
            meter: [7, 8],
        });
        assert_eq!(c.musical_position(-1.), (0, 4.));
        assert_eq!(c.musical_position(5.), (2, 2.));
        assert_eq!(c.musical_position(6.5), (3, 2.));
        assert_eq!(c.musical_position(9.5), (4, 1.));
    }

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
