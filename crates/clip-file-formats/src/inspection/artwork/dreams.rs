//! Recover verified embedded pictures in Valkyrie blocks without interpreting
//! the animation timeline. Saved images may be older revisions or source media.
use super::{AtomicBool, Drawing, File, Inspection};
use std::{os::unix::fs::FileExt, sync::atomic::Ordering};

const BLOCK: usize = 65536;
const MAGIC: &[u8; 8] = b"Valkyrie";
static PNG: std::sync::LazyLock<regex::bytes::Regex> =
    std::sync::LazyLock::new(|| regex::bytes::Regex::new(r"(?-u:\x89PNG\r\n\x1a\n)").unwrap());

fn png_end(data: &[u8]) -> Option<usize> {
    if data.get(8..16)? != b"\0\0\0\rIHDR" {
        return None;
    }
    let mut pos = 8usize;
    for _ in 0..4096 {
        let len = u32::from_be_bytes(*data.get(pos..)?.first_chunk()?) as usize;
        let end = (pos + 8).checked_add(len)?;
        let chunk = data.get(pos + 4..end)?;
        let checksum = data.get(end..)?.first_chunk::<4>()?;
        if crc32fast::hash(chunk).to_be_bytes() != *checksum {
            return None;
        }
        pos = end + 4;
        if &chunk[..4] == b"IEND" {
            return (len == 0).then_some(pos);
        }
    }
    None
}

// A record boundary may interrupt any PNG chunk. Accept a proposed record
// header width only if every CRC through IEND survives the join.
fn recover(data: &[u8], offset: usize, budget: &mut usize) -> Option<Vec<u8>> {
    let raw = &data[offset..data.len().min(offset + (4 << 20))];
    if let Some(end) = png_end(raw) {
        return Some(raw[..end].to_vec());
    }
    let boundary = (offset / BLOCK + 1) * BLOCK;
    let blocks: Vec<_> = data
        .get(boundary..)?
        .chunks(BLOCK)
        .take(16)
        .take_while(|b| b.starts_with(MAGIC))
        .collect();
    if blocks.is_empty() {
        return None;
    }
    let cost = boundary - offset + blocks.len() * BLOCK;
    let mut joined = Vec::with_capacity(cost);
    for skip in (8..=256).step_by(4) {
        *budget = budget.checked_sub(cost)?;
        joined.clear();
        joined.extend_from_slice(&data[offset..boundary]);
        for block in &blocks {
            joined.extend_from_slice(block.get(skip..).unwrap_or_default());
        }
        if let Some(end) = png_end(&joined) {
            joined.truncate(end);
            return Some(joined);
        }
    }
    None
}

#[derive(Default)]
struct Pictures {
    seen: Vec<Vec<u8>>,
    budget: usize,
}

impl Pictures {
    fn scan(
        &mut self,
        doc: &mut Drawing,
        data: &[u8],
        start: u64,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        for hit in PNG.find_iter(data).take(32) {
            if self.seen.len() >= 6 {
                break;
            }
            if cancel.load(Ordering::Relaxed) {
                return Err("Dreams preview cancelled".into());
            }
            let offset = hit.start();
            if let Some(png) = recover(data, offset, &mut self.budget)
                && !self.seen.contains(&png)
            {
                self.add(doc, png, start + offset as u64)?;
            }
        }
        Ok(())
    }

    fn add(&mut self, doc: &mut Drawing, png: Vec<u8>, offset: u64) -> Result<(), String> {
        // png_end has already checked the 13-byte IHDR.
        let width = u32::from_be_bytes(png[16..20].try_into().unwrap());
        let height = u32::from_be_bytes(png[20..24].try_into().unwrap());
        if width.min(height) > 0 && width.max(height) <= 8192 && width * height <= 16_000_000 {
            let label = format!("Image {}", self.seen.len() + 1);
            let page = doc.page(&label)?;
            doc.row(
                label,
                format!("{width} × {height}"),
                format!("Embedded PNG at byte {offset}"),
                Some(page),
            );
            doc.preview(page, &png);
            self.seen.push(png);
        }
        Ok(())
    }
}

pub fn dreams_blocks(file: &File, size: u64) -> Result<u64, String> {
    let magic = |offset| {
        let mut buf = [0; 8];
        file.read_exact_at(&mut buf, offset).is_ok() && &buf == MAGIC
    };
    if size < 32 || !magic(0) || (size > BLOCK as u64 && !magic(BLOCK as u64)) {
        return Err("Expected a Procreate Dreams Valkyrie document".into());
    }
    Ok(size.div_ceil(BLOCK as u64))
}

pub(super) fn read(file: &File, cancel: &AtomicBool) -> Result<Inspection, String> {
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    let blocks = dreams_blocks(file, size)?;
    let mut doc = Drawing::new("Procreate Dreams");
    doc.report.limited = true;
    doc.row(
        "Document",
        "Valkyrie",
        format!("{size} bytes · {blocks} blocks"),
        None,
    );
    doc.row("Coverage","Embedded images only","The movie timeline and layers are unavailable. Saved images may be earlier versions or source media.",None);
    let mut pictures = Pictures {
        budget: 96 << 20,
        ..Default::default()
    };
    const SPAN: u64 = (256 * BLOCK) as u64;
    let end = blocks.saturating_sub(256) * BLOCK as u64;
    for start in [0, SPAN.max(end)].into_iter().filter(|&n| n < size) {
        if cancel.load(Ordering::Relaxed) {
            return Err("Dreams preview cancelled".into());
        }
        let mut data = vec![0; SPAN.min(size - start) as usize];
        file.read_exact_at(&mut data, start)
            .map_err(|e| e.to_string())?;
        pictures.scan(&mut doc, &data, start, cancel)?;
    }
    let count = pictures.seen.len();
    doc.report.summary = format!("Valkyrie · {size} bytes · embedded images found {count}");
    if count == 0 {
        doc.row(
            "Preview unavailable",
            "No verified PNG",
            "Checked up to 16 MiB at either end of the document.",
            None,
        );
    }
    doc.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joining_blocks_requires_valid_crc_and_bounded_retries() {
        let mut bytes = std::io::Cursor::new(vec![]);
        image::RgbaImage::new(2, 3)
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        let png = bytes.into_inner();
        let mut blocks = vec![0; BLOCK - 23];
        blocks.extend(&png[..23]);
        blocks.extend(MAGIC);
        blocks.extend([0; 12]);
        blocks.extend(&png[23..]);
        assert!(recover(&blocks, BLOCK - 23, &mut 0).is_none());
        assert_eq!(recover(&blocks, BLOCK - 23, &mut (8 << 20)), Some(png));
        blocks.pop();
        assert!(recover(&blocks, BLOCK - 23, &mut (8 << 20)).is_none());
    }
}
