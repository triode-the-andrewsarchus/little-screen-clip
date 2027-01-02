//! Virtual disks. Read allocation metadata and a small contiguous prefix of
//! plain guest sectors through the retained file. Paths in an image are labels.
mod partitions;
mod qcow2;
mod vdi;
mod vmdk;

#[cfg(test)]
mod tests;

use super::{AtomicBool, File, Inspection, Ordering, Report, storage::Geometry};
use little_clip_core::file_inventory::format_size;
use std::os::unix::fs::FileExt;

type Result<T> = std::result::Result<T, String>;
const SECTOR: u64 = 512;
const PREFIX: u64 = 64 << 10;
// One map shared by allocation runs and partition entries (at least 128 bytes per GPT entry).
const MAX_RUNS: usize = 8192 - PREFIX as usize / 128;

pub(super) fn geometry(
    file: &File,
    ext: &str,
    cancel: &AtomicBool,
) -> Result<super::storage::Geometry> {
    let mut disk = Disk::open(file, cancel)?;
    let info = match ext {
        "vdi" => vdi::geometry(&mut disk)?,
        "qcow2" => qcow2::geometry(&mut disk)?,
        _ => vmdk::geometry(&mut disk)?,
    };
    if info.capacity == 0 {
        return Err("Invalid disk capacity".into());
    }
    Ok(info)
}

/// Reuse the same validated MBR/GPT entries as the interactive disk map.
pub(super) fn partitions(
    prefix: &[u8],
    size: u64,
    info: &mut Geometry,
) -> Vec<super::storage::Region> {
    let mut report = Report::default();
    report.map_size(size, "bytes");
    let flags = partitions::inspect(prefix, size, &mut report);
    let ranges = report.storage.map.map_or_else(Vec::new, |m| m.ranges);
    if !ranges.is_empty() {
        info.partitions = Some(ranges.len());
        info.partition_table = flags.table;
        info.bootable = Some(flags.active || flags.efi);
        info.efi_partition = Some(flags.efi);
    }
    ranges
}

pub(super) fn read(file: &File, ext: &str, cancel: &AtomicBool) -> Result<Inspection> {
    let mut disk = Disk::open(file, cancel)?;
    let mut report = Report::default();
    let map = match ext {
        "vdi" => vdi::read(&mut disk, &mut report)?,
        "vmdk" => vmdk::read(&mut disk, &mut report)?,
        "qcow2" => qcow2::read(&mut disk, &mut report)?,
        _ => return Err("Unknown virtual disk".into()),
    };
    map.publish(&disk, &mut report)?;
    Ok(Inspection {
        report,
        image: None,
    })
}

struct Disk<'a> {
    file: &'a File,
    cancel: &'a AtomicBool,
    length: u64,
    budget: u64,
    reads: usize,
}

impl<'a> Disk<'a> {
    fn open(file: &'a File, cancel: &'a AtomicBool) -> Result<Self> {
        Ok(Self {
            file,
            cancel,
            length: file.metadata().map_err(|e| e.to_string())?.len(),
            budget: 24 << 20,
            reads: 8192,
        })
    }

    fn check(&self) -> Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err("Virtual disk inspection cancelled".into());
        }
        Ok(())
    }

    fn fits(&self, offset: u64, size: u64) -> Result<()> {
        if offset.checked_add(size).is_none_or(|end| end > self.length) {
            return Err("Virtual disk record outside the image".into());
        }
        Ok(())
    }

    fn fetch(&mut self, offset: u64, size: u64) -> Result<Vec<u8>> {
        self.check()?;
        self.fits(offset, size)?;
        if !self.can_scan(size) {
            return Err("Virtual disk metadata limit exceeded".into());
        }
        self.reads -= 1;
        self.budget -= size;
        let mut bytes = vec![0; size as usize];
        self.file
            .read_exact_at(&mut bytes, offset)
            .map_err(|e| e.to_string())?;
        Ok(bytes)
    }

    fn can_scan(&self, size: u64) -> bool {
        self.budget >= size && self.reads != 0
    }
}

/// Uncompressed CHD v5 maps have a big-endian block index per hunk.
/// Zero references the parent (or implicit zeroes in a standalone image).
pub(super) fn chd_map(
    file: &File,
    cancel: &AtomicBool,
    report: &mut Report,
    bytes: u64,
    hunk: u64,
    table: u64,
    parent: bool,
) -> Result<()> {
    let mut disk = Disk::open(file, cancel)?;
    let mut map = Allocation::new(bytes)?;
    let count = bytes.div_ceil(hunk).min(1 << 20);
    let indices = disk.fetch(table, count * 4)?;
    for entry in indices.as_chunks::<4>().0 {
        if !map.scanning() {
            break;
        }
        let block = u64::from(u32::from_be_bytes(*entry));
        if block == 0 {
            map.push(hunk, if parent { "Backing" } else { "Zero" });
        } else {
            map.plain(&mut disk, block * hunk, hunk)?;
        }
    }
    map.publish(&disk, report)
}

// These offsets are constants inside fixed-size records checked at admission.
fn le32(record: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(record[at..at + 4].try_into().unwrap())
}

fn le64(record: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(record[at..at + 8].try_into().unwrap())
}

fn sectors(n: u64) -> Result<u64> {
    n.checked_mul(SECTOR)
        .ok_or_else(|| "Sector count overflow".into())
}

fn text(raw: &[u8]) -> String {
    let data = raw.split(|b| *b == 0).next().unwrap_or_default();
    String::from_utf8_lossy(data).trim().to_string()
}

struct Run {
    start: u64,
    end: u64,
    kind: &'static str,
    row: Option<usize>,
}

#[derive(Default)]
struct Allocation {
    size: u64,
    cursor: u64,
    mapped: u64,
    runs: Vec<Run>,
    prefix: Vec<u8>,
}

impl Allocation {
    fn new(size: u64) -> Result<Self> {
        if size == 0 || size > i64::MAX as u64 {
            return Err("Invalid virtual capacity".into());
        }
        Ok(Self {
            size,
            ..Self::default()
        })
    }

    /// Reserve the last entry for an explicit uninspected remainder.
    fn scanning(&self) -> bool {
        self.cursor < self.size && self.runs.len() + 1 < MAX_RUNS
    }

    fn push(&mut self, bytes: u64, kind: &'static str) {
        let end = self.cursor.saturating_add(bytes).min(self.size);
        if end == self.cursor {
            return;
        }
        // Explicit zeroes and holes without a parent can complete a sparse
        // GPT array. Never synthesize bytes for an unavailable backing file.
        if self.cursor < PREFIX
            && self.cursor == self.prefix.len() as u64
            && matches!(kind, "Zero" | "Unmapped")
        {
            self.prefix.resize(end.min(PREFIX) as usize, 0);
        }
        if matches!(kind, "Allocated" | "Compressed") {
            self.mapped += end - self.cursor;
        }
        if let Some(last) = self.runs.last_mut().filter(|r| r.kind == kind) {
            last.end = end;
        } else {
            self.runs.push(Run {
                start: self.cursor,
                end,
                kind,
                row: None,
            });
        }
        self.cursor = end;
    }

    fn plain(&mut self, disk: &mut Disk<'_>, offset: u64, bytes: u64) -> Result<()> {
        let count = bytes.min(self.size - self.cursor);
        disk.fits(offset, count)?;
        if self.cursor < PREFIX && self.cursor == self.prefix.len() as u64 {
            let len = count.min(PREFIX - self.cursor);
            if disk.can_scan(len) {
                self.prefix.extend(disk.fetch(offset, len)?);
            }
        }
        self.push(count, "Allocated");
        Ok(())
    }

    fn publish(mut self, disk: &Disk<'_>, report: &mut Report) -> Result<()> {
        disk.check()?;
        let size = format_size(self.size);
        let length = format_size(disk.length);
        report.row("Virtual capacity", &size, format!("{} bytes", self.size));
        report.row(
            "Container length",
            &length,
            format!(
                "{} bytes · file length including metadata and holes",
                disk.length
            ),
        );
        let partial = self.cursor < self.size;
        if partial {
            report.limited = true;
            self.push(self.size - self.cursor, "Uninspected");
        }
        let coverage = if partial { " in scanned ranges" } else { "" };
        let mapped = format_size(self.mapped);
        report.summary = format!("{size} virtual · {length} file");
        if self
            .runs
            .iter()
            .any(|r| matches!(r.kind, "Allocated" | "Compressed" | "Unmapped" | "Backing"))
        {
            report.summary += &format!(" · {mapped} mapped{coverage}");
            report.row("Mapped data", mapped, format!("{} guest bytes{coverage}. These are mapped guest ranges. Filesystem usage may differ.", self.mapped));
        }
        report.map_size(self.size, "bytes");
        partitions::inspect(&self.prefix, self.size, report);
        for Run {
            start,
            end,
            kind,
            row,
        } in self.runs
        {
            disk.check()?;
            if let Some(row) = row {
                report.map_range(start, end, row, kind);
                continue;
            }
            let row = report.rows.len();
            let value = format!("{} · {}", format_size(start), format_size(end - start));
            if !report.row(
                kind,
                value,
                format!("Guest byte range {start}..{end} · {} bytes", end - start),
            ) {
                break;
            }
            report.map_range(start, end, row, kind);
        }
        Ok(())
    }
}
