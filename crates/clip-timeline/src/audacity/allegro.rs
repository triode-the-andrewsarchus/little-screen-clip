//! Read and write the PortSMF text embedded in Audacity note-track XML.

use std::sync::atomic::AtomicBool;

use super::{DOCUMENT_LIMIT, Element, check};
use crate::{Clock, Event, Kind, MAX_TIME, MAX_TRACKS, Note, Project, Sequence, Track};

mod encode;
mod text;
pub(super) use encode::export;

use text::{Row, Time, number};

const MAX_ROWS: usize = 200_000;
pub(super) const MAX_NOTES: usize = 100_000;
const MAX_TEMPO_POINTS: usize = 4_096;
const MAX_SYSEX_BYTES: usize = (1 << 20) + 2;
const DEFAULT_TEMPO: f64 = 100.0;

pub(super) fn import(
    node: &Element,
    project: &mut Project,
    cancel: &AtomicBool,
) -> Result<(), String> {
    check(cancel)?;
    if project.tracks.len() >= MAX_TRACKS {
        return Err("Audacity note track would exceed the track limit".into());
    }
    let data = node
        .attr("data")
        .ok_or("Audacity note track has no Allegro data")?;
    if data.len() > DOCUMENT_LIMIT {
        return Err("Audacity note track data exceeds the document limit".into());
    }
    let offset = setting(node, "offset", 0.0)?;
    let velocity = setting(node, "velocity", 0.0)?.trunc();
    let available_notes =
        MAX_NOTES.saturating_sub(project.tracks.iter().map(|t| t.sequence.notes.len()).sum());
    let local_time = TempoMap::read(data, cancel)?;
    let mut reader = Reader {
        offset,
        velocity,
        local_time,
        clock: &project.clock,
        warnings: Warnings::default(),
        sequence: Sequence::default(),
    };
    reader.read(data, available_notes, cancel)?;
    let Reader {
        sequence, warnings, ..
    } = reader;

    let name = node
        .attr("name")
        .filter(|name| !name.is_empty())
        .unwrap_or("Notes");
    let mut track = Track::new(0, Kind::Instrument, name);
    track.mute = flag(node, "mute");
    track.solo = flag(node, "solo");
    track.sequence = sequence;
    if !track.sequence.valid() {
        return Err("Audacity note track exceeds the supported MIDI ranges".into());
    }

    check(cancel)?;
    track.id = project.allocate();
    for note in &mut track.sequence.notes {
        note.id = project.allocate();
    }
    warnings.report(project, node);
    project.tracks.push(track);
    Ok(())
}

fn setting(node: &Element, key: &str, fallback: f64) -> Result<f64, String> {
    match node.attr(key) {
        Some(raw) => number(raw).map_err(|_| format!("Invalid Audacity note track {key}")),
        None => Ok(fallback),
    }
}

fn flag(node: &Element, key: &str) -> bool {
    matches!(node.attr(key), Some("1" | "true" | "yes"))
}

#[derive(Default)]
struct Warnings {
    invalid: bool,
    unsupported: bool,
    meter: bool,
    extra_ports: bool,
}

impl Warnings {
    fn report(self, project: &mut Project, node: &Element) {
        let messages = [
            (
                self.invalid,
                "Malformed Audacity note or update rows were skipped",
            ),
            (
                self.unsupported,
                "Some Audacity note attributes or update types were skipped",
            ),
            (
                self.meter,
                "Audacity note track meter is independent of the project meter and was not imported",
            ),
            (
                self.extra_ports,
                "Audacity note track MIDI ports were folded into the same 16 channels",
            ),
            (
                node.attr("visiblechannels")
                    .and_then(|s| s.parse::<u16>().ok())
                    .is_some_and(|mask| mask != u16::MAX),
                "Audacity note track channel visibility was not imported",
            ),
        ];
        for (applies, message) in messages {
            if applies {
                project.warn(message);
            }
        }
    }
}

/// A note track's private tempo map is used to resolve beat-valued rows.
/// Start and end are then converted separately into the existing project clock.
struct TempoMap {
    points: Vec<TempoPoint>,
    standalone_anchor: bool,
}

struct TempoPoint {
    seconds: f64,
    beat: f64,
    seconds_per_beat: f64,
}

impl TempoMap {
    fn read(data: &str, cancel: &AtomicBool) -> Result<Self, String> {
        let mut map = Self {
            points: vec![TempoPoint {
                seconds: 0.0,
                beat: 0.0,
                seconds_per_beat: 60.0 / DEFAULT_TEMPO,
            }],
            standalone_anchor: false,
        };
        for (index, line) in data.lines().enumerate() {
            if index.is_multiple_of(1024) {
                check(cancel)?;
            }
            if index >= MAX_ROWS {
                return Err("Audacity note track contains too many Allegro rows".into());
            }
            if !line.contains("-tempor:") && !line.contains("-beatr:") {
                continue;
            }
            let Some(row) = Row::read(line)? else {
                continue;
            };
            for (name, value) in row.attributes {
                match name {
                    "tempor" => map.tempo(
                        row.time.ok_or("Missing Allegro tempo timestamp")?,
                        number(value)?,
                    )?,
                    "beatr" => map.standalone_anchor = true,
                    _ => {}
                }
            }
        }
        Ok(map)
    }

    fn tempo(&mut self, time: Time, bpm: f64) -> Result<(), String> {
        let stamp = self.seconds(time)?;
        if !(0.0..=MAX_TIME).contains(&stamp) || !(1.0..=2_000.0).contains(&bpm) {
            return Err("Allegro tempo marker is outside the supported range".into());
        }
        let prior = self
            .points
            .last_mut()
            .ok_or("Missing Allegro tempo origin")?;
        if stamp < prior.seconds {
            return Err("Allegro tempo markers are out of order".into());
        }
        if stamp == prior.seconds {
            prior.seconds_per_beat = 60.0 / bpm;
            return Ok(());
        }
        if self.points.len() >= MAX_TEMPO_POINTS {
            return Err("Audacity note track has too many tempo changes".into());
        }
        let beat = self.beat(stamp);
        self.points.push(TempoPoint {
            seconds: stamp,
            beat,
            seconds_per_beat: 60.0 / bpm,
        });
        Ok(())
    }

    fn seconds(&self, time: Time) -> Result<f64, &'static str> {
        match time {
            Time::Seconds(seconds) => Ok(seconds),
            Time::Beats(beat) if !self.standalone_anchor => {
                if beat < 0.0 {
                    // PortSMF treats negative positions as preroll seconds.
                    return Ok(beat);
                }
                let index = self
                    .points
                    .partition_point(|p| p.beat <= beat)
                    .saturating_sub(1);
                let point = &self.points[index];
                Ok(point.seconds + (beat - point.beat) * point.seconds_per_beat)
            }
            Time::Beats(_) => {
                Err("Beat-valued Allegro data with explicit beatr anchors is unsupported")
            }
        }
    }

    fn beat(&self, seconds: f64) -> f64 {
        if seconds < 0.0 {
            return seconds;
        }
        let index = self
            .points
            .partition_point(|p| p.seconds <= seconds)
            .saturating_sub(1);
        let point = &self.points[index];
        point.beat + (seconds - point.seconds) / point.seconds_per_beat
    }
}

struct Reader<'a> {
    offset: f64,
    velocity: f64,
    local_time: TempoMap,
    clock: &'a Clock,
    warnings: Warnings,
    sequence: Sequence,
}

impl Reader<'_> {
    fn read(
        &mut self,
        data: &str,
        available_notes: usize,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        for (index, line) in data.lines().enumerate() {
            if index.is_multiple_of(1024) {
                check(cancel)?;
            }
            match Row::read(line) {
                Ok(Some(row)) => {
                    if self.row(row).is_err() {
                        self.warnings.invalid = true;
                    }
                }
                Ok(None) => (),
                Err(_) => self.warnings.invalid = true,
            }
            if self.sequence.notes.len() > available_notes || self.sequence.events.len() > MAX_ROWS
            {
                return Err("Audacity note track exceeds the note or event budget".into());
            }
        }
        self.sequence
            .notes
            .sort_by(|a, b| a.beat.total_cmp(&b.beat));
        self.sequence
            .events
            .sort_by(|a, b| a.beat.total_cmp(&b.beat));
        Ok(())
    }

    fn row(&mut self, row: Row<'_>) -> Result<(), &'static str> {
        let start = self
            .local_time
            .seconds(row.time.ok_or("missing Allegro timestamp")?)?;
        let beat = self.timeline_beat(start)?;
        if row.channel > 15 {
            self.warnings.extra_ports = true;
        }
        let channel = (row.channel & 15) as u8;
        if row.pitch.is_some() || row.duration.is_some() {
            let note = self.note(&row, start, beat, channel)?;
            self.sequence.notes.push(note);
            self.warnings.unsupported |= !row.attributes.is_empty();
        } else {
            self.updates(row, start, beat, channel);
        }
        Ok(())
    }

    fn timeline_beat(&self, seconds: f64) -> Result<f64, &'static str> {
        let seconds = self.offset + seconds;
        if !(-MAX_TIME..=MAX_TIME).contains(&seconds) {
            return Err("Allegro event is outside timeline bounds");
        }
        let beat = self.clock.beat(seconds);
        if !(-MAX_TIME * 34.0..=MAX_TIME * 34.0).contains(&beat) {
            return Err("Allegro beat is outside timeline bounds");
        }
        Ok(beat)
    }

    fn note(
        &self,
        row: &Row<'_>,
        start: f64,
        beat: f64,
        channel: u8,
    ) -> Result<Note, &'static str> {
        let end = match row.duration.ok_or("Allegro note has no duration")? {
            Time::Seconds(seconds) => start + seconds,
            Time::Beats(duration) => self
                .local_time
                .seconds(Time::Beats(self.local_time.beat(start) + duration))?,
        };
        let length = self.timeline_beat(end)? - beat;
        if length < 1e-9 {
            return Err("Allegro note has no positive duration");
        }
        let pitch = row
            .pitch
            .or_else(|| row.key.map(f64::from))
            .ok_or("Allegro note has no pitch")?;
        if !(0.0..=127.0).contains(&pitch) {
            return Err("Allegro note pitch is outside the MIDI keyboard");
        }
        let key = row
            .key
            .and_then(|key| u8::try_from(key).ok())
            .filter(|key| *key < 128)
            .unwrap_or_else(|| pitch.round() as u8);
        let cents = (pitch - f64::from(key)) * 100.0;
        if !(-9_600.0..=9_600.0).contains(&cents) {
            return Err("Allegro note detuning is outside the supported range");
        }
        let velocity = (row.velocity.unwrap_or(100.0).trunc() + self.velocity).clamp(1.0, 127.0);
        let mut note = Note::new(0, beat, length, key, velocity as f32 / 127.0);
        note.channel = channel;
        note.cents = cents as f32;
        Ok(note)
    }

    fn updates(&mut self, row: Row<'_>, start: f64, beat: f64, channel: u8) {
        for (name, value) in row.attributes {
            match name {
                "tempor" | "beatr" | "seqnames" | "tracknames" => (),
                "timesig_numr" | "timesig_denr" => {
                    let component = usize::from(name == "timesig_denr");
                    self.warnings.meter |=
                        start != 0.0 || number(value) != Ok(f64::from(self.clock.meter[component]));
                }
                _ => match message(name, value, channel, row.key) {
                    Ok(Some(data)) => self.sequence.events.push(Event { beat, data }),
                    Ok(None) => self.warnings.unsupported = true,
                    Err(_) => self.warnings.invalid = true,
                },
            }
        }
    }
}

fn message(
    name: &str,
    value: &str,
    channel: u8,
    key: Option<i32>,
) -> Result<Option<Vec<u8>>, &'static str> {
    let data = match name {
        "programi" => vec![0xc0 | channel, midi_byte(value)?],
        "bendr" => {
            let value = ((normalized(value, -1.0)? + 1.0) * 8192.0)
                .round()
                .min(16383.0) as u16;
            vec![0xe0 | channel, (value & 127) as u8, (value >> 7) as u8]
        }
        "pressurer" => {
            let pressure = (normalized(value, 0.0)? * 127.0).round() as u8;
            if let Some(key) = key {
                let key = u8::try_from(key)
                    .ok()
                    .filter(|key| *key < 128)
                    .ok_or("invalid Allegro pressure key")?;
                vec![0xa0 | channel, key, pressure]
            } else {
                vec![0xd0 | channel, pressure]
            }
        }
        "sysexs" => sysex(value)?,
        other => {
            let Some(controller) = other
                .strip_prefix("control")
                .and_then(|tail| tail.strip_suffix('r'))
            else {
                return Ok(None);
            };
            vec![
                0xb0 | channel,
                midi_byte(controller)?,
                (normalized(value, 0.0)? * 127.0).round() as u8,
            ]
        }
    };
    Ok(Some(data))
}

fn midi_byte(value: &str) -> Result<u8, &'static str> {
    value
        .parse::<u8>()
        .ok()
        .filter(|value| *value < 128)
        .ok_or("invalid MIDI data byte in Allegro")
}

fn normalized(value: &str, minimum: f64) -> Result<f64, &'static str> {
    let value = number(value)?;
    (minimum..=1.0)
        .contains(&value)
        .then_some(value)
        .ok_or("invalid normalized Allegro update")
}

fn sysex(value: &str) -> Result<Vec<u8>, &'static str> {
    let value = value
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .ok_or("unquoted Allegro SysEx")?;
    if value.len() / 2 >= MAX_SYSEX_BYTES || !value.len().is_multiple_of(2) || !value.is_ascii() {
        return Err("invalid or oversized Allegro SysEx");
    }
    let mut data = Vec::with_capacity(value.len() / 2 + 1);
    if !value
        .as_bytes()
        .get(..2)
        .is_some_and(|head| head.eq_ignore_ascii_case(b"F0"))
    {
        data.push(0xf0);
    }
    for index in (0..value.len()).step_by(2) {
        data.push(
            u8::from_str_radix(&value[index..index + 2], 16)
                .map_err(|_| "invalid Allegro SysEx byte")?,
        );
    }
    if !matches!(data.as_slice(), [0xf0, payload @ .., 0xf7] if payload.iter().all(|byte| *byte < 128))
    {
        return Err("Allegro SysEx is not a complete message");
    }
    Ok(data)
}

#[cfg(test)]
mod tests;
