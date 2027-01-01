//! Sampler metadata can follow gigabytes of audio. Jump between chunk headers,
//! reading only fixed-size fields, including the first declared loop.
use super::*;

pub(super) fn root(n: u32, out: &mut Summary) {
    if n <= 127 {
        out.amount(
            Field::RootNote,
            n.into(),
            format!("{} ({n})", little_clip_core::midi::midi_note_name(n as u8)),
        )
    }
}

pub(super) fn read(file: &File, cancel: &AtomicBool, out: &mut Summary) {
    let mut header = [0; 12];
    if file.read_exact_at(&mut header, 0).is_err()
        || &header[..4] != b"RIFF"
        || &header[8..] != b"WAVE"
    {
        return;
    }
    let end = 8 + u64::from(le(&header, 4));
    if !file.metadata().is_ok_and(|m| m.len() >= end) {
        return;
    }
    if scan(file, end, cancel, out).is_some() && out.value(Field::HasLoop).is_none() {
        out.flag(Field::HasLoop, false);
    }
}

fn scan(file: &File, end: u64, cancel: &AtomicBool, out: &mut Summary) -> Option<()> {
    let mut pos = 12;
    for _ in 0..4096 {
        if pos == end {
            return Some(());
        }
        if pos + 8 > end || cancel.load(Ordering::Relaxed) {
            break;
        }
        let mut h = [0; 8];
        file.read_exact_at(&mut h, pos).ok()?;
        let size = u64::from(le(&h, 4));
        pos += 8;
        if pos + size > end {
            break;
        }
        let key = &h[..4];
        if matches!(key, b"smpl" | b"inst" | b"acid" | b"cue ") {
            let mut buf = [0; 60];
            let part = &mut buf[..size.min(60) as usize];
            file.read_exact_at(part, pos).ok()?;
            chunk(key, part, out);
        }
        pos += size + size % 2;
    }
    None
}

fn le(data: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]])
}

fn chunk(kind: &[u8], data: &[u8], out: &mut Summary) {
    match kind {
        b"inst" if data.len() >= 7 && out.value(Field::RootNote).is_none() => {
            root(data[0].into(), out)
        }
        b"smpl" if data.len() >= 36 => {
            root(le(data, 12), out);
            if le(data, 28) == 0 || data.len() < 60 {
                return;
            }
            let (start, end) = (le(data, 44), le(data, 48));
            if end < start {
                return;
            }
            out.flag(Field::HasLoop, true);
            out.number(Field::LoopStart, start);
            out.number(Field::LoopEnd, end);
            out.text(
                Field::LoopType,
                match le(data, 40) {
                    0 => "Forward",
                    1 => "Ping-pong",
                    2 => "Reverse",
                    _ => "Other",
                },
            );
        }
        b"cue " if data.len() >= 4 => out.number(Field::Cues, le(data, 0)),
        b"acid" if data.len() >= 24 => acid(data, out),
        _ => {}
    }
}

fn acid(data: &[u8], out: &mut Summary) {
    let word = |i: usize| u16::from_le_bytes([data[i], data[i + 1]]);
    if le(data, 0) & 2 != 0 {
        root(word(4).into(), out)
    }
    out.number(Field::Beats, le(data, 12));
    let (num, den) = (word(18), word(16));
    if num > 0 && den > 0 {
        out.text(Field::Meter, format!("{num}/{den}"))
    }
    let bpm = f32::from_bits(le(data, 20));
    if bpm > 0. && bpm.is_finite() {
        out.measurement(Field::Tempo, bpm.into(), format!("{bpm} BPM"))
    }
}

#[test]
fn jumps_over_pcm_and_ignores_unrelated_embedded_markers() {
    let file = tempfile::tempfile().unwrap();
    file.write_all_at(b"RIFF\0\0\0\0WAVEdata", 0).unwrap();
    let frames = 1000000u32;
    file.write_all_at(&frames.to_le_bytes(), 16).unwrap();
    file.write_all_at(b"smpl", 100).unwrap();
    file.write_all_at(b"smpl\x3c\0\0\0", 20 + u64::from(frames))
        .unwrap();
    let sampler = [0, 0, 0, 60, 0, 0, 0, 1, 0, 0, 1, 100, 899, 0, 0u32]
        .map(u32::to_le_bytes)
        .concat();
    file.write_all_at(&sampler, 28 + u64::from(frames)).unwrap();
    file.write_all_at(&(frames + 80).to_le_bytes(), 4).unwrap();
    let mut out = Summary::default();
    read(&file, &AtomicBool::new(false), &mut out);
    assert_eq!(out.cell(Field::RootNote), "C4 (60)");
    assert_eq!(out.cell(Field::LoopType), "Ping-pong");
    assert_eq!(out.count(Field::LoopEnd), Some(899));
    let data = [2, 60, 0, 12, 0x00030004, 100f32.to_bits()]
        .map(u32::to_le_bytes)
        .concat();
    chunk(b"acid", &data, &mut out);
    assert_eq!(out.cell(Field::Meter), "3/4");
    assert_eq!(out.cell(Field::Tempo), "100 BPM");
}
