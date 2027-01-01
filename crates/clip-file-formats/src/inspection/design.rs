//! Keep the isolated reader pinned to the database and Quick Look images.
//! Only the full viewer can load individual, validated bitmap members.
mod affinity;
pub use affinity::{AffinityHeader, affinity_inventory};
pub mod layers;
mod pixlr;

use super::{AtomicBool, File, FileSource, Inspection, Ordering, Visual, artwork, sandbox};
use little_clip_core::kernel_interface::DocumentResources;
use std::io::{self, Read, Seek};
use std::os::unix::fs::FileExt;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

const SCRIPT: &str = concat!(
    include_str!("artwork_packet.py"),
    include_str!("design/layers.py"),
    include_str!("design/reader.py")
);

/// Query only the retained index. Folder packages pass the observed SQLite
/// marker directly and need no access to assets, previews or sibling files.
pub fn layer_inventory(
    file: &mut File,
    ext: &str,
    cancel: &AtomicBool,
) -> Result<little_clip_core::image_document::Inventory, String> {
    if ext == "pxd" {
        let mut byte = [0];
        file.read_exact_at(&mut byte, 0)
            .map_err(|e| e.to_string())?;
        if byte[0] == 0x78 {
            return pixlr::inventory(file);
        }
    }
    let reply = sandbox::Worker::Design
        .read(file, &["--inventory".into(), ext.into()], cancel)?
        .ok_or("Design reader unavailable")?;
    serde_json::from_slice(&reply).map_err(|e| e.to_string())
}

pub(super) fn read(file: &mut File, ext: &str, cancel: &AtomicBool) -> Result<Inspection, String> {
    if matches!(ext, "afdesign" | "afphoto" | "afpub") {
        return affinity::read(file, ext, cancel);
    }
    let mut prefix = [0; 8];
    file.read_at(&mut prefix, 0).map_err(|e| e.to_string())?;
    if ext == "pxd" && prefix[0] == 0x78 {
        return pixlr::read(file, cancel);
    }
    if !prefix.starts_with(b"PK\x03\x04") && &prefix != b"PXMDMETA" {
        return Err("Unrecognized image document".into());
    }
    pixelmator(file, None, cancel, false)
}

/// Opt in only on open. Scrolling and Canvas use the saved composite.
pub fn read_layered_design(
    file: &mut File,
    ext: &str,
    cancel: &AtomicBool,
    root: Option<&DocumentResources>,
) -> Result<Inspection, String> {
    let source = FileSource::capture_file(file)?;
    let mut prefix = [0; 1];
    file.read_at(&mut prefix, 0).map_err(|e| e.to_string())?;
    let doc = match (ext, root) {
        ("pxd", _) if prefix[0] == 0x78 => pixlr::read(file, cancel)?,
        ("pxd" | "pxm", _) => pixelmator(file, None, cancel, true)?,
        ("pxd-directory" | "pxm-directory", Some(dir)) => bundle(file, dir, cancel, true)?,
        _ => return Err("No accessible Pixelmator package".into()),
    };
    source.check_file(file)?;
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled design preview".into());
    }
    Ok(doc)
}

fn pixelmator(
    file: &File,
    root: Option<&DocumentResources>,
    cancel: &AtomicBool,
    full: bool,
) -> Result<Inspection, String> {
    let args = if full {
        vec!["layers".to_owned()]
    } else {
        vec![]
    };
    let packet = if !full && let Some(packet) = sandbox::Worker::Design.read(file, &[], cancel)? {
        packet
    } else {
        sandbox::run(file, SCRIPT, &args, true, cancel)?
    };
    let mut result = if full {
        match layers::decode(&packet, root, cancel) {
            Ok(result) => result,
            Err(_) if !cancel.load(Ordering::Relaxed) => {
                // Unknown layer schema must not disable a readable saved picture.
                let mut saved = pixelmator(file, None, cancel, false)?;
                saved.report.limited = true;
                saved.report.summary += " · Layer data unavailable";
                return Ok(saved);
            }
            Err(error) => return Err(error),
        }
    } else {
        artwork::decode(&packet, cancel)?
    };
    if result.image.is_none() {
        result.report.visual = Visual::List;
        result.report.summary += " · No saved preview available";
    }
    Ok(result)
}

// Reuse the single-file reader without exposing an entire bundle to Python.
// The marker must be the same regular file used to identify this package.
pub(super) fn read_directory(
    file: &File,
    dir: &DocumentResources,
    cancel: &AtomicBool,
) -> Result<Inspection, String> {
    bundle(file, dir, cancel, false)
}

fn package_marker(
    file: &File,
    dir: &DocumentResources,
) -> Result<(&'static str, FileSource), String> {
    let marker = FileSource::capture_file(file)?;
    let name = ["metadata.info", "document/info"]
        .into_iter()
        .find(|name| {
            dir.open_reference(name)
                .is_ok_and(|handle| marker.check_file(&handle).is_ok())
        })
        .ok_or("Pixelmator metadata changed")?;
    Ok((name, marker))
}

fn bundle(
    file: &File,
    dir: &DocumentResources,
    cancel: &AtomicBool,
    full: bool,
) -> Result<Inspection, String> {
    let (name, marker) = package_marker(file, dir)?;
    let mut source = tempfile::NamedTempFile::new().map_err(|e| e.to_string())?;
    let mut snapshot = ZipWriter::new(source.as_file_mut());
    store(&mut snapshot, name, file, &marker, cancel)?;
    let mut members = vec![(name, marker)];
    if let Some((name, handle, identity)) = saved_picture(dir, full)? {
        store(&mut snapshot, name, &handle, &identity, cancel)?;
        members.push((name, identity));
    }
    let result = pixelmator(
        snapshot.finish().map_err(|e| e.to_string())?,
        Some(dir),
        cancel,
        full,
    )?;
    for (name, identity) in members {
        let current = dir.open_reference(name).map_err(|e| e.to_string())?;
        identity.check_file(&current)?;
    }
    Ok(result)
}

/// Saved Pixelmator composites in display order. Use the smaller Quick Look
/// member for a strip but prefer the large composite for a full viewer.
pub fn pixelmator_previews(full: bool) -> [&'static str; 6] {
    let mut names = [
        "QuickLook/Preview.tiff",
        "QuickLook/Thumbnail.webp",
        "QuickLook/Thumbnail.tiff",
        "QuickLook/Thumbnail.png",
        "QuickLook/Icon.webp",
        "QuickLook/Icon.tiff",
    ];
    if !full {
        names[..4].rotate_left(1);
    }
    names
}

fn saved_picture(
    dir: &DocumentResources,
    full: bool,
) -> Result<Option<(&'static str, File, FileSource)>, String> {
    for name in pixelmator_previews(full) {
        let Ok(handle) = dir.open_reference(name) else {
            continue;
        };
        let identity = FileSource::capture_file(&handle)?;
        if identity.observed_size() > 16 << 20 {
            continue;
        }
        return Ok(Some((name, handle, identity)));
    }
    Ok(None)
}

fn store(
    writer: &mut ZipWriter<&mut File>,
    name: &str,
    file: &File,
    identity: &FileSource,
    cancel: &AtomicBool,
) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled design preview".into());
    }
    let size = identity.observed_size();
    if size > 16 << 20 {
        return Err("Pixelmator metadata exceeds 16 MiB".into());
    }
    writer
        .start_file(
            name,
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
        )
        .map_err(|e| e.to_string())?;
    let mut input = file;
    input.rewind().map_err(|e| e.to_string())?;
    if io::copy(&mut input.take(size), writer).map_err(|e| e.to_string())? != size {
        return Err("Truncated Pixelmator member".into());
    }
    identity.check_file(file)
}

#[cfg(test)]
mod tests;
