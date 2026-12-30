use super::{Document, Platform, Rom, text};
use little_clip_core::file_inventory::format_size;

pub(super) fn nes(rom: &Rom<'_>) -> Result<Document, String> {
    let h = rom.window::<16>(0)?;
    if !h.starts_with(b"NES\x1a") {
        return Err("Missing iNES or NES 2.0 signature".into());
    }
    let mut d = rom.document(Platform::Nes, 0, &h);
    let extended = h[7] & 0x0c == 8;
    let mapper = u16::from(h[6] >> 4 | (h[7] & 0xf0))
        | if extended {
            u16::from(h[8] & 15) << 8
        } else {
            0
        };
    d.field("Format", if extended { "NES 2.0" } else { "iNES" });
    d.field("Mapper", mapper);
    if extended {
        d.field("Submapper", h[8] >> 4);
    }
    let hi = if extended { h[9] } else { 0 };
    let prg = nes_size(h[4], hi & 15, 16384).ok_or("Invalid PRG size")?;
    let chr = nes_size(h[5], hi >> 4, 8192).ok_or("Invalid CHR size")?;
    d.field("PRG ROM", format_size(prg));
    d.field("CHR ROM", format_size(chr));
    let trainer = h[6] & 4 != 0;
    d.field("Trainer", if trainer { "512 bytes" } else { "None" });
    d.field("Battery flag", if h[6] & 2 != 0 { "Set" } else { "Clear" });
    d.field(
        "Mirroring",
        if h[6] & 8 != 0 {
            "Four-screen"
        } else if h[6] & 1 != 0 {
            "Vertical"
        } else {
            "Horizontal"
        },
    );
    let required = (16 + if trainer { 512 } else { 0 }) as u64;
    if required.saturating_add(prg).saturating_add(chr) > rom.size {
        d.notices
            .push("File shorter than declared PRG and CHR data".into());
    }
    Ok(d)
}

fn nes_size(lo: u8, hi: u8, unit: u64) -> Option<u64> {
    if hi == 15 {
        (1u64 << (lo >> 2)).checked_mul(u64::from((lo & 3) * 2 + 1))
    } else {
        Some((u64::from(hi) * 256 + u64::from(lo)) * unit)
    }
}

pub(super) fn n64(rom: &Rom<'_>) -> Result<Document, String> {
    let mut h = rom.window::<64>(0)?;
    let mut d = rom.document(Platform::N64, 0, &h);
    let (group, order) = match h[..4] {
        [0x80, 0x37, 0x12, 0x40] => (1, "Big-endian · Z64"),
        [0x37, 0x80, 0x40, 0x12] => (2, "Byte-swapped · V64"),
        [0x40, 0x12, 0x37, 0x80] => (4, "Little-endian · N64"),
        _ => return Err("Unknown Nintendo 64 byte order".into()),
    };
    for word in h.chunks_exact_mut(group) {
        word.reverse();
    }
    d.title = text(&h[32..52]);
    d.field("Byte order", order);
    d.code(&h[59..63]);
    d.field("Revision", h[63]);
    d.field(
        "Stored CRC 1",
        format!("{:08X}", u32::from_be_bytes([h[16], h[17], h[18], h[19]])),
    );
    d.field(
        "Stored CRC 2",
        format!("{:08X}", u32::from_be_bytes([h[20], h[21], h[22], h[23]])),
    );
    Ok(d)
}

// SNES has no fixed signature. Prefer the header whose mapping and checksum
// complement agree. A copier prefix adds 512 bytes to the normal file offsets.
pub(super) fn snes(rom: &Rom<'_>) -> Result<Document, String> {
    let prefix = if rom.size % 0x8000 == 512 { 512 } else { 0 };
    let mut candidates = Vec::new();
    for (address, label, hi) in [
        (0x7fc0, "LoROM", false),
        (0xffc0, "HiROM", true),
        (0x407fc0, "ExLoROM", false),
        (0x40ffc0, "ExHiROM", true),
    ] {
        let at = address + prefix;
        if at + 32 > rom.size {
            continue;
        }
        let h = rom.window::<32>(at)?;
        let mode = h[21] & 0xef;
        let compatible = matches!(mode, 0x20..=0x25) && (hi == (mode & 1 == 1) || mode == 0x23);
        let complement = h[28] ^ h[30] == 255 && h[29] ^ h[31] == 255;
        let title = h[..21].iter().any(u8::is_ascii_graphic);
        let score = 4 * u8::from(complement) + 2 * u8::from(compatible) + u8::from(title);
        if score >= 3 {
            candidates.push((score, label, at, h, complement));
        }
    }
    let (score, label, at, h, complement) = candidates
        .iter()
        .max_by_key(|c| c.0)
        .copied()
        .ok_or("No plausible SNES mapping header")?;
    let mut d = rom.document(Platform::Snes, at, &h);
    if candidates.iter().filter(|c| c.0 == score).count() > 1 {
        d.notices.push("Multiple plausible SNES headers".into());
    }
    d.title = text(&h[..21]);
    d.field("Map mode", format!("{label} · 0x{:02X}", h[21]));
    d.field("Chipset", snes_chipset(h[22]));
    d.field(
        "Destination",
        match h[25] {
            0 => "Japan".into(),
            1 => "North America".into(),
            2 => "Europe".into(),
            n => format!("Code 0x{n:02X}"),
        },
    );
    d.field("Revision", h[27]);
    d.field("Copier prefix", format!("{prefix} bytes"));
    if h[23] <= 16 {
        d.field("Declared ROM", format_size(1024u64 << h[23]));
    }
    if (1..=12).contains(&h[24]) {
        d.field("Declared SRAM", format_size(1024u64 << h[24]));
    }
    d.field(
        "Stored checksum",
        format!("{:04X}", u16::from_le_bytes([h[30], h[31]])),
    );
    d.header_check(complement, "Checksum complement");
    Ok(d)
}

fn snes_chipset(code: u8) -> String {
    match code {
        0x00 => "ROM only".into(),
        0x01 => "ROM + RAM".into(),
        0x02 => "ROM + RAM + Battery".into(),
        0x03 => "ROM + DSP".into(),
        0x04 => "ROM + DSP + RAM".into(),
        0x05 => "ROM + DSP + RAM + Battery".into(),
        0x06 => "ROM + DSP + Battery".into(),
        0x13..=0x15 | 0x1a => "ROM + SuperFX / GSU".into(),
        0x25 => "ROM + OBC1 + RAM + Battery".into(),
        0x32..=0x35 => "ROM + SA-1".into(),
        0x43..=0x45 => "ROM + S-DD1".into(),
        0x55 => "ROM + S-RTC + RAM + Battery".into(),
        0xe3 | 0xe5 => "ROM + Other coprocessor".into(),
        0xf3 => "ROM + CX4".into(),
        0xf5 | 0xf9 => "ROM + SPC7110".into(),
        other => format!("Type 0x{other:02X}"),
    }
}

pub(super) fn genesis(rom: &Rom<'_>) -> Result<Document, String> {
    let h = rom.window::<256>(0x100)?;
    if !h.starts_with(b"SEGA") {
        return Err("Missing Mega Drive header".into());
    }
    let mut d = rom.document(Platform::Genesis, 0x100, &h);
    let domestic = text(&h[0x20..0x50]);
    d.title = text(&h[0x50..0x80]);
    d.field("Product", text(&h[0x80..0x8e]));
    d.field("Region flags", text(&h[0xf0..]));
    d.field("System", text(&h[..16]));
    d.field("Copyright", text(&h[16..32]));
    if d.title.is_empty() {
        d.title = domestic;
    } else if domestic != d.title {
        d.field("Domestic title", domestic);
    }
    d.field(
        "Stored checksum",
        format!("{:04X}", u16::from_be_bytes([h[0x8e], h[0x8f]])),
    );
    Ok(d)
}

pub(super) fn sega8(rom: &Rom<'_>) -> Result<Document, String> {
    for offset in [0x7ff0, 0x3ff0, 0x1ff0] {
        if offset + 16 > rom.size {
            continue;
        }
        let h = rom.window::<16>(offset)?;
        if !h.starts_with(b"TMR SEGA") {
            continue;
        }
        let (system, region) = match h[15] >> 4 {
            3 => (Platform::MasterSystem, "Japan"),
            4 => (Platform::MasterSystem, "Export"),
            5 => (Platform::GameGear, "Japan"),
            6 => (Platform::GameGear, "Export"),
            7 => (Platform::GameGear, "International"),
            _ => return Err("Unrecognized Sega region and system code".into()),
        };
        let mut d = rom.document(system, offset, &h);
        d.field(
            "Product",
            format!("{}{:02X}{:02X}", h[14] >> 4, h[13], h[12]),
        );
        d.field("Region", region);
        d.field("Revision", h[14] & 15);
        d.field(
            "Stored checksum",
            format!("{:04X}", u16::from_le_bytes([h[10], h[11]])),
        );
        return Ok(d);
    }
    Err("TMR SEGA header not found".into())
}
