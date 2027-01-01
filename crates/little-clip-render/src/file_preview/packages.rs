//! Read copied directory packages without mounting the surrounding filesystem.
use super::{Preview, Summary};
use clip_file_formats::inspection;
use little_clip_core::{
    file_format::package_markers,
    file_inventory::identity,
    file_source::{FileSource, ReadCheck, read_held_snapshot},
    kernel_interface::{DocumentResources, pin_content_directory},
};
use serde_json::Value;
use std::{
    fs::File,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

// Only list direct names from an ordinary directory. Inventory collection
// would open files to identify their formats and read through symlinks.
pub(super) fn folder(path: &Path) -> Option<Preview> {
    const LIMIT: usize = 128;
    let directory = pin_content_directory(path).ok()?;
    let revision = identity(&directory.metadata().ok()?);
    let mut entries = std::fs::read_dir(directory.anchor()).ok()?;
    let mut names = Vec::new();
    for entry in entries.by_ref().take(LIMIT) {
        let entry = entry.ok()?;
        let name = entry.file_name();
        if name.as_encoded_bytes().starts_with(b".") {
            continue;
        }
        let kind = entry.file_type().ok()?;
        names.push((!kind.is_dir(), name, entry_label(kind)));
    }
    let title = if entries.next().is_some() {
        format!("{} visible in first {LIMIT}", names.len())
    } else {
        format!("{} visible", names.len())
    };
    if identity(&directory.metadata().ok()?) != revision
        || identity(&path.metadata().ok()?) != revision
    {
        return None;
    }
    names.sort_unstable();
    let mut card = Summary::new("Folder contents", title);
    for (_, name, label) in names.into_iter().take(6) {
        card.row(
            label,
            little_clip_core::path_address::display_path(Path::new(&name)),
        );
    }
    Some(Preview::Summary(card))
}

fn entry_label(kind: std::fs::FileType) -> &'static str {
    if kind.is_dir() {
        "Folder"
    } else if kind.is_symlink() {
        "Link"
    } else if kind.is_file() {
        "File"
    } else {
        "Other"
    }
}

fn metadata_name(path: &Path) -> Option<&str> {
    match path.file_name()?.to_str()? {
        name @ (".zarray" | ".zgroup" | "zarr.json") => Some(name),
        _ => None,
    }
}

pub(super) fn candidate(path: &Path) -> bool {
    !package_markers(path).is_empty() || metadata_name(path).is_some()
}

pub(super) fn load(path: &Path, cancel: &AtomicBool) -> Option<Preview> {
    if let Some(name) = metadata_name(path) {
        let (mut file, source) = ReadCheck::default().open(path, None, cancel).ok()?;
        let result = zarr_metadata(&mut file, name)?;
        source.check_file(&file).ok()?;
        source.check().ok()?;
        return (!cancel.load(Ordering::Relaxed)).then_some(result);
    }
    directory(path, cancel)
}

fn directory(path: &Path, cancel: &AtomicBool) -> Option<Preview> {
    let markers = package_markers(path);
    let format = match *markers.first()? {
        "metadata.info" => "pxd-directory",
        "document/info" => "pxm-directory",
        _ => "zarr-directory",
    };
    let original = path.symlink_metadata().ok()?;
    if !original.is_dir() || cancel.load(Ordering::Relaxed) {
        return None;
    }
    let directory = pin_content_directory(path).ok()?;
    let revision = identity(&original);
    if identity(&directory.metadata().ok()?) != revision {
        return None;
    }
    let resources = DocumentResources::from(directory);
    let result = inspect_directory(&resources, format, markers, cancel)?;
    let current = path.symlink_metadata().ok()?;
    (current.is_dir() && identity(&current) == revision && !cancel.load(Ordering::Relaxed))
        .then_some(result)
}

fn inspect_directory(
    resources: &DocumentResources,
    format: &str,
    markers: &[&str],
    cancel: &AtomicBool,
) -> Option<Preview> {
    let (name, mut marker) = markers.iter().find_map(|name| {
        resources
            .open_reference(name)
            .ok()
            .map(|file| (*name, file))
    })?;
    let marker_source = FileSource::capture_file(&marker).ok()?;
    let result = match inspection::read_with_resources(&mut marker, format, cancel, Some(resources))
    {
        Ok(result) => super::inspector::summarize(result),
        Err(_) if format == "zarr-directory" && !cancel.load(Ordering::Relaxed) => {
            zarr_metadata(&mut marker, name)?
        }
        Err(_) => return None,
    };
    marker_source
        .check_file(&resources.open_reference(name).ok()?)
        .ok()?;
    Some(result)
}

// A copied metadata file does not authorize reads from its parent directory.
// Show only what is stored in this one JSON file.
fn zarr_metadata(file: &mut File, name: &str) -> Option<Preview> {
    let (bytes, _) = read_held_snapshot(file, 256 << 10).ok()?;
    let metadata: Value = serde_json::from_slice(&bytes).ok()?;
    let node = match (name, metadata["zarr_format"].as_u64()?) {
        (".zarray", 2) => "array",
        (".zgroup", 2) => "group",
        ("zarr.json", 3) => metadata["node_type"].as_str()?,
        _ => return None,
    };
    let version = metadata["zarr_format"].as_u64()?;
    let mut summary = Summary::new(format!("Zarr v{version} {node}"), "Metadata only");
    match node {
        "array" => {
            let shape = dimensions(&metadata["shape"])?;
            let (dtype, chunks) = if version == 2 {
                (&metadata["dtype"], &metadata["chunks"])
            } else {
                (
                    &metadata["data_type"],
                    &metadata["chunk_grid"]["configuration"]["chunk_shape"],
                )
            };
            if !dtype.is_string() && !dtype.is_array() {
                return None;
            }
            let dtype = dtype.as_str().unwrap_or("Structured type");
            summary.row("Shape", shape);
            summary.row("Type", dtype);
            if let Some(chunks) = dimensions(chunks) {
                summary.row("Chunk shape", chunks);
            }
        }
        "group" => (),
        _ => return None,
    }
    Some(Preview::Summary(summary))
}

fn dimensions(value: &Value) -> Option<String> {
    let axes = value.as_array()?;
    if axes.is_empty() {
        return Some("Scalar".into());
    }
    if axes.len() > 32 {
        return None;
    }
    let axes = axes
        .iter()
        .map(|axis| axis.as_u64().map(|n| n.to_string()))
        .collect::<Option<Vec<_>>>()?;
    Some(axes.join(" × "))
}

#[cfg(test)]
mod tests;
