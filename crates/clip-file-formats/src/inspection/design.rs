//! Saved document previews. Only a Pixelmator bundle's database and named
//! Quick Look pictures may cross the sandbox boundary. Never read layer files.
mod affinity;
mod pixlr;

use super::{AtomicBool, File, FileSource, Inspection, Ordering, Visual, artwork, sandbox};
use little_clip_core::kernel_interface::DocumentResources;
use std::io::{self, Read};
use std::os::unix::fs::FileExt;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

const SCRIPT: &str = concat!(
    include_str!("artwork_packet.py"),
    include_str!("design/reader.py")
);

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
    let packet = sandbox::run(file, SCRIPT, &[], true, cancel)?;
    let mut result = artwork::decode(&packet, cancel)?;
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
    let marker = FileSource::capture_file(file)?;
    let mut source = tempfile::NamedTempFile::new().map_err(|e| e.to_string())?;
    let mut snapshot = ZipWriter::new(source.as_file_mut());
    let name = ["metadata.info", "document/info"]
        .into_iter()
        .find(|name| {
            dir.open_reference(name)
                .is_ok_and(|handle| marker.check_file(&handle).is_ok())
        })
        .ok_or("Pixelmator metadata changed")?;
    store(&mut snapshot, name, file, &marker, cancel)?;
    let mut members = vec![(name, marker)];
    if let Some((name, handle, identity)) = saved_picture(dir)? {
        store(&mut snapshot, name, &handle, &identity, cancel)?;
        members.push((name, identity));
    }
    let result = read(
        snapshot.finish().map_err(|e| e.to_string())?,
        "bundle",
        cancel,
    )?;
    for (name, identity) in members {
        let current = dir.open_reference(name).map_err(|e| e.to_string())?;
        identity.check_file(&current)?;
    }
    Ok(result)
}

fn saved_picture(
    dir: &DocumentResources,
) -> Result<Option<(&'static str, File, FileSource)>, String> {
    for name in [
        "QuickLook/Preview.tiff",
        "QuickLook/Thumbnail.webp",
        "QuickLook/Thumbnail.tiff",
        "QuickLook/Thumbnail.png",
        "QuickLook/Icon.webp",
        "QuickLook/Icon.tiff",
    ] {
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
    io::copy(&mut file.take(size), writer).map_err(|e| e.to_string())?;
    identity.check_file(file)
}

#[cfg(test)]
mod tests;
