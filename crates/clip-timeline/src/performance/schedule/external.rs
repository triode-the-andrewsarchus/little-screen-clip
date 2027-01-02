//! External MIDI follows the same channel allocator and held-note recovery
//! as plug-ins. Only verbatim events in the selected span can send SysEx.
use super::{Chase, Clock, Track, channel};
use crate::performance::messages;

#[derive(Default)]
pub struct Output {
    master: bool,
    packets: Vec<(i64, Vec<u8>)>,
    next: Option<i64>,
}
impl Output {
    pub fn new(track: &Track, clock: &Clock, rate: u32) -> Result<Self, String> {
        Self::timed(track, clock, rate, None)
    }

    /// Schedule external messages on the same audible clock as a time track.
    pub fn timed(
        track: &Track,
        clock: &Clock,
        rate: u32,
        warp: Option<&crate::timewarp::TimeWarp>,
    ) -> Result<Self, String> {
        if !clock.valid() || rate == 0 {
            return Err("Invalid output clock".into());
        }
        let mut elapsed = clock.ordered_seconds();
        let packets = messages(track)?
            .into_iter()
            .map(|e| {
                let source = elapsed(e.beat);
                let wall = warp.map_or(source, |w| w.wall_at(source));
                ((wall * rate as f64).round() as i64, e.data)
            })
            .collect();
        Ok(Self {
            master: track.sequence.mpe,
            packets,
            next: None,
        })
    }

    pub fn resume(&mut self, old: &Self) {
        if let Some(at) = old.next {
            let past = |events: &[(i64, Vec<u8>)]| events.partition_point(|e| e.0 < at);
            let i = past(&old.packets);
            self.next = Some(if old.packets[..i] == self.packets[..past(&self.packets)] {
                at
            } else {
                i64::MIN
            });
        }
    }

    pub fn block(
        &mut self,
        start: i64,
        frames: usize,
        allow_sysex: bool,
    ) -> Result<Vec<(u32, Vec<u8>)>, String> {
        if frames > crate::mix::BLOCK || start.unsigned_abs() > i64::MAX as u64 / 2 {
            return Err("Invalid outgoing MIDI block".into());
        }
        let i = self.packets.partition_point(|e| e.0 < start);
        let mut result = vec![];
        if self.next != Some(start) {
            let mut held = vec![];
            Chase::prepare(
                &mut held,
                self.packets[..i].iter().filter_map(|e| channel(&e.1)),
                self.next.is_some(),
                self.master,
            )?;
            result.extend(held.into_iter().map(|(_, status, a, b)| {
                let data = match status & 0xf0 {
                    0xc0 | 0xd0 => vec![status, a],
                    _ => vec![status, a, b],
                };
                (0, data)
            }));
        }
        let end = start + frames as i64;
        for (at, bytes) in self.packets[i..].iter().take_while(|e| e.0 < end) {
            if bytes[0] == 0xf0 && !allow_sysex {
                continue;
            }
            if result.len() >= 16384 {
                return Err("MIDI output burst exceeds 16384 messages".into());
            }
            result.push(((at - start) as u32, bytes.clone()));
        }
        self.next = Some(end);
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Event, Kind, Note, Tempo};
    #[test]
    fn a_time_track_moves_the_packet_once_without_changing_its_midi_data() {
        use crate::timewarp::{Interpolation, RatePoint, TimeWarp};
        let mut t = Track::new(1, Kind::Instrument, "Wired");
        t.sequence.events.push(Event {
            beat: 1.,
            data: vec![0xc0, 5],
        });
        let warp =
            TimeWarp::new(Interpolation::Linear, &[RatePoint { time: 0., rate: 2. }]).unwrap();
        let mut out = Output::timed(&t, &Clock::default(), 8000, Some(&warp)).unwrap();
        let events = out.block(1970, 100, false).unwrap();
        assert_eq!(events, vec![(30, vec![0xc0, 5])]);
    }
    #[test]
    fn exact_offsets_for_program_bend_and_notes_without_replaying_prior_sysex() {
        let mut t = Track::new(1, Kind::Instrument, "Out");
        t.sequence.notes.push(Note::new(2, 0., 1., 43, 1.));
        t.sequence.events = vec![
            Event {
                beat: 0.,
                data: vec![0xc0, 3],
            },
            Event {
                beat: 0.1,
                data: vec![0xf0, 1, 0xf7],
            },
            Event {
                beat: 0.8,
                data: vec![0xe0, 64, 64],
            },
        ];
        let clock = Clock {
            changes: vec![Tempo {
                beat: 0.5,
                bpm: 60.,
            }],
            ..Default::default()
        };
        let mut output = Output::new(&t, &clock, 1000).unwrap();
        let events = output.block(400, 400, true).unwrap();
        assert_eq!(
            events,
            vec![
                (0, vec![0xc0, 3]),
                (0, vec![0x90, 43, 127]),
                (150, vec![0xe0, 64, 64]),
                (350, vec![0x80, 43, 0])
            ]
        );
        assert!(
            output
                .block(0, 100, false)
                .unwrap()
                .iter()
                .all(|e| e.1[0] != 0xf0)
        );
        assert!(
            output
                .block(0, 100, true)
                .unwrap()
                .contains(&(50, vec![0xf0, 1, 0xf7]))
        );
    }
}
