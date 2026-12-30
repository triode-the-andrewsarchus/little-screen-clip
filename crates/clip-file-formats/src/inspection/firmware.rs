//! Passive decoding of firmware into sparse, absolute byte addresses.
mod records;
#[cfg(test)]
mod tests;
mod uf2;

use super::{AtomicBool, File, FileSource, Inspection, Ordering, Report};
use std::{fmt::Write, os::unix::fs::FileExt};

type Result<T> = std::result::Result<T, String>;
const MAX_FILE: u64 = 32 << 20;
const PAGE: usize = 512;

/// A contiguous sequence of loaded bytes starting at an absolute address.
#[derive(Debug, PartialEq, Eq)]
pub struct Segment {
    pub address: u64,
    pub bytes: Vec<u8>,
}

impl Segment {
    fn end(&self) -> u64 {
        self.address + self.bytes.len() as u64
    }
}

/// One target's memory, with adjacent bytes merged in ascending address order.
///
/// Gaps have no specified value. An entry point can be outside the saved ranges.
#[derive(Default, Debug)]
pub struct Image {
    pub segments: Vec<Segment>,
    pub entry: Option<u64>,
    pub family: Option<u32>,
    records: usize,
    repeated: usize,
    notes: Vec<(&'static str, String)>,
    unchecked: bool,
}

impl Image {
    // Coalesce sequential records as they arrive to bound allocation overhead.
    fn append(&mut self, address: u64, bytes: &[u8]) -> Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        if let Some(last) = self.segments.last_mut()
            && last.end() == address
        {
            last.bytes.extend_from_slice(bytes);
        } else {
            if self.segments.len() >= 131_072 {
                return Err("Too many discontiguous firmware records".into());
            }
            self.segments.push(Segment {
                address,
                bytes: bytes.to_vec(),
            });
        }
        Ok(())
    }

    fn normalize(&mut self, cancel: &AtomicBool) -> Result<()> {
        if self.segments.is_empty() {
            return Err("No firmware data for the target address space".into());
        }
        let mut records = std::mem::take(&mut self.segments);
        records.sort_unstable_by_key(|segment| segment.address);
        for record in records {
            check(cancel)?;
            if let Some(last) = self.segments.last_mut()
                && record.address <= last.end()
            {
                let offset = (record.address - last.address) as usize;
                let shared = record.bytes.len().min(last.bytes.len() - offset);
                if let Some(index) = last.bytes[offset..]
                    .iter()
                    .zip(&record.bytes)
                    .position(|(a, b)| a != b)
                {
                    return Err(format!(
                        "Conflicting firmware data at 0x{:08X}",
                        record.address + index as u64
                    ));
                }
                self.repeated += shared;
                last.bytes.extend_from_slice(&record.bytes[shared..]);
            } else {
                self.segments.push(record);
            }
        }
        Ok(())
    }
}

fn check(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Firmware inspection cancelled".into());
    }
    Ok(())
}

fn load(file: &mut File, ext: &str, cancel: &AtomicBool) -> Result<Vec<Image>> {
    check(cancel)?;
    let source = FileSource::capture_file(file)?;
    if source.observed_size() > MAX_FILE {
        return Err("Firmware exceeds the 32 MiB inspection limit".into());
    }
    let mut data = vec![0; source.observed_size() as usize];
    const CHUNK: usize = 64 << 10;
    for (index, chunk) in data.chunks_mut(CHUNK).enumerate() {
        check(cancel)?;
        file.read_exact_at(chunk, (index * CHUNK) as u64)
            .map_err(|e| e.to_string())?;
    }
    let images = match ext {
        "hex" | "srec" | "s19" | "s28" | "s37" => {
            vec![records::decode(&data, ext == "hex", cancel)?]
        }
        "uf2" => uf2::decode(&data, cancel)?,
        _ => return Err("Unknown firmware format".into()),
    };
    check(cancel)?;
    source.check_file(file)?;
    Ok(images)
}

/// Decodes one complete target for comparison from a retained ordinary file.
///
/// # Errors
/// Rejects invalid, incomplete or oversized inputs, ambiguous targets, unverifiable
/// checksums, a changed source, and cancellation.
pub fn parse(file: &mut File, ext: &str, cancel: &AtomicBool) -> Result<Image> {
    let mut images = load(file, ext, cancel)?;
    if images.len() != 1 {
        return Err("UF2 has multiple target families. Compare single-target images.".into());
    }
    let image = images.pop().unwrap();
    if image.unchecked {
        return Err("UF2 checksum covers data unavailable for comparison".into());
    }
    Ok(image)
}

pub(super) fn read(file: &mut File, ext: &str, cancel: &AtomicBool) -> Result<Inspection> {
    let images = load(file, ext, cancel)?;
    let report = if let [image] = &images[..] {
        inspect(image, ext)
    } else {
        // Families can occupy the same addresses. Keep their inventories separate.
        let mut report = Report::new("UF2 firmware");
        report.summary = format!("{} target families · separate address spaces", images.len());
        for image in &images {
            inventory(&mut report, image, false);
        }
        report
    };
    Ok(Inspection {
        report,
        image: None,
    })
}

/// Builds a bounded memory map and hex previews for the decoded image.
pub fn inspect(image: &Image, ext: &str) -> Report {
    let title = match ext {
        "hex" => "Intel HEX firmware",
        "uf2" => "UF2 firmware",
        _ => "Motorola S-record firmware",
    };
    let mut report = Report::new(title);
    let Some(last) = image.segments.last() else {
        return report;
    };
    let bytes: usize = image.segments.iter().map(|s| s.bytes.len()).sum();
    let holes = last.end() - image.segments[0].address - bytes as u64;
    let unit = if ext == "uf2" { "block" } else { "record" };
    let plural = if image.records == 1 { "" } else { "s" };
    report.summary = format!(
        "{bytes} B mapped · {} {unit}{plural} · {holes} B in gaps",
        image.records
    );
    report.map_size(last.end(), "address");
    inventory(&mut report, image, true);
    for segment in &image.segments {
        for (index, bytes) in segment.bytes.chunks(PAGE).enumerate().skip(1) {
            let address = segment.address + (index * PAGE) as u64;
            if !report.row(
                format!("0x{address:08X}"),
                format!("{} B · continued", bytes.len()),
                dump(address, bytes),
            ) {
                return report;
            }
        }
    }
    report
}

fn inventory(report: &mut Report, image: &Image, map: bool) {
    let family = image.family.map(|id| format!("0x{id:08X}"));
    if image.family.is_some() || !map {
        report.row(
            "UF2 family",
            family.as_deref().unwrap_or("Unspecified"),
            format!("Block count · {}", image.records),
        );
    }
    for (name, value) in &image.notes {
        report.row(*name, value, "");
    }
    if let Some(entry) = image.entry {
        report.row(
            "Entry point",
            format!("0x{entry:08X}"),
            "Declared start address",
        );
    }
    if image.repeated > 0 {
        report.row(
            "Overlapping data",
            format!("{} B repeated", image.repeated),
            "All repeated bytes agree",
        );
    }
    for segment in &image.segments {
        let start = segment.address;
        let end = segment.end();
        let row = report.rows.len();
        let mut value = format!("{} B", segment.bytes.len());
        if !map {
            value += &format!(" · {}", family.as_deref().unwrap_or("Unspecified family"));
        }
        if !report.row(
            format!("0x{start:08X}–0x{:08X}", end - 1),
            value,
            dump(start, &segment.bytes),
        ) {
            break;
        }
        if map {
            report.map_range(start, end, row, "Data");
        }
    }
}

fn dump(address: u64, bytes: &[u8]) -> String {
    let mut detail = String::new();
    for (index, line) in bytes[..bytes.len().min(PAGE)].chunks(16).enumerate() {
        let _ = write!(detail, "{:08X}  ", address + (index * 16) as u64);
        for byte in line {
            let _ = write!(detail, "{byte:02X} ");
        }
        for _ in line.len()..16 {
            detail.push_str("   ");
        }
        detail.push(' ');
        for &byte in line {
            detail.push(if (32..127).contains(&byte) {
                byte as char
            } else {
                '.'
            });
        }
        detail.push('\n');
    }
    if bytes.len() > PAGE {
        detail.push_str("… first 512 bytes");
    }
    detail
}
