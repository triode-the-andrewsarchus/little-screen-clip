//! CorelDRAW stream and package headers. Never extract package paths.
use super::{Drawing, File, Import, MAX_PNG, Result, le32_at, region};
use little_clip_core::zip_content;
use std::{collections::HashMap, io::Read};

pub(super) fn inspect(doc: &mut Drawing, file: &File, len: u64) -> Result<Import> {
    let header = region(file, 0, 12)?;
    if header.starts_with(b"RIFF") {
        let size = u64::from(le32_at(&header, 4)?);
        if size <= 4 || size + 8 > len || !header[8..].starts_with(b"CDR") {
            return Err("Invalid CorelDRAW RIFF header".into());
        }
        doc.row(
            "RIFF drawing",
            String::from_utf8_lossy(&header[8..]),
            format!("{} bytes", size + 8),
            None,
        );
        return Ok(Import::Vector);
    }
    if !header.starts_with(b"PK\x03\x04") {
        return Err("Expected a CorelDRAW RIFF drawing or ZIP package".into());
    }
    let mut zip = zip_content::package_archive(file.try_clone().map_err(|e| e.to_string())?, 0)?;
    let keys = package_names(&zip)?;
    validate_stream(doc, &mut zip, &keys)?;
    Ok(saved_preview(doc, &mut zip, &keys))
}

fn package_names(zip: &zip::ZipArchive<File>) -> Result<HashMap<String, String>> {
    if zip.len() > 20_000 {
        return Err("CorelDRAW package has too many entries".into());
    }
    let keys = zip
        .file_names()
        .map(|name| {
            let name = name.map_err(|e| e.to_string())?;
            Ok((name.to_ascii_lowercase(), name.into_owned()))
        })
        .collect::<Result<HashMap<_, _>>>()?;
    if keys.len() != zip.len() {
        return Err("Ambiguous CorelDRAW package paths".into());
    }
    Ok(keys)
}

fn validate_stream(
    doc: &mut Drawing,
    zip: &mut zip::ZipArchive<File>,
    keys: &HashMap<String, String>,
) -> Result<()> {
    let root = keys
        .get("content/root.dat")
        .or_else(|| keys.get("content/riffdata.cdr"))
        .ok_or("Missing CorelDRAW document stream")?;
    let mut stream = zip.by_name(root).map_err(|e| e.to_string())?;
    let mut header = [0; 12];
    stream.read_exact(&mut header).map_err(|e| e.to_string())?;
    if !header.starts_with(b"RIFF") || &header[8..11] != b"CDR" {
        return Err("Invalid CorelDRAW document stream".into());
    }
    doc.row(
        "CorelDRAW package",
        format!("{} entries", keys.len()),
        root,
        None,
    );
    doc.row(
        "Drawing stream",
        String::from_utf8_lossy(&header[8..]),
        format!("{} bytes", stream.size()),
        None,
    );
    Ok(())
}

fn saved_preview(
    doc: &mut Drawing,
    zip: &mut zip::ZipArchive<File>,
    keys: &HashMap<String, String>,
) -> Import {
    let mut remaining = 32 << 20;
    for key in [
        "previews/page1.png",
        "previews/thumbnail.png",
        "previews/preview.png",
    ] {
        let Some(name) = keys.get(key) else { continue };
        let Ok(data) = zip_content::entry(zip, name, remaining.min(MAX_PNG)) else {
            continue;
        };
        remaining -= data.len();
        if !data.starts_with(b"\x89PNG\r\n\x1a\n") {
            continue;
        }
        doc.preview(0, &data);
        if !doc.art.previews.is_empty() {
            doc.row("Saved preview", name, "", None);
            return Import::Saved;
        }
    }
    Import::Vector
}
