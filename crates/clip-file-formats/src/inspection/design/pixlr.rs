//! Legacy Pixlr PXD is one zlib stream of big-endian layer records and ARGB.
use super::super::{AtomicBool, File, ImageThumbnail, Inspection, Ordering, Report, artwork};
use flate2::{Decompress, FlushDecompress, Status};

type Result<T> = std::result::Result<T, String>;
fn word(buf: &[u8], at: usize) -> Result<u32> {
    let data = buf
        .get(at..)
        .and_then(|s| s.first_chunk())
        .ok_or("Truncated Pixlr word")?;
    Ok(u32::from_be_bytes(*data))
}

fn decompress(file: &mut File, cancel: &AtomicBool) -> Result<Vec<u8>> {
    let input = super::super::bytes(file, 64 << 20)?;
    let mut decoder = Decompress::new(true);
    let mut raw = Vec::new();
    let mut buffer = [0; 65536];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled Pixlr preview".into());
        }
        let (start, written) = (decoder.total_in() as usize, decoder.total_out());
        let status = decoder
            .decompress(&input[start..], &mut buffer, FlushDecompress::None)
            .map_err(|e| e.to_string())?;
        let n = (decoder.total_out() - written) as usize;
        if raw.len() + n > 128 << 20 {
            return Err("Pixlr stream exceeds 128 MiB".into());
        }
        raw.extend_from_slice(&buffer[..n]);
        let end = decoder.total_in() as usize;
        if status == Status::StreamEnd {
            if end != input.len() {
                return Err("Trailing bytes after Pixlr stream".into());
            }
            return Ok(raw);
        }
        if start == end && n == 0 {
            return Err("Incomplete Pixlr stream".into());
        }
    }
}

pub(super) fn inventory(file: &mut File) -> Result<little_clip_core::image_document::Inventory> {
    use std::io::Read;
    let mut bytes = [0; 14];
    flate2::read::ZlibDecoder::new(file.take(65536))
        .read_exact(&mut bytes)
        .map_err(|e| e.to_string())?;
    let h = Header::parse(&bytes)?;
    Ok(little_clip_core::image_document::Inventory {
        dimensions: Some((h.w, h.hgt)),
        layers: Some(h.count.into()),
        ..Default::default()
    })
}

pub(super) fn read(file: &mut File, cancel: &AtomicBool) -> Result<Inspection> {
    let raw = decompress(file, cancel)?;
    let Header {
        version,
        mode,
        w,
        hgt,
        count,
    } = Header::parse(&raw)?;
    let mut report = Report::new("Pixlr");
    report.summary = format!(
        "{w} × {hgt} px · {count} layer{}",
        if count == 1 { "" } else { "s" }
    );
    report.row(
        "Canvas",
        report.summary.clone(),
        format!("PXD v{version} · color mode {mode}"),
    );
    let cursor = layers(
        &mut report,
        &raw,
        if version == 3 { 18 } else { 14 },
        count,
        cancel,
    )?;
    let image = if cursor == raw.len() || mode != 0 {
        None
    } else {
        let offset = if version == 3 {
            word(&raw, 14)? as usize
        } else {
            cursor + 4
        };
        if version != 3 && word(&raw, cursor)? as usize + offset != raw.len() {
            return Err("Incorrect Pixlr composite size".into());
        }
        composite(raw, cursor, offset, w, hgt)
    };
    if image.is_none() {
        report.summary.push_str(" · No saved preview available");
        report.limited = true;
    }
    Ok(artwork::single(report, "Canvas", image))
}

fn layers(
    report: &mut Report,
    raw: &[u8],
    mut cursor: usize,
    count: u16,
    cancel: &AtomicBool,
) -> Result<usize> {
    for index in 1..=count {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled Pixlr preview".into());
        }
        let len = word(raw, cursor)? as usize;
        cursor += 4;
        let record = raw
            .get(cursor..)
            .and_then(|r| r.get(..len))
            .ok_or("Truncated Pixlr layer")?;
        layer(report, index, record)?;
        cursor += len;
    }
    Ok(cursor)
}

fn layer(report: &mut Report, index: u16, data: &[u8]) -> Result<()> {
    let len = u16::from_be_bytes(*data.first_chunk().ok_or("Missing Pixlr name length")?) as usize;
    let info = data
        .get(2 + len..)
        .and_then(|s| s.first_chunk::<20>())
        .ok_or("Missing Pixlr layer properties")?;
    let name = String::from_utf8_lossy(&data[2..2 + len]);
    let kind = match info[0] {
        0 => "Bitmap",
        1 => "Text",
        2 => "Shape",
        _ => "Layer",
    };
    let label = if info[18] == 0 {
        format!("{kind} · hidden")
    } else {
        kind.into()
    };
    let (x, y) = (word(info, 1)? as i32, word(info, 5)? as i32);
    let (w, h) = (word(info, 9)?, word(info, 13)?);
    let detail = format!(
        "Position {x}, {y} · {w} × {h} px\nOpacity {}% · blend mode {}",
        info[17], info[19]
    );
    report.row(
        if name.is_empty() {
            format!("Layer {index}")
        } else {
            name.into_owned()
        },
        label,
        detail,
    );
    Ok(())
}

fn composite(
    mut raw: Vec<u8>,
    cursor: usize,
    offset: usize,
    w: u32,
    h: u32,
) -> Option<ImageThumbnail> {
    if offset < cursor || raw.len().checked_sub(offset)? as u64 != u64::from(w) * u64::from(h) * 4 {
        return None;
    }
    raw.drain(..offset);
    for pixel in raw.as_chunks_mut::<4>().0 {
        pixel.rotate_left(1);
    }
    let image = image::RgbaImage::from_raw(w, h, raw)?;
    Some(super::super::special_raster::thumbnail(image, false))
}

struct Header {
    version: u16,
    mode: u16,
    w: u32,
    hgt: u32,
    count: u16,
}
impl Header {
    fn parse(raw: &[u8]) -> Result<Self> {
        let h = raw.first_chunk::<14>().ok_or("Short Pixlr header")?;
        let version = u16::from_be_bytes([h[0], h[1]]);
        let mode = u16::from_be_bytes([h[2], h[3]]);
        let (w, hgt) = (word(h, 4)?, word(h, 8)?);
        let count = u16::from_be_bytes([h[12], h[13]]);
        if !(1..=3).contains(&version)
            || mode > 2
            || w.min(hgt) == 0
            || w.max(hgt) > 32768
            || !(1..=8192).contains(&count)
        {
            return Err("Unsupported Pixlr header".into());
        }
        Ok(Self {
            version,
            mode,
            w,
            hgt,
            count,
        })
    }
}
