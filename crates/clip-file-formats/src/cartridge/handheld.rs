use super::{Document, Platform, Rom, text};
use image::{Rgba, RgbaImage};
use little_clip_core::{file_inventory::format_size, item::ImageThumbnail};

pub(super) fn game_boy(rom: &Rom<'_>) -> Result<Document, String> {
    // Pan Docs, cartridge header at 0x100. Color flags share the title's final byte.
    let h = rom.window::<80>(0x100)?;
    let color = matches!(h[0x43], 0x80 | 0xc0);
    let kind = if color { Platform::Gbc } else { Platform::Gb };
    let mut d = rom.document(kind, 0x100, &h);
    let end = if color { 0x43 } else { 0x44 };
    d.title = text(&h[0x34..end]);
    let sum = h[0x34..=0x4c]
        .iter()
        .fold(0u8, |s, b| s.wrapping_sub(*b).wrapping_sub(1));
    if d.title.is_empty() && h[0x4d] != sum {
        return Err("No readable Game Boy header".into());
    }
    let mode = match h[0x43] {
        0xc0 => "Color only",
        0x80 => "Dual mode",
        _ => "Monochrome",
    };
    d.field("Display", mode);
    d.field(
        "Destination",
        match h[0x4a] {
            0 => "Japan",
            1 => "Overseas",
            _ => "Unknown",
        },
    );
    d.field("Revision", h[0x4c]);
    d.field(
        "Cartridge",
        match h[0x47] {
            0 => "ROM only".into(),
            1..=3 => "MBC1".into(),
            5..=6 => "MBC2".into(),
            0x0f..=0x13 => "MBC3".into(),
            0x19..=0x1e => "MBC5".into(),
            other => format!("Type 0x{other:02X}"),
        },
    );
    if h[0x48] <= 8 {
        let declared = 32768u64 << h[0x48];
        d.field("Declared ROM", format_size(declared));
        if declared > rom.size {
            d.notices.push("Smaller than declared ROM size".into());
        }
    }
    if let Some(size) =
        ["None", "Reserved", "8 KiB", "32 KiB", "128 KiB", "64 KiB"].get(usize::from(h[0x49]))
    {
        d.field("External RAM", size);
    }
    d.field(
        "Licensee",
        if h[0x4b] == 0x33 {
            gb_new_licensee(&h[0x44..0x46])
        } else {
            gb_old_licensee(h[0x4b])
        },
    );
    d.header_check(sum == h[0x4d], "Header checksum");
    Ok(d)
}

fn gb_new_licensee(bytes: &[u8]) -> String {
    let code = text(bytes);
    let publisher = match code.as_str() {
        "00" => "None",
        "01" => "Nintendo R&D1",
        "08" => "Capcom",
        "13" | "69" => "Electronic Arts",
        "18" => "Hudson Soft",
        "19" => "B-AI",
        "20" => "KSS",
        "24" => "PCM Complete",
        "28" => "Kemco",
        "31" => "Nintendo",
        "33" => "Ocean / Acclaim",
        "34" | "A4" => "Konami",
        "35" => "Hector",
        "37" => "Taito",
        "38" => "Hudson",
        "39" => "Banpresto",
        "41" => "Ubi Soft",
        "42" => "Atlus",
        "49" => "Irem",
        "51" => "Acclaim",
        "52" => "Activision",
        "54" => "Konami",
        "56" => "LJN",
        "60" => "Titus",
        "61" => "Virgin",
        "64" => "LucasArts",
        "67" => "Ocean",
        "70" => "Infogrames",
        "71" => "Interplay",
        "72" => "Broderbund",
        "75" => "SCI",
        "78" => "THQ",
        "79" => "Accolade",
        "80" => "Misawa",
        "83" => "Lozc",
        "86" => "Tokuma Shoten",
        "87" => "Tsukuda Original",
        "91" => "Chunsoft",
        "92" => "Video System",
        "95" => "Varie",
        "99" => "Pack-In-Video",
        "B2" => "Bandai",
        "C0" => "Taito",
        "C2" => "Kemco",
        "C3" => "SquareSoft",
        "C6" => "Tonkin House",
        "CA" => "Konami / Ultra / Palcom",
        "CE" => "Pony Canyon",
        "D1" => "Sofel",
        "D9" => "Banpresto",
        "DA" => "Tomy",
        "E0" => "Jaleco",
        "E5" => "Epoch",
        "EB" => "Atlus",
        "EE" => "IGS",
        "F0" => "A Wave",
        "G1" => "Ubi Soft",
        "H4" => "Hal Laboratory",
        _ => "",
    };
    if publisher.is_empty() {
        code
    } else {
        format!("{publisher} ({code})")
    }
}

fn gb_old_licensee(code: u8) -> String {
    let publisher = match code {
        0x00 => "None",
        0x01 => "Nintendo",
        0x08 | 0xc8 => "Capcom",
        0x13 | 0x69 => "Electronic Arts",
        0x18 => "Hudson Soft",
        0x28 => "Kemco",
        0x34 | 0xa4 => "Konami",
        0x39 => "Banpresto",
        0x41 => "Ubisoft",
        0x42 | 0xeb => "Atlus",
        0x52 => "Activision",
        0x70 => "Infogrames",
        0x78 => "THQ",
        0x8b | 0xb2 => "Bandai",
        0x91 => "Chunsoft",
        0xc0 => "Taito",
        0xc3 => "Square",
        0xe0 => "Jaleco",
        _ => "",
    };
    if publisher.is_empty() {
        format!("0x{code:02X}")
    } else {
        format!("{publisher} (0x{code:02X})")
    }
}

pub(super) fn advance(rom: &Rom<'_>) -> Result<Document, String> {
    // Skip the entry point and logo. The complement covers 0xA0..=0xBC.
    let h = rom.window::<32>(0xa0)?;
    if h[0x12] != 0x96 {
        return Err("Missing Game Boy Advance header marker".into());
    }
    let mut d = rom.document(Platform::Gba, 0xa0, &h);
    d.title = text(&h[..12]);
    d.code(&h[12..16]);
    d.field("Revision", h[0x1c]);
    d.field("Maker code", text(&h[16..18]));
    let sum = h[..=0x1d].iter().fold(0x19u8, |s, b| s.wrapping_add(*b));
    d.header_check(sum == 0, "Header complement");
    if let Some(chip) = scan_gba_save_chip(rom)? {
        d.field("Save chip", chip);
    }
    Ok(d)
}

fn scan_gba_save_chip(rom: &Rom<'_>) -> Result<Option<String>, String> {
    use std::os::unix::fs::FileExt;
    const LIMIT: u64 = 32 * 1024 * 1024;
    const CHUNK: usize = 64 * 1024;
    const OVERLAP: usize = 16;
    const MARKERS: &[(&[u8], &str)] = &[
        (b"EEPROM_V", "EEPROM"),
        (b"SRAM_F_V", "FRAM / SRAM"),
        (b"SRAM_V", "SRAM"),
        (b"FLASH1M_V", "Flash 1M"),
        (b"FLASH512_V", "Flash 512K"),
        (b"FLASH_V", "Flash 512K"),
    ];
    let total = rom.size.min(LIMIT);
    let mut offset = 0u64;
    let mut buf = Vec::with_capacity(CHUNK + OVERLAP);
    let mut carry = Vec::with_capacity(OVERLAP);
    while offset < total {
        rom.active()?;
        let take = (total - offset).min(CHUNK as u64) as usize;
        buf.clear();
        buf.extend_from_slice(&carry);
        let start = buf.len();
        buf.resize(start + take, 0);
        rom.file
            .read_exact_at(&mut buf[start..], offset)
            .map_err(|e| e.to_string())?;
        for &(prefix, label) in MARKERS {
            let need = prefix.len() + 3;
            if buf.len() < need {
                continue;
            }
            for pos in 0..=buf.len() - need {
                if buf[pos..].starts_with(prefix)
                    && buf[pos + prefix.len()..pos + need]
                        .iter()
                        .all(u8::is_ascii_digit)
                {
                    let marker = String::from_utf8_lossy(&buf[pos..pos + need]);
                    return Ok(Some(format!("{label} ({marker})")));
                }
            }
        }
        carry.clear();
        let keep = buf.len().min(OVERLAP);
        carry.extend_from_slice(&buf[buf.len() - keep..]);
        offset += take as u64;
    }
    Ok(None)
}

pub(super) fn ds(rom: &Rom<'_>) -> Result<Document, String> {
    let h = rom.window::<0x160>(0)?;
    let mut d = rom.document(Platform::Ds, 0, &h[..128]);
    d.title = text(&h[..12]);
    if d.title.is_empty() && text(&h[12..16]).is_empty() && h[0x20..0x24] == [0; 4] {
        return Err("Missing Nintendo DS title and program header".into());
    }
    d.code(&h[12..16]);
    d.field("Revision", h[0x1e]);
    d.field(
        "Hardware",
        match h[0x12] {
            0 => "DS",
            2 => "DS + DSi",
            3 => "DSi",
            _ => "Unknown",
        },
    );
    d.field("Maker code", text(&h[16..18]));
    if h[0x14] <= 13 {
        d.field("Declared capacity", format_size(131072u64 << h[0x14]));
    }
    let arm9_entry = u32::from_le_bytes([h[0x24], h[0x25], h[0x26], h[0x27]]);
    let arm7_entry = u32::from_le_bytes([h[0x34], h[0x35], h[0x36], h[0x37]]);
    d.field("ARM9 entry", format!("0x{arm9_entry:08X}"));
    d.field("ARM7 entry", format!("0x{arm7_entry:08X}"));
    let stored = u16::from_le_bytes([h[0x15e], h[0x15f]]);
    let crc = h[..0x15e].iter().fold(0xffffu16, |crc, b| {
        let init = crc ^ u16::from(*b);
        (0..8).fold(init, |v, _| {
            if v & 1 != 0 {
                (v >> 1) ^ 0xa001
            } else {
                v >> 1
            }
        })
    });
    d.header_check(crc == stored, "Header CRC");
    let offset = u64::from(u32::from_le_bytes([h[0x68], h[0x69], h[0x6a], h[0x6b]]));
    if offset != 0 {
        match rom.window::<0x440>(offset) {
            Ok(bytes) if matches!(u16::from_le_bytes([bytes[0], bytes[1]]), 1..=3 | 0x103) => {
                banner(&mut d, &bytes);
            }
            _ => d.notices.push("Unreadable DS banner".into()),
        }
    }
    Ok(d)
}

fn banner(d: &mut Document, b: &[u8; 0x440]) {
    // The legacy frame is present even in animated DSi banners. Read tiles
    // left-to-right in 8x8 blocks with two palette indices per byte.
    let channel = |v: u16| ((v & 31) * 255 / 31) as u8;
    let icon = RgbaImage::from_fn(32, 32, |x, y| {
        let tile = y / 8 * 4 + x / 8;
        let pair = b[0x20 + (tile * 32 + y % 8 * 4 + x % 8 / 2) as usize];
        let index = if x % 2 == 0 { pair & 15 } else { pair >> 4 };
        let at = 0x220 + usize::from(index) * 2;
        let color = u16::from_le_bytes([b[at], b[at + 1]]);
        Rgba([
            channel(color),
            channel(color >> 5),
            channel(color >> 10),
            if index == 0 { 0 } else { 255 },
        ])
    });
    if icon.pixels().any(|p| p[3] != 0) {
        d.icon = Some(ImageThumbnail::from_rgba(icon));
    }
    // Prefer the English menu title, then the original Japanese slot.
    for start in [0x340, 0x240] {
        let codes = b[start..start + 256]
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_le_bytes)
            .take_while(|c| *c != 0)
            .collect::<Vec<_>>();
        let label = String::from_utf16_lossy(&codes)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if !label.is_empty() {
            let internal = std::mem::replace(&mut d.title, label);
            d.field("Internal title", internal);
            break;
        }
    }
}
