//! Only infer partition layouts from contiguous, directly readable guest data.
use super::*;

#[derive(Default)]
pub(super) struct Flags {
    pub table: &'static str,
    pub active: bool,
    pub efi: bool,
}

pub(super) fn inspect(prefix: &[u8], capacity: u64, report: &mut Report) -> Flags {
    let mut flags = Flags::default();
    for sector in [512usize, 4096] {
        if let Some(header) = prefix.get(sector..sector * 2)
            && header.starts_with(b"EFI PART")
            && gpt(prefix, header, sector as u64, capacity, report, &mut flags)
        {
            return flags;
        }
    }
    if prefix.get(510..512) != Some(&[0x55, 0xaa]) {
        return flags;
    }
    for (i, entry) in prefix[446..510].as_chunks::<16>().0.iter().enumerate() {
        let kind = entry[4];
        let start = u64::from(le32(entry, 8));
        let count = u64::from(le32(entry, 12));
        if matches!(kind, 0 | 0xee)
            || !matches!(entry[0], 0 | 128)
            || start == 0
            || count == 0
            || start + count > capacity / SECTOR
        {
            continue;
        }
        flags.table = "MBR";
        flags.active |= entry[0] == 0x80;
        flags.efi |= kind == 0xef;
        let boot = if entry[0] == 128 { " · bootable" } else { "" };
        let row = report.rows.len();
        report.row(
            format!("Partition {}", i + 1),
            format_size(count * SECTOR),
            format!(
                "MBR type 0x{kind:02x}{boot} · sectors {start}..{}",
                start + count
            ),
        );
        report.map_range(start * SECTOR, (start + count) * SECTOR, row, "Partition");
    }
    flags
}

fn gpt(
    prefix: &[u8],
    header: &[u8],
    sector: u64,
    capacity: u64,
    report: &mut Report,
    flags: &mut Flags,
) -> bool {
    let header_size = le32(header, 12) as usize;
    if !(92..=header.len()).contains(&header_size) {
        return false;
    }
    let mut data = header[..header_size].to_vec();
    data[16..20].fill(0);
    if crc32fast::hash(&data) != le32(header, 16) {
        return false;
    }
    let count = u64::from(le32(header, 80));
    let size = u64::from(le32(header, 84));
    let offset = le64(header, 72).saturating_mul(sector);
    if size < 128
        || offset < sector * 2
        || offset.saturating_add(count * size) > prefix.len() as u64
    {
        report.row(
            "GPT",
            format!("{count} entries"),
            "Partition array outside the readable prefix or invalid",
        );
        return true;
    }
    let entries = &prefix[offset as usize..(offset + count * size) as usize];
    if crc32fast::hash(entries) != le32(header, 88) {
        report.row(
            "GPT",
            "Invalid partition array checksum",
            "Partition list omitted",
        );
        return true;
    }
    for (index, entry) in entries.chunks_exact(size as usize).enumerate() {
        let start = le64(entry, 32);
        let end = le64(entry, 40);
        if entry[..16] == [0; 16] || start > end || end >= capacity / sector {
            continue;
        }
        // EFI System Partition GUID in GPT's mixed-endian byte order.
        const ESP: [u8; 16] = [
            0x28, 0x73, 0x2a, 0xc1, 0x1f, 0xf8, 0xd2, 0x11, 0xba, 0x4b, 0x00, 0xa0, 0xc9, 0x3e,
            0xc9, 0x3b,
        ];
        flags.table = "GPT";
        flags.active |= le64(entry, 48) & 4 != 0;
        flags.efi |= entry[..16] == ESP;
        let name: Vec<_> = entry[56..128]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .take_while(|v| *v != 0)
            .collect();
        let label = String::from_utf16_lossy(&name);
        let bytes = format_size((end + 1 - start) * sector);
        let row = report.rows.len();
        report.row(
            format!("Partition {}", index + 1),
            format!("{bytes} {label}"),
            format!(
                "GPT · sectors {start}..={} · {sector} bytes per sector",
                end
            ),
        );
        report.map_range(start * sector, (end + 1) * sector, row, "Partition");
    }
    true
}
