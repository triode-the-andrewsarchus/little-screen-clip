//! VMware sparse extents and disk descriptors.
//! https://github.com/qemu/qemu/blob/master/block/vmdk.c
use super::*;

const MAX_DESCRIPTOR: u64 = 1 << 20;

pub(super) fn geometry(disk: &mut Disk<'_>) -> Result<(String, u64, u64)> {
    let h = disk.fetch(0, disk.length.min(SECTOR))?;
    if h.starts_with(b"COWD") && h.len() >= 512 {
        return Ok((
            "VMFS sparse".into(),
            sectors(le32(&h, 12).into())?,
            sectors(le32(&h, 16).into())?,
        ));
    }
    let mut report = Report::default();
    let descriptor = if h.starts_with(b"KDMV") {
        let header = sparse_header(disk, h)?;
        let size = sectors(le64(&header, 12))?;
        if size > 0 {
            return Ok(("VMDK sparse".into(), size, sectors(le64(&header, 20))?));
        }
        embedded_descriptor(disk, &mut report, &header)?
    } else {
        if disk.length > MAX_DESCRIPTOR {
            return Err("Oversized VMDK descriptor".into());
        }
        Descriptor::parse(&disk.fetch(0, disk.length)?, &mut report, disk)?
    };
    Ok(("VMDK descriptor".into(), descriptor.capacity, 0))
}

pub(super) fn read(disk: &mut Disk<'_>, report: &mut Report) -> Result<Allocation> {
    let header = disk.fetch(0, disk.length.min(SECTOR))?;
    if header.starts_with(b"COWD") {
        return vmfs(disk, report, &header);
    }
    if !header.starts_with(b"KDMV") {
        if disk.length > MAX_DESCRIPTOR {
            return Err("Unrecognized or oversized VMDK descriptor".into());
        }
        let bytes = disk.fetch(0, disk.length)?;
        report.title = "VMware VMDK · Disk descriptor".into();
        return Descriptor::parse(&bytes, report, disk)?.extents();
    }
    let header = sparse_header(disk, header)?;
    let descriptor = embedded_descriptor(disk, report, &header)?;
    let capacity = sectors(le64(&header, 12))?;
    if capacity == 0 {
        report.title = "VMware VMDK · Embedded disk descriptor".into();
        return descriptor.extents();
    }
    let mut map = Allocation::new(capacity)?;
    let sparse = Sparse::parse(&header, &descriptor, report)?;
    sparse.scan(disk, &mut map, sectors(le64(&header, 56))?)?;
    Ok(map)
}

// Older VMFS sparse extents (COWD) use 32-bit header fields and fixed-size
// grain tables. The optional parent relationship lives in a separate file.
fn vmfs(disk: &mut Disk<'_>, report: &mut Report, h: &[u8]) -> Result<Allocation> {
    if h.len() < 512 {
        return Err("Truncated VMFS sparse header".into());
    }
    let mut map = Allocation::new(sectors(u64::from(le32(h, 12)))?)?;
    let grain = sectors(u64::from(le32(h, 16)))?;
    let count = u64::from(le32(h, 24));
    if !grain.is_power_of_two() || grain > 1 << 30 || count < map.size.div_ceil(grain * 4096) {
        return Err("Invalid VMFS grain geometry".into());
    }
    report.title = "VMware VMDK · VMFS sparse".into();
    report.row(
        "Grain size",
        format_size(grain),
        format!("COWD v{} · {count} directory entries", le32(h, 4)),
    );
    let sparse = Sparse {
        grain,
        per_table: 4096,
        overhead: SECTOR,
        zero: false,
        compressed: false,
        gap: "Unmapped",
    };
    sparse.scan(disk, &mut map, sectors(u64::from(le32(h, 20)))?)?;
    Ok(map)
}

fn sparse_header(disk: &mut Disk<'_>, mut header: Vec<u8>) -> Result<Vec<u8>> {
    if header.len() < 512 {
        return Err("Truncated VMDK header".into());
    }
    if le64(&header, 56) == u64::MAX {
        let tail = disk.fetch(disk.length.saturating_sub(1536), 1536)?;
        if le32(&tail, 8) != 0
            || le32(&tail, 12) != 3
            || &tail[512..516] != b"KDMV"
            || tail[1024..1040] != [0; 16]
        {
            return Err("Invalid VMDK stream footer".into());
        }
        header.copy_from_slice(&tail[512..1024]);
    }
    if !(1..=3).contains(&le32(&header, 4)) {
        return Err("Unsupported VMDK sparse version".into());
    }
    Ok(header)
}

fn embedded_descriptor(disk: &mut Disk<'_>, report: &mut Report, h: &[u8]) -> Result<Descriptor> {
    let offset = sectors(le64(h, 28))?;
    let length = sectors(le64(h, 36))?;
    if offset == 0 || length == 0 {
        return Ok(Descriptor::default());
    }
    disk.fits(offset, length)?;
    let data = disk.fetch(offset, length.min(MAX_DESCRIPTOR))?;
    if length > MAX_DESCRIPTOR && !data.contains(&0) {
        return Err("Oversized VMDK embedded descriptor".into());
    }
    Descriptor::parse(&data, report, disk)
}

#[derive(Default)]
struct Descriptor {
    version: bool,
    parent: bool,
    capacity: u64,
    runs: Vec<Run>,
}

impl Descriptor {
    fn parse(bytes: &[u8], report: &mut Report, disk: &Disk<'_>) -> Result<Self> {
        let mut descriptor = Self::default();
        for line in text(bytes).lines().map(str::trim) {
            disk.check()?;
            if line.starts_with('#') || line.is_empty() {
                continue;
            }
            if matches!(
                line.split_whitespace().next(),
                Some("RW" | "RDONLY" | "NOACCESS")
            ) {
                descriptor.extent(line, report)?;
            } else if let Some((key, value)) = line.split_once('=') {
                let key = key.trim();
                let value = value.trim().trim_matches('"');
                match key {
                    "version" => descriptor.version = matches!(value, "1" | "2" | "3"),
                    "parentCID" if !value.eq_ignore_ascii_case("ffffffff") => {
                        descriptor.parent = true
                    }
                    "parentFileNameHint" if !value.is_empty() => descriptor.parent = true,
                    _ => {}
                }
                if report.rows.len() < 512 {
                    report.row(key, value, "VMDK descriptor · references are not opened");
                } else {
                    report.limited = true;
                }
            }
        }
        Ok(descriptor)
    }

    fn extent(&mut self, line: &str, report: &mut Report) -> Result<()> {
        let mut words = line.split_whitespace();
        let access = words.next().unwrap_or_default();
        let count = words
            .next()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|n| *n > 0)
            .ok_or("Invalid VMDK extent size")?;
        let bytes = sectors(count)?;
        let format = words.next().ok_or("Missing VMDK extent format")?;
        if format != "ZERO" && words.next().is_none() {
            return Err("Missing VMDK extent name".into());
        }
        let start = self.capacity;
        let end = start.checked_add(bytes).ok_or("VMDK capacity overflow")?;
        let row = report.rows.len();
        if self.runs.len() >= MAX_RUNS
            || !report.row(
                format!("Extent {} · {format}", self.runs.len() + 1),
                format!("{} · {access}", format_size(bytes)),
                format!("{line}\nGuest bytes {start}..{end} · extent references are not opened"),
            )
        {
            return Err("Too many VMDK extents".into());
        }
        let kind = if format == "ZERO" { "Zero" } else { "External" };
        self.runs.push(Run {
            start,
            end,
            kind,
            row: Some(row),
        });
        self.capacity = end;
        Ok(())
    }

    fn extents(self) -> Result<Allocation> {
        if !self.version {
            return Err("Missing VMDK descriptor version".into());
        }
        let mut map = Allocation::new(self.capacity)?;
        map.runs = self.runs;
        map.cursor = map.size;
        Ok(map)
    }
}

struct Sparse {
    grain: u64,
    per_table: u64,
    overhead: u64,
    zero: bool,
    compressed: bool,
    gap: &'static str,
}

impl Sparse {
    fn parse(h: &[u8], descriptor: &Descriptor, report: &mut Report) -> Result<Self> {
        let grain = sectors(le64(h, 20))?;
        let per_table = u64::from(le32(h, 44));
        if !grain.is_power_of_two() || grain > 1 << 30 || !(1..=512).contains(&per_table) {
            return Err("Invalid VMDK grain geometry".into());
        }
        let flags = le32(h, 8);
        let compressed = match u16::from_le_bytes([h[77], h[78]]) {
            0 if flags & (1 << 16) == 0 => false,
            1 => true,
            _ => return Err("Unsupported VMDK compression".into()),
        };
        let layout = if compressed {
            "Compressed sparse"
        } else {
            "Sparse"
        };
        report.title = format!("VMware VMDK · {layout}");
        report.row(
            "Grain size",
            format_size(grain),
            format!(
                "Version {} · {per_table} entries per grain table · flags 0x{flags:x}",
                le32(h, 4)
            ),
        );
        if h[72] != 0 {
            report.row("Unclean shutdown", "Yes", "Allocation records may be stale");
        }
        Ok(Self {
            grain,
            per_table,
            overhead: sectors(le64(h, 64))?,
            zero: flags & 4 != 0,
            compressed,
            gap: if descriptor.parent {
                "Backing"
            } else {
                "Unmapped"
            },
        })
    }

    fn scan(&self, disk: &mut Disk<'_>, map: &mut Allocation, directory: u64) -> Result<()> {
        let span = self.grain * self.per_table;
        let count = map.size.div_ceil(span);
        if directory == 0 {
            return Err("Missing VMDK grain directory".into());
        }
        disk.fits(0, self.overhead)?;
        disk.fits(directory, count * 4)?;
        let indices = disk.fetch(directory, count.min(1 << 20) * 4)?;
        for index in indices.as_chunks::<4>().0 {
            disk.check()?;
            if !map.scanning() {
                break;
            }
            let table = sectors(u64::from(le32(index, 0)))?;
            if table == 0 {
                map.push(span, self.gap);
                continue;
            }
            if !disk.can_scan(self.per_table * 4) {
                break;
            }
            let entries = disk.fetch(table, self.per_table * 4)?;
            for entry in entries.as_chunks::<4>().0 {
                if !map.scanning() {
                    break;
                }
                self.entry(disk, map, u64::from(le32(entry, 0)))?;
            }
        }
        Ok(())
    }

    fn entry(&self, disk: &mut Disk<'_>, map: &mut Allocation, index: u64) -> Result<()> {
        let offset = sectors(index)?;
        match index {
            0 => map.push(self.grain, self.gap),
            1 if self.zero => map.push(self.grain, "Zero"),
            _ if offset < self.overhead => return Err("Invalid VMDK grain offset".into()),
            _ if self.compressed => {
                disk.fits(offset, 12)?;
                map.push(self.grain, "Compressed");
            }
            _ => map.plain(disk, offset, self.grain)?,
        }
        Ok(())
    }
}
