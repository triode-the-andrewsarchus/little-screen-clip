//! Passive readers for a retained Pixelmator project or index, Clip Studio
//! document or compressed Outlook rich text property at /input.
#![forbid(unsafe_code)]

mod index;
mod inventory;
mod picture;
#[cfg(test)]
mod tests;

use little_clip_core::{sqlite_snapshot, zip_content};
use serde_json::{Value, json};
use std::{
    fs::File,
    io::{self, Read, Write},
    os::unix::fs::FileExt,
    process::ExitCode,
};
use zip::{CompressionMethod, ZipArchive};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const MEMBER_LIMIT: usize = 16 << 20;

struct Drawing {
    header: Value,
    image: Vec<u8>,
}

impl Drawing {
    fn write(&self, mut output: impl Write) -> Result<()> {
        serde_json::to_writer(&mut output, &self.header)?;
        output.write_all(b"\n")?;
        output.write_all(&self.image)?;
        Ok(())
    }
}

fn read(file: File) -> Result<Option<Drawing>> {
    let (archive, first) = package(&file)?;
    project(archive, &file, first)
}
fn package(file: &File) -> Result<(ZipArchive<File>, u64)> {
    let mut header = [0; 12];
    file.read_exact_at(&mut header, 0)?;
    // Classic counts the leading property list in its offsets. Read the index
    // directly so even a large document never loads layer payloads here.
    let first = if &header[..8] == b"PXMDMETA" {
        12 + u64::from(u32::from_le_bytes(header[8..].try_into()?))
    } else {
        0
    };
    let archive = zip_content::absolute_package_archive(file.try_clone()?, first)?;
    Ok((archive, first))
}

fn member(archive: &mut ZipArchive<File>, file: &File, first: u64, name: &str) -> Result<Vec<u8>> {
    let index = archive
        .index_for_name(name)
        .ok_or("Missing design member")?;
    let mut entry = archive.by_index_raw(index)?;
    if entry.header_start() < first
        || !entry.is_file()
        || entry.encrypted()
        || entry.size() > MEMBER_LIMIT as u64
        || entry.compressed_size() > 32 << 20
    {
        return Err("Invalid or oversized design member".into());
    }
    if entry.crc32() != 0 || entry.compression() != CompressionMethod::Stored {
        drop(entry);
        return Ok(zip_content::entry(archive, name, MEMBER_LIMIT)?);
    }
    if entry.compressed_size() != entry.size() {
        return Err("Inconsistent stored design size".into());
    }
    let crc = local_checksum(file, entry.header_start(), name, entry.size() as u32)?;
    let mut bytes = vec![0u8; entry.size() as usize];
    entry.read_exact(&mut bytes)?;
    if crc32fast::hash(&bytes) != crc {
        return Err("Invalid local design checksum".into());
    }
    Ok(bytes)
}

// Some Classic packages leave the central CRC blank. Only accept the
// checksum of a matching, unencrypted local header without a data descriptor.
fn local_checksum(file: &File, start: u64, name: &str, size: u32) -> Result<u32> {
    let mut header = [0u8; 30];
    file.read_exact_at(&mut header, start)?;
    if &header[..4] != b"PK\x03\x04"
        || header[6] & 9 != 0
        || header[8..10] != [0; 2]
        || header[18..22] != size.to_le_bytes()
        || header[22..26] != size.to_le_bytes()
        || u16::from_le_bytes([header[26], header[27]]) as usize != name.len()
    {
        return Err("Invalid local design record".into());
    }
    let mut local = vec![0u8; name.len()];
    file.read_exact_at(&mut local, start + 30)?;
    if local != name.as_bytes() {
        return Err("Mismatched local design name".into());
    }
    Ok(u32::from_le_bytes(header[14..18].try_into()?))
}

fn project_index(
    archive: &mut ZipArchive<File>,
    file: &File,
    first: u64,
) -> Result<(rusqlite::Connection, bool)> {
    if archive.len() > 65536 {
        return Err("Too many design entries".into());
    }
    let pro = archive.index_for_name("metadata.info").is_some();
    let data = member(archive, file, first, index_key(pro))?;
    Ok((open_index(&data)?, pro))
}

fn index_key(pro: bool) -> &'static str {
    if pro {
        "metadata.info"
    } else {
        "document/info"
    }
}

fn open_index(data: &[u8]) -> Result<rusqlite::Connection> {
    if !data.starts_with(b"SQLite format 3\0") {
        return Err("Missing design database".into());
    }
    let mut db = sqlite_snapshot::open(data, MEMBER_LIMIT as i32)?;
    sqlite_snapshot::authorize_reads(&mut db)?;
    Ok(db)
}

fn project(mut archive: ZipArchive<File>, file: &File, first: u64) -> Result<Option<Drawing>> {
    let (db, pro) = project_index(&mut archive, file, first)?;
    let key = index_key(pro);
    let title = if pro {
        "Pixelmator Pro"
    } else {
        "Pixelmator Classic"
    };
    let mut layers = index::Layers::read(&db, pro)?;
    let summary = layers.summary();
    layers.rows.insert(
        0,
        index::row("Canvas", title, &format!("Layer records from {key}")),
    );
    let mut image = Vec::new();
    let mut previews = Vec::new();
    for name in clip_file_formats::inspection::pixelmator_previews(false) {
        if archive.index_for_name(name).is_none() {
            continue;
        }
        match member(&mut archive, file, first, name).and_then(picture::prepare) {
            Ok(Some(bytes)) => image = bytes,
            // Unsupported image layout. Retry in the isolated specialist.
            Ok(None) => return Ok(None),
            // A corrupt optional thumbnail must not hide valid metadata.
            Err(_) => {
                layers.limited = true;
                continue;
            }
        }
        previews.push((0, image.len()));
        layers.rows.push(index::row(
            "Saved preview",
            name.trim_start_matches("QuickLook/"),
            name,
        ));
        break;
    }
    let header = json!({
        "title":title, "summary":summary, "rows":layers.rows, "limited":layers.limited,
        "sheets":["Canvas"], "previews":previews,
    });
    Ok(Some(Drawing { header, image }))
}

fn rich_text(input: File) -> Result<()> {
    let mut data = Vec::new();
    input.take((2 << 20) + 1).read_to_end(&mut data)?;
    if !(16..=2 << 20).contains(&data.len()) {
        return Err("Invalid rich text size".into());
    }
    let length = u32::from_le_bytes(data[4..8].try_into()?) as usize;
    if length > 4 << 20 || (&data[8..12] == b"MELA" && length > data.len() - 16) {
        return Err("Invalid uncompressed rich text size".into());
    }
    let rtf = compressed_rtf::decompress_rtf(&data)?;
    if rtf.len() > 4 << 20 {
        return Err("Rich text exceeds preview limits".into());
    }
    let text = little_clip_core::document::extract_rtf_text(rtf.as_bytes(), 256 << 10)?;
    serde_json::to_writer(io::stdout().lock(), &(text.text, text.complete))?;
    Ok(())
}

fn run() -> Result<ExitCode> {
    let input =
        little_clip_core::kernel_interface::open_content(std::path::Path::new("/input"), false)?;
    let mode = std::env::args_os().nth(1);
    if mode.as_deref() == Some(std::ffi::OsStr::new("--inventory")) {
        let ext = std::env::args().nth(2).ok_or("Missing inventory format")?;
        serde_json::to_writer(io::stdout().lock(), &inventory::read(input, &ext)?)?;
    } else if mode.as_deref() == Some(std::ffi::OsStr::new("--audacity")) {
        let index = clip_file_formats::audacity::inspect_mounted(&input, "", &false.into())?;
        serde_json::to_writer(io::stdout().lock(), &index.project)?;
    } else if mode.is_some_and(|v| v == "--outlook-rtf") {
        rich_text(input)?;
    } else if let Some(drawing) = read(input)? {
        drawing.write(io::stdout().lock())?;
    } else {
        return Ok(ExitCode::from(3));
    }
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    let result = run();
    result.unwrap_or_else(|error| {
        eprintln!("{error}");
        ExitCode::FAILURE
    })
}
