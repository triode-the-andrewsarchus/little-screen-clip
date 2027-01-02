//! Effective note ends without lengthening the authored gate or its curves.
//! A member can still be held by the master when its local pedal goes up.
use crate::{Event, Note, Sequence};

#[derive(Default)]
pub(super) struct Pedals {
    down: [bool; 16],
    pub master: bool,
}
impl Pedals {
    pub fn pressed(&self, channel: u8) -> bool {
        self.down[usize::from(channel & 15)] || self.master && self.down[0]
    }
    pub fn set(&mut self, channel: u8, down: bool) {
        self.down[usize::from(channel)] = down;
    }
}

fn change(event: &Event) -> Option<(f64, u8, bool)> {
    let [cmd @ 0xb0..=0xbf, cc @ (64 | 121), v] = event.data[..] else {
        return None;
    };
    Some((event.beat, cmd & 15, cc == 64 && v >= 64))
}

/// At the end of a live pass, close pedals still down so the last held
/// note reaches the recorder's clock without leaking into the next take.
/// The capture queue is already ordered by beat.
pub(crate) fn close_pass(events: &mut Vec<Event>, beat: f64) {
    let mut down = [false; 16];
    for (_, channel, state) in events.iter().filter_map(change) {
        down[usize::from(channel)] = state;
    }
    for (channel, _) in down.iter().enumerate().filter(|(_, v)| **v) {
        events.push(Event {
            beat,
            data: vec![0xb0 | channel as u8, 64, 0],
        });
    }
}

/// One sweep of controller events and key releases. Processing all controllers
/// at a beat first matches the order used for emitting the device stream.
pub(crate) fn ends(s: &Sequence) -> Vec<f64> {
    let mut result: Vec<_> = s.notes.iter().map(Note::end).collect();
    let mut events: Vec<_> = s.events.iter().filter_map(change).collect();
    if events.is_empty() {
        return result;
    }
    events.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut pedals = Pedals {
        master: s.mpe,
        ..Default::default()
    };
    let mut pending: [Vec<usize>; 16] = Default::default();
    let mut release: Vec<_> = (0..s.notes.len()).collect();
    release.sort_unstable_by(|&a, &b| result[b].total_cmp(&result[a]));
    for (time, ch, down) in events {
        while let Some(&i) = release.last().filter(|&&i| result[i] < time) {
            release.pop();
            let channel = s.notes[i].channel & 15;
            if pedals.pressed(channel) {
                pending[usize::from(channel)].push(i);
            }
        }
        pedals.set(ch, down);
        if !down {
            for (channel, waiting) in pending.iter_mut().enumerate() {
                if !pedals.pressed(channel as u8) {
                    for i in waiting.drain(..) {
                        result[i] = time;
                    }
                }
            }
        }
    }
    // A missing pedal-up must never leave the output hanging past the part.
    let limit = s.end();
    for i in pending.into_iter().flatten().chain(release) {
        if pedals.pressed(s.notes[i].channel) {
            result[i] = limit;
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_held_reference_follows_both_wheels_until_pedal_up() {
        use crate::{Kind, Track, pitch::Guide};
        let mut track = Track::new(1, Kind::Instrument, "Pedal");
        let seq = &mut track.sequence;
        seq.mpe = true;
        seq.bend_range = 2;
        let mut n = Note::new(5, 0., 1., 60, 1.);
        n.channel = 3;
        seq.notes.push(n);
        let event = |beat, data: [u8; 3]| Event {
            beat,
            data: data.to_vec(),
        };
        seq.events = vec![
            event(0., [0xb0, 64, 127]),
            event(1.25, [0xe0, 0, 96]),
            event(1.5, [0xe3, 0, 80]),
            event(2., [0xb0, 64, 0]),
            event(2., [0xe0, 0, 64]),
            event(2., [0xe3, 0, 64]),
        ];
        let guide = Guide::new(seq);
        let pitch = |t| {
            guide
                .bends
                .pitch(seq, &seq.notes[guide.sounding(t).unwrap()], t)
        };
        assert_eq!(pitch(1.), 60.);
        assert_eq!(pitch(1.25), 61.);
        assert_eq!(pitch(1.5), 61.5);
        assert_eq!(pitch(5.), 61.5);
        assert_eq!(seq.notes[0].end(), 1.);
        let events = super::super::messages(&track).unwrap();
        assert!(events.contains(&event(1., [0x81, 60, 0])));
        assert!(events.contains(&event(1.5, [0xe1, 0, 80])));
    }
    #[test]
    fn releasing_one_of_two_pedals_keeps_the_voice_and_reset_drops_it() {
        let mut first = Note::new(2, 0., 1., 60, 1.);
        first.channel = 7;
        let mut other = first.clone();
        other.channel = 8;
        let event = |beat, status, cc, v| Event {
            beat,
            data: vec![status, cc, v],
        };
        let mut s = Sequence {
            mpe: true,
            notes: vec![first, other],
            events: vec![
                event(3., 0xb7, 121, 0),
                event(0., 0xb0, 64, 127),
                event(1.25, 0xb7, 64, 127),
                event(2., 0xb0, 64, 0),
            ],
            ..Default::default()
        };
        assert_eq!(ends(&s), [3., 2.]);
        s.mpe = false;
        assert_eq!(ends(&s), [1., 1.]);
        s.events.push(event(0., 0xb8, 64, 127));
        assert_eq!(ends(&s), [1., 3.]);
    }
}
