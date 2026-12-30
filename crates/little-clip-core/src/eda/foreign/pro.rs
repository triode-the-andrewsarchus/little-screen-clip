//! The CLI importer cannot choose a PCB inside a project. Project thumbnails
//! use a bounded native drawing. Selecting a board feeds only that layout and
//! its library data to the existing sandbox, with no writable source paths.
mod drawing;
#[cfg(test)]
mod tests;

use super::{MAX_BYTES, board, check_cancelled, import_snapshot};
use crate::{
    eda::{Document, drawing::Drawing},
    file_source::{FileSource, ReadCheck, read_held_snapshot},
    zip_content,
};
use serde_json::Value;
use std::{
    io::{Cursor, Write},
    path::Path,
    sync::atomic::AtomicBool,
};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

const FAMILY: &str = "EasyEDA Pro PCB";
const CANCELLED: &str = "EasyEDA Pro preview cancelled";
const MAX_LAYOUTS: usize = 64;
type Archive<'a> = ZipArchive<Cursor<&'a [u8]>>;

/// A board declared in a project. The id is a manifest key, never a path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EasyEdaLayout {
    id: String,
    /// Human-readable layout name supplied by the project.
    pub name: String,
}

impl EasyEdaLayout {
    fn member(&self) -> String {
        format!("PCB/{}.epcb", self.id)
    }

    /// Import this board from the exact source revision used for its overview.
    ///
    /// # Errors
    /// Reports stale sources, malformed or oversized projects, conversion
    /// failures and cancellation. Run this on a read worker.
    pub fn load(&self, source: &FileSource, cancel: &AtomicBool) -> Result<Document, String> {
        check_cancelled(cancel, CANCELLED)?;
        let (mut file, _) = ReadCheck::default().open(source.path(), Some(source), cancel)?;
        let (bytes, _) = read_held_snapshot(&mut file, MAX_BYTES).map_err(|e| e.to_string())?;
        source.check_file(&file)?;
        let snapshot = self.isolate(&bytes, cancel)?;
        let imported = import_snapshot(FAMILY, "epro", snapshot, cancel)?;
        let doc = board(imported, cancel)?;
        source.check_file(&file)?;
        Ok(doc)
    }

    fn isolate(&self, bytes: &[u8], cancel: &AtomicBool) -> Result<Vec<u8>, String> {
        let mut archive = zip_content::archive(bytes)?;
        let metadata = self.selected_manifest(manifest(&mut archive)?)?;
        let mut output = ZipWriter::new(Cursor::new(Vec::new()));
        let mut remaining = MAX_BYTES;
        add(&mut output, "project.json", &metadata, &mut remaining)?;
        let members = archive
            .file_names()
            .flatten()
            .filter(|name| footprint(name))
            .map(|name| name.into_owned())
            .collect::<Vec<_>>();
        for name in std::iter::once(self.member()).chain(members) {
            check_cancelled(cancel, CANCELLED)?;
            let data = zip_content::entry(&mut archive, &name, remaining)?;
            add(&mut output, &name, &data, &mut remaining)?;
        }
        let data = output.finish().map_err(|e| e.to_string())?.into_inner();
        if data.len() > MAX_BYTES {
            return Err("Selected PCB and footprints exceed 32 MiB".into());
        }
        Ok(data)
    }

    fn selected_manifest(&self, mut project: Value) -> Result<Vec<u8>, String> {
        if !layouts(&project)?.contains(self) {
            return Err("Selected PCB is no longer in the project".into());
        }
        if let Some(pcbs) = project["pcbs"].as_object_mut() {
            pcbs.retain(|id, _| id == &self.id);
        }
        if let Some(boards) = project.get_mut("boards").and_then(Value::as_object_mut) {
            boards.retain(|_, board| board["pcb"].as_str() == Some(&self.id));
        }
        serde_json::to_vec(&project).map_err(|e| e.to_string())
    }
}

fn add(
    output: &mut ZipWriter<Cursor<Vec<u8>>>,
    name: &str,
    data: &[u8],
    remaining: &mut usize,
) -> Result<(), String> {
    *remaining = remaining
        .checked_sub(data.len())
        .ok_or("PCB expansion limit reached")?;
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    output
        .start_file(name, options)
        .map_err(|e| e.to_string())?;
    output.write_all(data).map_err(|e| e.to_string())
}

fn valid_id(id: &str) -> bool {
    (1..=96).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn footprint(name: &str) -> bool {
    name.strip_prefix("FOOTPRINT/")
        .and_then(|n| n.strip_suffix(".efoo"))
        .is_some_and(valid_id)
}

fn manifest(archive: &mut Archive<'_>) -> Result<Value, String> {
    let metadata = zip_content::entry(archive, "project.json", 2 << 20)?;
    serde_json::from_slice(&metadata).map_err(|_| "Invalid EasyEDA Pro project metadata".into())
}

fn layouts(project: &Value) -> Result<Vec<EasyEdaLayout>, String> {
    let pcbs = project["pcbs"]
        .as_object()
        .ok_or("Missing EasyEDA Pro board list")?;
    if !(1..=MAX_LAYOUTS).contains(&pcbs.len()) {
        return Err(format!(
            "EasyEDA Pro project has {} layouts. Expected 1–{MAX_LAYOUTS}.",
            pcbs.len()
        ));
    }
    pcbs.iter()
        .map(|(id, entry)| {
            if !valid_id(id) {
                return Err("Invalid EasyEDA Pro layout id".into());
            }
            let title = entry
                .as_str()
                .or_else(|| entry["title"].as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(id);
            let name = title
                .chars()
                .filter(|c| !c.is_control())
                .take(128)
                .collect();
            Ok(EasyEdaLayout {
                id: id.clone(),
                name,
            })
        })
        .collect()
}

pub(in crate::eda) fn overview(
    path: &Path,
    bytes: &[u8],
    multiple_only: bool,
    cancel: &AtomicBool,
) -> Result<Option<Document>, String> {
    if !matches!(super::extension(path), Some("epro" | "zip"))
        || super::detect(path, bytes) != Some(FAMILY)
    {
        return Ok(None);
    }
    check_cancelled(cancel, CANCELLED)?;
    let mut archive = zip_content::archive(bytes)?;
    if archive.index_for_name("project.json").is_none() {
        return Ok(None);
    }
    let project = manifest(&mut archive)?;
    let layouts = layouts(&project)?;
    let drawing = if let [layout] = layouts.as_slice() {
        if multiple_only {
            return Ok(None);
        }
        // Keep the existing full importer for unsupported single-board variants.
        let mut remaining = MAX_BYTES;
        let Ok(tile) = drawing::plan(&mut archive, layout, &mut remaining)
            .and_then(|input| input.read(&mut archive, layout.name.clone(), cancel))
        else {
            check_cancelled(cancel, CANCELLED)?;
            return Ok(None);
        };
        tile.finish(&[])?
    } else {
        contact_sheet(&mut archive, layouts, cancel)?
    };
    Ok(Some(Document::Drawing(Box::new(drawing))))
}

fn contact_sheet(
    archive: &mut Archive<'_>,
    layouts: Vec<EasyEdaLayout>,
    cancel: &AtomicBool,
) -> Result<Drawing, String> {
    let count = layouts.len();
    // Library cells fit each layout independently. Compare must never treat
    // two such overviews as drawings in a shared coordinate system.
    let mut sheet = Drawing::new(FAMILY, format!("{count} PCB layouts"), "cells");
    let columns = (count as f64).sqrt().ceil() as usize;
    let mut remaining = MAX_BYTES;
    const GROUP: usize = 4;
    for (group, batch) in layouts.chunks(GROUP).enumerate() {
        check_cancelled(cancel, CANCELLED)?;
        let tiles = drawing::tiles(archive, batch, &mut remaining, cancel);
        for (offset, (layout, tile)) in batch.iter().zip(tiles).enumerate() {
            let i = group * GROUP + offset;
            // The tiny stroke font cannot represent arbitrary project languages.
            // Place the number in the cell and keep the name in the Unicode UI.
            let center = [(i % columns) as f64 + 0.5, -((i / columns) as f64) - 0.85];
            sheet.label("Layouts", center, &(i + 1).to_string());
            sheet
                .details
                .push((format!("Layout {}", i + 1), layout.name.clone()));
            match tile {
                Ok(tile) => sheet.append_tile(tile, i, columns)?,
                Err(e) => {
                    check_cancelled(cancel, CANCELLED)?;
                    sheet.notes.push(format!("{} · {e}", layout.name));
                }
            }
        }
    }
    sheet.notes.push("Layout overview · routes, vias, outlines and placement centers. Select a board for its imported footprints and nets.".into());
    sheet.layouts = layouts;
    sheet.finish(&[])
}
