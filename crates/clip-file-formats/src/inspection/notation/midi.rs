use super::*;
use midly::{MetaMessage, MidiMessage, TrackEventKind};
use std::sync::atomic::Ordering;

#[derive(Default)]
struct First {
    meter: Option<(u64, u8, u32)>,
    key: Option<(u64, i8, bool)>,
    tempo: Option<(u64, u32)>,
}

impl First {
    fn update(&mut self, tick: u64, message: MetaMessage<'_>, summary: &mut Inventory) {
        match message {
            MetaMessage::TimeSignature(n, power, _, _) if self.meter.is_none_or(|m| m.0 > tick) => {
                if let Some(d) = 1u32.checked_shl(power.into()) {
                    self.meter = Some((tick, n, d));
                }
            }
            MetaMessage::KeySignature(count, minor) if self.key.is_none_or(|k| k.0 > tick) => {
                self.key = Some((tick, count, minor))
            }
            MetaMessage::Tempo(us) if us.as_int() > 0 && self.tempo.is_none_or(|t| t.0 > tick) => {
                self.tempo = Some((tick, us.as_int()))
            }
            MetaMessage::TrackName(raw) if summary.title.is_empty() => {
                summary.title = String::from_utf8_lossy(&raw[..raw.len().min(512)])
                    .trim()
                    .into();
            }
            _ => {}
        }
    }
}

pub(super) fn read(data: &[u8], cancel: &AtomicBool) -> Result<Inventory, String> {
    let (_, tracks) = midly::parse(data).map_err(|e| e.to_string())?;
    let mut summary = Inventory::default();
    let mut first = First::default();
    let mut events = 0;
    let mut count = 0;
    for track in tracks {
        count += 1;
        let mut tick = 0u64;
        for event in track.map_err(|e| e.to_string())? {
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            let event = event.map_err(|e| e.to_string())?;
            tick += u64::from(event.delta.as_int());
            match event.kind {
                TrackEventKind::Meta(m) => first.update(tick, m, &mut summary),
                TrackEventKind::Midi {
                    message: MidiMessage::NoteOn { key, vel },
                    ..
                } if vel.as_int() != 0 => {
                    summary.pitch(key.as_int());
                    events += 1;
                }
                _ => {}
            }
        }
    }
    summary.notes = Some(events);
    summary.tracks = Some(count);
    summary.tempo = first.tempo.map(|(_, us)| 60_000_000. / f64::from(us));
    if let Some((_, n, d)) = first.meter {
        summary.meter = format!("{n}/{d}")
    }
    if let Some((_, accidentals, minor)) = first.key {
        summary.signature(accidentals, Some(if minor { "minor" } else { "major" }))
    }
    Ok(summary)
}

#[test]
fn note_off_by_zero_velocity_is_not_another_note() {
    let events=b"\0\xff\x58\x04\x03\x03\x18\x08\0\xff\x59\x02\xfe\0\0\x90\x3c\x40\x18\x90\x3c\0\0\xff\x2f\0";
    let mut input = b"MThd\0\0\0\x06\0\0\0\x01\0\x18MTrk".to_vec();
    input.extend((events.len() as u32).to_be_bytes());
    input.extend(events);
    let result = read(&input, &AtomicBool::new(false)).unwrap();
    assert_eq!(result.notes, Some(1));
    assert_eq!(result.meter, "3/8");
    assert_eq!(result.key, "2 flats major");
    assert_eq!(result.range, Some((60, 60)));
}
