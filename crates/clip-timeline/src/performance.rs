//! Translate the same timeline gestures used by the piano roll into device,
//! instrument and Standard MIDI File messages. Nothing here opens a port.
mod control;
mod live;
mod remap;
mod schedule;
pub(crate) mod sustain;
use crate::{Curve, Event, Note, Track, Tuning};
pub use live::LiveNotes;
pub use schedule::{Change, Message, Output, Schedule};

const MAX_EVENTS: usize = 1_000_000;
const POLY_LIMIT: &str =
    "This MPE zone has more than 15 overlapping notes. Split the part between two tracks.";

#[derive(Default)]
struct Stream(Vec<Event>);

impl Stream {
    fn push(&mut self, beat: f64, data: &[u8]) -> Result<(), String> {
        if self.0.len() >= MAX_EVENTS {
            return Err("MIDI render exceeds one million events".into());
        }
        self.0.push(Event {
            beat,
            data: data.to_vec(),
        });
        Ok(())
    }
    fn rpn(&mut self, beat: f64, channel: u8, param: u8, value: u8) -> Result<(), String> {
        for (cc, data) in [
            (101, 0),
            (100, param),
            (6, value),
            (38, 0),
            (101, 127),
            (100, 127),
        ] {
            self.push(beat, &[0xb0 | channel, cc, data])?;
        }
        Ok(())
    }
    fn zone(&mut self, beat: f64, master: u8, range: u8) -> Result<(), String> {
        self.rpn(beat, master, 6, 15)?;
        for ch in (0..16).filter(|&ch| ch != master) {
            self.rpn(beat, ch, 0, range)?;
        }
        Ok(())
    }
    fn keys(&mut self, n: &Note, ch: u8, key: u8) -> Result<(), String> {
        let velocity = (n.velocity * 127.).round().clamp(1., 127.) as u8;
        self.push(n.beat, &[0x90 | ch, key, velocity])?;
        self.push(n.end(), &[0x80 | ch, key, n.release])
    }
    fn expression(
        &mut self,
        n: &Note,
        member: &Member,
        controls: &remap::Channel,
        release: f64,
        remaining: &mut usize,
    ) -> Result<(), String> {
        let mut last = None;
        // Include every authored breakpoint and sample long ramps, with
        // identical quantized controller values suppressed.
        for (beat, phase) in controls.samples(n, release, remaining)? {
            let sample = controls.sample(member, n, beat, phase)?;
            let ch = member.channel;
            if last.is_none_or(|v: State| v.bend != sample.bend) {
                self.push(
                    beat,
                    &[
                        0xe0 | ch,
                        (sample.bend & 127) as u8,
                        (sample.bend >> 7) as u8,
                    ],
                )?;
            }
            if last.is_none_or(|v| v.pressure != sample.pressure) {
                self.push(beat, &[0xd0 | ch, sample.pressure])?;
            }
            if last.is_none_or(|v| v.timbre != sample.timbre) {
                self.push(beat, &[0xb0 | ch, 74, sample.timbre])?;
            }
            last = Some(sample);
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct State {
    bend: u16,
    pressure: u8,
    timbre: u8,
}
struct Member {
    channel: u8,
    key: u8,
    residual: f64,
    range: f64,
}
impl Member {
    fn new(channel: u8, key: u8, tuning: &Tuning, range: u8) -> Self {
        let pitch = tuning.pitch(key);
        let key = pitch.round().clamp(0., 127.) as u8;
        Self {
            channel,
            key,
            residual: pitch - f64::from(key),
            range: f64::from(range),
        }
    }
    fn bend(&self, adjustment: f64) -> Result<u16, String> {
        let pitch = self.residual + adjustment;
        if pitch.abs() > self.range + 1e-8 {
            return Err("Note pitch exceeds the configured MPE bend range".into());
        }
        Ok(((1. + pitch / self.range) * 8192.)
            .round()
            .clamp(0., 16383.) as u16)
    }
}

/// Emit a lower MPE zone on demand. Never steal a held note or send two
/// different bends to one voice. A plain MIDI part retains its input channels.
pub fn messages(track: &Track) -> Result<Vec<Event>, String> {
    Ok(filtered(track, |_| true)?.events)
}

pub(crate) struct Performance {
    pub events: Vec<Event>,
    pub zone: bool,
}

pub(crate) fn filtered(
    track: &Track,
    accepts: impl Fn(&Note) -> bool,
) -> Result<Performance, String> {
    let s = &track.sequence;
    if !s.valid() {
        return Err("Invalid MIDI sequence".into());
    }
    let mut notes: Vec<_> = s
        .notes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.velocity > 0. && accepts(n))
        .collect();
    notes.sort_by(|(_, a), (_, b)| a.beat.total_cmp(&b.beat));
    let expressive = s.mpe || !s.tuning.standard() || notes.iter().any(|(_, n)| n.expressive());
    let mut stream = Stream::default();
    let zone = expressive && !notes.is_empty();
    if zone {
        members(&mut stream, s, notes)?;
    } else {
        stream.0.extend(s.events.iter().cloned());
        for (_, note) in notes {
            stream.keys(note, note.channel, note.key)?;
        }
    }
    stream.0.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    Ok(Performance {
        events: stream.0,
        zone,
    })
}

fn members(
    stream: &mut Stream,
    s: &crate::Sequence,
    notes: Vec<(usize, &Note)>,
) -> Result<(), String> {
    stream.zone(s.start(), 0, s.bend_range)?;
    let releases = sustain::ends(s);
    let controls = remap::route(s, stream);
    let mut remaining = 4 * MAX_EVENTS;
    let mut until = [f64::NEG_INFINITY; 15];
    for (i, n) in notes {
        let slot = until
            .iter()
            .position(|&end| end <= n.beat + 1e-10)
            .ok_or(POLY_LIMIT)?;
        until[slot] = releases[i];
        let member = Member::new(slot as u8 + 1, n.key, &s.tuning, s.bend_range);
        let ctrl = &controls[usize::from(n.channel)];
        stream.expression(n, &member, ctrl, releases[i], &mut remaining)?;
        ctrl.keys(stream, n, &member, releases[i])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Kind, Point};
    #[test]
    fn independent_bends_and_reuse_order() {
        let mut track = Track::new(1, Kind::Instrument, "test");
        let mut a = Note::new(2, 0., 1., 0, 0.5);
        a.cents = 50.;
        a.pitch.set(Point::new(0., 0.));
        a.pitch.set(Point::new(1., 50.));
        let mut b = a.clone();
        b.cents = -25.;
        let mut c = a.clone();
        c.beat = 1.;
        track.sequence.notes = vec![a, b, c];
        track.sequence.bend_range = 2;
        let events = messages(&track).unwrap();
        let at = |data: &[u8]| events.iter().position(|e| e.data == data).unwrap();
        assert!(at(&[0xe1, 0, 80]) < at(&[0x91, 0, 64]));
        assert!(at(&[0xe2, 0, 56]) < at(&[0x92, 0, 64]));
        let after: Vec<_> = events
            .iter()
            .filter(|e| e.beat == 1.)
            .map(|e| e.data[0])
            .collect();
        assert_eq!(after, &[0x81, 0x82, 0xe1, 0xd1, 0xb1, 0x91]);
        assert!(events.iter().all(|e| e.valid()));
    }
    #[test]
    fn excess_polyphony_does_not_steal_an_active_voice() {
        let mut t = Track::new(1, Kind::Instrument, "test");
        t.sequence.mpe = true;
        t.sequence.notes = vec![Note::new(2, 0., 1., 0, 0.5); 16];
        assert_eq!(messages(&t).unwrap_err(), POLY_LIMIT);
    }
}
