//! Guarded host input for Audacity projects. The model and sample decoders
//! live in `clip-timeline`. Ordinary inspection uses only the admitted main file.

mod legacy_media;
mod snapshot;

use clip_timeline::{
    Session,
    audacity::{self, Element, Index},
};
use little_clip_core::{
    file_source::{FileSource, ReadCheck},
    kernel_interface::{PinnedContentDir, classify_handle, pin_content_directory},
};
use rustix::fs::{Mode, OFlags, ResolveFlags, openat2};
use std::{
    fs::File,
    os::unix::fs::{FileExt, MetadataExt},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

type Result<T> = std::result::Result<T, String>;

/// Opens an ordinary Audacity project for editing on a worker thread.
///
/// # Errors
///
/// Returns an error for an invalid or changed project, incomplete audio
/// data, exhausted snapshot storage, or cancellation.
pub fn open(path: &Path, cancel: &AtomicBool) -> Result<Session> {
    open_checked(path, None, &ReadCheck::default(), cancel)
}

/// Opens an editor session from a caller's previously observed file revision.
///
/// The same checked file supplies the project signature and snapshot bytes.
/// Legacy blocks are resolved relative to the observed project directory.
///
/// # Errors
///
/// Also returns an error if the supplied source observation expires.
pub fn open_checked(
    path: &Path,
    expected: Option<&FileSource>,
    read_check: &ReadCheck,
    cancel: &AtomicBool,
) -> Result<Session> {
    check(cancel)?;
    let (file, source) = read_check.open(path, expected, cancel)?;
    let version = Revision::capture(&file)?;
    let title = source
        .path()
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy();
    let session = match format(&file, version.length)? {
        Format::Xml => {
            let root = legacy(&file, version.length, cancel)?;
            legacy_media::load(&root, &title, &source, &file, cancel)?
        }
        Format::Database => snapshot::edit(&source, &file, version, &title, cancel)?,
    };
    source.check_file(&file)?;
    read_check.validate(cancel)?;
    check(cancel)?;
    Ok(session)
}

/// Reads timeline metadata without opening legacy blocks or SQLite sidecars.
///
/// The handle must already refer to admitted ordinary content.
///
/// # Errors
///
/// Returns an error if the file changes, the document is invalid, or a large
/// project cannot be inspected without copying its audio payload.
pub fn inspect(file: &File, title: &str, cancel: &AtomicBool) -> Result<Index> {
    inspect_with(file, title, false, cancel)
}

/// Reads timeline metadata in the isolated design worker's read-only mount.
///
/// The worker must bind the supplied file as `/input` inside its private
/// filesystem namespace. This permits metadata access for large projects
/// even when the preview cache lives on a different filesystem.
///
/// # Errors
///
/// Also returns an error if the private mount does not refer to the supplied
/// read-only input.
pub fn inspect_mounted(file: &File, title: &str, cancel: &AtomicBool) -> Result<Index> {
    inspect_with(file, title, true, cancel)
}

fn inspect_with(file: &File, title: &str, mounted: bool, cancel: &AtomicBool) -> Result<Index> {
    check(cancel)?;
    if classify_handle(file).map_err(io_error)?.protected() {
        return Err("Audacity inspection requires an ordinary file".into());
    }
    let version = Revision::capture(file)?;
    let index = match format(file, version.length)? {
        Format::Xml => audacity::index(&legacy(file, version.length, cancel)?, title, cancel)?,
        Format::Database => {
            let database = if mounted {
                snapshot::open_mount(version)?
            } else {
                snapshot::open(file, version, snapshot::Purpose::Preview, cancel)?
            };
            database.index(title, cancel)?
        }
    };
    version.verify(file)?;
    check(cancel)?;
    Ok(index)
}

fn project_directory(source: &FileSource, file: &File) -> Result<PinnedContentDir> {
    let path = source.path();
    let parent = pin_content_directory(path.parent().ok_or("Missing Audacity project directory")?)
        .map_err(|e| e.to_string())?;
    let name = Path::new(
        path.file_name()
            .ok_or("Missing Audacity project filename")?,
    );
    let original = path_handle(&parent, name, OFlags::empty())?;
    // Check the held parent still names the same project before resolving
    // anything from it, including when the original path used a symlink.
    source.check_file(file)?;
    source.check_file(&original)?;
    Ok(parent)
}

fn path_handle(directory: &PinnedContentDir, name: &Path, flags: OFlags) -> Result<File> {
    openat2(
        directory,
        name,
        flags | OFlags::PATH | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_MAGICLINKS,
    )
    .map(File::from)
    .map_err(|e| format!("Cannot pin the Audacity project or data directory: {e}"))
}

enum Format {
    Xml,
    Database,
}

fn format(file: &File, length: u64) -> Result<Format> {
    let mut header = [0; 100];
    let prefix = &mut header[..length.min(100) as usize];
    file.read_exact_at(prefix, 0).map_err(io_error)?;
    if prefix.starts_with(b"SQLite format 3\0") {
        audacity::format(prefix)
            .map(|_| Format::Database)
            .ok_or_else(|| "SQLite file is not a supported Audacity project".into())
    } else {
        Ok(Format::Xml)
    }
}

fn legacy(file: &File, length: u64, cancel: &AtomicBool) -> Result<Element> {
    let bytes = read_bytes(file, length, audacity::DOCUMENT_LIMIT, cancel)?;
    audacity::legacy(&bytes, cancel)
}

fn read_bytes(file: &File, len: u64, limit: usize, cancel: &AtomicBool) -> Result<Vec<u8>> {
    if len > limit as u64 {
        return Err("Audacity document or sample block exceeds its read limit".into());
    }
    let mut bytes = vec![0; len as usize];
    const CHUNK: usize = 256 * 1024;
    for (number, chunk) in bytes.chunks_mut(CHUNK).enumerate() {
        check(cancel)?;
        file.read_exact_at(chunk, (number * CHUNK) as u64)
            .map_err(io_error)?;
    }
    Ok(bytes)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Revision {
    device: u64,
    inode: u64,
    length: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl Revision {
    fn capture(file: &File) -> Result<Self> {
        let stat = file.metadata().map_err(io_error)?;
        if !stat.is_file() {
            return Err("Audacity project input is not an ordinary file".into());
        }
        Ok(Self {
            device: stat.dev(),
            inode: stat.ino(),
            length: stat.len(),
            modified: (stat.mtime(), stat.mtime_nsec()),
            changed: (stat.ctime(), stat.ctime_nsec()),
        })
    }

    fn verify(self, file: &File) -> Result<()> {
        if Self::capture(file)? != self {
            return Err("Audacity project changed while it was being read".into());
        }
        Ok(())
    }
}

fn check(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Audacity read cancelled".into());
    }
    Ok(())
}

fn io_error(error: std::io::Error) -> String {
    format!("Cannot read Audacity project: {error}")
}

#[cfg(test)]
mod tests;
