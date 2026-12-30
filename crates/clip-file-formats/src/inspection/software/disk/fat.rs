//! Collapse adjacent clusters in the active FAT into allocation regions.
//! Decode table entries independently. Never chase links from the image.
use super::{AtomicBool, File, FileExt, Package, Result, check};

const MAX_CLUSTERS: u64 = 262_144;

struct Layout {
    reserved: u64,
    tables: u64,
    root: u64,
    active: u64,
    stride: u64,
    count: u64,
    bits: usize,
}

impl Layout {
    fn parse(boot: &[u8; 512], length: u64) -> Option<Self> {
        let short = |i: usize| u64::from(u16::from_le_bytes(boot[i..i + 2].try_into().unwrap()));
        let long = |i: usize| u64::from(u32::from_le_bytes(boot[i..i + 4].try_into().unwrap()));
        let sector = short(11);
        let unit = u64::from(boot[13]);
        if !matches!(sector, 512 | 1024 | 2048 | 4096) || !unit.is_power_of_two() {
            return None;
        }
        let reserved = short(14);
        let copies = u64::from(boot[16]);
        let root = (short(17) * 32).div_ceil(sector);
        let sectors = if short(19) == 0 { long(32) } else { short(19) };
        let fat32 = short(22) == 0;
        let per_copy = if fat32 { long(36) } else { short(22) };
        let data = reserved + per_copy * copies + root;
        let count = sectors.checked_sub(data)? / unit;
        if reserved == 0 || count == 0 || sectors * sector > length {
            return None;
        }
        let bits = match (fat32, count) {
            (true, _) => 32,
            (_, ..4085) => 12,
            _ => 16,
        };
        let active = if fat32 && short(40) & 128 != 0 {
            short(40) & 15
        } else {
            0
        };
        if active >= copies || (count + 2) * bits > per_copy * sector * 8 {
            return None;
        }
        Some(Self {
            reserved: reserved * sector,
            tables: copies * per_copy * sector,
            root: root * sector,
            active: (reserved + active * per_copy) * sector,
            stride: unit * sector,
            count,
            bits: bits as usize,
        })
    }

    fn runs(&self, table: &[u8], package: &mut Package, cancel: &AtomicBool) -> Result<()> {
        let start = self.reserved + self.tables + self.root;
        let add = |p: &mut Package, kind: &str, first: u64, end: u64| {
            p.region(
                kind,
                start + first * self.stride,
                (end - first) * self.stride,
                None,
            );
        };
        let mut first = 0;
        let limit = self.count.min(MAX_CLUSTERS);
        let kind = |i: u64| entry_kind(table, i as usize + 2, self.bits);
        while first < limit && package.fields.len() < 320 {
            check(cancel)?;
            let current = kind(first);
            let mut end = first + 1;
            while end < limit && kind(end) == current {
                end += 1;
            }
            add(package, current, first, end);
            first = end;
        }
        if first < self.count {
            package.limited = true;
            add(package, "Uninspected", first, self.count);
        }
        Ok(())
    }
}

fn entry_kind(table: &[u8], cluster: usize, bits: usize) -> &'static str {
    let offset = cluster * bits / 8;
    let entry = &table[offset..];
    let value = if bits == 32 {
        u32::from_le_bytes(entry[..4].try_into().unwrap()) & 0x0fff_ffff
    } else {
        let pair = u16::from_le_bytes(entry[..2].try_into().unwrap());
        let value = if bits == 12 {
            (pair >> (4 * (cluster % 2))) & 0xfff
        } else {
            pair
        };
        u32::from(value)
    };
    match value {
        0 => "Free",
        n if n == (1 << bits.min(28)) - 9 => "Bad cluster",
        _ => "In use",
    }
}

pub(super) fn layout(
    file: &File,
    length: u64,
    boot: &[u8; 512],
    package: &mut Package,
    cancel: &AtomicBool,
) -> Result<bool> {
    let Some(geometry) = Layout::parse(boot, length) else {
        return Ok(false);
    };
    let Layout {
        reserved,
        tables,
        root,
        active,
        count,
        bits,
        ..
    } = geometry;
    let mut table = vec![0; ((count.min(MAX_CLUSTERS) as usize + 2) * bits).div_ceil(8)];
    file.read_exact_at(&mut table, active)
        .map_err(|e| e.to_string())?;
    package.region("Reserved", 0, reserved, None);
    package.region(&format!("FAT{bits} tables"), reserved, tables, None);
    if root > 0 {
        package.region("Root directory", reserved + tables, root, None);
    }
    geometry.runs(&table, package, cancel)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_and_reserved_bits_do_not_cross_cluster_boundaries() {
        let packed = [0x00, 0x70, 0xff];
        assert_eq!(entry_kind(&packed, 0, 12), "Free");
        assert_eq!(entry_kind(&packed, 1, 12), "Bad cluster");
        assert_eq!(entry_kind(&[0xf7, 0xff], 0, 16), "Bad cluster");
        assert_eq!(entry_kind(&[0, 0, 0, 0xf0], 0, 32), "Free");
    }

    #[test]
    fn fragmented_active_copy_is_bounded_and_preserves_unknown_tail() {
        let file = tempfile::tempfile().unwrap();
        let length = 408 * 512;
        file.set_len(length).unwrap();
        let mut boot = [0u8; 512];
        boot[11..13].copy_from_slice(&512_u16.to_le_bytes());
        boot[13] = 1;
        boot[14] = 1;
        boot[16] = 2;
        boot[32..36].copy_from_slice(&408_u32.to_le_bytes());
        boot[36] = 4;
        boot[40] = 0x81;
        // The first copy is all free. In the active copy alternating entries
        // point at cluster two, including a cycle at cluster two itself.
        let active = [2, 0, 0, 0, 0, 0, 0, 0].repeat(201);
        file.write_all_at(&active, 5 * 512).unwrap();
        let mut package = Package::default();
        assert!(layout(&file, length, &boot, &mut package, &AtomicBool::new(false)).unwrap());
        assert_eq!(package.fields[2].0, "In use");
        assert_eq!(package.fields[3].0, "Free");
        assert!(package.limited);
        assert_eq!(package.fields.len(), 321);
        assert_eq!(package.fields[320].0, "Uninspected");
        assert_eq!(package.ranges.last().unwrap().1, length);
        assert!(Layout::parse(&boot, length - 1).is_none());
        boot[40] = 0x82;
        assert!(Layout::parse(&boot, length).is_none());
    }
}
