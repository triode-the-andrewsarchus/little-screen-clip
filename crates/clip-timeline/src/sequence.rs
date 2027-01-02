//! Note gestures live directly on the arrangement. Curves follow note
//! duration, so resizing the gate scales the gesture with it.
use crate::{Curve, Id, MAX_TIME};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub id: Id,
    pub beat: f64,
    pub length: f64,
    pub key: u8,
    pub channel: u8,
    pub velocity: f32,
    /// Note-off velocity (MPE Lift). Older projects had no release data.
    #[serde(default)]
    pub release: u8,
    pub cents: f32,
    /// Relative cents. All per-note curves have normalized time in 0..=1.
    pub pitch: Curve,
    pub pressure: Curve,
    pub timbre: Curve,
    pub locks: Vec<Lock>,
    /// MPE controller changes made with the key up and the pedal down.
    /// Offsets follow the end of the gate rather than stretching the note.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sustained: Vec<SustainPoint>,
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SustainPoint {
    pub after: f64,
    pub cents: f32,
    pub pressure: Option<f32>,
    pub timbre: Option<f32>,
}

impl SustainPoint {
    fn valid(&self) -> bool {
        (0.0..=MAX_TIME * 68.).contains(&self.after)
            && (-9600.0..=9600.).contains(&self.cents)
            && [self.pressure, self.timbre]
                .into_iter()
                .flatten()
                .all(|v| (0.0..=1.).contains(&v))
    }
}

impl Note {
    pub fn new(id: Id, beat: f64, length: f64, key: u8, velocity: f32) -> Self {
        Self {
            id,
            beat,
            length,
            key,
            channel: 0,
            velocity,
            release: 0,
            cents: 0.,
            pitch: Curve::default(),
            pressure: Curve::default(),
            timbre: Curve::default(),
            locks: vec![],
            sustained: vec![],
        }
    }
    pub fn end(&self) -> f64 {
        self.beat + self.length
    }
    pub fn phase(&self, beat: f64) -> f64 {
        ((beat - self.beat) / self.length).clamp(0., 1.)
    }
    pub fn sustained_at(&self, beat: f64) -> Option<&SustainPoint> {
        self.sustained
            .partition_point(|p| self.end() + p.after <= beat)
            .checked_sub(1)
            .map(|i| &self.sustained[i])
    }
    pub fn detune(&self, beat: f64) -> f64 {
        f64::from(self.cents + self.pitch.at(self.phase(beat), 0.))
    }
    /// Crop a performed gate, interpolating each expression lane at the two
    /// cuts instead of shrinking the whole original gesture into the new gate.
    pub fn fragment(&self, start: f64, end: f64) -> Option<Self> {
        let start = self.beat.max(start);
        let end = self.end().min(end);
        if end - start < 1e-9 {
            return None;
        }
        let (a, b) = (self.phase(start), self.phase(end));
        let crop = |curve: &Curve| {
            let mut result = curve.segment(a, b);
            for p in &mut result.points {
                p.time = ((p.time - a) / (b - a)).clamp(0., 1.);
            }
            result
        };
        Some(Self {
            beat: start,
            length: end - start,
            pitch: crop(&self.pitch),
            pressure: crop(&self.pressure),
            timbre: crop(&self.timbre),
            locks: self.locks.clone(),
            sustained: if end == self.end() {
                self.sustained.clone()
            } else {
                vec![]
            },
            ..*self
        })
    }
    pub fn expressive(&self) -> bool {
        self.cents != 0.
            || !self.sustained.is_empty()
            || [&self.pitch, &self.pressure, &self.timbre]
                .iter()
                .any(|c| !c.points.is_empty())
    }
    fn valid(&self) -> bool {
        valid_beat(self.beat)
            && valid_beat(self.end())
            && self.length >= 1e-9
            && self.key <= 127
            && self.release <= 127
            && self.channel < 16
            && (0.0..=1.).contains(&self.velocity)
            && (-9600.0..=9600.).contains(&self.cents)
            && self.valid_expression()
            && self.locks.len() <= 128
            && self.locks.iter().all(|l| l.value.is_finite())
    }
    fn valid_expression(&self) -> bool {
        self.sustained.len() <= 200_000
            && self.sustained.iter().all(SustainPoint::valid)
            && self.sustained.is_sorted_by(|a, b| a.after <= b.after)
            && self.pitch.valid(-9600.0..=9600.)
            && self.pressure.valid(0.0..=1.)
            && self.timbre.valid(0.0..=1.)
            && [&self.pitch, &self.pressure, &self.timbre]
                .iter()
                .all(|c| c.points.iter().all(|p| (0.0..=1.).contains(&p.time)))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lock {
    pub slot: Id,
    pub parameter: u32,
    pub value: f64,
}

/// Complete MIDI messages. SysEx is stored as inert data. Sending it to a
/// physical device is always a separate user action.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub beat: f64,
    pub data: Vec<u8>,
}

fn valid_beat(beat: f64) -> bool {
    (-MAX_TIME * 34.0..=MAX_TIME * 34.0).contains(&beat)
}

impl Event {
    pub fn valid(&self) -> bool {
        if !valid_beat(self.beat) {
            return false;
        }
        match self.data.as_slice() {
            [0xf0, body @ .., 0xf7] => body.len() <= 1 << 20 && body.iter().all(|&b| b <= 127),
            [0xc0..=0xdf, a] => *a <= 127,
            [0x80..=0xbf | 0xe0..=0xef, a, b] => a | b <= 127,
            _ => false,
        }
    }
}

/// Repeating tuning from the implicit unison through one period inclusive.
/// Non-octave periods and unequal steps are supported, even below the root.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tuning {
    pub name: String,
    pub root: u8,
    pub frequency: f64,
    pub cents: Vec<f64>,
}

impl Default for Tuning {
    fn default() -> Self {
        Self::equal(12)
    }
}
impl Tuning {
    pub fn equal(divisions: u16) -> Self {
        let n = divisions.clamp(1, 4096);
        Self {
            name: format!("{n} EDO"),
            root: 69,
            frequency: 440.,
            cents: (0..=n)
                .map(|i| 1200. * f64::from(i) / f64::from(n))
                .collect(),
        }
    }
    pub fn valid(&self) -> bool {
        (2..=4097).contains(&self.cents.len())
            && self.root < 128
            && (1.0..=20000.).contains(&self.frequency)
            && self.cents[0] == 0.
            && self.cents.last().is_some_and(|&p| p > 0.)
            && self.cents.iter().all(|v| (-24000.0..=24000.).contains(v))
    }
    /// Floating-point MIDI pitch under the standard A4 reference.
    pub fn pitch(&self, key: u8) -> f64 {
        let n = self.cents.len() as i32 - 1;
        let delta = i32::from(key) - i32::from(self.root);
        let step = self.cents[delta.rem_euclid(n) as usize];
        let period = self.cents[n as usize];
        69. + 12. * (self.frequency / 440.).log2()
            + (delta.div_euclid(n) as f64 * period + step) / 100.
    }
    pub fn hz(&self, key: u8, cents: f64) -> f64 {
        440. * 2f64.powf(((self.pitch(key) - 69.) + cents / 100.) / 12.)
    }
    pub fn standard(&self) -> bool {
        self.root == 69
            && self.frequency == 440.
            && self.cents.len() == 13
            && self
                .cents
                .iter()
                .enumerate()
                .all(|(i, &s)| s == 100. * i as f64)
    }
}

/// A zone can be a single choked pad, a velocity layer or a pitched sample
/// spanning several keys. Matching layers stack.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    pub id: Id,
    pub source: Id,
    pub name: String,
    pub root: u8,
    pub keys: [u8; 2],
    pub velocity: [u8; 2],
    pub choke: u8,
    pub one_shot: bool,
    pub gain: f32,
    pub pan: f32,
    pub cents: f32,
}
impl Layer {
    pub fn pad(id: Id, source: Id, name: String, key: u8) -> Self {
        Self {
            id,
            source,
            name,
            root: key,
            keys: [key, key],
            velocity: [1, 127],
            choke: 0,
            one_shot: true,
            gain: 1.,
            pan: 0.,
            cents: 0.,
        }
    }
    pub fn matches(&self, note: &Note) -> bool {
        let v = (note.velocity * 127.).round() as u8;
        (self.keys[0]..=self.keys[1]).contains(&note.key)
            && (self.velocity[0]..=self.velocity[1]).contains(&v)
    }
    fn valid(&self) -> bool {
        self.root < 128
            && self.keys[0] <= self.keys[1]
            && self.keys[1] <= 127
            && self.velocity[0] > 0
            && self.velocity[0] <= self.velocity[1]
            && self.velocity[1] <= 127
            && self.choke <= 32
            && (0.0..=16.).contains(&self.gain)
            && (-1.0..=1.).contains(&self.pan)
            && (-9600.0..=9600.).contains(&self.cents)
    }
}

/// A non-destructive visual guide in tuning degrees. Empty membership means
/// every step in the tuning. The root is an input key, not a MIDI pitch
/// class, so non-octave periods and scales larger than twelve work too.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Scale {
    pub root: u8,
    pub degrees: Vec<u16>,
}
impl Default for Scale {
    fn default() -> Self {
        Self {
            root: 60,
            degrees: vec![0, 2, 4, 5, 7, 9, 11],
        }
    }
}
impl Scale {
    pub fn degree(&self, key: i32, steps: usize) -> u16 {
        (key - i32::from(self.root)).rem_euclid(steps.max(1) as i32) as u16
    }
    pub fn contains(&self, key: i32, steps: usize) -> bool {
        self.degrees.is_empty() || self.degrees.binary_search(&self.degree(key, steps)).is_ok()
    }
    fn valid(&self) -> bool {
        self.root < 128
            && self.degrees.len() <= 4096
            && self.degrees.last().is_none_or(|&d| d < 4096)
            && self.degrees.windows(2).all(|d| d[0] < d[1])
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sequence {
    pub notes: Vec<Note>,
    pub events: Vec<Event>,
    pub mpe: bool,
    pub bend_range: u8,
    pub tuning: Tuning,
    #[serde(default)]
    pub scale: Scale,
    pub layers: Vec<Layer>,
    pub grid: crate::rhythm::Grid,
}
impl Default for Sequence {
    fn default() -> Self {
        Self {
            notes: vec![],
            events: vec![],
            mpe: false,
            bend_range: 48,
            tuning: Tuning::default(),
            scale: Scale::default(),
            layers: vec![],
            grid: Default::default(),
        }
    }
}
impl Sequence {
    pub fn is_empty(&self) -> bool {
        self.notes.is_empty() && self.events.is_empty() && self.layers.is_empty()
    }
    pub fn end(&self) -> f64 {
        self.notes
            .iter()
            .map(Note::end)
            .chain(self.events.iter().map(|e| e.beat))
            .fold(0., f64::max)
    }
    pub fn start(&self) -> f64 {
        self.notes
            .iter()
            .map(|n| n.beat)
            .chain(self.events.iter().map(|e| e.beat))
            .fold(0., f64::min)
    }
    pub fn valid(&self) -> bool {
        self.notes.len() <= 200_000
            && self.events.len() <= 500_000
            && self.layers.len() <= 256
            && self.notes.iter().all(Note::valid)
            && self.events.iter().all(Event::valid)
            && self.layers.iter().all(Layer::valid)
            && (1..=96).contains(&self.bend_range)
            && self.tuning.valid()
            && self.scale.valid()
            && self.grid.valid()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn highlighted_degrees_repeat_in_the_tunings_own_period() {
        let guide = Scale {
            root: 64,
            degrees: vec![0, 4, 7, 16],
        };
        assert!(guide.contains(64 - 3, 19));
        assert!(!guide.contains(64 + 12, 19));
        assert!(guide.contains(64 + 2 * 19 + 7, 19));
    }

    #[test]
    fn arbitrary_periods_and_ratios_repeat_above_and_below_reference() {
        let mut t = Tuning::equal(19);
        assert_eq!(t.hz(50, 0.), 220.);
        assert_eq!(t.hz(88, 0.), 880.);
        t.cents = vec![0., 1200. * 1.5f64.log2(), 1200. * 3f64.log2()];
        assert!(t.valid());
        assert!((t.hz(70, 0.) - 660.).abs() < 1e-7);
        assert!((t.hz(68, 0.) - 220.).abs() < 1e-7);
    }
    #[test]
    fn channel_midi_and_sysex_are_strictly_framed() {
        for (data, valid) in [
            (vec![0xe0, 127, 127], true),
            (vec![0x91, 255, 1], false),
            (vec![0xcf, 4], true),
            (vec![0xf0, 0x7d, 1, 0xf7], true),
            (vec![0xf0, 0x01], false),
            (vec![0xf0, 0x82, 0xf7], false),
        ] {
            assert_eq!(Event { beat: 1., data }.valid(), valid);
        }
    }
}
