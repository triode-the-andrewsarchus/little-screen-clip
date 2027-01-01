//! Altium's framed OLE documents and project manifests. Only the selected
//! snapshot is inspected. Paths, linked templates and component models are data.
//! Record layout notes: https://github.com/alplabai/signex-altium-import/blob/d6d7ddbc2aa5804938783b1150a20cf34870f032/docs/FORMAT_NOTES.md

mod board;
mod footprint;
pub(super) use board::draw as draw_routing;
mod schematic;
#[cfg(test)]
mod tests;

use super::{MAX_BYTES, check_cancelled, drawing::Drawing};
use cfb::CompoundFile;
use std::{
    borrow::Cow,
    io::{Cursor, Read},
    path::Path,
    sync::atomic::AtomicBool,
};

const DOC: &str = "Altium schematic";
const PROJECT: &str = "Altium project";
const SYMBOLS: &str = "Altium symbol library";
const FOOTPRINTS: &str = "Altium footprint library";
const OLE: &[u8] = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1";
const SYMBOL_LIMIT: usize = 64;
type Container<'a> = CompoundFile<Cursor<&'a [u8]>>;

fn family(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?;
    [
        ("SchDoc", DOC),
        ("SchLib", SYMBOLS),
        ("PcbLib", FOOTPRINTS),
        ("PrjPcb", PROJECT),
    ]
    .into_iter()
    .find_map(|(suffix, name)| ext.eq_ignore_ascii_case(suffix).then_some(name))
}

/// A suffix hint for the inventory's bounded probe.
pub fn candidate(path: &Path) -> bool {
    family(path).is_some()
}

fn text_head(bytes: &[u8]) -> &[u8] {
    bytes
        .strip_prefix(b"\xef\xbb\xbf")
        .unwrap_or(bytes)
        .trim_ascii_start()
}

/// Admit Altium candidates with a compatible container or text header.
pub fn detect(path: &Path, prefix: &[u8]) -> Option<&'static str> {
    let name = family(path)?;
    let head = text_head(prefix);
    match name {
        PROJECT => head.starts_with(b"[Design]").then_some(name),
        DOC if head.starts_with(b"|HEADER=Protel for Windows - Schematic Capture") => Some(name),
        _ => prefix.starts_with(OLE).then_some(name),
    }
}

/// Read one schematic, a contact sheet of library items or a project index.
///
/// # Errors
/// Returns a diagnostic on malformed records, resource limits or cancellation.
pub fn read(path: &Path, bytes: &[u8], cancel: &AtomicBool) -> Result<Drawing, String> {
    check_cancelled(cancel, "Altium preview cancelled")?;
    if bytes.len() > MAX_BYTES {
        return Err("Altium input exceeds 32 MiB".into());
    }
    let kind = detect(path, bytes).ok_or("Invalid Altium document header")?;
    let title = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let mut drawing = Drawing::new(
        kind,
        title,
        match kind {
            DOC => "mm",
            PROJECT => "rows",
            _ => "cells",
        },
    );
    if kind == PROJECT {
        project(&mut drawing, bytes, cancel)?;
    } else if !bytes.starts_with(OLE) {
        schematic::draw(&mut drawing, text_head(bytes), false, cancel)?;
    } else {
        compound_document(&mut drawing, bytes, cancel)?;
    }
    Ok(drawing)
}

pub(super) fn metrics(
    ext: &str,
    bytes: &[u8],
    out: &mut super::Inventory,
    cancel: &AtomicBool,
) -> Result<(), String> {
    if ext == "prjpcb" {
        let text = decode(text_head(bytes));
        let docs = documents(&text, 4096, cancel)?;
        if docs.len() <= 4096 {
            out.files = Some(docs.len());
            out.sheets = Some(
                docs.iter()
                    .filter(|s| family(Path::new(s)) == Some(DOC))
                    .count(),
            );
            out.boards = Some(
                docs.iter()
                    .filter(|s| s.to_ascii_lowercase().ends_with(".pcbdoc"))
                    .count(),
            );
        }
        return Ok(());
    }
    if ext == "schdoc" && !bytes.starts_with(OLE) {
        return schematic::metrics(text_head(bytes), false, out, cancel);
    }
    let mut file = CompoundFile::open(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    match ext {
        "schdoc" => {
            let header = stream(&mut file, Path::new("FileHeader"), &mut (4 << 20))?;
            let mut records = &header[..];
            frame(&mut records)?;
            schematic::metrics(records, true, out, cancel)?;
        }
        "schlib" => out.symbols = Some(library_paths(4096, &file, true, cancel)?.len()),
        "pcblib" => out.footprints = Some(library_paths(4096, &file, false, cancel)?.len()),
        _ => board::metrics(&mut file, out),
    }
    Ok(())
}

fn compound_document(
    drawing: &mut Drawing,
    bytes: &[u8],
    cancel: &AtomicBool,
) -> Result<(), String> {
    let kind = drawing.name;
    let mut compound =
        CompoundFile::open(Cursor::new(bytes)).map_err(|e| format!("Altium storage: {e}"))?;
    let mut budget = MAX_BYTES;
    let header = stream(&mut compound, Path::new("FileHeader"), &mut budget)?;
    let mut records = &header[..];
    let (_, first) = frame(&mut records)?;
    match kind {
        DOC if first.starts_with(b"|HEADER=Protel for Windows - Schematic Capture") => {
            schematic::draw(drawing, records, true, cancel)?
        }
        SYMBOLS if first.starts_with(b"|HEADER=Protel for Windows - Schematic Library") => {
            library(drawing, &mut compound, budget, cancel)?
        }
        // PCB libraries count the text, excluding the short-string length byte.
        FOOTPRINTS
            if header.get(4..32).is_some_and(|h| {
                matches!(
                    h,
                    b"\x1bPCB 5.0 Binary Library File" | b"\x1bPCB 6.0 Binary Library File"
                )
            }) =>
        {
            library(drawing, &mut compound, budget, cancel)?
        }
        _ => return Err("Unrecognized Altium FileHeader stream".into()),
    }
    Ok(())
}

fn stream(
    compound: &mut Container<'_>,
    path: &Path,
    budget: &mut usize,
) -> Result<Vec<u8>, String> {
    let stream = compound
        .open_stream(path)
        .map_err(|e| format!("Altium stream {}: {e}", path.display()))?;
    if stream.len() > *budget as u64 {
        return Err("Altium stream budget exceeded".into());
    }
    let mut data = Vec::new();
    stream
        .take(*budget as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    *budget = budget
        .checked_sub(data.len())
        .ok_or("Altium stream budget exceeded")?;
    Ok(data)
}

fn library_paths(
    limit: usize,
    compound: &Container<'_>,
    is_symbol: bool,
    cancel: &AtomicBool,
) -> Result<Vec<(String, std::path::PathBuf)>, String> {
    let mut paths = Vec::new();
    for (index, item) in compound
        .read_root_storage()
        .filter(|e| e.is_storage())
        .enumerate()
    {
        if index >= 4096 {
            return Err("Excessive library directory entries".into());
        }
        check_cancelled(cancel, "Library preview cancelled")?;
        let data = item.path().join("Data");
        if !compound.is_stream(&data)
            || (!is_symbol && !compound.is_stream(item.path().join("Parameters")))
        {
            continue;
        }
        paths.push((item.name().to_owned(), data));
        if paths.len() > limit {
            break;
        }
    }
    Ok(paths)
}

fn library(
    out: &mut Drawing,
    compound: &mut Container<'_>,
    mut budget: usize,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let is_symbol = out.name == SYMBOLS;
    let mut paths = library_paths(SYMBOL_LIMIT, compound, is_symbol, cancel)?;
    if paths.len() > SYMBOL_LIMIT {
        paths.truncate(SYMBOL_LIMIT);
        out.notes
            .push("Showing the first 64 library entries.".into());
    }
    let columns = (paths.len() as f64).sqrt().ceil() as usize;
    let mut displayed = 0;
    for (name, path) in paths {
        check_cancelled(cancel, "Library preview cancelled")?;
        let data = stream(compound, &path, &mut budget)?;
        let mut tile = Drawing::new(out.name, name, "mm");
        if is_symbol {
            schematic::draw(&mut tile, &data, true, cancel)?;
        } else {
            footprint::decode(&mut tile, &data, cancel)?;
        }
        if tile.is_empty() {
            out.details
                .push((tile.title, "No supported objects".into()));
            continue;
        }
        out.details.push((
            tile.title.clone(),
            tile.layers
                .iter()
                .map(|(l, n)| format!("{n} {l}"))
                .collect::<Vec<_>>()
                .join(" · "),
        ));
        out.append_tile(tile, displayed, columns)?;
        displayed += 1;
    }
    if displayed == 0 {
        return Err("No supported library drawings".into());
    }
    out.title = format!("{} · {displayed} entries", out.title);
    out.notes
        .push("Each library item is scaled independently. Locations are display cells.".into());
    out.notes.push(if is_symbol {"Current part and display mode. Pin text and curves are approximate. Images and models stay unlinked."} else {"Approximate pad stacks and fills. Regions, 3D bodies and font outlines are omitted."}.into());
    Ok(())
}

fn documents<'a>(text: &'a str, limit: usize, cancel: &AtomicBool) -> Result<Vec<&'a str>, String> {
    let mut docs = Vec::new();
    let mut is_document = false;
    for (i, line) in text.lines().enumerate() {
        if i.is_multiple_of(256) {
            check_cancelled(cancel, "Project preview cancelled")?;
        }
        if line.starts_with('[') {
            is_document = line
                .strip_prefix("[Document")
                .and_then(|s| s.strip_suffix(']'))
                .is_some_and(|n| n.parse::<usize>().is_ok());
        } else if is_document
            && let Some(path) = line
                .strip_prefix("DocumentPath=")
                .map(str::trim)
                .filter(|v| !v.is_empty())
        {
            docs.push(path);
            if docs.len() > limit {
                break;
            }
        }
    }
    Ok(docs)
}

fn project(out: &mut Drawing, bytes: &[u8], cancel: &AtomicBool) -> Result<(), String> {
    let text = decode(text_head(bytes));
    for (i, path) in documents(&text, 128, cancel)?.into_iter().enumerate() {
        if i == 128 {
            out.notes.push("Showing the first 128 documents.".into());
            break;
        }
        let layer = match family(Path::new(path)) {
            Some(DOC) => "Schematics",
            Some(SYMBOLS | FOOTPRINTS) => "Libraries",
            _ if path.to_ascii_lowercase().ends_with(".pcbdoc") => "Boards",
            _ => "Other documents",
        };
        let y = -(i as f64);
        out.rect(layer, [0., y], [18., y - 0.88]);
        out.label(
            layer,
            [0.38, y - 0.43],
            path.rsplit(['/', '\\']).next().unwrap_or(path),
        );
        out.details
            .push((layer.into(), path.chars().take(512).collect()));
    }
    if out.details.is_empty() {
        return Err("Altium project lists no documents".into());
    }
    out.title = format!("{} · {} documents", out.title, out.details.len());
    out.notes
        .push("Generated project index in manifest order. Referenced files are not opened.".into());
    Ok(())
}

fn decode(bytes: &[u8]) -> Cow<'_, str> {
    std::str::from_utf8(bytes)
        .map(Cow::Borrowed)
        .unwrap_or_else(|_| encoding_rs::WINDOWS_1252.decode(bytes).0)
}

fn take<'a>(data: &mut &'a [u8], n: usize) -> Result<&'a [u8], String> {
    let (front, tail) = data.split_at_checked(n).ok_or("Truncated Altium record")?;
    *data = tail;
    Ok(front)
}

fn frame<'a>(data: &mut &'a [u8]) -> Result<(u8, &'a [u8]), String> {
    let header = take(data, 4)?;
    let n = u32::from_le_bytes([header[0], header[1], header[2], 0]) as usize;
    Ok((header[3], take(data, n)?))
}

fn short_text<'a>(data: &mut &'a [u8]) -> Result<Cow<'a, str>, String> {
    let n = take(data, 1)?[0] as usize;
    Ok(decode(take(data, n)?))
}

// Tightly bound tessellation for partial arcs. Angles run counterclockwise.
fn arc(
    out: &mut Drawing,
    layer: &str,
    center: [f64; 2],
    radius: f64,
    start: f64,
    end: f64,
    width: f64,
) {
    if !radius.is_finite() || radius <= 0.0 || !start.is_finite() || !end.is_finite() {
        return;
    }
    let span = (end - start).rem_euclid(360.);
    if span < 0.00001 {
        out.circle(layer, center, radius, false);
        return;
    }
    let n = (span / 6.).ceil() as u32;
    let point = |i: u32| {
        let (s, c) = (start + span * f64::from(i) / f64::from(n))
            .to_radians()
            .sin_cos();
        [center[0] + radius * c, center[1] + radius * s]
    };
    for i in 0..n {
        out.line(layer, point(i), point(i + 1), width);
    }
}
