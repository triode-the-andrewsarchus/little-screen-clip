//! Prepare worker packets independently of the audio callback. Event times
//! are absolute output frames until the final conversion to block offsets.
mod external;
pub use super::control::Change;
use super::{control::Controls, filtered, sustain::Pedals};
use crate::{Clock, Note, Slot, Track};
pub use external::Output;
use std::collections::BTreeMap;

pub type Message = (u32, u8, u8, u8);
type Timed = (i64, [u8; 3]);
#[derive(Default)]
struct Chase {
    keys: BTreeMap<(u8, u8), (u8, Option<u8>)>,
    pedals: Pedals,
    settings: BTreeMap<(u8, u8), [u8; 3]>,
    rpn: Vec<[u8; 3]>,
}
impl Chase {
    fn event(&mut self, msg: [u8; 3]) {
        let [status, a, b] = msg;
        let ch = status & 15;
        match (status & 0xf0, a, b) {
            (0x80, _, _) | (0x90, _, 0) => {
                if self.pedals.pressed(ch) {
                    if let Some(note) = self.keys.get_mut(&(ch, a)) {
                        note.1 = Some(b);
                    }
                } else {
                    self.keys.remove(&(ch, a));
                }
            }
            (0x90, _, _) => {
                self.keys.insert((ch, a), (b, None));
            }
            (0xb0, 120 | 123, _) => self.keys.retain(|&(c, _), _| c != ch),
            (0xb0, 64 | 121, _) => {
                self.pedals.set(ch, a == 64 && b >= 64);
                self.keys
                    .retain(|&(c, _), k| k.1.is_none() || self.pedals.pressed(c));
                if a == 121 {
                    self.settings.remove(&(status, 64));
                    self.settings.remove(&(0xe0 | ch, 0));
                } else {
                    self.settings.insert((status, a), msg);
                }
            }
            (0xb0, 101 | 100 | 99 | 98 | 6 | 38 | 96 | 97, _) => self.rpn.push(msg),
            (0xa0 | 0xb0, _, _) => {
                self.settings.insert((status, a), msg);
            }
            _ => {
                self.settings.insert((status, 0), msg);
            }
        }
    }
    fn prepare(
        out: &mut Vec<Message>,
        events: impl Iterator<Item = [u8; 3]>,
        jump: bool,
        master: bool,
    ) -> Result<(), String> {
        let mut c = Self::default();
        c.pedals.master = master;
        if jump {
            for ch in 0..16 {
                out.push((0, 0xb0 | ch, 64, 0));
                out.push((0, 0xb0 | ch, 123, 0));
            }
        }
        for msg in events {
            c.event(msg);
            if c.rpn.len() > 8192 {
                return Err("Too many MIDI setup events to chase".into());
            }
        }
        for [status, a, b] in c.settings.into_values().chain(c.rpn) {
            out.push((0, status, a, b));
        }
        for ((ch, key), (velocity, off)) in c.keys {
            out.push((0, 0x90 | ch, key, velocity));
            if let Some(velocity) = off {
                out.push((0, 0x80 | ch, key, velocity));
            }
        }
        Ok(())
    }
}

fn channel(data: &[u8]) -> Option<[u8; 3]> {
    match *data {
        [status @ 0x80..=0xef, a, ref rest @ ..] => {
            Some([status, a, rest.first().copied().unwrap_or(0)])
        }
        _ => None,
    }
}

pub struct Schedule {
    master: bool,
    rate: f64,
    notes: Vec<Timed>,
    params: Controls,
    next: Option<i64>,
    pub midi: Vec<Message>,
    pub changes: Vec<Change>,
}
impl Schedule {
    pub fn new(t: &Track, s: &Slot, clock: &Clock, rate: u32) -> Result<Self, String> {
        if rate == 0 || !s.valid() || !clock.valid() {
            return Err("Invalid plug-in schedule".into());
        }
        let accept = |n: &Note| {
            let vel = (127. * n.velocity).round().clamp(1., 127.) as u8;
            n.velocity > 0.
                && (s.keys[0]..=s.keys[1]).contains(&n.key)
                && (s.velocity[0]..=s.velocity[1]).contains(&vel)
        };
        let rate = rate as f64;
        let mut notes = Vec::new();
        let mut master = t.sequence.mpe;
        if s.device.midi {
            let part = filtered(t, accept)?;
            master |= part.zone;
            let mut elapsed = clock.ordered_seconds();
            for event in part.events {
                if let Some(data) = channel(&event.data) {
                    let frame = (elapsed(event.beat) * rate).round() as i64;
                    notes.push((frame, data));
                }
            }
        }
        let params = Controls::new(
            s,
            t.sequence.notes.iter().filter(|n| accept(n)),
            clock,
            rate,
        )?;
        Ok(Self {
            master,
            rate,
            notes,
            params,
            next: None,
            midi: vec![],
            changes: vec![],
        })
    }
    /// Reuse a running instrument after a graph edit. A fader move or a
    /// change to a future note must not retrigger already sounding voices.
    pub fn resume(&mut self, previous: &Self, old: &Slot, slot: &Slot) {
        self.params.resume(&previous.params, old, slot);
        if let Some(at) = previous.next {
            let past = |events: &[Timed]| events.partition_point(|e| e.0 < at);
            if previous.notes[..past(&previous.notes)] == self.notes[..past(&self.notes)] {
                self.next = Some(at);
            } else {
                self.reset();
            }
        }
    }
    /// Temporarily audition controls touched in an editor. An empty set
    /// resumes the active gate, automation or saved value at this frame.
    pub fn touch(&mut self, slot: &Slot, values: &BTreeMap<u32, f64>) -> Result<(), String> {
        self.params.touch(slot, values)
    }
    /// Force a new stream (or loop) to restore controllers and held notes.
    pub fn reset(&mut self) {
        self.next = Some(i64::MIN);
    }
    pub fn prepare(&mut self, start: i64, frames: usize) -> Result<(), String> {
        if !(1..=crate::mix::BLOCK).contains(&frames)
            || start.unsigned_abs() > (crate::MAX_TIME * self.rate * 2.) as u64
        {
            return Err("Invalid event block".into());
        }
        let end = start + frames as i64;
        let reset = self.next != Some(start);
        self.midi.clear();
        let idx = self.notes.partition_point(|e| e.0 < start);
        if reset && (!self.notes.is_empty() || self.next == Some(i64::MIN)) {
            Chase::prepare(
                &mut self.midi,
                self.notes[..idx].iter().map(|e| e.1),
                self.next.is_some(),
                self.master,
            )?;
        }
        for &(at, [status, a, b]) in self.notes[idx..].iter().take_while(|e| e.0 < end) {
            self.midi.push(((at - start) as u32, status, a, b));
        }
        if self.midi.len() > 16384 {
            return Err("Too many MIDI changes in one plug-in block".into());
        }
        self.params
            .changes(&mut self.changes, start, end, self.rate, reset)?;
        self.next = Some(end);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Device, Event, Kind, Lock, Parameter, Point};
    fn slot() -> Slot {
        Slot::new(
            5,
            Device {
                name: "test".into(),
                inputs: 0,
                outputs: 2,
                midi: true,
                ara: false,
                latency: 0,
                parameters: vec![Parameter {
                    id: 3,
                    name: "test".into(),
                    default: 0.8,
                    min: 0.,
                    max: 1.,
                }],
            },
            "CLAP".into(),
            "".into(),
        )
    }
    #[test]
    fn live_touch_temporarily_overrides_gates_and_returns_to_the_current_value() {
        let mut t = Track::new(1, Kind::Instrument, "");
        let mut note = Note::new(2, 0., 1., 60, 1.);
        note.locks.push(Lock {
            slot: 5,
            parameter: 3,
            value: 0.4,
        });
        t.sequence.notes.push(note);
        let mut slot = slot();
        let mut s = Schedule::new(&t, &slot, &Clock::default(), 1000).unwrap();
        s.prepare(0, 64).unwrap();
        assert_eq!(s.changes, [(0, 3, 0.4)]);
        s.touch(&slot, &BTreeMap::from([(3, 0.65)])).unwrap();
        s.prepare(64, 64).unwrap();
        assert_eq!(s.changes, [(0, 3, 0.65)]);
        s.prepare(128, 64).unwrap();
        assert!(s.changes.is_empty());
        assert!(s.touch(&slot, &BTreeMap::from([(3, f64::NAN)])).is_err());
        s.touch(&slot, &BTreeMap::new()).unwrap();
        s.prepare(192, 400).unwrap();
        assert_eq!(s.changes, [(0, 3, 0.4), (308, 3, 0.8)]);
        slot.automation
            .entry(3)
            .or_default()
            .set(Point::new(0., 0.25));
        let mut s = Schedule::new(&t, &slot, &Clock::default(), 1000).unwrap();
        s.touch(&slot, &BTreeMap::from([(3, 0.65)])).unwrap();
        s.prepare(480, 64).unwrap();
        assert_eq!(s.changes, [(0, 3, 0.65)]);
        s.touch(&slot, &BTreeMap::new()).unwrap();
        s.prepare(544, 32).unwrap();
        assert_eq!(s.changes, [(0, 3, 0.25)]);
    }
    #[test]
    fn revisions_keep_held_notes_and_release_even_the_last_deleted_voice() {
        let mut t = Track::new(1, Kind::Instrument, "");
        let mut device = slot();
        t.sequence.notes.push(Note::new(2, 0., 1., 60, 1.));
        let build = |row: &Track, s: &Slot| Schedule::new(row, s, &Clock::default(), 1000).unwrap();
        let mut first = build(&t, &device);
        first.prepare(0, 64).unwrap();
        t.sequence.notes.push(Note::new(3, 8., 1., 61, 1.));
        let mut second = build(&t, &device);
        second.resume(&first, &device, &device);
        second.prepare(64, 64).unwrap();
        assert!(second.midi.is_empty());
        t.sequence.notes.clear();
        let old = device.clone();
        device.values.insert(3, 0.123);
        let mut next = build(&t, &device);
        next.resume(&second, &old, &device);
        next.prepare(128, 64).unwrap();
        assert_eq!(next.changes, [(0, 3, 0.123)]);
        assert!(next.midi.contains(&(0, 0xb0, 123, 0)));
        next.prepare(192, 64).unwrap();
        assert!(next.changes.is_empty() && next.midi.is_empty());
    }
    #[test]
    fn locked_controls_return_to_held_values_then_to_the_curve_at_exact_offsets() {
        let mut row = Track::new(1, Kind::Instrument, "");
        let mut slot = slot();
        let curve = slot.automation.entry(3).or_default();
        curve.set(Point::new(0., 0.));
        curve.set(Point::new(1., 1.));
        for (id, start, end, value) in [(2, 20., 100., 0.7), (3, 30., 40., 0.9)] {
            let mut n = Note::new(id, start / 500., (end - start) / 500., 60, 0.4);
            n.locks.push(Lock {
                slot: 5,
                parameter: 3,
                value,
            });
            row.sequence.notes.push(n);
        }
        let mut s = Schedule::new(&row, &slot, &Clock::default(), 1000).unwrap();
        s.prepare(0, 128).unwrap();
        let all = s.changes.clone();
        assert_eq!(
            all[..4],
            [(0, 3, 0.), (20, 3, 0.7), (30, 3, 0.9), (40, 3, 0.7)]
        );
        assert_eq!(all[4].0, 100);
        assert!((all[4].2 - 0.1).abs() < 1e-6);
        let mut split = Vec::new();
        for (a, n) in [(0, 33), (33, 72), (105, 23)] {
            s.prepare(a, n).unwrap();
            split.extend(s.changes.iter().map(|&(at, p, v)| (a as u32 + at, p, v)));
        }
        assert_eq!(all, split);
        s.prepare(38, 5).unwrap();
        assert_eq!(s.changes, [(0, 3, 0.9), (2, 3, 0.7)]);
    }
    #[test]
    fn master_pedal_reserves_members_and_seek_reconstructs_release_velocity() {
        let mut row = Track::new(1, Kind::Instrument, "");
        row.sequence.mpe = true;
        let mut n = Note::new(2, 0., 0.1, 60, 1.);
        n.release = 103;
        row.sequence.notes = vec![
            n,
            Note::new(3, 0.2, 0.1, 65, 0.25),
            Note::new(4, 0.5, 1., 67, 1.),
        ];
        row.sequence.events = vec![
            Event {
                beat: 0.01,
                data: vec![0xb0, 64, 127],
            },
            Event {
                beat: 0.5,
                data: vec![0xb0, 64, 0],
            },
        ];
        let mut s = Schedule::new(&row, &slot(), &Clock::default(), 1000).unwrap();
        s.prepare(75, 213).unwrap();
        assert!(s.midi.contains(&(0, 0x91, 60, 127)) && s.midi.contains(&(0, 0x81, 60, 103)));
        assert!(s.midi.contains(&(25, 0x92, 65, 32)));
        assert!(s.midi.contains(&(175, 0x91, 67, 127)));
        s.prepare(300, 20).unwrap();
        assert!(
            !s.midi
                .iter()
                .any(|v| v.1 == 0x92 || (v.1 == 0x91 && v.2 == 60))
        );
    }

    #[test]
    fn seek_recovers_held_notes_program_and_sustain_after_zone_filtering() {
        let mut row = Track::new(1, Kind::Instrument, "");
        row.sequence.notes = vec![Note::new(2, 0., 0.1, 60, 1.), Note::new(3, 0., 1., 90, 1.)];
        row.sequence.events = vec![
            Event {
                beat: 0.,
                data: vec![0xc0, 8],
            },
            Event {
                beat: 0.01,
                data: vec![0xb0, 64, 127],
            },
            Event {
                beat: 0.2,
                data: vec![0xb0, 64, 0],
            },
        ];
        let mut slot = slot();
        slot.keys = [54, 72];
        let mut s = Schedule::new(&row, &slot, &Clock::default(), 1000).unwrap();
        s.prepare(75, 35).unwrap();
        assert!(s.midi.contains(&(0, 0xc0, 8, 0)));
        assert!(s.midi.contains(&(0, 0x90, 60, 127)) && s.midi.contains(&(0, 0x80, 60, 0)));
        assert!(s.midi.contains(&(25, 0xb0, 64, 0)));
        assert!(!s.midi.iter().any(|e| e.2 == 90));
        s.prepare(150, 50).unwrap();
        assert!(!s.midi.iter().any(|e| e.1 == 0x90));
    }
}
