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

fn stream_name(keys: &HashMap<String, String>) -> Result<&str> {
    keys.get("content/root.dat")
        .or_else(|| keys.get("content/riffdata.cdr"))
        .map(String::as_str)
        .ok_or_else(|| "Missing CorelDRAW document stream".into())
}

fn validate_stream(
    doc: &mut Drawing,
    zip: &mut zip::ZipArchive<File>,
    keys: &HashMap<String, String>,
) -> Result<()> {
    let root = stream_name(keys)?;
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

fn drawing_stream(file: &File) -> Result<Vec<u8>> {
    if region(file, 0, 4)? == b"RIFF" {
        let len = file.metadata().map_err(|e| e.to_string())?.len();
        region(file, 0, len.min(4 << 20))
    } else {
        let mut zip =
            zip_content::package_archive(file.try_clone().map_err(|e| e.to_string())?, 0)?;
        let keys = package_names(&zip)?;
        let root = stream_name(&keys)?;
        zip_content::entry(&mut zip, root, 4 << 20)
    }
}

pub(super) fn inventory(file: &File) -> Result<super::super::LayoutInfo> {
    let data = drawing_stream(file)?;
    if data.get(..4) != Some(b"RIFF") || data.get(8..11) != Some(b"CDR") {
        return Err("Invalid CorelDRAW stream".into());
    }
    let mut info = super::super::LayoutInfo {
        version: String::from_utf8_lossy(data.get(8..12).ok_or("Short CDR header")?).into_owned(),
        ..Default::default()
    };
    let end = 8 + le32_at(&data, 4)? as usize;
    if let Some(body) = data.get(12..end)
        && let Some([pages, layers, objects]) = list_counts(body)
    {
        info.pages = Some(pages);
        info.layers = Some(layers);
        info.objects = Some(objects);
    }
    Ok(info)
}

// Count only real RIFF lists. Compressed streams and partial records have
// unknown totals. A tag-like byte sequence in a preview must never count.
fn list_counts(body: &[u8]) -> Option<[usize; 3]> {
    let mut counts = [0; 3];
    let mut pending = vec![body];
    let mut budget = 65536usize;
    while let Some(mut slice) = pending.pop() {
        while !slice.is_empty() {
            budget = budget.checked_sub(1)?;
            let len = le32_at(slice, 4).ok()? as usize;
            if &slice[..4] == b"LIST" {
                let list = slice.get(8..8 + len)?;
                match list.get(..4)? {
                    b"page" => counts[0] += 1,
                    b"layr" => counts[1] += 1,
                    b"obj " => counts[2] += 1,
                    b"cmpr" => return None,
                    _ => {}
                }
                pending.push(&list[4..]);
            }
            slice = slice.get(8 + len.next_multiple_of(2)..)?;
        }
    }
    (counts[0] > 0).then_some(counts)
}
