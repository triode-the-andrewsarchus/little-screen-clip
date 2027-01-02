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
