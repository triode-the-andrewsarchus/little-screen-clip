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
    if h[0x4b] == 0x33 {
        d.field("Maker code", text(&h[0x44..0x46]));
    } else if h[0x4b] != 0 {
        d.field("Maker code", format!("0x{:02X}", h[0x4b]));
    }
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
    d.header_check(sum == h[0x4d], "Header checksum");
    Ok(d)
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
    Ok(d)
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
