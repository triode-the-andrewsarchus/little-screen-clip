//! Read copied directory packages without mounting the surrounding filesystem.
use super::{Preview, Summary};
use clip_file_formats::inspection::{self, Inspection};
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
        Ok(result) => summarize(result),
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

fn summarize(result: Inspection) -> Preview {
    if let Some(image) = result.image {
        return Preview::thumbnail(image);
    }
    let report = result.report;
    let mut summary = Summary::new(&report.title, &report.summary);
    for row in report.rows.into_iter().take(6) {
        summary.row(row.name, row.value);
    }
    Preview::Summary(summary)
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
