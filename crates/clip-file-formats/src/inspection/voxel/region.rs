//! Legacy McRegion occupancy and timestamps. Only inspect the first few
//! populated chunks to recover the region origin without depending on a name.
use super::*;
use chrono::DateTime;
use image::{Rgba, RgbaImage};
use little_clip_core::ImageThumbnail;
use std::io::{Seek, SeekFrom};

const SECTOR: usize = 4096;

fn location(b: [u8; 4], length: u64) -> Result<(u64, usize), String> {
    let start = u32::from_be_bytes([0, b[0], b[1], b[2]]) as u64 * SECTOR as u64;
    let size = usize::from(b[3]) * SECTOR;
    if start < 8192 || size == 0 || start + size as u64 > length {
        return Err("McRegion chunk outside file".into());
    }
    Ok((start, size))
}

pub(super) fn chunks(file: &mut File) -> Result<usize, String> {
    let length = file.metadata().map_err(|e| e.to_string())?.len();
    let mut header = [0; 2 * SECTOR];
    file.read_exact(&mut header).map_err(|e| e.to_string())?;
    let mut chunks = 0;
    for &b in header[..SECTOR].as_chunks::<4>().0 {
        if b != [0; 4] {
            location(b, length)?;
            chunks += 1
        }
    }
    Ok(chunks)
}

pub(super) fn read(file: &mut File, cancel: &AtomicBool) -> Result<Inspection, String> {
    let length = file.metadata().map_err(|e| e.to_string())?.len();
    let mut header = [0; SECTOR * 2];
    file.read_exact(&mut header)
        .map_err(|_| "Truncated McRegion header")?;
    let (locations, times) = header.split_at(SECTOR);
    let mut entries = Vec::new();
    let mut region = None;
    for (slot, &b) in locations.as_chunks::<4>().0.iter().enumerate() {
        check(cancel)?;
        if b == [0; 4] {
            continue;
        }
        let (start, size) = location(b, length)?;
        let local = [(slot % 32) as i32, (slot / 32) as i32];
        if entries.len() < 3 && region.is_none() {
            region = coordinates(file, start, size, local, cancel);
        }
        let updated = u32::from_be_bytes(times[slot * 4..slot * 4 + 4].try_into().unwrap());
        entries.push((local, start, size, updated));
    }
    Ok(overview(region, entries))
}

fn overview(region: Option<[i32; 2]>, entries: Vec<([i32; 2], u64, usize, u32)>) -> Inspection {
    let mut report = Report::new("Minecraft · McRegion");
    let name = region.map_or_else(
        || "Region unknown · local coordinates".into(),
        |[x, z]| format!("Region {x}, {z}"),
    );
    report.summary = format!("{name} · {} / 1024 chunks", entries.len());
    let mut map = RgbaImage::from_pixel(256, 256, Rgba([44, 51, 65, 255]));
    for ([x, z], start, size, time) in entries {
        let [cx, cz] = region.map_or([x, z], |[rx, rz]| [rx * 32 + x, rz * 32 + z]);
        let date = if time == 0 {
            "Unknown modification time".into()
        } else {
            DateTime::from_timestamp(time.into(), 0)
                .unwrap()
                .to_rfc3339()
        };
        report.row(
            format!("Chunk {cx}, {cz}"),
            &date,
            format!("{name}\nLocal X {x} · Z {z}\n{date}\nOffset {start} · {size} allocated bytes"),
        );
        for dx in 0..7 {
            for dz in 0..7 {
                map.put_pixel(
                    x as u32 * 8 + dx,
                    z as u32 * 8 + dz,
                    Rgba([92, 196, 150, 255]),
                );
            }
        }
    }
    if report.rows.is_empty() {
        report.row("Empty region", "No allocated chunks", "");
    }
    Inspection {
        report,
        image: Some(ImageThumbnail::from_rgba(map)),
    }
}

fn coordinates(
    file: &mut File,
    start: u64,
    size: usize,
    local: [i32; 2],
    cancel: &AtomicBool,
) -> Option<[i32; 2]> {
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut prefix = [0; 5];
    file.read_exact(&mut prefix).ok()?;
    let len = u32::from_be_bytes(prefix[..4].try_into().ok()?) as usize;
    if len < 2 || len > size - 4 || !matches!(prefix[4], 1..=3) {
        return None;
    }
    let mut payload = vec![0; len - 1];
    file.read_exact(&mut payload).ok()?;
    let bytes = nbt::decode(&payload, 2 << 20, cancel).ok()?;
    let root = nbt::parse(&bytes, cancel).ok()?;
    let level = root.get("Level").unwrap_or(&root);
    let position = [
        level.get("xPos")?.number().ok()?,
        level.get("zPos")?.number().ok()?,
    ];
    (position.map(|v| v.rem_euclid(32)) == local).then(|| position.map(|v| v.div_euclid(32)))
}
