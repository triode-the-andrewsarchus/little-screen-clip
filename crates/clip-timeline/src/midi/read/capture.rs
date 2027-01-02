//! Event times come from the recording transport, in unquantized beats.
//! Reuse the SMF note matcher and zone expression decoder without generating
//! a temporary MIDI file or rounding timestamps to an arbitrary PPQ.
use super::{Part, Zone};
use crate::{
    Event, Id, Kind, Project,
    midi::{EVENT_LIMIT, FILE_LIMIT, file_event},
};
use midly::TrackEventKind;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InputMode {
    #[default]
    Midi,
    Lower,
    Upper,
}

pub struct Capture {
    part: Part,
    staging: Project,
    last: Option<f64>,
    count: usize,
    bytes: usize,
}

impl Capture {
    pub fn new(mode: InputMode, bend_range: u8) -> Self {
        let zone = match mode {
            InputMode::Midi => None,
            InputMode::Lower => Zone::from_size(0, 15),
            InputMode::Upper => Zone::from_size(15, 15),
        };
        let mut part = Part::new(zone);
        if let Some(expression) = &mut part.expression {
            expression.set_initial_range(bend_range);
        }
        Self {
            part,
            staging: Project::new("", 48_000),
            last: None,
            count: 0,
            bytes: 0,
        }
    }

    pub fn note_count(&self) -> usize {
        self.part.sequence.notes.len()
    }
    pub fn event_count(&self) -> usize {
        self.count
    }
    pub fn push(&mut self, beat: f64, data: &[u8]) -> Result<(), String> {
        if !beat.is_finite()
            || beat.abs() > crate::MAX_TIME * 34.
            || self.last.is_some_and(|v| beat < v)
        {
            return Err("Incoming MIDI time is outside the recording pass".into());
        }
        if self.count >= EVENT_LIMIT || data.len() > FILE_LIMIT - self.bytes {
            return Err("MIDI take reached its event or size limit".into());
        }
        match file_event(data)? {
            TrackEventKind::Midi { channel, message } => {
                self.part
                    .message(&mut self.staging, beat, channel, message)?
            }
            TrackEventKind::SysEx(_) => self.part.sequence.events.push(Event {
                beat,
                data: data.to_vec(),
            }),
            _ => {
                return Err("Only MIDI channel messages and complete SysEx can be recorded".into());
            }
        }
        self.last = Some(beat);
        self.count += 1;
        self.bytes += data.len();
        Ok(())
    }

    /// Overlay the performance without changing the existing tuning, drum
    /// layers, grid, controller messages or channel configuration.
    pub fn place(mut self, project: &mut Project, track: Id, end: f64) -> Result<Vec<Id>, String> {
        if !end.is_finite() || end.abs() > crate::MAX_TIME * 34. {
            return Err("Invalid recording stop".into());
        }
        let end = self.last.map_or(end, |last| last.max(end));
        let mut take = self.part.finish(&mut self.staging, end, 1. / 9600.);
        if take.notes.is_empty() && take.events.is_empty() {
            return Ok(vec![]);
        }
        let seq = &project
            .track(track)
            .filter(|t| t.kind == Kind::Instrument)
            .ok_or("Choose an instrument track to keep this take")?
            .sequence;
        if !take.valid()
            || seq.notes.len() + take.notes.len() > 200_000
            || seq.events.len() + take.events.len() > 500_000
        {
            return Err("Recorded MIDI exceeds this track’s limits".into());
        }
        let mut ids = Vec::with_capacity(take.notes.len());
        for n in &mut take.notes {
            n.id = project.allocate();
            ids.push(n.id);
        }
        let seq = &mut project.track_mut(track).unwrap().sequence;
        if take.mpe {
            seq.mpe = true;
            seq.bend_range = take.bend_range;
        }
        seq.notes.append(&mut take.notes);
        seq.events.append(&mut take.events);
        seq.events.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        for message in self.staging.warnings {
            project.warn(message);
        }
        Ok(ids)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captured_mpe_respects_both_ends_of_the_zone_and_records_controllers() {
        for (mode, ch) in [(InputMode::Lower, 1), (InputMode::Upper, 14)] {
            let mut project = Project::new("Test", 44100);
            let id = project.add_track(Kind::Instrument, "Monitor");
            let mut take = Capture::new(mode, 12);
            take.push(1., &[0xc0, 0x21]).unwrap();
            take.push(1., &[0xf0, 0x7d, 0x00, 0xf7]).unwrap();
            take.push(1.25, &[0x90 | ch, 45, 77]).unwrap();
            take.push(1.5, &[0xe0 | ch, 0, 96]).unwrap();
            take.push(1.75, &[0xb0 | ch, 74, 88]).unwrap();
            take.push(2., &[0xd0 | ch, 120]).unwrap();
            take.push(2.25, &[0x80 | ch, 45, 0]).unwrap();
            let ids = take.place(&mut project, id, 3.).unwrap();
            project.validate().unwrap();
            let seq = &project.track(id).unwrap().sequence;
            assert!(seq.mpe);
            assert_eq!(seq.events.len(), 2);
            assert_eq!(seq.bend_range, 12);
            let n = &seq.notes[0];
            assert_eq!(ids, [n.id]);
            assert_eq!((n.beat, n.length), (1.25, 1.));
            assert!((n.detune(1.55) - 600.).abs() < 1.);
            assert!((n.timbre.at(0.6, 0.) - 88. / 127.).abs() < 1e-5);
            assert!((n.pressure.at(0.8, 0.) - 120. / 127.).abs() < 1e-5);
        }
    }

    #[test]
    fn capture_keeps_master_and_member_channels_distinct() {
        for (mode, master, member, saved_master, saved_member, pitch) in [
            (InputMode::Upper, 15, 0, 0, 15, 76.),
            (InputMode::Lower, 0, 15, 0, 15, 76.),
            (InputMode::Midi, 15, 0, 15, 0, 70.),
        ] {
            let mut project = Project::new("Channel mapping", 48_000);
            let id = project.add_track(Kind::Instrument, "Monitor");
            let mut take = Capture::new(mode, 12);
            take.push(0., &[0xb0 | master, 1, 90]).unwrap();
            take.push(0., &[0xb0 | member, 1, 30]).unwrap();
            take.push(1., &[0x90 | member, 69, 77]).unwrap();
            take.push(1.25, &[0xe0 | master, 0, 96]).unwrap();
            take.push(1.5, &[0xe0 | member, 0, 96]).unwrap();
            take.push(2., &[0x80 | member, 69, 0]).unwrap();
            take.place(&mut project, id, 3.).unwrap();

            let seq = &project.track(id).unwrap().sequence;
            assert_eq!(seq.events[0].data, [0xb0 | saved_master, 1, 90]);
            assert_eq!(seq.events[1].data, [0xb0 | saved_member, 1, 30]);
            assert_eq!(seq.events[2].data, [0xe0 | saved_master, 0, 96]);
            let note = &seq.notes[0];
            assert_eq!((note.channel, note.end()), (saved_member, 2.));
            assert_eq!(crate::pitch::Bends::new(seq).pitch(seq, note, 1.75), pitch);
        }
    }

    #[test]
    fn invalid_packets_cannot_poison_the_take_and_stop_closes_held_notes() {
        let mut p = Project::new("Test", 48000);
        let id = p.add_track(Kind::Instrument, "Overdub");
        let mut take = Capture::new(InputMode::Midi, 2);
        take.push(3., &[0x90, 60, 80]).unwrap();
        assert!(take.push(2., &[0x90, 60, 0]).is_err());
        assert!(take.push(3.1, &[0xf0, 0]).is_err());
        assert!(take.push(3.2, &[0xef, 0xff, 0]).is_err());
        take.place(&mut p, id, 4.2).unwrap();
        assert_eq!(p.track(id).unwrap().sequence.notes[0].end(), 4.2);
        p.validate().unwrap();
    }
}
