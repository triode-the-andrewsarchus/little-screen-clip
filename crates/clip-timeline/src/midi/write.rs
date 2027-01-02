use std::io::{self, Write};
use std::sync::atomic::AtomicBool;

use midly::num::{u15, u24, u28};
use midly::{Format, Header, MetaMessage, Smf, Timing, TrackEvent, TrackEventKind};

use super::{EVENT_LIMIT, FILE_LIMIT, check_cancel, file_event};
use crate::{Clock, Event, Kind, Label, MAX_TIME, Project, performance};

const PPQ: u16 = 960;
const MAX_DELTA: u64 = 0x0fff_ffff;

/// Exports instrument tracks, the tempo and meter maps, and point markers as
/// a format 1 Standard MIDI File. MIDI message generation is shared with
/// instrument playback. Independent MPE zones carry both device name and
/// MIDI port metadata. A player must honor the routing for separate bends.
///
/// # Errors
///
/// Returns an error when timing or MIDI messages cannot be represented, the
/// export exceeds the file budget, or cancellation is requested.
pub fn export(project: &Project, cancel: &AtomicBool) -> Result<Vec<u8>, String> {
    check_cancel(cancel)?;
    project.validate()?;
    let mut messages = Vec::new();
    let mut count =
        project.labels.len() + project.clock.changes.len() + project.clock.meters.len() + 4;
    let mut bytes = project
        .labels
        .iter()
        .fold(project.title.len(), |bytes, label| {
            bytes.saturating_add(label.title.len())
        });
    check_budget(count, bytes)?;
    for track in project
        .tracks
        .iter()
        .filter(|track| track.kind == Kind::Instrument)
    {
        check_cancel(cancel)?;
        let part = performance::filtered(track, |_| true)?;
        count += part.events.len() + 2;
        bytes = part
            .events
            .iter()
            .fold(bytes.saturating_add(track.name.len()), |bytes, event| {
                bytes.saturating_add(event.data.len())
            });
        check_budget(count, bytes)?;
        messages.push((track.name.as_str(), part));
    }

    let ports = assign_ports(&messages)?;
    for port in ports.iter().flatten() {
        count += 2;
        bytes += port.name.len();
    }
    check_budget(count, bytes)?;
    encode(project, &messages, &ports, cancel)
}

fn encode(
    project: &Project,
    messages: &[(&str, performance::Performance)],
    ports: &[Option<Port>],
    cancel: &AtomicBool,
) -> Result<Vec<u8>, String> {
    let mut smf = Smf::new(Header::new(
        Format::Parallel,
        Timing::Metrical(u15::new(PPQ)),
    ));
    smf.tracks.push(conductor(project, cancel)?);
    for ((name, part), port) in messages.iter().zip(ports) {
        check_cancel(cancel)?;
        smf.tracks
            .push(instrument(name, &part.events, port.as_ref(), cancel)?);
    }
    let mut writer = BoundedWriter {
        data: Vec::new(),
        cancel,
    };
    smf.write_std(&mut writer)
        .map_err(|e| format!("Could not write MIDI file: {e}"))?;
    check_cancel(cancel)?;
    Ok(writer.data)
}

struct Port {
    index: u8,
    name: String,
}

// A lower zone owns all 16 channels. Ordinary MIDI parts retain their shared
// port and channel numbers. Leave single-device files exactly as they were.
fn assign_ports(parts: &[(&str, performance::Performance)]) -> Result<Vec<Option<Port>>, String> {
    let zones = parts.iter().filter(|(_, p)| p.zone).count();
    let plain = parts.iter().any(|(_, p)| !p.zone && !p.events.is_empty());
    let mut next = u8::from(plain);
    let total = usize::from(next) + zones;
    if total > 128 {
        return Err(
            "MIDI export needs more than 128 ports. Export fewer MPE tracks together.".into(),
        );
    }
    Ok(parts
        .iter()
        .map(|(_, part)| {
            if total <= 1 || part.events.is_empty() {
                return None;
            }
            let index = if part.zone {
                let index = next;
                next += 1;
                index
            } else {
                0
            };
            Some(Port {
                index,
                name: format!("Timeline port {}", index + 1),
            })
        })
        .collect())
}

fn check_budget(count: usize, bytes: usize) -> Result<(), String> {
    if count > EVENT_LIMIT || bytes > FILE_LIMIT {
        return Err("MIDI export exceeds the file budget".into());
    }
    Ok(())
}

fn conductor<'a>(project: &'a Project, cancel: &AtomicBool) -> Result<Vec<TrackEvent<'a>>, String> {
    let clock = &project.clock;
    let mut events = vec![
        (
            0,
            TrackEventKind::Meta(MetaMessage::TrackName(project.title.as_bytes())),
        ),
        (0, tempo(clock.bpm)?),
        (0, meter(clock.meter)),
    ];
    for change in &clock.changes {
        events.push((beat_to_tick(change.beat)?, tempo(change.bpm)?));
    }
    for change in &clock.meters {
        events.push((beat_to_tick(change.beat)?, meter(change.meter)));
    }
    add_markers(clock, &project.labels, &mut events, cancel)?;
    encode_track(events, cancel)
}

fn add_markers<'a>(
    clock: &Clock,
    labels: &'a [Label],
    events: &mut Vec<(u64, TrackEventKind<'a>)>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let mut markers: Vec<_> = labels.iter().collect();
    markers.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut tempo = clock.changes.iter().peekable();
    let (mut beat, mut seconds, mut period) = (0.0, 0.0, 60.0 / clock.bpm);
    for marker in markers {
        check_cancel(cancel)?;
        while let Some(change) =
            tempo.next_if(|change| seconds + (change.beat - beat) * period <= marker.start)
        {
            seconds += (change.beat - beat) * period;
            (beat, period) = (change.beat, 60.0 / change.bpm);
        }
        let at = beat + (marker.start - seconds) / period;
        let text = marker.title.as_bytes();
        let meta = if matches!(&marker.lane, crate::LabelLane::Named(name) if name == "MIDI Cues") {
            MetaMessage::CuePoint(text)
        } else {
            MetaMessage::Marker(text)
        };
        events.push((beat_to_tick(at)?, TrackEventKind::Meta(meta)));
    }
    Ok(())
}

fn instrument<'a>(
    name: &'a str,
    messages: &'a [Event],
    port: Option<&'a Port>,
    cancel: &AtomicBool,
) -> Result<Vec<TrackEvent<'a>>, String> {
    let mut events = Vec::with_capacity(messages.len() + 1 + usize::from(port.is_some()) * 2);
    events.push((
        0,
        TrackEventKind::Meta(MetaMessage::TrackName(name.as_bytes())),
    ));
    if let Some(port) = port {
        events.push((
            0,
            TrackEventKind::Meta(MetaMessage::DeviceName(port.name.as_bytes())),
        ));
        events.push((
            0,
            TrackEventKind::Meta(MetaMessage::MidiPort(port.index.into())),
        ));
    }
    for (i, message) in messages.iter().enumerate() {
        if i.is_multiple_of(1024) {
            check_cancel(cancel)?;
        }
        events.push((beat_to_tick(message.beat)?, file_event(&message.data)?));
    }
    encode_track(events, cancel)
}

fn beat_to_tick(beat: f64) -> Result<u64, String> {
    if !(0.0..=MAX_TIME * 34.0).contains(&beat) {
        return Err("A MIDI event is outside the supported nonnegative beat range".into());
    }
    Ok((beat * f64::from(PPQ)).round() as u64)
}

fn tempo(bpm: f64) -> Result<TrackEventKind<'static>, String> {
    let value = (60_000_000.0 / bpm).round();
    if !(1.0..=16_777_215.0).contains(&value) {
        return Err("A tempo is outside the MIDI file format range".into());
    }
    Ok(TrackEventKind::Meta(MetaMessage::Tempo(u24::new(
        value as u32,
    ))))
}

fn meter([top, bottom]: [u8; 2]) -> TrackEventKind<'static> {
    TrackEventKind::Meta(MetaMessage::TimeSignature(
        top,
        bottom.trailing_zeros() as u8,
        24,
        8,
    ))
}

fn encode_track<'a>(
    mut events: Vec<(u64, TrackEventKind<'a>)>,
    cancel: &AtomicBool,
) -> Result<Vec<TrackEvent<'a>>, String> {
    events.sort_by_key(|event| event.0);
    let mut track = Vec::with_capacity(events.len() + 1);
    let mut last_tick = 0;
    for (i, (tick, kind)) in events.into_iter().enumerate() {
        if i.is_multiple_of(1024) {
            check_cancel(cancel)?;
        }
        // A delta is 28 bits. Bridge unusually long gaps with empty metadata.
        while tick - last_tick > MAX_DELTA {
            track.push(TrackEvent {
                delta: u28::new(MAX_DELTA as u32),
                kind: TrackEventKind::Meta(MetaMessage::SequencerSpecific(&[])),
            });
            last_tick += MAX_DELTA;
        }
        track.push(TrackEvent {
            delta: u28::new((tick - last_tick) as u32),
            kind,
        });
        last_tick = tick;
    }
    track.push(TrackEvent {
        delta: u28::new(0),
        kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
    });
    Ok(track)
}

struct BoundedWriter<'a> {
    data: Vec<u8>,
    cancel: &'a AtomicBool,
}

impl Write for BoundedWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        check_cancel(self.cancel).map_err(io::Error::other)?;
        if self.data.len().saturating_add(buf.len()) > FILE_LIMIT {
            return Err(io::Error::other("MIDI output exceeds the 32 MiB limit"));
        }
        self.data.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
