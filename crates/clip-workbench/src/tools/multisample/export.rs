//! A sampler pack is published in one directory rename. No source recording is
//! duplicated in memory. See export/FORMATS.md for mapping and file conventions.
mod folder;
mod maps;
mod soundfont;
mod wave;

use super::Take;
use folder::Folder;
use std::{
    collections::BTreeMap,
    io::{self, Write},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

pub(super) const FORMATS: &[&str] = &[
    "All formats",
    "SFZ",
    "SoundFont 2",
    "Decent Sampler",
    "WAV",
    "Bitwig",
];

pub(super) fn save(
    path: &Path,
    name: &str,
    takes: &[Take],
    format: usize,
    low: u8,
    high: u8,
    cancel: &AtomicBool,
) -> Result<String, String> {
    if format >= FORMATS.len() {
        return Err("Unknown sample format".into());
    }
    checkpoint(cancel).map_err(|e| e.to_string())?;
    let zones = mappings(takes, low, high)?;
    let mut pack = Folder::begin(path, name).map_err(|e| e.to_string())?;
    write_pack(&mut pack, name, &zones, format, cancel)
        .map_err(|e| format!("Export failed: {e}"))?;
    checkpoint(cancel).map_err(|e| e.to_string())?;
    pack.publish(name).map_err(|e| e.to_string())?;
    Ok(format!(
        "Saved {} stereo samples in {}",
        zones.len(),
        path.join(name).display()
    ))
}

fn write_pack(
    pack: &mut Folder,
    name: &str,
    zones: &[Zone<'_>],
    format: usize,
    cancel: &AtomicBool,
) -> io::Result<()> {
    if matches!(format, 0 | 2) {
        pack.file(&format!("{name}.sf2"), |writer| {
            soundfont::write(writer, name, zones, cancel)
        })?;
    }
    if matches!(format, 0 | 1 | 3 | 4) {
        for zone in zones {
            checkpoint(cancel)?;
            pack.file(&zone.filename(), |writer| wave::write(writer, zone, cancel))?;
        }
    }
    if matches!(format, 0 | 1) {
        pack.file(&format!("{name}.sfz"), |writer| maps::sfz(writer, zones))?;
    }
    if matches!(format, 0 | 3) {
        pack.file(&format!("{name}.dspreset"), |writer| {
            maps::decent(writer, name, zones)
        })?;
    }
    if matches!(format, 0 | 5) {
        pack.file(&format!("{name}.multisample"), |writer| {
            maps::bitwig(writer, name, zones, cancel)
        })?;
    }
    Ok(())
}

fn checkpoint(cancel: &AtomicBool) -> io::Result<()> {
    if cancel.load(Ordering::Relaxed) {
        return Err(io::Error::other("Export cancelled"));
    }
    Ok(())
}

pub(super) struct Zone<'a> {
    pub(super) take: &'a Take,
    pub(super) keys: [u8; 2],
    pub(super) velocities: [u8; 2],
}
impl Zone<'_> {
    pub(super) fn filename(&self) -> String {
        format!("n{:03}-v{:03}.wav", self.take.key, self.take.velocity)
    }
    fn frames(&self) -> &[[f32; 2]] {
        &self.take.audio[self.take.start..self.take.end]
    }
    fn release(&self) -> f32 {
        let frames = self.take.sustain.map_or(0, |(_, e)| self.take.end - e);
        (frames as f32 / self.take.rate as f32).clamp(0.25, 30.)
    }
    fn sustain(&self) -> Option<(u32, u32)> {
        self.take
            .sustain
            .map(|(s, e)| ((s - self.take.start) as u32, (e - self.take.start) as u32))
    }
}

fn validate(take: &Take, keys: std::ops::RangeInclusive<u8>) -> Result<(), String> {
    if !keys.contains(&take.key) || !(1..=127).contains(&take.velocity) {
        return Err(format!(
            "Note {} or velocity {} outside the capture range",
            take.key, take.velocity
        ));
    }
    if !(400..=768_000).contains(&take.rate) {
        return Err(format!("Invalid sample rate {} Hz", take.rate));
    }
    if take.start >= take.end || take.end > take.audio.len() {
        return Err(format!("Invalid trim for note {}", take.key));
    }
    if (take.end - take.start) as u64 > (u64::from(u32::MAX) - 128) / 6 {
        return Err("Sample exceeds the RIFF file size limit".into());
    }
    if let Some((s, e)) = take.sustain
        && !(take.start <= s && s < e && e <= take.end)
    {
        return Err(format!(
            "Loop is empty or outside the trim for note {}",
            take.key
        ));
    }
    Ok(())
}

// The nearest measured root owns a note, with midpoint ties going to the
// lower root. Compute velocity splits independently for each root.
pub(super) fn partitions(points: &[u8], low: u8, high: u8) -> impl Iterator<Item = [u8; 2]> + '_ {
    let mut start = low;
    points.iter().enumerate().map(move |(i, &v)| {
        let end = points.get(i + 1).map_or(high, |&next| v.midpoint(next));
        let region = [start, end];
        start = end + 1;
        region
    })
}
pub(super) fn mappings(takes: &[Take], low: u8, high: u8) -> Result<Vec<Zone<'_>>, String> {
    if takes.is_empty() {
        return Err("Record a sample before exporting".into());
    }
    if low > high || high > 127 {
        return Err("Invalid MIDI key range".into());
    }
    let mut roots = BTreeMap::<u8, BTreeMap<u8, &Take>>::new();
    for t in takes {
        validate(t, low..=high)?;
        if roots
            .entry(t.key)
            .or_default()
            .insert(t.velocity, t)
            .is_some()
        {
            return Err(format!(
                "Duplicate note {} at velocity {}",
                t.key, t.velocity
            ));
        }
    }
    let keys: Vec<_> = roots.keys().copied().collect();
    let mut zones = Vec::with_capacity(takes.len());
    for (takes, keys) in roots.into_values().zip(partitions(&keys, low, high)) {
        let velocities: Vec<_> = takes.keys().copied().collect();
        for (take, velocities) in takes.into_values().zip(partitions(&velocities, 1, 127)) {
            zones.push(Zone {
                take,
                keys,
                velocities,
            });
        }
    }
    Ok(zones)
}

// Both encapsulations use signed, little-endian, full-scale integer PCM.
fn pcm(v: f32, scale: f32) -> io::Result<i32> {
    if !v.is_finite() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Recording contains non-finite samples",
        ));
    }
    Ok((v * scale).round().clamp(-scale, scale - 1.) as i32)
}

fn riff_chunk(out: &mut impl Write, tag: &[u8; 4], data: &[u8]) -> io::Result<()> {
    out.write_all(tag)?;
    out.write_all(&(data.len() as u32).to_le_bytes())?;
    out.write_all(data)?;
    if data.len() % 2 == 1 {
        out.write_all(&[0])?;
    }
    Ok(())
}
#[cfg(test)]
mod tests;
