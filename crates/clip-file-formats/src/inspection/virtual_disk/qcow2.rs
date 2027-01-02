//! https://github.com/qemu/qemu/blob/master/docs/interop/qcow2.rst
//! Only traverse the active mapping, never the trees referenced by snapshots.
use super::*;

const OFFSET: u64 = 0x00ff_ffff_ffff_fe00;
const COMPRESSED: u64 = 1 << 62;
const COPIED: u64 = 1 << 63;

fn be32(record: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(record[at..at + 4].try_into().unwrap())
}

fn be64(record: &[u8], at: usize) -> u64 {
    u64::from_be_bytes(record[at..at + 8].try_into().unwrap())
}

fn geometry_fields(h: &[u8]) -> Result<(u32, u64, u64)> {
    let version = be32(h, 4);
    let bits = be32(h, 20);
    if &h[..4] != b"QFI\xfb" || !matches!(version, 2 | 3) || !(9..=21).contains(&bits) {
        return Err("Expected a QCOW2 v2 or v3 header".into());
    }
    Ok((version, be64(h, 24), 1 << bits))
}

pub(super) fn geometry(disk: &mut Disk<'_>) -> Result<Geometry> {
    let header = disk.fetch(0, SECTOR)?;
    let (version, capacity, cluster) = geometry_fields(&header)?;
    Ok(Geometry {
        format: format!("QCOW2 v{version}"),
        version: version.to_string(),
        capacity,
        unit: Some(cluster),
        snapshots: Some(be32(&header, 60)),
        // A preallocated QCOW2 can have the same header as a sparse one.
        allocation: "Copy-on-write".into(),
        ..Default::default()
    })
}

pub(super) fn read(disk: &mut Disk<'_>, report: &mut Report) -> Result<Allocation> {
    let h = disk.fetch(0, SECTOR)?;
    let (version, size, cluster) = geometry_fields(&h)?;
    let mut map = Allocation::new(size)?;
    let (flags, header_len) = features(&h, version, cluster, report)?;
    let extended = flags & 16 != 0;
    let external = flags & 4 != 0;
    report.title = format!("QEMU QCOW2 · v{version}");
    let layout = if extended {
        "Extended L2 · 32 subclusters"
    } else {
        "Standard L2"
    };
    report.row(
        "Cluster size",
        format_size(cluster),
        format!("{layout} · {} active L1 entries", be32(&h, 36)),
    );
    let gap = references(disk, report, &h, header_len, cluster, external)?;
    snapshots(disk, report, be64(&h, 64), be32(&h, 60), cluster)?;
    let tables = Tables {
        cluster,
        extended,
        external,
        encrypted: be32(&h, 32) != 0,
        v3: version == 3,
        gap,
    };
    if flags & 2 == 0 {
        let allocated = tables.scan(disk, &mut map, be64(&h, 40), u64::from(be32(&h, 36)))?;
        let covered = map.cursor.div_ceil(cluster);
        report.row("Allocated clusters", format!("{allocated} of {covered} scanned"),
            "Active guest cluster descriptors referencing storage, including compressed and externally stored clusters. Shared blocks can occur more than once.");
    }
    Ok(map)
}

fn features(h: &[u8], version: u32, cluster: u64, report: &mut Report) -> Result<(u64, u64)> {
    let crypt = be32(h, 32);
    if crypt != 0 {
        let algorithm = match crypt {
            1 => "AES",
            2 => "LUKS",
            _ => "Unknown",
        };
        report.row("Encryption", algorithm, "Guest sectors not read");
    }
    if version == 2 {
        return Ok((0, 72));
    }
    let flags = be64(h, 72);
    let len = u64::from(be32(h, 100));
    if !(104..=cluster).contains(&len) || flags & !31 != 0 || (flags & 16 != 0 && cluster < 16384) {
        return Err("Unsupported QCOW2 header or incompatible features".into());
    }
    if flags & 1 != 0 {
        report.row("Dirty image", "Yes", "Reference counts may be inconsistent");
    }
    if flags & 2 != 0 {
        report.row("Corrupt image", "Yes", "Active allocation map omitted");
    }
    if flags & 8 != 0 {
        let algorithm = if len > 104 && h[104] == 1 {
            "Zstandard"
        } else {
            "Unknown"
        };
        report.row(
            "Compression",
            algorithm,
            "Compressed clusters are not expanded",
        );
    }
    Ok((flags, len))
}

fn references(
    disk: &mut Disk<'_>,
    report: &mut Report,
    h: &[u8],
    header: u64,
    cluster: u64,
    external: bool,
) -> Result<&'static str> {
    let offset = be64(h, 8);
    let size = u64::from(be32(h, 16));
    if offset != 0 {
        if offset < header || !(1..=1023).contains(&size) || offset.saturating_add(size) > cluster {
            return Err("Invalid QCOW2 backing path".into());
        }
        let name = disk.fetch(offset, size)?;
        report.row(
            "Backing file",
            text(&name),
            "Reference only · parent not opened",
        );
    }
    if external {
        let end = if offset == 0 { cluster } else { offset };
        let data = disk.fetch(header, end - header)?;
        report.row(
            "External data file",
            data_name(&data),
            "Reference only · external data not opened",
        );
    }
    Ok(if offset == 0 { "Unmapped" } else { "Backing" })
}

fn data_name(mut extensions: &[u8]) -> String {
    while extensions.len() >= 8 {
        let id = be32(extensions, 0);
        let len = be32(extensions, 4) as usize;
        if id == 0 || len > extensions.len() - 8 {
            break;
        }
        if id == 0x4441_5441 {
            return text(&extensions[8..8 + len]);
        }
        extensions = extensions
            .get(8 + len.next_multiple_of(8)..)
            .unwrap_or_default();
    }
    "Name unavailable".into()
}

fn snapshots(
    disk: &mut Disk<'_>,
    report: &mut Report,
    mut offset: u64,
    count: u32,
    cluster: u64,
) -> Result<()> {
    report.row(
        "Internal snapshots",
        count.to_string(),
        "The map shows the active disk only",
    );
    if count > 0 && (offset == 0 || !offset.is_multiple_of(cluster)) {
        return Err("Invalid QCOW2 snapshot table".into());
    }
    report.limited |= count > 64;
    for _ in 0..count.min(64) {
        let record = disk.fetch(offset, 40)?;
        let id = u16::from_be_bytes([record[12], record[13]]) as usize;
        let name = u16::from_be_bytes([record[14], record[15]]) as usize;
        let stamp = chrono::DateTime::from_timestamp(i64::from(be32(&record, 16)), 0).unwrap();
        let extra = u64::from(be32(&record, 36));
        let strings = disk.fetch(offset + 40 + extra, (id + name) as u64)?;
        report.row(
            format!("Snapshot {}", text(&strings[..id])),
            text(&strings[id..]),
            format!("{stamp} · {} L1 entries", be32(&record, 8)),
        );
        offset = (offset + 40 + extra + strings.len() as u64).next_multiple_of(8);
    }
    Ok(())
}

struct Tables {
    cluster: u64,
    extended: bool,
    external: bool,
    encrypted: bool,
    v3: bool,
    gap: &'static str,
}

impl Tables {
    fn active_l1(
        &self,
        disk: &mut Disk<'_>,
        first: u64,
        count: u64,
        needed: u64,
    ) -> Result<Vec<u8>> {
        if count < needed || first == 0 || !first.is_multiple_of(self.cluster) {
            return Err("Invalid active QCOW2 L1 table".into());
        }
        disk.fits(first, count * 8)?;
        disk.fetch(first, needed.min(1 << 19) * 8)
    }

    fn scan(
        &self,
        disk: &mut Disk<'_>,
        map: &mut Allocation,
        first: u64,
        count: u64,
    ) -> Result<u64> {
        let mut allocated = 0;
        let stride = if self.extended { 16 } else { 8 };
        let span = self.cluster * self.cluster / stride;
        let needed = map.size.div_ceil(span);
        let l1 = self.active_l1(disk, first, count, needed)?;
        for entry in l1.as_chunks::<8>().0 {
            disk.check()?;
            if !map.scanning() {
                break;
            }
            let raw = be64(entry, 0);
            let offset = raw & OFFSET;
            if raw & !(COPIED | OFFSET) != 0 || !offset.is_multiple_of(self.cluster) {
                return Err("Invalid QCOW2 L2 table offset".into());
            }
            if offset == 0 {
                map.push(span, self.gap);
                continue;
            }
            if !disk.can_scan(self.cluster) {
                break;
            }
            let l2 = disk.fetch(offset, self.cluster)?;
            for data in l2.chunks_exact(stride as usize) {
                disk.check()?;
                if !map.scanning() {
                    break;
                }
                self.entry(disk, map, data)?;
                allocated += u64::from(be64(data, 0) & (OFFSET | COPIED | COMPRESSED) != 0);
            }
        }
        Ok(allocated)
    }

    fn compressed(
        &self,
        disk: &Disk<'_>,
        map: &mut Allocation,
        raw: u64,
        record: &[u8],
    ) -> Result<()> {
        if self.external || raw & COPIED != 0 || (self.extended && be64(record, 8) != 0) {
            return Err("Invalid compressed QCOW2 entry".into());
        }
        let shift = 62 - (self.cluster.trailing_zeros() - 8);
        let offset = raw & ((1 << shift) - 1);
        let count = 1 + ((raw & (COMPRESSED - 1)) >> shift);
        if offset < self.cluster || offset >> 56 != 0 {
            return Err("Invalid compressed QCOW2 offset".into());
        }
        disk.fits(offset & !(SECTOR - 1), count * SECTOR)?;
        map.push(self.cluster, "Compressed");
        Ok(())
    }

    fn entry(&self, disk: &mut Disk<'_>, map: &mut Allocation, record: &[u8]) -> Result<()> {
        let raw = be64(record, 0);
        if raw & COMPRESSED != 0 {
            return self.compressed(disk, map, raw, record);
        }
        let offset = raw & OFFSET;
        let zero = raw & 1 != 0;
        if raw & !(COPIED | OFFSET | 1) != 0
            || !offset.is_multiple_of(self.cluster)
            || (zero && (self.extended || !self.v3))
        {
            return Err("Invalid QCOW2 cluster descriptor".into());
        }
        if offset == 0 && !self.external && raw & COPIED != 0 {
            return Err("Missing QCOW2 data cluster".into());
        }
        let allocated = raw & (OFFSET | COPIED) != 0;
        if self.extended {
            self.subclusters(disk, map, be64(record, 8), offset, allocated)?;
        } else if zero {
            map.push(self.cluster, "Zero");
        } else if allocated {
            self.data(disk, map, offset, self.cluster)?;
        } else {
            map.push(self.cluster, self.gap);
        }
        Ok(())
    }

    fn subclusters(
        &self,
        disk: &mut Disk<'_>,
        map: &mut Allocation,
        bitmap: u64,
        offset: u64,
        allocated: bool,
    ) -> Result<()> {
        let data = bitmap as u32;
        let zero = (bitmap >> 32) as u32;
        if data & zero != 0 || (!allocated && data != 0) {
            return Err("Invalid QCOW2 subcluster bitmap".into());
        }
        // A normal full cluster and a complete hole each take one operation.
        if data == u32::MAX {
            return self.data(disk, map, offset, self.cluster);
        }
        if bitmap == 0 || zero == u32::MAX {
            map.push(self.cluster, if zero == 0 { self.gap } else { "Zero" });
            return Ok(());
        }
        let size = self.cluster / 32;
        for bit in 0..32 {
            if !map.scanning() {
                break;
            }
            if data & (1 << bit) != 0 {
                self.data(disk, map, offset + bit * size, size)?;
            } else {
                map.push(
                    size,
                    if zero & (1 << bit) != 0 {
                        "Zero"
                    } else {
                        self.gap
                    },
                );
            }
        }
        Ok(())
    }

    fn data(
        &self,
        disk: &mut Disk<'_>,
        map: &mut Allocation,
        offset: u64,
        size: u64,
    ) -> Result<()> {
        if self.external {
            map.push(size, "External");
        } else if self.encrypted {
            disk.fits(offset, size)?;
            map.push(size, "Allocated");
        } else {
            map.plain(disk, offset, size)?;
        }
        Ok(())
    }
}
