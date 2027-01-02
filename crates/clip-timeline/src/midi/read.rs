use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::atomic::AtomicBool;

use midly::{EventIter, Format, MetaMessage, MidiMessage, Timing, TrackEventKind, TrackIter};

use super::expression::{self, Expression, Zone};
use super::{EVENT_LIMIT, FILE_LIMIT, SYSEX_LIMIT, channel_bytes, check_cancel, framed_sysex};
use crate::{Event, Kind, Label, MAX_TRACKS, MeterChange, Note, Project, Sequence, Tempo, Track};

mod capture;
pub use capture::{Capture, InputMode, RecordedPart};

type Stamped<'a> = (u64, TrackEventKind<'a>);
const DEFAULT_RATE: u32 = 48_000;
const TEXT_LIMIT: usize = 4_096;

/// Imports one synchronous PPQ MIDI arrangement as instrument tracks.
///
/// MIDI notes use quarter-note positions. Tempo and meter changes are global.
/// MIDI marker and cue points are converted to timeline seconds. Standard MPE
/// zones are imported as editable note expression. System Exclusive messages
/// are retained as inert data.
///
/// # Errors
///
/// Returns an error for malformed, oversized, or cancelled input, SMPTE
/// timecode divisions, or asynchronous format 2 files.
pub fn import(bytes: &[u8], title: &str, cancel: &AtomicBool) -> Result<Project, String> {
    check_cancel(cancel)?;
    let (ppq, expected, tracks) = read_header(bytes)?;
    let mut project = Project::new(title, DEFAULT_RATE);
    let mut metadata = Metadata::default();
    let mut count = 0;
    let mut actual = 0;
    for track in tracks {
        actual += 1;
        if actual > expected {
            return Err("MIDI file contains more tracks than declared".into());
        }
        let events = collect_track(track.map_err(malformed)?, &mut count, cancel)?;
        let name = metadata
            .read(&events)?
            .unwrap_or_else(|| format!("Track {actual}"));
        read_track(&mut project, name, &events, ppq, cancel)?;
    }
    if actual != expected {
        return Err("MIDI file contains fewer tracks than declared".into());
    }
    metadata.apply(&mut project, ppq, cancel)?;
    check_cancel(cancel)?;
    project.validate()?;
    Ok(project)
}

fn read_header(bytes: &[u8]) -> Result<(f64, usize, TrackIter<'_>), String> {
    if bytes.len() > FILE_LIMIT {
        return Err("MIDI file exceeds the 32 MiB limit".into());
    }
    let (header, tracks) = midly::parse(bytes).map_err(malformed)?;
    if header.format == Format::Sequential {
        return Err("Asynchronous MIDI format 2 files are unsupported".into());
    }
    let Timing::Metrical(division) = header.timing else {
        return Err("SMPTE time divisions in MIDI files are unsupported".into());
    };
    let ppq = f64::from(division.as_int());
    if ppq == 0.0 {
        return Err("MIDI file has a zero quarter-note division".into());
    }

    let expected = tracks.size_hint().0;
    if expected == 0
        || expected > MAX_TRACKS
        || (header.format == Format::SingleTrack && expected != 1)
    {
        return Err("MIDI file has an invalid or unsupported track count".into());
    }
    Ok((ppq, expected, tracks))
}

fn malformed(error: midly::Error) -> String {
    format!("Invalid MIDI file: {error}")
}

fn collect_track<'a>(
    events: EventIter<'a>,
    count: &mut usize,
    cancel: &AtomicBool,
) -> Result<Vec<Stamped<'a>>, String> {
    check_cancel(cancel)?;
    let mut stamp = 0;
    let mut track = Vec::new();
    for event in events {
        *count += 1;
        if *count > EVENT_LIMIT {
            return Err("MIDI file contains too many events".into());
        }
        if (*count).is_multiple_of(1024) {
            check_cancel(cancel)?;
        }
        let event = event.map_err(malformed)?;
        stamp += u64::from(event.delta.as_int());
        track.push((stamp, event.kind));
    }
    if !matches!(
        track.last(),
        Some((_, TrackEventKind::Meta(MetaMessage::EndOfTrack)))
    ) {
        return Err("MIDI track is truncated or lacks an end-of-track event".into());
    }
    Ok(track)
}

#[derive(Default)]
struct Metadata {
    tempos: BTreeMap<u64, f64>,
    meters: BTreeMap<u64, [u8; 2]>,
    markers: Vec<(u64, String, &'static str)>,
}

impl Metadata {
    fn read(&mut self, events: &[Stamped<'_>]) -> Result<Option<String>, String> {
        let mut name = None;
        for &(tick, event) in events {
            let TrackEventKind::Meta(meta) = event else {
                continue;
            };
            match meta {
                MetaMessage::TrackName(bytes) if name.is_none() => {
                    let value = text(bytes);
                    if !value.is_empty() {
                        name = Some(value);
                    }
                }
                MetaMessage::Tempo(us) => {
                    let bpm = 60_000_000.0 / f64::from(us.as_int());
                    if !(1.0..=2000.0).contains(&bpm) {
                        return Err("MIDI tempo is outside the supported range".into());
                    }
                    self.tempos.insert(tick, bpm);
                }
                MetaMessage::TimeSignature(top, exponent, ..) => {
                    if !(1..=64).contains(&top) || exponent > 6 {
                        return Err("MIDI meter is outside the supported range".into());
                    }
                    self.meters.insert(tick, [top, 1 << exponent]);
                }
                MetaMessage::Marker(bytes) => {
                    self.markers.push((tick, text(bytes), "MIDI Markers"))
                }
                MetaMessage::CuePoint(bytes) => self.markers.push((tick, text(bytes), "MIDI Cues")),
                _ => {}
            }
        }
        Ok(name)
    }

    fn apply(mut self, project: &mut Project, ppq: f64, cancel: &AtomicBool) -> Result<(), String> {
        if let Some(bpm) = self.tempos.remove(&0) {
            project.clock.bpm = bpm;
        }
        if let Some(meter) = self.meters.remove(&0) {
            project.clock.meter = meter;
        }
        project.clock.changes = self
            .tempos
            .into_iter()
            .map(|(tick, bpm)| Tempo {
                beat: tick as f64 / ppq,
                bpm,
            })
            .collect();
        project.clock.meters = self
            .meters
            .into_iter()
            .map(|(tick, meter)| MeterChange {
                beat: tick as f64 / ppq,
                meter,
            })
            .collect();
        if !project.clock.valid() {
            return Err("MIDI tempo or meter changes exceed the timeline limits".into());
        }

        // Convert sorted markers with a single pass through the tempo map.
        self.markers.sort_by_key(|marker| marker.0);
        let mut changes = project.clock.changes.iter().peekable();
        let (mut beat, mut seconds, mut period) = (0.0, 0.0, 60.0 / project.clock.bpm);
        for (tick, title, lane) in self.markers {
            check_cancel(cancel)?;
            let marker_beat = tick as f64 / ppq;
            while let Some(change) = changes.next_if(|change| change.beat <= marker_beat) {
                seconds += (change.beat - beat) * period;
                (beat, period) = (change.beat, 60.0 / change.bpm);
            }
            let time = seconds + (marker_beat - beat) * period;
            project.labels.push(Label {
                start: time,
                end: time,
                title,
                lane: lane.into(),
                band: [None; 2],
            });
        }
        Ok(())
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(&bytes[..bytes.len().min(TEXT_LIMIT)]).into_owned()
}

fn read_track(
    project: &mut Project,
    name: String,
    events: &[Stamped<'_>],
    ppq: f64,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let zone =
        expression::find_zone(events.iter().map(|&(_, kind)| kind)).unwrap_or_else(|warning| {
            project.warn(warning);
            None
        });
    if zone.is_some_and(|zone| zone.master == 15) {
        project.warn("The upper MPE zone is mapped to the lower zone on export");
    }
    let mut parts = BTreeMap::new();
    let mut sysex = Vec::new();
    let sysex_part = events
        .iter()
        .filter_map(|(_, event)| match event {
            TrackEventKind::Midi { channel, .. } => {
                Some(zone.map_or(channel.as_int(), |z| z.part(channel.as_int())))
            }
            _ => None,
        })
        .min()
        .unwrap_or(0);
    for (i, &(tick, event)) in events.iter().enumerate() {
        if i.is_multiple_of(1024) {
            check_cancel(cancel)?;
        }
        let beat = tick as f64 / ppq;
        match event {
            TrackEventKind::Midi { channel, message } => {
                let ch = channel.as_int();
                let part_key = zone.map_or(ch, |zone| zone.part(ch));
                let part = parts
                    .entry(part_key)
                    .or_insert_with(|| Part::new(zone.filter(|zone| zone.master == part_key)));
                part.message(project, beat, channel, message)?;
            }
            TrackEventKind::SysEx(body) | TrackEventKind::Escape(body) => {
                let start = matches!(event, TrackEventKind::SysEx(_));
                if let Some(event) = read_sysex(project, &mut sysex, beat, start, body) {
                    let part = parts.entry(sysex_part).or_insert_with(|| {
                        Part::new(zone.filter(|zone| zone.master == sysex_part))
                    });
                    part.sequence.events.push(event);
                }
            }
            TrackEventKind::Meta(_) => {}
        }
    }

    if !sysex.is_empty() {
        project.warn("Unterminated MIDI System Exclusive data was skipped");
    }
    let split = parts.len() > 1;
    let end = events.last().map_or(0.0, |(tick, _)| *tick as f64 / ppq);
    if project.tracks.len() + parts.len() > MAX_TRACKS {
        return Err(
            "MIDI file expands to more than the supported number of timeline tracks".into(),
        );
    }
    for (ch, part) in parts {
        let track_name = if split {
            format!("{name} (ch {})", ch + 1)
        } else {
            name.clone()
        };
        let mut track = Track::new(project.allocate(), Kind::Instrument, track_name);
        track.sequence = part.finish(project, end, 1.0 / ppq);
        project.tracks.push(track);
    }
    Ok(())
}

fn read_sysex(
    project: &mut Project,
    pending: &mut Vec<u8>,
    beat: f64,
    start: bool,
    body: &[u8],
) -> Option<Event> {
    if start {
        if !pending.is_empty() {
            project.warn("Unterminated MIDI System Exclusive data was skipped");
        }
        pending.clear();
        pending.push(0xf0);
    } else if pending.is_empty() {
        project.warn("MIDI escape packets outside System Exclusive messages were skipped");
        return None;
    }
    if pending.len().saturating_add(body.len()) > SYSEX_LIMIT {
        pending.clear();
        project.warn("Oversized MIDI System Exclusive messages were skipped");
        return None;
    }
    pending.extend_from_slice(body);
    if pending.last() != Some(&0xf7) {
        return None;
    }

    // The complete message takes effect when its final packet arrives.
    let data = std::mem::take(pending);
    if !framed_sysex(&data) {
        project.warn("Invalid MIDI System Exclusive data was skipped");
        return None;
    }
    Some(Event { beat, data })
}

struct Part {
    sequence: Sequence,
    pending: HashMap<(u8, u8), VecDeque<usize>>,
    expression: Option<Expression>,
    upper_zone: bool,
}

fn normalize_gate(note: &mut Note, tick: f64) {
    if note.length <= 0. {
        note.length = tick;
    }
    for curve in [&mut note.pitch, &mut note.pressure, &mut note.timbre] {
        for point in &mut curve.points {
            point.time = ((point.time - note.beat) / note.length).clamp(0., 1.);
        }
    }
}

impl Part {
    fn new(zone: Option<Zone>) -> Self {
        let sequence = Sequence {
            mpe: zone.is_some(),
            ..Sequence::default()
        };
        Self {
            sequence,
            pending: HashMap::new(),
            expression: zone.map(Expression::new),
            upper_zone: zone.is_some_and(|zone| zone.master == 15),
        }
    }

    fn sequence_channel(&self, channel: u8) -> u8 {
        // Channel 0 holds the timeline's MPE master. Move the upper zone's
        // channel-zero member to 15 to keep its notes and controllers distinct.
        if self.upper_zone && channel == 0 {
            15
        } else {
            self.expression
                .as_ref()
                .map_or(channel, |expression| expression.export_channel(channel))
        }
    }

    fn message(
        &mut self,
        project: &mut Project,
        beat: f64,
        channel: midly::num::u4,
        message: MidiMessage,
    ) -> Result<(), String> {
        let ch = channel.as_int();
        match message {
            MidiMessage::NoteOn { key, vel } if vel.as_int() != 0 => {
                let mut note = Note::new(
                    project.allocate(),
                    beat,
                    0.0,
                    key.as_int(),
                    f32::from(vel.as_int()) / 127.0,
                );
                note.channel = ch;
                self.start(note);
            }
            MidiMessage::NoteOff { key, vel } | MidiMessage::NoteOn { key, vel } => {
                if let Some(index) = self
                    .pending
                    .get_mut(&(ch, key.as_int()))
                    .and_then(VecDeque::pop_front)
                {
                    let gate = &mut self.sequence.notes[index];
                    gate.length = beat - gate.beat;
                    gate.release = vel.as_int();
                    if let Some(expression) = &mut self.expression {
                        expression.note_off(ch);
                    }
                } else {
                    project.warn("Unmatched MIDI note-off events were skipped");
                }
            }
            _ => {
                let consumed = self.expression.as_mut().is_some_and(|expr| {
                    expr.event(
                        ch,
                        message,
                        beat,
                        &mut self.sequence.notes,
                        &mut self.sequence.events,
                    )
                });
                if !consumed {
                    let status = midly::num::u4::from(self.sequence_channel(ch));
                    let data = channel_bytes(status, message)?;
                    self.sequence.events.push(Event { beat, data });
                }
            }
        }
        Ok(())
    }

    fn start(&mut self, mut note: Note) {
        let index = self.sequence.notes.len();
        if let Some(expression) = &mut self.expression {
            expression.note_on(&mut note, index);
        }
        self.pending
            .entry((note.channel, note.key))
            .or_default()
            .push_back(index);
        note.channel = self.sequence_channel(note.channel);
        self.sequence.notes.push(note);
    }

    fn finish(mut self, project: &mut Project, end: f64, tick: f64) -> Sequence {
        for index in self.pending.into_values().flatten() {
            let note = &mut self.sequence.notes[index];
            note.length = end - note.beat;
            project.warn("Unterminated MIDI notes were closed at the end of their track");
        }
        for note in &mut self.sequence.notes {
            normalize_gate(note, tick);
        }
        if let Some(expression) = self.expression {
            self.sequence.bend_range = expression.bend_range.clamp(1, 96);
        }
        self.sequence.events.retain(|event| !event.data.is_empty());
        self.sequence
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::midi::file_event;

    #[test]
    fn import_maps_channel_zero_according_to_upper_zone_membership() {
        for (members, tracks, channel, pitch) in [(14, 2, 0, 69.), (15, 1, 15, 70.)] {
            let events = [
                (0, [0xbf, 101, 0]),
                (0, [0xbf, 100, 6]),
                (0, [0xbf, 6, members]),
                (0, [0xe0 | 15, 0, 96]),
                (0, [0xb0, 1, 30]),
                (96, [0x90, 69, 77]),
                (192, [0x80, 69, 0]),
            ];
            let events: Vec<_> = events
                .iter()
                .map(|(tick, data)| (*tick, file_event(data).unwrap()))
                .collect();
            let mut project = Project::new("Upper zone", 48_000);
            let cancel = AtomicBool::new(false);
            read_track(&mut project, "Upper".into(), &events, 96., &cancel).unwrap();

            assert_eq!(project.tracks.len(), tracks);
            let seq = &project.tracks[0].sequence;
            let note = &seq.notes[0];
            assert_eq!(note.channel, channel);
            assert!(seq.events.iter().any(|e| e.data == [0xb0 | channel, 1, 30]));
            assert_eq!(crate::pitch::Bends::new(seq).pitch(seq, note, 1.5), pitch);
        }
    }
}
