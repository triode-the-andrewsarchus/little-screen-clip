//! Metadata from cartridge dumps. Read only the fixed header windows, plus
//! the original DS menu icon and two title slots when a banner is present.
mod handheld;
mod home;
#[cfg(test)]
mod tests;

use little_clip_core::{
    file_source::{FileSource, open_regular_file},
    item::ImageThumbnail,
};
use std::{
    fs::File,
    os::unix::fs::FileExt,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

pub use little_clip_core::file_format::CartridgeKind as Platform;

pub fn platform_name(platform: Platform) -> &'static str {
    match platform {
        Platform::Nes => "Nintendo Entertainment System",
        Platform::N64 => "Nintendo 64",
        Platform::Ds => "Nintendo DS",
        Platform::Gba => "Game Boy Advance",
        Platform::Gb => "Game Boy",
        Platform::Gbc => "Game Boy Color",
        Platform::Snes => "Super Nintendo / Super Famicom",
        Platform::Genesis => "Mega Drive / Genesis",
        Platform::MasterSystem => "Master System",
        Platform::GameGear => "Game Gear",
    }
}

/// Only reported fields appear here. A valid header is not proof of a complete dump.
pub struct Document {
    pub platform: Platform,
    pub bytes: u64,
    pub title: String,
    pub facts: Vec<(&'static str, String)>,
    pub notices: Vec<String>,
    pub header_offset: u64,
    /// The stored bytes, even for byte-swapped dumps.
    pub header: Vec<u8>,
    pub icon: Option<ImageThumbnail>,
}

impl Document {
    pub fn read(path: &Path, cancel: &AtomicBool) -> Result<Self, String> {
        let kind = Platform::for_path(path).ok_or("Unsupported cartridge type")?;
        let file = open_regular_file(path, true).map_err(|e| e.to_string())?;
        let source = FileSource::capture_file(&file)?;
        let rom = Rom {
            file: &file,
            size: source.observed_size(),
            cancel,
        };
        let doc = match kind {
            Platform::Nes => home::nes(&rom),
            Platform::N64 => home::n64(&rom),
            Platform::Ds => handheld::ds(&rom),
            Platform::Gba => handheld::advance(&rom),
            Platform::Gb | Platform::Gbc => handheld::game_boy(&rom),
            Platform::Snes => home::snes(&rom),
            Platform::Genesis => home::genesis(&rom),
            Platform::MasterSystem | Platform::GameGear => home::sega8(&rom),
        }?;
        rom.active()?;
        source.check_file(&file)?;
        Ok(doc)
    }

    fn field(&mut self, label: &'static str, value: impl ToString) {
        let value = value.to_string();
        if !value.is_empty() {
            self.facts.push((label, value));
        }
    }

    fn code(&mut self, code: &[u8]) {
        self.field("Game code", text(code));
        if let Some(region) = code.last().and_then(|c| match c {
            b'J' => Some("Japan"),
            b'E' => Some("North America"),
            b'P' => Some("Europe"),
            b'K' => Some("Korea"),
            b'D' => Some("Germany"),
            b'F' => Some("France"),
            b'I' => Some("Italy"),
            b'S' => Some("Spain"),
            b'A' => Some("Worldwide"),
            _ => None,
        }) {
            self.field("Market hint", region);
        }
    }

    fn header_check(&mut self, valid: bool, name: &'static str) {
        if valid {
            self.field(name, "Matches");
        } else {
            self.notices.push(format!("{name} mismatch"));
        }
    }
}

struct Rom<'a> {
    file: &'a File,
    size: u64,
    cancel: &'a AtomicBool,
}

impl Rom<'_> {
    fn active(&self) -> Result<(), String> {
        if self.cancel.load(Ordering::Relaxed) {
            Err("Cartridge inspection cancelled".into())
        } else {
            Ok(())
        }
    }

    fn window<const N: usize>(&self, offset: u64) -> Result<[u8; N], String> {
        self.active()?;
        if offset.saturating_add(N as u64) > self.size {
            return Err(format!("Missing {N} header bytes at 0x{offset:X}"));
        }
        let mut bytes = [0; N];
        self.file
            .read_exact_at(&mut bytes, offset)
            .map_err(|e| e.to_string())?;
        Ok(bytes)
    }

    fn document(&self, platform: Platform, header_offset: u64, header: &[u8]) -> Document {
        Document {
            platform,
            bytes: self.size,
            title: String::new(),
            facts: Vec::new(),
            notices: Vec::new(),
            header_offset,
            header: header.into(),
            icon: None,
        }
    }
}

fn text(data: &[u8]) -> String {
    data.iter()
        .take_while(|b| **b != 0)
        .map(|&b| match b {
            0x20..=0x7e => char::from(b),
            0xa1..=0xdf => char::from_u32(0xff61 + u32::from(b - 0xa1)).unwrap_or('�'),
            _ => '�',
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
