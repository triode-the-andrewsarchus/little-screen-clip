//! Data-only program previews. An MPC sample name is a label, never a path
//! to resolve. MIDI program numbers are displayed one-based with wire values.
use super::{AtomicBool, Report, Result, Visual, check};
use little_clip_core::presentation::midi::midi_note_name;
use midly::{MidiMessage, TrackEventKind};

pub struct Pad {
    pub name: String,
    pub layers: u8,
    pub note: u8,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ProgramInfo {
    Bank { pads: usize, regions: usize },
    Midi { messages: usize, channels: usize },
}

/// Return counts only for complete programs. Reading never resolves a sample path.
pub fn program_info(bytes: &[u8], token: &AtomicBool) -> Result<ProgramInfo> {
    let mut report = Report::default();
    let pads = read(bytes, &mut report, token)?;
    if !pads.is_empty() {
        return Ok(ProgramInfo::Bank {
            pads: pads.iter().filter(|p| p.layers != 0).count(),
            regions: pads.iter().map(|p| usize::from(p.layers)).sum(),
        });
    }
    if report.limited {
        return Err("Program table truncated".into());
    }
    let used = report
        .rows
        .iter()
        .filter_map(|r| r.span)
        .fold(0u16, |bits, s| bits | 1 << s.lane);
    Ok(ProgramInfo::Midi {
        messages: report.rows.len(),
        channels: used.count_ones() as usize,
    })
}

pub(super) fn read(bytes: &[u8], report: &mut Report, token: &AtomicBool) -> Result<Vec<Pad>> {
    if bytes.get(4..20) == Some(b"MPC1000 PGM 1.00") {
        return mpc(bytes, report, token);
    }
    if bytes.starts_with(b"MThd") {
        midi(bytes, report, token)?;
    } else {
        raw(bytes, report, token)?;
    }
    if report.rows.is_empty() {
        return Err("No MIDI program changes".into());
    }
    report.title = "MIDI programs".into();
    Ok(Vec::new())
}

fn mpc(bytes: &[u8], report: &mut Report, token: &AtomicBool) -> Result<Vec<Pad>> {
    // 24-byte header, 64 pad records, note maps, program, sliders and footer.
    if bytes.len() != 0x2a04 || bytes[..2] != 0x2a04u16.to_le_bytes() {
        return Err("Unsupported MPC1000 program size".into());
    }
    let mut pads = Vec::with_capacity(64);
    for (index, record) in bytes[24..0x2918].as_chunks::<164>().0.iter().enumerate() {
        check(token)?;
        let note = bytes[0x2918 + index];
        let key = format!(
            "{}{:02}",
            char::from(b'A' + (index / 16) as u8),
            index % 16 + 1
        );
        let (pad, detail) = pad_detail(record, note);
        let label = if pad.layers == 0 {
            "Unassigned"
        } else {
            &pad.name
        };
        report.row(format!("Pad {key}"), format!("{label} · {note}"), detail);
        pads.push(pad);
    }
    let change = match bytes[0x29d8] {
        0 => "Off".to_owned(),
        n @ 1..=128 => n.to_string(),
        _ => return Err("Invalid MPC MIDI program number".into()),
    };
    report.row(
        "Program change",
        &change,
        "Saved program selection · 1–128 or Off",
    );
    let count = pads.iter().filter(|p| p.layers > 0).count();
    report.title = "Akai MPC1000 program".into();
    report.summary = format!("{count} of 64 pads assigned · Program change {change}");
    Ok(pads)
}

fn pad_detail(record: &[u8; 164], note: u8) -> (Pad, String) {
    use std::fmt::Write;
    let mut pad = Pad {
        name: String::new(),
        layers: 0,
        note,
    };
    let mut detail = format!(
        "MIDI {note} · {} · Level {} · Pan {} · Mute group {}\nAttack {} · Decay {}",
        midi_note_name(note),
        record[0x8f],
        record[0x90],
        record[0x63],
        record[0x66],
        record[0x67]
    );
    for (i, layer) in record[..96].as_chunks::<24>().0.iter().enumerate() {
        let name = String::from_utf8_lossy(&layer[..16]);
        let name = name
            .trim_matches(['\0', ' '])
            .replace(char::is_control, " ");
        if name.is_empty() {
            continue;
        }
        if pad.layers == 0 {
            pad.name = name.clone();
        }
        pad.layers += 1;
        let cents = i16::from_le_bytes([layer[20], layer[21]]);
        let mode = match layer[22] {
            0 => "One shot",
            1 => "Note on",
            _ => "Unknown mode",
        };
        let _ = write!(
            detail,
            "\nLayer {} · {name} · Velocity {}–{} · Level {} · {cents:+} cents · {mode}",
            i + 1,
            layer[18].min(layer[19]),
            layer[18].max(layer[19]),
            layer[17]
        );
    }
    (pad, detail)
}

fn change(doc: &mut Report, channel: u8, program: u8, time: f64, detail: String) {
    if doc.row(
        format!("Channel {}", channel + 1),
        format!("Program {}", program + 1),
        format!("{detail} · MIDI value {program}"),
    ) {
        doc.span(channel as usize, time, time);
    }
}

fn raw(bytes: &[u8], doc: &mut Report, token: &AtomicBool) -> Result<()> {
    if bytes.len() > 32768 || !little_clip_core::file_format::program_header(bytes) {
        return Err("Expected MIDI program-change messages".into());
    }
    for (i, &[status, value]) in bytes.as_chunks::<2>().0.iter().enumerate() {
        check(token)?;
        change(
            doc,
            status & 15,
            value,
            i as f64,
            format!("Message {}", i + 1),
        );
    }
    doc.summary = format!("{} program changes · explicit status bytes", doc.rows.len());
    doc.visual = Visual::Timeline {
        unit: "message index",
    };
    Ok(())
}

fn midi(bytes: &[u8], doc: &mut Report, token: &AtomicBool) -> Result<()> {
    let (header, tracks) = midly::parse(bytes).map_err(|e| e.to_string())?;
    for (i, track) in tracks.enumerate() {
        check(token)?;
        let mut ticks = 0u64;
        let mut banks = [[None; 2]; 16];
        for e in track.map_err(|e| e.to_string())? {
            let event = e.map_err(|e| e.to_string())?;
            check(token)?;
            ticks += u64::from(event.delta.as_int());
            if let TrackEventKind::Midi { channel, message } = event.kind {
                let channel = channel.as_int();
                let bank = &mut banks[channel as usize];
                match message {
                    MidiMessage::Controller { controller, value } => match controller.as_int() {
                        0 => bank[0] = Some(value.as_int()),
                        32 => bank[1] = Some(value.as_int()),
                        _ => (),
                    },
                    MidiMessage::ProgramChange { program } => {
                        let [msb, lsb] =
                            bank.map(|x| x.map_or_else(|| "—".to_string(), |v| v.to_string()));
                        change(
                            doc,
                            channel,
                            program.as_int(),
                            ticks as f64,
                            format!(
                                "Track {} · Tick {ticks} · Bank MSB {msb} / LSB {lsb}",
                                i + 1
                            ),
                        );
                    }
                    _ => (),
                }
            }
            if doc.limited {
                break;
            }
        }
        if doc.limited {
            break;
        }
    }
    doc.summary = format!(
        "{} program changes · {:?} · bank selectors per track",
        doc.rows.len(),
        header.timing
    );
    doc.visual = Visual::Timeline { unit: "ticks" };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    static RUN: AtomicBool = AtomicBool::new(false);
    #[test]
    fn bank_program_and_sample_layers_are_read_without_opening_references() {
        let mut bytes = vec![0; 0x2a04];
        bytes[..2].copy_from_slice(&0x2a04u16.to_le_bytes());
        bytes[4..20].copy_from_slice(b"MPC1000 PGM 1.00");
        bytes[24..28].copy_from_slice(b"Kick");
        bytes[48..53].copy_from_slice(b"Click");
        bytes[0x2918] = 36;
        bytes[0x29d8] = 12;
        let mut doc = Report::default();
        let pads = read(&bytes, &mut doc, &RUN).unwrap();
        assert_eq!(pads[0].layers, 2);
        assert_eq!(pads[0].note, 36);
        assert_eq!(
            program_info(&bytes, &RUN),
            Ok(ProgramInfo::Bank {
                pads: 1,
                regions: 2
            })
        );
        assert!(doc.rows[0].detail.contains("Click"));
        assert_eq!(doc.rows[64].value, "12");
        assert!(read(&bytes[..500], &mut doc, &RUN).is_err());
    }

    #[test]
    fn graymaps_are_separate_from_program_messages() {
        let mut doc = Report::default();
        assert!(read(b"P5\n1 1\n255\n\0", &mut doc, &RUN).is_err());
        read(&[0xc0, 0, 0xcf, 127], &mut doc, &RUN).unwrap();
        assert_eq!(doc.rows[1].name, "Channel 16");
        assert_eq!(doc.rows[1].value, "Program 128");
    }
    #[test]
    fn standard_midi_keeps_per_channel_bank_and_ticks() {
        let bytes=b"MThd\0\0\0\x06\0\0\0\x01\0\x60MTrk\0\0\0\x0f\0\xb0\0\x02\0\xb0\x20\x07\x0a\xc0\x0c\0\xff\x2f\0";
        let mut doc = Report::default();
        read(bytes, &mut doc, &RUN).unwrap();
        assert!(doc.rows[0].detail.contains("MSB 2 / LSB 7"));
        assert_eq!(doc.rows[0].span.unwrap().start, 10.);
    }
}
