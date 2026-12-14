//! 24-bit stereo WAVE with MIDI instrument and sampler chunks.
use super::{Zone, checkpoint, pcm, riff_chunk};
use std::{
    io::{self, Write},
    sync::atomic::AtomicBool,
};

pub(super) fn write(out: &mut impl Write, zone: &Zone<'_>, cancel: &AtomicBool) -> io::Result<()> {
    let frames = zone.frames();
    let bytes = frames.len() as u32 * 6;
    let (metadata, trailer) = chunks(zone)?;
    out.write_all(b"RIFF")?;
    out.write_all(&(12 + metadata.len() as u32 + trailer.len() as u32 + bytes).to_le_bytes())?;
    out.write_all(b"WAVE")?;
    out.write_all(&metadata)?;
    out.write_all(b"data")?;
    out.write_all(&bytes.to_le_bytes())?;
    let mut buffer = Vec::with_capacity(4096 * 6);
    for block in frames.chunks(4096) {
        checkpoint(cancel)?;
        buffer.clear();
        for &v in block.iter().flatten() {
            buffer.extend_from_slice(&pcm(v, 8388608.)?.to_le_bytes()[..3]);
        }
        out.write_all(&buffer)?;
    }
    out.write_all(&trailer)
}

fn chunks(zone: &Zone<'_>) -> io::Result<(Vec<u8>, Vec<u8>)> {
    let rate = zone.take.rate;
    let mut metadata = Vec::new();
    let mut format = Vec::new();
    format.extend(1u16.to_le_bytes());
    format.extend(2u16.to_le_bytes());
    format.extend(rate.to_le_bytes());
    format.extend((rate * 6).to_le_bytes());
    format.extend(6u16.to_le_bytes());
    format.extend(24u16.to_le_bytes());
    riff_chunk(&mut metadata, b"fmt ", &format)?;
    let [lo, hi] = zone.keys;
    let [soft, loud] = zone.velocities;
    // Readers such as hound skip unknown chunks without accounting for RIFF
    // word alignment. Keep the odd-sized inst chunk after the PCM data.
    let mut trailer = Vec::new();
    riff_chunk(
        &mut trailer,
        b"inst",
        &[zone.take.key, 0, 0, lo, hi, soft, loud],
    )?;
    let mut sampler = Vec::new();
    let period = (1_000_000_000.0 / f64::from(rate)).round() as u32;
    for v in [
        0,
        0,
        period,
        u32::from(zone.take.key),
        0,
        0,
        0,
        u32::from(zone.sustain().is_some()),
        0,
    ] {
        sampler.extend(v.to_le_bytes());
    }
    if let Some((s, e)) = zone.sustain() {
        for v in [0, 0, s, e - 1, 0, 0] {
            sampler.extend(v.to_le_bytes());
        }
    }
    riff_chunk(&mut metadata, b"smpl", &sampler)?;
    Ok((metadata, trailer))
}
