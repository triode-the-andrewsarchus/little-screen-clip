//! Event times come from the recording transport, in unquantized beats.
//! Reuse the SMF note matcher and zone expression decoder without generating
//! a temporary MIDI file or rounding timestamps to an arbitrary PPQ.
use super::{Part, Zone};
use crate::{
    Event, Id, Kind, Note, Project, Sequence,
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

    /// A small, read-only expression layer for the live roll. Display identities
    /// sort after authored notes. Keep long takes and SysEx out of the frame
    /// loop. The complete event stream is still available to `finish`.
    pub fn preview(&self, now: f64, track: &Sequence) -> Sequence {
        let seq = &self.part.sequence;
        let mut layer = Sequence {
            tuning: track.tuning.clone(),
            scale: track.scale.clone(),
            mpe: seq.mpe,
            ..Sequence::default()
        };
        let end = self.last.map_or(now, |last| last.max(now));
        let mut remaining = [4096_usize, 2048, 2048];
        for (i, n) in seq.notes.iter().rev().take(256).enumerate() {
            let id = Id::MAX - 1 - i as u64;
            let mut note = Note::new(id, n.beat, n.length, n.key, n.velocity);
            note.channel = n.channel;
            note.release = n.release;
            // The upper-zone master/member swap is its own inverse.
            let input = self.part.sequence_channel(n.channel);
            let index = seq.notes.len() - 1 - i;
            if n.length == 0.
                && self
                    .part
                    .pending
                    .get(&(input, n.key))
                    .is_some_and(|q| q.binary_search(&index).is_ok())
            {
                note.length = end - n.beat;
            }
            // A dense pressure or timbre stream must not evict pitch bends.
            for ((input, preview), budget) in [
                (&n.pitch, &mut note.pitch),
                (&n.pressure, &mut note.pressure),
                (&n.timbre, &mut note.timbre),
            ]
            .into_iter()
            .zip(&mut remaining)
            {
                let start = input.points.len().saturating_sub(*budget);
                preview.shape = input.shape;
                preview.points.extend_from_slice(&input.points[start..]);
                *budget -= preview.points.len();
            }
            let start = n.sustained.len().saturating_sub(remaining[0]);
            note.sustained.extend_from_slice(&n.sustained[start..]);
            remaining[0] -= note.sustained.len();
            super::normalize_gate(&mut note, 1. / 9600.);
            layer.notes.push(note);
        }
        layer.notes.reverse();
        layer.events.extend(
            seq.events
                .iter()
                .rev()
                .take(4096)
                .filter(|e| {
                    matches!(
                        e.data.as_slice(),
                        [0xe0..=0xef, _, _] | [0xb0..=0xbf, 6 | 38 | 64 | 98..=101 | 121, _]
                    )
                })
                .cloned(),
        );
        layer.events.reverse();
        crate::performance::sustain::close_pass(&mut layer.events, end);
        layer
    }

    /// Close held notes at the transport cursor. The pass can be retried
    /// without re-recording if a destination exceeds a project limit.
    pub fn finish(mut self, end: f64) -> Result<RecordedPart, String> {
        if !end.is_finite() || end.abs() > crate::MAX_TIME * 34. {
            return Err("Invalid recording stop".into());
        }
        let end = self.last.map_or(end, |last| last.max(end));
        let mut sequence = self.part.finish(&mut self.staging, end, 1. / 9600.);
        crate::performance::sustain::close_pass(&mut sequence.events, end);
        Ok(RecordedPart {
            sequence,
            warnings: self.staging.warnings,
        })
    }
}

/// An unquantized MIDI pass, independent of the destination's history.
pub struct RecordedPart {
    sequence: Sequence,
    warnings: Vec<String>,
}

impl RecordedPart {
    pub fn note_count(&self) -> usize {
        self.sequence.notes.len()
    }

    /// Return the destination row. If the old and new controller streams
    /// would affect each other's notes, give the pass a separate instrument.
    pub fn place(&self, project: &mut Project, track: Id) -> Result<Id, String> {
        let take = &self.sequence;
        if take.notes.is_empty() && take.events.is_empty() {
            return Ok(track);
        }
        let index = project
            .tracks
            .iter()
            .position(|t| t.id == track && t.kind == Kind::Instrument)
            .ok_or("Choose an instrument track to keep this take")?;
        if !take.valid() || !project.tracks[index].sequence.valid() {
            return Err("Recorded MIDI exceeds this track’s limits".into());
        }
        let old = &project.tracks[index].sequence;
        let row = if conflicts(old, take) {
            split_instrument(project, index)?
        } else {
            index
        };
        let notes = take
            .notes
            .iter()
            .cloned()
            .map(|mut note| {
                note.id = project.allocate();
                note
            })
            .collect::<Vec<_>>();
        let dest = &mut project.tracks[row].sequence;
        if dest.notes.is_empty() && dest.events.is_empty() {
            dest.mpe = take.mpe;
            if take.mpe {
                dest.bend_range = take.bend_range;
            }
        } else if take.mpe {
            dest.bend_range = dest.bend_range.max(take.bend_range);
        }
        dest.notes.extend(notes);
        dest.events.extend_from_slice(&take.events);
        dest.events.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        for message in &self.warnings {
            project.warn(message);
        }
        Ok(project.tracks[row].id)
    }
}

fn conflicts(old: &Sequence, take: &Sequence) -> bool {
    if old.notes.is_empty() && old.events.is_empty() {
        return false;
    }
    if old.mpe != take.mpe
        || old.notes.len() + take.notes.len() > 200_000
        || old.events.len() + take.events.len() > 500_000
    {
        return true;
    }
    // A controller-only pass intentionally edits the existing performance.
    !take.notes.is_empty() && (controls(old, take) || controls(take, old))
}

fn controls(source: &Sequence, target: &Sequence) -> bool {
    if source.events.is_empty() || target.notes.is_empty() {
        return false;
    }
    let used = target
        .notes
        .iter()
        .fold(0u16, |mask, n| mask | (1 << n.channel));
    source.events.iter().any(|e| {
        let ch = e.data[0] & 15;
        e.data[0] >= 0xf0 || (source.mpe && ch == 0) || used & (1 << ch) != 0
    })
}

fn split_instrument(project: &mut Project, index: usize) -> Result<usize, String> {
    if project.tracks.len() >= crate::MAX_TRACKS {
        return Err(
            "Free a track for this take. Sharing controllers would change earlier notes.".into(),
        );
    }
    let mut copy = project.tracks[index].clone();
    copy.id = project.allocate();
    copy.name.push_str(" · Take");
    copy.clips.clear();
    copy.sequence.notes = vec![];
    copy.sequence.events = vec![];
    for layer in &mut copy.sequence.layers {
        layer.id = project.allocate();
    }
    for slot in &mut copy.rack {
        slot.id = project.allocate();
    }
    project.tracks.insert(index + 1, copy);
    Ok(index + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_notes_follow_the_record_clock_and_match_the_saved_bend() {
        let mut take = Capture::new(InputMode::Lower, 48);
        take.push(1., &[0x91, 60, 100]).unwrap();
        take.push(1.5, &[0xe1, 0, 65]).unwrap();
        take.push(1.75, &[0xe0, 0, 80]).unwrap();
        let mut project = Project::new("", 48_000);
        let id = project.add_track(Kind::Instrument, "Take");
        let layer = take.preview(2., &project.tracks[0].sequence);
        let note = &layer.notes[0];
        assert_eq!(note.end(), 2.);
        let p = crate::pitch::Bends::new(&layer);
        assert_eq!(p.pitch(&layer, note, 1.25), 60.);
        assert_eq!(p.pitch(&layer, note, 1.9), 61.25);
        take.push(2., &[0x81, 60, 73]).unwrap();
        assert_eq!(take.preview(3., &layer).notes[0].length, 1.);
        take.finish(3.).unwrap().place(&mut project, id).unwrap();
        let saved = &project.tracks[0].sequence;
        assert_eq!(saved.notes[0].pitch, note.pitch);
        assert_eq!(saved.notes[0].release, 73);
    }

    #[test]
    fn holding_the_pedal_through_stop_gives_live_and_saved_notes_the_same_release() {
        let mut take = Capture::new(InputMode::Lower, 2);
        take.push(0., &[0x91, 60, 127]).unwrap();
        take.push(0.1, &[0xb0, 64, 127]).unwrap();
        take.push(0.5, &[0x81, 60, 100]).unwrap();
        take.push(0.75, &[0xe1, 0, 96]).unwrap();
        let mut p = Project::new("Pedal", 48_000);
        let id = p.add_track(Kind::Instrument, "Take");
        let layer = take.preview(2., &p.tracks[0].sequence);
        take.finish(2.).unwrap().place(&mut p, id).unwrap();
        for seq in [&layer, &p.tracks[0].sequence] {
            let n = &seq.notes[0];
            let bends = crate::pitch::Bends::new(seq);
            assert_eq!(n.end(), 0.5);
            assert_eq!(bends.release(n), 2.);
            assert_eq!(bends.pitch(seq, n, 1.25), 61.);
        }
    }

    #[test]
    fn captured_member_expression_after_lift_round_trips_without_moving_either_edge() {
        let mut take = Capture::new(InputMode::Upper, 2);
        for (time, data) in [
            (0., [0xbf, 64, 127]),
            (0., [0x91, 60, 100]),
            (1., [0x81, 60, 74]),
            (1.25, [0xe1, 0, 96]),
            (1.25, [0xb1, 74, 100]),
            (1.75, [0xef, 0, 80]),
            (2., [0xbf, 64, 0]),
            (2., [0xe1, 0, 64]),
        ] {
            take.push(time, &data).unwrap();
        }
        let mut p = Project::new("Pedal", 48_000);
        let id = p.add_track(Kind::Instrument, "Part");
        let layer = take.preview(3., &p.tracks[0].sequence);
        take.finish(3.).unwrap().place(&mut p, id).unwrap();
        let data = crate::midi::export(&p, &false.into()).unwrap();
        let imported = crate::midi::import(&data, "Check", &false.into()).unwrap();
        for seq in [&layer, &p.tracks[0].sequence, &imported.tracks[0].sequence] {
            let n = &seq.notes[0];
            assert_eq!(n.end(), 1.);
            assert_eq!(n.release, 74);
            assert_eq!(n.sustained.len(), 1);
            assert_eq!(n.sustained[0].timbre, Some(100. / 127.));
            let path = crate::pitch::Bends::new(seq);
            assert_eq!(path.release(n), 2.);
            for (at, expected) in [(1.2, 60.), (1.4, 61.), (1.9, 61.5), (3., 61.5)] {
                assert!((path.pitch(seq, n, at) - expected).abs() < 0.004);
            }
        }
    }

    #[test]
    fn deflected_wheel_follows_range_and_fine_range_until_reset() {
        let mut take = Capture::new(InputMode::Lower, 2);
        for (tick, data) in [
            [0xe1, 0, 80],
            [0x91, 60, 100],
            [0xb1, 101, 0],
            [0xb1, 100, 0],
            [0xb1, 6, 12],
            [0xb1, 38, 50],
            [0xb1, 74, 120],
            [0xb1, 121, 0],
            [0x81, 60, 1],
            [0x91, 63, 75],
            [0x81, 63, 1],
        ]
        .iter()
        .enumerate()
        {
            take.push(tick as f64, data).unwrap();
        }
        let mut p = Project::new("Range", 48_000);
        let id = p.add_track(Kind::Instrument, "Lead");
        let live = take.preview(11., &p.tracks[0].sequence);
        take.finish(11.).unwrap().place(&mut p, id).unwrap();
        for seq in [&live, &p.tracks[0].sequence] {
            let n = &seq.notes[0];
            assert_eq!(n.detune(2.), 50.);
            assert_eq!(n.detune(4.1), 300.);
            assert_eq!(n.detune(5.1), 312.5);
            assert_eq!(n.detune(7.1), 0.);
            assert_eq!(n.timbre.at(0.93, 0.), 64. / 127.);
            assert_eq!(seq.notes[1].detune(9.), 0.);
        }
    }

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
            take.push(2.25, &[0x80 | ch, 45, 93]).unwrap();
            let displayed = take.preview(2.5, &project.tracks[0].sequence);
            let dest = take.finish(3.).unwrap().place(&mut project, id).unwrap();
            project.validate().unwrap();
            let seq = &project.track(id).unwrap().sequence;
            assert!(seq.mpe);
            assert_eq!(seq.events.len(), 2);
            assert_eq!(seq.bend_range, 12);
            let n = &seq.notes[0];
            assert_eq!(dest, id);
            let live = &displayed.notes[0];
            assert_eq!(live.pitch, n.pitch);
            assert_eq!(live.pressure, n.pressure);
            assert_eq!(live.timbre, n.timbre);
            assert_eq!(live.release, 93);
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
            take.finish(3.).unwrap().place(&mut project, id).unwrap();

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
    fn merging_a_zone_does_not_turn_an_existing_channel_wheel_into_a_master_bend() {
        let mut project = Project::new("Overdub", 48000);
        let id = project.add_track(Kind::Instrument, "Lead");
        let bus = project.add_track(Kind::Bus, "Sub");
        let mut plain = Capture::new(InputMode::Midi, 2);
        plain.push(0., &[0xe0, 0, 96]).unwrap();
        plain.push(0., &[0x91, 60, 90]).unwrap();
        plain.finish(2.).unwrap().place(&mut project, id).unwrap();
        let original = project.track_mut(id).unwrap();
        original.output = Some(bus);
        original.sequence.tuning.root = 62;
        let before = original.clone();
        let mut expression = Capture::new(InputMode::Lower, 12);
        expression.push(0., &[0xe1, 0, 80]).unwrap();
        expression.push(0., &[0x91, 60, 90]).unwrap();
        let dest = expression
            .finish(2.)
            .unwrap()
            .place(&mut project, id)
            .unwrap();
        assert_eq!(before, project.tracks[0]);
        let copy = &project.tracks[1];
        assert_eq!(copy.id, dest);
        assert_eq!(copy.output, Some(bus));
        assert_eq!(copy.sequence.tuning, before.sequence.tuning);
        let seq = &copy.sequence;
        assert!(seq.mpe);
        assert_eq!(seq.bend_range, 12);
        let bends = crate::pitch::Bends::new(seq);
        assert_eq!(
            bends.pitch(seq, &seq.notes[0], 0.),
            seq.tuning.pitch(60) + 3.
        );
        project.validate().unwrap();
    }

    #[test]
    fn ordinary_punches_can_share_the_row_until_a_controller_crosses_parts() {
        let mut p = Project::new("", 48000);
        let id = p.add_track(Kind::Instrument, "Lead");
        for ch in [1, 2] {
            let mut pass = Capture::new(InputMode::Midi, 2);
            pass.push(0., &[0x90 | ch, 60, 90]).unwrap();
            assert_eq!(pass.finish(2.).unwrap().place(&mut p, id).unwrap(), id);
        }
        let mut pass = Capture::new(InputMode::Midi, 2);
        pass.push(0., &[0x91, 60, 80]).unwrap();
        pass.push(1., &[0xe1, 0, 96]).unwrap();
        let take = pass.finish(2.).unwrap();
        while p.tracks.len() < crate::MAX_TRACKS {
            p.add_track(Kind::Instrument, "Other");
        }
        let original = p.clone();
        assert!(take.place(&mut p, id).is_err());
        assert_eq!(p, original);
        p.tracks.pop();
        let dest = take.place(&mut p, id).unwrap();
        assert_ne!(id, dest);
        assert!(p.track(id).unwrap().sequence.events.is_empty());
        assert_eq!(p.track(dest).unwrap().sequence.events.len(), 1);
        p.validate().unwrap();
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
        take.finish(4.2).unwrap().place(&mut p, id).unwrap();
        assert_eq!(p.track(id).unwrap().sequence.notes[0].end(), 4.2);
        p.validate().unwrap();
    }
}
