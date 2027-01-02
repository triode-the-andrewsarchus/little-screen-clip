//! Sounding pitch shared by the roll, interval inspector and sample player.
//! Pitch includes the tuning table, individual gestures and channel bends.
mod guide;
pub use guide::Guide;

use crate::{Curve, Note, Point, Sequence, Shape};

#[derive(Clone, Copy)]
pub(crate) struct Bend {
    rpn: [u8; 2],
    range: [u8; 2],
    value: f32,
}
impl Default for Bend {
    fn default() -> Self {
        Self {
            rpn: [127; 2],
            range: [2, 0],
            value: 0.,
        }
    }
}
impl Bend {
    /// Return the current offset in cents only when a message actually
    /// affects wheel interpretation. RPN selection by itself does not.
    pub(crate) fn update(&mut self, status: u8, a: u8, b: u8) -> Option<f32> {
        match (status, a) {
            (0xb0, 101 | 100) => {
                self.rpn[usize::from(101 - a)] = b;
                return None;
            }
            (0xb0, 99 | 98) => {
                self.rpn = [127; 2];
                return None;
            }
            (0xb0, 6) if self.rpn == [0, 0] => self.range[0] = b,
            (0xb0, 38) if self.rpn == [0, 0] => self.range[1] = b,
            (0xb0, 121) => {
                self.value = 0.;
                self.rpn = [127; 2];
            }
            (0xe0, _) => self.value = (f32::from(a) + 128. * f32::from(b) - 8192.) / 8192.,
            _ => return None,
        }
        Some(self.value * (100. * f32::from(self.range[0]) + f32::from(self.range[1])))
    }
}

/// A step curve per original MIDI channel. Tracks with native MPE note
/// gestures also inherit master-channel pitch adjustments.
pub struct Bends {
    channels: [Curve; 16],
    // Only holds beyond the authored gate consume an entry.
    held: std::collections::HashMap<crate::Id, f64>,
}

impl Bends {
    pub fn new(s: &Sequence) -> Self {
        Self::with_releases(s, &crate::performance::sustain::ends(s))
    }
    pub(crate) fn with_releases(s: &Sequence, releases: &[f64]) -> Self {
        let mut tracks = Self {
            channels: std::array::from_fn(|_| Curve {
                shape: Shape::Hold,
                points: vec![],
            }),
            held: s
                .notes
                .iter()
                .zip(releases)
                .filter(|(n, at)| **at > n.end())
                .map(|(n, &at)| (n.id, at))
                .collect(),
        };
        let mut state = [Bend::default(); 16];
        let mut ordered: Vec<_> = s.events.iter().filter(|e| e.data.len() == 3).collect();
        ordered.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        for event in ordered {
            let [cmd, a, b] = event.data[..] else {
                continue;
            };
            let ch = (cmd & 15) as usize;
            let bend = &mut state[ch];
            if let Some(cents) = bend.update(cmd & 0xf0, a, b) {
                tracks.channels[ch]
                    .points
                    .push(Point::new(event.beat, cents));
            }
        }
        tracks
    }
    fn value(&self, channel: u8, beat: f64) -> f64 {
        let curve = &self.channels[usize::from(channel & 15)];
        if curve.points.first().is_none_or(|p| p.time > beat) {
            return 0.;
        }
        f64::from(curve.at(beat, 0.))
    }
    /// The pitch a new key press would have at this point on the timeline.
    /// Newly drawn notes use channel zero, also the master for MPE.
    pub fn entry_pitch(&self, s: &Sequence, key: u8, beat: f64) -> f64 {
        s.tuning.pitch(key) + self.value(0, beat) / 100.
    }
    /// The release includes sustain without moving the gate's editing handle.
    pub fn release(&self, n: &Note) -> f64 {
        self.held
            .get(&n.id)
            .copied()
            .unwrap_or_else(|| n.end())
            .max(n.end())
    }
    pub fn pitch(&self, s: &Sequence, n: &Note, beat: f64) -> f64 {
        let t = beat.clamp(n.beat, n.end());
        // Voice expression reaches its endpoint at key-up. Channel and
        // master wheels keep affecting a pedalled voice until pedal-up.
        // A reset or new attack at the actual release belongs to the next voice.
        let channel_time = if beat < n.end() {
            t
        } else {
            beat.min(self.release(n).next_down().max(n.beat))
        };
        let master = if s.mpe && n.channel != 0 {
            self.value(0, channel_time)
        } else {
            0.
        };
        let detune = n
            .sustained_at(channel_time)
            .map_or_else(|| n.detune(t), |v| f64::from(n.cents + v.cents));
        s.tuning.pitch(n.key) + (detune + master + self.value(n.channel, channel_time)) / 100.
    }
    pub fn breakpoints(&self, channel: u8) -> &[Point] {
        &self.channels[usize::from(channel & 15)].points
    }
}

/// Signed, continuous interval. Tension is an editing aid, not a judgment of
/// harmony: an interpolation between twelve interval classes, with some
/// extra emphasis on close detuning away from stable partials.
#[derive(Clone, Copy, Debug)]
pub struct Interval {
    pub semitones: f64,
    pub class: usize,
    pub cents: f32,
    pub tension: f32,
}
impl Interval {
    pub fn new(from: f64, to: f64) -> Self {
        let semitones = to - from;
        let distance = semitones.abs();
        const WEIGHT: [f32; 13] = [
            0., 1., 0.66, 0.34, 0.27, 0.18, 0.90, 0.10, 0.32, 0.29, 0.70, 0.94, 0.,
        ];
        let x = distance % 12.;
        let i = x.floor() as usize;
        let t = x.fract() as f32;
        let smooth = t * t * (3. - 2. * t);
        let base = WEIGHT[i] + (WEIGHT[i + 1] - WEIGHT[i]) * smooth;
        Self {
            semitones,
            class: distance.round() as usize % 12,
            cents: ((distance - distance.round()) * 100.) as f32,
            tension: (base + 0.18 * 4. * t * (1. - t)).min(1.),
        }
    }
    pub fn label(&self) -> String {
        let octaves = self.semitones.abs().round() as u32 / 12;
        let mut label = [
            "unison", "m2", "M2", "m3", "M3", "P4", "tritone", "P5", "m6", "M6", "m7", "M7",
        ][self.class]
            .to_owned();
        if octaves > 0 {
            label = if self.class == 0 {
                format!("{octaves} oct")
            } else {
                format!("{octaves} oct + {label}")
            };
        }
        if self.cents.abs() >= 0.05 {
            label.push_str(&format!(" {:+.1}¢", self.cents));
        }
        if self.semitones.abs() > 0.0005 {
            label.insert_str(0, if self.semitones > 0. { "↑ " } else { "↓ " });
        }
        label
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn last_placed_reference_holds_its_release_pitch_when_a_channel_is_reused() {
        let seq = Sequence {
            mpe: true,
            events: vec![
                crate::Event {
                    beat: 0.,
                    data: vec![0xe0, 0, 80],
                },
                crate::Event {
                    beat: 0.,
                    data: vec![0xe2, 0, 96],
                },
                crate::Event {
                    beat: 1.,
                    data: vec![0xe0, 0, 64],
                },
                crate::Event {
                    beat: 1.,
                    data: vec![0xe2, 0, 32],
                },
            ],
            ..Default::default()
        };
        let bends = Bends::new(&seq);
        let mut before = Note::new(1, 0., 1., 60, 1.);
        before.channel = 2;
        before.pitch.set(Point::new(0., 0.));
        before.pitch.set(Point::new(1., 25.));
        let mut after = Note::new(2, 1., 1., 60, 1.);
        after.channel = 2;
        assert_eq!(bends.pitch(&seq, &before, 1.), 61.75);
        assert_eq!(bends.pitch(&seq, &before, 2.), 61.75);
        assert_eq!(bends.pitch(&seq, &after, 1.), 59.);
    }

    #[test]
    fn drawing_uses_the_master_bend_and_the_tracks_tuning() {
        let mut seq = Sequence {
            mpe: true,
            ..Default::default()
        };
        seq.tuning.cents[1] = 80.;
        seq.events.push(crate::Event {
            beat: 1.,
            data: vec![0xe0, 0, 96],
        });
        let bends = Bends::new(&seq);
        let n = Note::new(9, 0., 3., 70, 0.5);
        for (beat, pitch) in [(0., 69.8), (1., 70.8), (2., 70.8)] {
            assert_eq!(bends.entry_pitch(&seq, n.key, beat), pitch);
            assert_eq!(bends.pitch(&seq, &n, beat), pitch);
        }
    }

    #[test]
    fn reference_and_target_bend_independently() {
        let mut seq = Sequence::default();
        let mut a = Note::new(1, 0., 1., 0, 1.);
        let mut b = Note::new(2, 0., 1., 7, 1.);
        b.channel = 1;
        a.pitch.set(Point::new(0., 0.));
        a.pitch.set(Point::new(1., 50.));
        seq.events.push(crate::Event {
            beat: 0.5,
            data: vec![0xe1, 0, 48],
        });
        let bends = Bends::new(&seq);
        let at = |t| Interval::new(bends.pitch(&seq, &a, t), bends.pitch(&seq, &b, t));
        assert_eq!(at(0.).label(), "↑ P5");
        assert_eq!(at(0.5).label(), "↑ tritone +25.0¢");
        assert!(at(1.).tension > at(0.).tension);
    }
}
