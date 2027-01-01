//! Read image geometry directly. Only enumerate a nested filesystem if the
//! partition map identifies one candidate. Never mount or extract a volume.
mod fat;

use super::{
    Package,
    filesystem::{self, Fields},
};
use std::{
    fs::File,
    os::unix::fs::FileExt,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, String>;

pub(super) fn read(file: &File, ext: &str, cancel: &AtomicBool) -> Result<Package> {
    check(cancel)?;
    let deadline = Instant::now() + Duration::from_secs(12);
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    let mut package = Package::default();
    if ext == "dmg" {
        trailer(file, size, &mut package)?;
        partitions(file, size, "Dmg", &mut package, cancel, deadline)?;
    } else {
        let bytes = prefix(file, 0, size)?;
        match volume_format(&bytes) {
            Some(fmt @ ("Iso" | "SquashFS")) => {
                filesystem::inventory(file, fmt, &mut package, cancel, deadline)?;
            }
            Some(fmt) => volume(file, size, &bytes, fmt, &mut package, cancel, deadline)?,
            None => {
                let format = if [512, 4096]
                    .into_iter()
                    .any(|i| bytes.get(i..i + 8) == Some(b"EFI PART"))
                {
                    "GPT"
                } else if bytes.get(510..512) == Some(b"\x55\xaa") {
                    "MBR"
                } else {
                    return Err("Unrecognized disk image".into());
                };
                partitions(file, size, format, &mut package, cancel, deadline)?;
            }
        }
    }
    Ok(package)
}

fn check(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Disk image inspection cancelled".into());
    }
    Ok(())
}

fn prefix(file: &File, offset: u64, length: u64) -> Result<Vec<u8>> {
    let mut bytes = vec![0; length.min(32774) as usize];
    file.read_exact_at(&mut bytes, offset)
        .map_err(|e| e.to_string())?;
    Ok(bytes)
}

fn volume_format(bytes: &[u8]) -> Option<&'static str> {
    const SIGNATURES: &[(usize, &[u8], &str)] = &[
        (32769, b"CD001", "Iso"),
        (0, b"hsqs", "SquashFS"),
        (0, b"XFSB", "XFS"),
        (32, b"NXSB", "APFS"),
        (3, b"NTFS    ", "NTFS"),
        (3, b"EXFAT   ", "exFAT"),
        (1080, b"\x53\xef", "Ext"),
        (1024, b"H+", "HFS"),
        (1024, b"HX", "HFS"),
        (1024, b"BD", "HFS"),
        (54, b"FAT", "FAT"),
        (82, b"FAT", "FAT"),
    ];
    SIGNATURES.iter().find_map(|&(offset, tag, kind)| {
        (bytes.get(offset..offset + tag.len()) == Some(tag)).then_some(kind)
    })
}

pub(super) fn geometry(
    file: &File,
    ext: &str,
    size: u64,
) -> Result<super::super::storage::Geometry> {
    use super::super::{storage::Geometry, virtual_disk};
    if ext == "dmg" {
        let capacity = trailer(file, size, &mut Package::default())?;
        return Ok(Geometry {
            capacity,
            format: "UDIF".into(),
            ..Default::default()
        });
    }
    let mut prefix_data = vec![0; size.min(64 << 10) as usize];
    file.read_exact_at(&mut prefix_data, 0)
        .map_err(|e| e.to_string())?;
    if let Some(fs) = volume_format(&prefix_data) {
        return Ok(Geometry {
            format: "Raw".into(),
            capacity: size,
            filesystem: fs.into(),
            partitions: Some(0),
            ..Default::default()
        });
    }
    let ranges = virtual_disk::partitions(&prefix_data, size);
    if ranges.is_empty() {
        return Err("No recognized volume".into());
    }
    let mut filesystems = std::collections::BTreeSet::new();
    for r in ranges.iter().take(16) {
        if let Some(fs) = volume_format(&prefix(file, r.start, r.end - r.start)?) {
            filesystems.insert(fs);
        }
    }
    let gpt = [512, 4096]
        .iter()
        .any(|&i| prefix_data.get(i..i + 8) == Some(b"EFI PART"));
    Ok(Geometry {
        format: if gpt { "GPT" } else { "MBR" }.into(),
        capacity: size,
        filesystem: filesystems.into_iter().collect::<Vec<_>>().join(", "),
        partitions: Some(ranges.len()),
        ..Default::default()
    })
}

fn trailer(file: &File, size: u64, package: &mut Package) -> Result<u64> {
    let offset = size.checked_sub(512).ok_or("Missing UDIF trailer")?;
    let mut bytes = [0u8; 512];
    file.read_exact_at(&mut bytes, offset)
        .map_err(|e| e.to_string())?;
    if &bytes[..4] != b"koly" || bytes[8..12] != 512_u32.to_be_bytes() {
        return Err("Invalid UDIF trailer".into());
    }
    let version = u32::from_be_bytes(bytes[4..8].try_into().unwrap());
    package.field("Format", &format!("UDIF v{version}"));
    let value = |i: usize| u64::from_be_bytes(bytes[i..i + 8].try_into().unwrap());
    for (label, index) in [
        ("Data fork", 24),
        ("Resource fork", 40),
        ("Property list", 216),
    ] {
        let start = value(index);
        let len = value(index + 8);
        if len != 0 {
            if start.checked_add(len).is_none_or(|end| end > offset) {
                return Err("UDIF section outside image".into());
            }
            package.region(label, start, len, None);
        }
    }
    package.region("UDIF trailer", offset, 512, None);
    let virtual_size = value(492)
        .checked_mul(512)
        .ok_or("Invalid UDIF sector count")?;
    package.field("Virtual size", &format!("{virtual_size} bytes"));
    Ok(virtual_size)
}

fn volume(
    file: &File,
    size: u64,
    bytes: &[u8],
    fmt: &str,
    package: &mut Package,
    cancel: &AtomicBool,
    deadline: Instant,
) -> Result<()> {
    let boot: &[u8; 512] = bytes.first_chunk().ok_or("Truncated volume header")?;
    if fmt != "FAT" || !fat::layout(file, size, boot, package, cancel)? {
        package.region(&format!("{fmt} volume"), 0, size, None);
    }
    if !matches!(fmt, "XFS" | "exFAT") {
        return filesystem::inventory(file, fmt, package, cancel, deadline);
    }
    // 7-Zip cannot enumerate these two filesystems.
    package.field("Filesystem", fmt);
    package.limited = true;
    if fmt == "XFS" {
        let block = u32::from_be_bytes(boot[4..8].try_into().unwrap());
        let count = u64::from_be_bytes(boot[8..16].try_into().unwrap());
        if !block.is_power_of_two()
            || !(512..=65536).contains(&block)
            || count == 0
            || count > size / u64::from(block)
        {
            return Err("Invalid XFS geometry".into());
        }
        package.field(
            "Name",
            String::from_utf8_lossy(&boot[108..120]).trim_end_matches('\0'),
        );
        package.field("Block bytes", &block.to_string());
        package.field("Blocks", &count.to_string());
    } else {
        let sectors = u64::from_le_bytes(boot[72..80].try_into().unwrap());
        let shift = boot[108];
        if sectors == 0
            || !(9..=12).contains(&shift)
            || boot[510..] != [0x55, 0xaa]
            || sectors > size >> shift
        {
            return Err("Invalid exFAT geometry".into());
        }
        let clusters = u32::from_le_bytes(boot[92..96].try_into().unwrap());
        package.field("Volume sectors", &sectors.to_string());
        package.field("Sector Size", &(1_u64 << shift).to_string());
        package.field("Clusters", &clusters.to_string());
    }
    Ok(())
}

fn section_type(name: &str) -> Option<&'static str> {
    match name.rsplit('.').next()?.to_ascii_lowercase().as_str() {
        "hfs" => Some("HFS"),
        "apfs" => Some("APFS"),
        "dos_fat_12" | "dos_fat_16" | "dos_fat_32" | "fat" => Some("FAT"),
        _ => None,
    }
}

fn partition(
    file: &File,
    size: u64,
    dmg: bool,
    item: &Fields,
    package: &mut Package,
) -> Result<Option<&'static str>> {
    let Some(name) = item.get("Path").filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let length = item
        .get("Size")
        .filter(|s| !s.is_empty())
        .map_or(Ok(0), |s| s.parse::<u64>())
        .map_err(|_| "Invalid partition size")?;
    let label = item
        .get("Comment")
        .filter(|s| !s.is_empty())
        .or_else(|| item.get("File System"))
        .map_or("", String::as_str);
    let description = format!("{name} · {label} · {length} bytes");
    if dmg {
        let stored = item.get("Packed Size").map_or("?", String::as_str);
        package.field("Section", &format!("{description} · {stored} stored"));
        return Ok(section_type(name));
    }
    let start = item
        .get("Offset")
        .and_then(|s| s.parse::<u64>().ok())
        .ok_or("Missing partition offset")?;
    if start.checked_add(length).is_none_or(|end| end > size) {
        return Err("Partition outside image".into());
    }
    package.region(
        "Partition",
        start,
        length,
        Some(&format!("{description} · offset {start}")),
    );
    Ok(volume_format(&prefix(file, start, length)?))
}

fn partitions(
    file: &File,
    size: u64,
    fmt: &str,
    package: &mut Package,
    cancel: &AtomicBool,
    deadline: Instant,
) -> Result<()> {
    let entries = filesystem::list(file, fmt, cancel, deadline)?;
    package.limited |= entries.limited;
    package.field("Layout", fmt);
    for name in ["ID", "Sector Size", "Method", "Blocks"] {
        if let Some(value) = entries.header.get(name) {
            package.field(name, value);
        }
    }
    let mut found = Vec::new();
    for item in entries.entries {
        check(cancel)?;
        if let Some(volume) = partition(file, size, fmt == "Dmg", &item, package)? {
            found.push(volume);
        }
        if package.fields.len() >= 384 {
            package.limited = true;
            return Ok(());
        }
    }
    match found.as_slice() {
        [] => {}
        [volume] if !entries.limited => {
            if filesystem::inventory(file, &format!("{volume}.{fmt}"), package, cancel, deadline)
                .is_err()
            {
                check(cancel)?;
                package.limited = true;
            }
        }
        [_] => {}
        _ => {
            package.field("Contents", "Multiple volumes · partition map only");
            package.limited = true;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_overflowing_or_missing_partition_offsets_before_reading() {
        let file = tempfile::tempfile().unwrap();
        let mut package = Package::default();
        let mut item = Fields::from([
            ("Path".into(), "0.fat".into()),
            ("Size".into(), "1024".into()),
        ]);
        for offset in ["", "-1", "1", "18446744073709551615"] {
            item.insert("Offset".into(), offset.into());
            assert!(partition(&file, 1024, false, &item, &mut package).is_err());
        }
        assert!(package.ranges.is_empty());
    }

    #[test]
    fn exfat_geometry_is_bounded_even_if_sectors_would_overflow() {
        let file = tempfile::tempfile().unwrap();
        let mut boot = [0_u8; 512];
        boot[3..11].copy_from_slice(b"EXFAT   ");
        boot[72] = 1;
        boot[108] = 9;
        boot[510..].copy_from_slice(&[0x55, 0xaa]);
        file.write_all_at(&boot, 0).unwrap();
        let inspect = || read(&file, "img", &AtomicBool::new(false));
        let package = inspect().unwrap();
        assert!(package.limited);
        assert!(
            package
                .fields
                .contains(&("Sector Size".into(), "512".into()))
        );
        file.write_all_at(&u64::MAX.to_le_bytes(), 72).unwrap();
        assert!(inspect().is_err());
        file.write_all_at(&[255], 108).unwrap();
        assert!(inspect().is_err());
    }

    #[test]
    fn udif_ranges_cannot_cross_the_trailer_or_wrap() {
        let file = tempfile::tempfile().unwrap();
        assert!(trailer(&file, 511, &mut Package::default()).is_err());
        let mut tail = [0u8; 512];
        tail[..4].copy_from_slice(b"koly");
        tail[8..12].copy_from_slice(&512_u32.to_be_bytes());
        tail[32..40].copy_from_slice(&512_u64.to_be_bytes());
        file.write_all_at(&tail, 512).unwrap();
        let inspect = || trailer(&file, 1024, &mut Package::default());
        inspect().unwrap();
        for start in [1, u64::MAX] {
            file.write_all_at(&start.to_be_bytes(), 512 + 24).unwrap();
            assert!(inspect().is_err());
        }
    }
}
