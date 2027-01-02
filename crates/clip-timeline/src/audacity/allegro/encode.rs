use std::fmt::Write;
use std::sync::atomic::AtomicBool;

use crate::{Clock, Event, Kind, MAX_TIME, Note, Track};

use super::{DOCUMENT_LIMIT, MAX_NOTES, MAX_ROWS, check};

/// Returns the XML offset and PortSMF text for a plain Audacity note track.
pub(in crate::audacity) fn export(
    track: &Track,
    clock: &Clock,
    cancel: &AtomicBool,
) -> Result<(f64, String), String> {
    check(cancel)?;
    if !clock.valid() || !clock.changes.is_empty() || !clock.meters.is_empty() {
        return Err("Audacity note export requires a single valid project tempo and meter".into());
    }
    compatible_track(track)?;
    compatible_sequence(&track.sequence)?;
    let sequence = &track.sequence;
    let mut rows = Vec::with_capacity(sequence.notes.len() + sequence.events.len());
    let items = sequence
        .events
        .iter()
        .map(Item::Update)
        .chain(sequence.notes.iter().map(Item::Note));
    for item in items {
        check(cancel)?;
        rows.push((checked_seconds(clock, item.beat())?, item));
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    let offset = rows.first().map_or(0.0, |row| row.0.min(0.0));
    let mut data = String::from("#offset 0\n#track 0\n");
    write!(
        data,
        "T0 -tempor:{:.9}\nT0 V- -timesig_numr:{}\nT0 V- -timesig_denr:{}\n",
        clock.bpm, clock.meter[0], clock.meter[1],
    )
    .map_err(format_error)?;
    for row in rows {
        check(cancel)?;
        write_row(&mut data, offset, clock, row)?;
    }
    if data.len() > DOCUMENT_LIMIT {
        return Err("Encoded Audacity note data exceeds the document limit".into());
    }
    Ok((offset, data))
}

enum Item<'a> {
    Note(&'a Note),
    Update(&'a Event),
}

impl Item<'_> {
    fn beat(&self) -> f64 {
        match self {
            Self::Note(note) => note.beat,
            Self::Update(event) => event.beat,
        }
    }
}

fn compatible_track(track: &Track) -> Result<(), String> {
    if track.kind != Kind::Instrument
        || !track.clips.is_empty()
        || track.destinations().next().is_some()
        || !track.rack.is_empty()
        || (track.gain, track.pan, track.eq) != (1.0, 0.0, [0.0; 3])
        || !track.volume.points.is_empty()
        || track.color.is_some()
    {
        return Err(
            "Audacity note export cannot preserve this track's mixer, routing, devices or color"
                .into(),
        );
    }
    Ok(())
}

fn compatible_sequence(sequence: &crate::Sequence) -> Result<(), String> {
    if sequence.mpe
        || !sequence.tuning.standard()
        || sequence.bend_range != 48
        || !sequence.layers.is_empty()
        || sequence.grid != Default::default()
    {
        return Err("Audacity note export cannot preserve this track's MPE, tuning, sample layers or rhythm grid".into());
    }
    if !sequence.valid()
        || sequence.notes.len() > MAX_NOTES
        || sequence.notes.len() + sequence.events.len() + 5 > MAX_ROWS
    {
        return Err("Invalid or oversized Audacity note sequence".into());
    }
    Ok(())
}

fn checked_seconds(clock: &Clock, beat: f64) -> Result<f64, String> {
    let seconds = clock.seconds(beat);
    (-MAX_TIME..=MAX_TIME)
        .contains(&seconds)
        .then_some(seconds)
        .ok_or_else(|| "Audacity note timestamp is outside the supported range".into())
}

fn write_row(
    data: &mut String,
    offset: f64,
    clock: &Clock,
    (seconds, item): (f64, Item<'_>),
) -> Result<(), String> {
    let local = seconds - offset;
    if local > MAX_TIME {
        return Err("Audacity note track exceeds the supported duration".into());
    }
    match item {
        Item::Note(note) => write_note(
            data,
            local,
            checked_seconds(clock, note.end())? - seconds,
            note,
        ),
        Item::Update(event) => write_update(data, local, event),
    }
}

fn write_note(data: &mut String, seconds: f64, length: f64, note: &Note) -> Result<(), String> {
    if note.release != 0 || note.expressive() || !note.locks.is_empty() || note.velocity == 0.0 {
        return Err("Audacity note export cannot preserve release velocity, per-note expression, parameter locks or silent notes".into());
    }
    // PortSMF rounds saved durations to four decimal places.
    if length < 0.0001 {
        return Err("An Audacity note is shorter than the saved duration precision".into());
    }
    let velocity = (note.velocity * 127.0).round().clamp(1.0, 127.0) as u8;
    writeln!(
        data,
        "T{seconds:.9} V{} K{} P{} U{length:.9} L{velocity}",
        note.channel, note.key, note.key
    )
    .map_err(format_error)
}

fn write_update(data: &mut String, seconds: f64, event: &Event) -> Result<(), String> {
    let Some(&status) = event.data.first() else {
        return Err("Empty MIDI update in Audacity note track".into());
    };
    let channel = status & 15;
    write!(data, "T{seconds:.9} V{channel}").map_err(format_error)?;
    let result = match event.data.as_slice() {
        [0xc0..=0xcf, program] => writeln!(data, " -programi:{program}"),
        [0xb0..=0xbf, cc, value] => {
            let value = f64::from(*value) / 127.0;
            writeln!(data, " -control{cc}r:{value:.9}")
        }
        [0xe0..=0xef, low, high] => {
            let value = (f64::from(*low) + f64::from(*high) * 128.0) / 8192.0 - 1.0;
            writeln!(data, " -bendr:{value:.9}")
        }
        [0xd0..=0xdf, pressure] => writeln!(data, " -pressurer:{:.9}", pressure_text(*pressure)),
        // Older PortSMF readers interpret a keyed pressure row as a note.
        [0xa0..=0xaf, ..] => {
            return Err("Audacity note export cannot safely preserve polyphonic pressure".into());
        }
        _ => return Err("Audacity note export cannot preserve this raw MIDI update".into()),
    };
    result.map_err(format_error)
}

fn pressure_text(pressure: u8) -> f64 {
    // Audacity truncates pressure while PortSMF rounded text to six digits.
    (f64::from(pressure) + 0.01).min(127.0) / 127.0
}

fn format_error(error: std::fmt::Error) -> String {
    error.to_string()
}
