//! Source identity and guarded atomic saves for file-backed desktop editors.
mod rename;
mod stream;
pub use rename::{rename_at_noreplace, rename_noreplace};
pub use stream::{CopyStats, copy_checked};

use crate::kernel_interface::PinnedContentDir;
use std::fs::File;
use std::io::{Read, Seek, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

type InputValidation = dyn Fn(&std::sync::atomic::AtomicBool) -> Result<(), String> + Send + Sync;

/// Optional source-observation validation retained across deferred studio jobs.
#[derive(Clone, Default)]
pub struct ReadCheck(Option<std::sync::Arc<InputValidation>>);
impl PartialEq for ReadCheck {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(left), Some(right)) => std::sync::Arc::ptr_eq(left, right),
            (None, None) => true,
            _ => false,
        }
    }
}
impl std::fmt::Debug for ReadCheck {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ReadCheck")
            .field("active", &self.active())
            .finish()
    }
}
impl ReadCheck {
    pub fn new(
        check: impl Fn(&std::sync::atomic::AtomicBool) -> Result<(), String> + Send + Sync + 'static,
    ) -> Self {
        Self(Some(std::sync::Arc::new(check)))
    }
    pub fn active(&self) -> bool {
        self.0.is_some()
    }
    pub fn validate(&self, cancel: &std::sync::atomic::AtomicBool) -> Result<(), String> {
        self.0.as_ref().map_or(Ok(()), |check| check(cancel))
    }
    /// Pins ordinary content and checks its observed identity before payload access.
    pub fn open(
        &self,
        path: &Path,
        expected: Option<&FileSource>,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<(File, FileSource), String> {
        self.validate(cancel)?;
        let input =
            crate::kernel_interface::open_content(path, true).map_err(|error| error.to_string())?;
        let observed = FileSource::capture_file(&input)?;
        if expected.is_some_and(|expected| *expected != observed) {
            return Err("File source changed; reload before reading.".into());
        }
        self.validate(cancel)?;
        Ok((input, observed))
    }
    pub fn read<T>(
        &self,
        cancel: &std::sync::atomic::AtomicBool,
        read: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        self.validate(cancel)?;
        let result = read()?;
        self.validate(cancel)?;
        Ok(result)
    }
}

#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub mod read_check_tests {
    #[cfg(test)]
    use super::ReadCheck;
    #[cfg(test)]
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    pub fn assert_deferred_rejected<T>(
        receiver: &std::sync::mpsc::Receiver<Result<Result<T, String>, crate::JobError>>,
    ) {
        let result = receiver
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap()
            .unwrap();
        assert_eq!(result.err().as_deref(), Some("source context expired"));
    }

    #[test]
    fn deferred_checks_reject_before_read_and_before_returning_content() {
        let changed = Arc::new(AtomicBool::new(false));
        let observed = changed.clone();
        let check = ReadCheck::new(move |_| {
            if observed.load(Ordering::Relaxed) {
                Err("source changed".into())
            } else {
                Ok(())
            }
        });
        let cancel = AtomicBool::new(false);
        assert!(check.active());
        assert_eq!(
            check
                .read(&cancel, || {
                    changed.store(true, Ordering::Relaxed);
                    Ok(42)
                })
                .unwrap_err(),
            "source changed"
        );
        assert_eq!(
            check
                .read(&cancel, || -> Result<(), String> {
                    panic!("a stale source must not be read")
                })
                .unwrap_err(),
            "source changed"
        );
        assert_eq!(ReadCheck::default().read(&cancel, || Ok(42)).unwrap(), 42);
    }
}

#[derive(Clone)]
pub struct FileSource {
    path: PathBuf,
    version: [u64; 7],
    mode: u32,
    _workspace: Option<crate::staging::TemporaryWorkspace>,
}
// Runtime ownership must not change source identity or cache keys derived from Debug.
impl PartialEq for FileSource {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path && self.version == other.version && self.mode == other.mode
    }
}
impl Eq for FileSource {}
impl std::fmt::Debug for FileSource {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("FileSource")
            .field("path", &self.path)
            .field("version", &self.version)
            .field("mode", &self.mode)
            .finish()
    }
}
impl FileSource {
    /// The pathname retained with this observed or successfully saved revision.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns the byte length recorded for this revision.
    ///
    /// This observation does not refresh metadata or authorize a read. Use
    /// [`Self::check_file`] to validate the retained input before processing it.
    pub fn observed_size(&self) -> u64 {
        self.version[2]
    }

    /// Captures the resolved regular file's identity and timestamps on a worker.
    ///
    /// Classification, metadata and the resolved name come from the same pinned file.
    ///
    /// # Errors
    /// Returns an error for protected interfaces, non-regular files or unavailable metadata.
    pub fn capture(path: &Path) -> Result<Self, String> {
        let source = crate::kernel_interface::pin(path, true).map_err(|e| e.to_string())?;
        Self::capture_file(&source)
    }
    /// Captures identity from a retained ordinary-file handle without reopening its name.
    ///
    /// # Errors
    /// Returns an error for protected or non-regular handles, unavailable metadata,
    /// or a descriptor whose resolved name cannot be obtained.
    pub fn capture_file(source: &File) -> Result<Self, String> {
        if crate::kernel_interface::classify_handle(source)
            .map_err(|e| e.to_string())?
            .protected()
        {
            return Err("Kernel interfaces are inspection-only".into());
        }
        let metadata = source.metadata().map_err(|e| e.to_string())?;
        if !metadata.is_file() {
            return Err("Source is not a regular file".into());
        }
        let path = std::fs::read_link(format!("/proc/self/fd/{}", source.as_raw_fd()))
            .map_err(|e| e.to_string())?;
        let workspace =
            crate::staging::retain_source_workspace(&path).map_err(|error| error.to_string())?;
        Ok(Self {
            _workspace: workspace,
            path,
            version: [
                metadata.dev(),
                metadata.ino(),
                metadata.len(),
                metadata.mtime() as u64,
                metadata.mtime_nsec() as u64,
                metadata.ctime() as u64,
                metadata.ctime_nsec() as u64,
            ],
            mode: metadata.permissions().mode(),
        })
    }
    /// Returns a stable, byte-exact cache revision from the pinned file metadata.
    /// Includes device/inode, size, and mtime/ctime with nanosecond precision.
    /// This is a metadata cache token, not a content digest or read authorization;
    /// content readers must still open their inputs through the guarded path.
    pub fn revision_key(&self) -> Vec<u8> {
        self.version
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect()
    }
    /// Rejects a source whose identity or timestamps changed since capture.
    pub fn check(&self) -> Result<(), String> {
        if Self::capture(&self.path)? == *self {
            Ok(())
        } else {
            Err("Source changed outside Files. Reload it before saving.".into())
        }
    }
    /// Checks both a retained content handle and this source's named identity.
    ///
    /// # Errors
    /// Returns an error if either identity changed or can no longer be read.
    pub fn check_file(&self, file: &File) -> Result<(), String> {
        if Self::capture_file(file)? != *self {
            return Err("File source changed during processing; reload it.".into());
        }
        self.check()
    }
    /// Hashes the observed file with SHA-256 without changing its seek position.
    ///
    /// Run on a worker. Cancellation and the elapsed-time limit are checked
    /// between bounded reads; they cannot interrupt a filesystem read in flight.
    /// The handle and named source must still match before and after hashing.
    ///
    /// # Errors
    /// Returns source-validation, read, cancellation or elapsed-time failures.
    pub fn sha256(
        &self,
        file: &File,
        cancelled: &std::sync::atomic::AtomicBool,
        timeout: std::time::Duration,
    ) -> Result<String, String> {
        use sha2::{Digest, Sha256};
        use std::os::unix::fs::FileExt;
        use std::sync::atomic::Ordering;

        let started = std::time::Instant::now();
        self.check_file(file)?;
        if cancelled.load(Ordering::Relaxed) {
            return Err("File hashing cancelled".into());
        }
        if timeout.is_zero() {
            return Err("File hashing timed out".into());
        }
        let mut digest = Sha256::new();
        let mut buffer = [0_u8; 32 * 1024];
        let mut offset = 0;
        let length = self.version[2];
        while offset < length {
            if cancelled.load(Ordering::Relaxed) {
                return Err("File hashing cancelled".into());
            }
            if started.elapsed() >= timeout {
                return Err("File hashing timed out".into());
            }
            let amount = (length - offset).min(buffer.len() as u64) as usize;
            let read = match file.read_at(&mut buffer[..amount], offset) {
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                result => result.map_err(|error| error.to_string())?,
            };
            if read == 0 {
                return Err("File shortened while hashing".into());
            }
            digest.update(&buffer[..read]);
            offset += read as u64;
        }
        self.check_file(file)?;
        Ok(format!("{:x}", digest.finalize()))
    }

    /// Writes beside the destination and atomically installs the completed file.
    ///
    /// Replacing this source requires its identity and timestamps to match.
    /// Other destinations must be unused. Existing hard links retain their old
    /// contents after source replacement. The final check and rename are separate
    /// filesystem operations, so arbitrary concurrent writers are not locked out.
    /// Staging and installation retain the validated ordinary parent directory.
    ///
    /// # Errors
    /// Returns an error for protected/invalid parents, changed sources, existing Save As
    /// destinations or filesystem failures.
    pub fn write(&self, destination: &Path, bytes: &[u8]) -> Result<Self, String> {
        let parent = destination
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let directory =
            crate::kernel_interface::pin_content_directory(parent).map_err(|e| e.to_string())?;
        let parent = std::fs::read_link(directory.anchor()).map_err(|e| e.to_string())?;
        let destination = parent.join(destination.file_name().ok_or("Missing filename")?);
        self.write_in(&destination, bytes, &directory)
    }
    pub fn write_in(
        &self,
        destination: &Path,
        bytes: &[u8],
        directory: &PinnedContentDir,
    ) -> Result<Self, String> {
        self.write_stream_in(destination, directory, write_bytes(bytes))
    }

    /// Stage a streamed replacement for this observed revision or install a new copy.
    /// Recheck the destination after the encoder finishes and before replacing it.
    ///
    /// # Errors
    /// Rejects changed originals, aliases, occupied copy destinations, invalid
    /// directory handles, and failed encoders without publishing partial output.
    pub fn write_stream_in(
        &self,
        destination: &Path,
        directory: &PinnedContentDir,
        encode: impl FnOnce(&mut File) -> Result<(), String>,
    ) -> Result<Self, String> {
        if destination != self.path.as_path() {
            let installed = write_new_file_in(destination, directory, encode)?;
            return Self::capture_file(&installed);
        }
        let parent = directory.anchor();
        let target = parent.join(destination.file_name().ok_or("Missing filename")?);
        let temporary = stage_file_in(directory, Some(self.mode), None, encode)?;
        let current = Self::capture(&target)?;
        if current != *self
            || std::fs::symlink_metadata(&target)
                .map_err(|e| e.to_string())?
                .file_type()
                .is_symlink()
        {
            return Err(
                "Source changed outside Files. Reload it or save to a new filename.".into(),
            );
        }
        let installed = temporary.persist(&target).map_err(|e| e.to_string())?;
        Self::capture_file(&installed)
    }
}

/// Atomically creates a private file beside an unused destination in a held directory.
///
/// The returned handle owns the installed file for identity and metadata operations
/// without reopening its pathname.
///
/// # Errors
/// Returns an error for protected/non-directory handles, existing destinations,
/// missing filenames, or staging/installation failures.
pub fn create_file_in(
    destination: &Path,
    bytes: &[u8],
    directory: &PinnedContentDir,
) -> Result<File, String> {
    write_new_file_in(destination, directory, write_bytes(bytes))
}

/// Stream a new private file through a pinned destination directory.
///
/// The encoder writes only to the staging descriptor. The complete file
/// is synced before installation. The returned handle identifies the
/// installed file even if the directory is subsequently renamed.
///
/// # Errors
/// An encoder or I/O failure discards staging. Installation rejects an
/// existing destination and never replaces it.
pub fn write_new_file_in(
    destination: &Path,
    directory: &PinnedContentDir,
    encode: impl FnOnce(&mut File) -> Result<(), String>,
) -> Result<File, String> {
    install_new_file_in(destination, directory, None, encode)
}

/// Atomically creates a file with ordinary permissions subject to the umask.
///
/// # Errors
/// Returns an error for invalid destinations, existing files or I/O failures.
pub fn create_ordinary_file_in(
    destination: &Path,
    bytes: &[u8],
    directory: &PinnedContentDir,
) -> Result<File, String> {
    install_new_file_in(destination, directory, Some(0o666), write_bytes(bytes))
}

fn write_bytes(bytes: &[u8]) -> impl FnOnce(&mut File) -> Result<(), String> {
    move |file| file.write_all(bytes).map_err(|e| e.to_string())
}

fn install_new_file_in(
    destination: &Path,
    directory: &PinnedContentDir,
    initial_mode: Option<u32>,
    encode: impl FnOnce(&mut File) -> Result<(), String>,
) -> Result<File, String> {
    let parent = directory.anchor();
    let target = parent.join(destination.file_name().ok_or("Missing filename")?);
    let temporary = stage_file_in(directory, None, initial_mode, encode)?;
    crate::kernel_interface::pin_content_directory(&parent).map_err(|e| e.to_string())?;
    let installed = temporary
        .persist_noclobber(&target)
        .map_err(|e| format!("Choose an unused filename: {e}"))?;
    Ok(installed)
}

fn stage_file_in(
    directory: &PinnedContentDir,
    final_mode: Option<u32>,
    initial_mode: Option<u32>,
    encode: impl FnOnce(&mut File) -> Result<(), String>,
) -> Result<tempfile::NamedTempFile, String> {
    let parent = directory.anchor();
    crate::kernel_interface::pin_content_directory(&parent).map_err(|error| error.to_string())?;
    let mut builder = tempfile::Builder::new();
    if let Some(mode) = initial_mode {
        builder.permissions(std::fs::Permissions::from_mode(mode));
    }
    let mut temporary = builder
        .tempfile_in(&parent)
        .map_err(|error| error.to_string())?;
    encode(temporary.as_file_mut())?;
    if let Some(mode) = final_mode {
        temporary
            .as_file()
            .set_permissions(std::fs::Permissions::from_mode(mode))
            .map_err(|error| error.to_string())?;
    }
    temporary
        .as_file()
        .sync_all()
        .map_err(|error| error.to_string())?;
    Ok(temporary)
}

/// Opens regular sources without blocking on a FIFO substituted after enumeration.
pub fn open_regular_file(path: &Path, follow_symlinks: bool) -> std::io::Result<File> {
    let file = crate::kernel_interface::open_content(path, follow_symlinks)?;
    Ok(file)
}

pub fn read_file_bytes(
    path: &Path,
    limit: usize,
    complete: bool,
    follow_symlinks: bool,
) -> Result<Vec<u8>, std::io::Error> {
    let file = open_regular_file(path, follow_symlinks)?;
    let mut bytes = Vec::new();
    file.take((limit as u64).saturating_add(u64::from(complete)))
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(std::io::Error::other(
            "Preview source exceeds its read limit",
        ));
    }
    Ok(bytes)
}

/// Reads a complete bounded snapshot through one guarded handle and checks its identity.
pub fn read_file_snapshot(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    read_file_snapshot_with_source(path, limit)
        .map(|(bytes, _)| bytes)
        .map_err(|error| error.to_string())
}

/// Reads a complete bounded snapshot and returns its same-handle source identity.
///
/// # Errors
/// Returns an error for protected/non-regular sources, oversized or changed input,
/// or filesystem failures. Missing inputs preserve `ErrorKind::NotFound`.
pub fn read_file_snapshot_with_source(
    path: &Path,
    limit: usize,
) -> std::io::Result<(Vec<u8>, FileSource)> {
    let mut file = open_regular_file(path, true)?;
    let (bytes, source) = read_held_snapshot(&mut file, limit)?;
    source.check().map_err(std::io::Error::other)?;
    Ok((bytes, source))
}

/// Reads a complete bounded snapshot from an admitted ordinary file, rewinding
/// the handle first. The caller owns any subsequent named-path validation.
///
/// # Errors
/// Rejects protected or nonregular handles, changes, read errors and oversized files.
pub fn read_held_snapshot(file: &mut File, limit: usize) -> std::io::Result<(Vec<u8>, FileSource)> {
    let source = FileSource::capture_file(file).map_err(std::io::Error::other)?;
    if file.metadata()?.len() > limit as u64 {
        return Err(std::io::Error::other(
            "Preview source exceeds its read limit",
        ));
    }
    file.rewind()?;
    let mut bytes = Vec::new();
    std::io::Read::by_ref(file)
        .take((limit as u64).saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(std::io::Error::other(
            "Preview source exceeds its read limit",
        ));
    }
    if FileSource::capture_file(file).map_err(std::io::Error::other)? != source {
        return Err(std::io::Error::other("Source changed while reading"));
    }
    Ok((bytes, source))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streamed_exports_discard_partial_bytes_and_never_overwrite_a_racing_destination() {
        let scratch = tempfile::tempdir().unwrap();
        let path = scratch.path().join("session");
        let held = crate::kernel_interface::pin_content_directory(scratch.path()).unwrap();
        let failed = write_new_file_in(&path, &held, |file| {
            file.write_all(b"unfinished").unwrap();
            Err("failed encoder".into())
        });
        assert_eq!(failed.unwrap_err(), "failed encoder");
        assert_eq!(std::fs::read_dir(scratch.path()).unwrap().count(), 0);
        let raced = write_new_file_in(&path, &held, |file| {
            file.write_all(b"first").unwrap();
            std::fs::write(&path, b"another export").unwrap();
            file.write_all(b"second").map_err(|e| e.to_string())
        });
        assert!(raced.is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"another export");
        assert_eq!(std::fs::read_dir(scratch.path()).unwrap().count(), 1);
    }

    #[test]
    fn streamed_exports_keep_the_admitted_directory_during_encoding() {
        let scratch = tempfile::tempdir().unwrap();
        let parent = scratch.path().join("album");
        let moved = scratch.path().join("moved");
        std::fs::create_dir(&parent).unwrap();
        let path = parent.join("photo");
        let held = crate::kernel_interface::pin_content_directory(&parent).unwrap();
        let saved = write_new_file_in(&path, &held, |file| {
            file.write_all(b"one").unwrap();
            std::fs::rename(&parent, &moved).unwrap();
            std::fs::create_dir(&parent).unwrap();
            file.write_all(b"two").map_err(|e| e.to_string())
        })
        .unwrap();
        let installed = moved.join("photo");
        assert!(!path.exists());
        assert_eq!(std::fs::read(&installed).unwrap(), b"onetwo");
        assert_eq!(
            FileSource::capture_file(&saved).unwrap(),
            FileSource::capture(&installed).unwrap()
        );
    }

    #[test]
    fn save_as_accepts_a_bare_relative_destination() {
        const CHILD: &str = "LITTLE_CLIP_TEST_RELATIVE_SAVE";
        if std::env::var_os(CHILD).is_none() {
            let scratch = tempfile::tempdir().unwrap();
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "file_source::tests::save_as_accepts_a_bare_relative_destination",
                ])
                .env(CHILD, "1")
                .current_dir(scratch.path())
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stdout)
            );
            assert_eq!(
                std::fs::read(scratch.path().join("saved.txt")).unwrap(),
                b"edited"
            );
            return;
        }
        std::fs::write("source.txt", b"original").unwrap();
        let source = FileSource::capture(Path::new("source.txt")).unwrap();
        source.write(Path::new("saved.txt"), b"edited").unwrap();
        assert_eq!(std::fs::read("source.txt").unwrap(), b"original");
    }

    #[test]
    fn sha256_reads_all_bytes_without_moving_the_cursor_and_rejects_stale_sources() {
        use std::io::{Seek, SeekFrom};
        use std::sync::atomic::AtomicBool;
        use std::time::Duration;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("line\nbreak.bin");
        std::fs::write(&path, b"abc").unwrap();
        let mut file = open_regular_file(&path, true).unwrap();
        let source = FileSource::capture_file(&file).unwrap();
        assert_eq!(source.observed_size(), 3);
        file.seek(SeekFrom::Start(2)).unwrap();
        assert_eq!(
            source
                .sha256(&file, &AtomicBool::new(false), Duration::from_secs(5))
                .unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(file.stream_position().unwrap(), 2);
        assert!(
            source
                .sha256(&file, &AtomicBool::new(true), Duration::from_secs(5))
                .unwrap_err()
                .contains("cancelled")
        );
        assert!(
            source
                .sha256(&file, &AtomicBool::new(false), Duration::ZERO)
                .unwrap_err()
                .contains("timed out")
        );
        std::fs::write(&path, b"changed").unwrap();
        assert_eq!(
            source.observed_size(),
            3,
            "the original reservation must not grow"
        );
        assert!(
            source
                .sha256(&file, &AtomicBool::new(false), Duration::from_secs(5))
                .is_err()
        );
    }

    #[test]
    fn sha256_handles_empty_and_multiple_read_chunks() {
        use sha2::{Digest, Sha256};
        use std::sync::atomic::AtomicBool;
        use std::time::Duration;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("input");
        for bytes in [Vec::new(), vec![b'x'; 100_000]] {
            std::fs::write(&path, &bytes).unwrap();
            let file = open_regular_file(&path, true).unwrap();
            let source = FileSource::capture_file(&file).unwrap();
            assert_eq!(
                source
                    .sha256(&file, &AtomicBool::new(false), Duration::from_secs(5))
                    .unwrap(),
                format!("{:x}", Sha256::digest(&bytes))
            );
        }
    }

    #[test]
    fn retained_input_check_rejects_changed_content_and_replaced_names() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("input");
        std::fs::write(&path, b"original").unwrap();
        let file = File::open(&path).unwrap();
        let source = FileSource::capture_file(&file).unwrap();
        source.check_file(&file).unwrap();
        std::fs::write(&path, b"modified and longer").unwrap();
        assert!(source.check_file(&file).is_err());
        let source = FileSource::capture_file(&file).unwrap();
        std::fs::rename(&path, dir.path().join("moved")).unwrap();
        std::fs::write(&path, b"replacement").unwrap();
        assert!(source.check_file(&file).is_err());
    }

    #[test]
    fn installed_source_metadata_cannot_adopt_a_replaced_path() {
        let temp = tempfile::tempdir().unwrap();
        let target = temp.path().join("installed.txt");
        let moved = temp.path().join("moved.txt");
        let mut installed = File::create(&target).unwrap();
        installed.write_all(b"installed snapshot").unwrap();
        let inode = installed.metadata().unwrap().ino();
        std::fs::rename(&target, &moved).unwrap();
        std::fs::write(&target, b"replacement").unwrap();
        let captured = FileSource::capture_file(&installed).unwrap();
        assert_eq!(captured.path, moved);
        assert_eq!(captured.version[1], inode);
        assert_ne!(captured, FileSource::capture(&target).unwrap());
        assert_eq!(
            std::fs::read(&captured.path).unwrap(),
            b"installed snapshot"
        );
        captured.check().unwrap();
    }

    #[test]
    fn save_as_uses_the_validated_directory_when_its_path_is_replaced() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source.txt");
        std::fs::write(&source, b"original").unwrap();
        let original = FileSource::capture(&source).unwrap();
        let parent = temp.path().join("parent");
        let moved = temp.path().join("moved");
        std::fs::create_dir(&parent).unwrap();
        let directory = crate::kernel_interface::pin_content_directory(&parent).unwrap();
        std::fs::rename(&parent, &moved).unwrap();
        // Cover replacement by a fresh directory; the naming fixture covers an alias.
        std::fs::create_dir(&parent).unwrap();
        let saved = original
            .write_in(&parent.join("saved.txt"), b"snapshot", &directory)
            .unwrap();
        assert_eq!(std::fs::read(moved.join("saved.txt")).unwrap(), b"snapshot");
        assert!(!parent.join("saved.txt").exists());
        assert_eq!(std::fs::read_dir(&parent).unwrap().count(), 0);
        assert_eq!(std::fs::read_dir(&moved).unwrap().count(), 1);
        assert_eq!(saved.path, moved.join("saved.txt"));
        saved.check().unwrap();
        original.check().unwrap();
    }

    #[test]
    fn streamed_save_rechecks_original_after_encoding() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("recording");
        let held = crate::kernel_interface::pin_content_directory(dir.path()).unwrap();
        std::fs::write(&path, b"original").unwrap();
        let observed = FileSource::capture(&path).unwrap();
        let saved = observed.write_stream_in(&path, &held, |file| {
            file.write_all(b"new mix").unwrap();
            std::fs::write(&path, b"external edit").map_err(|e| e.to_string())
        });
        assert!(saved.is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"external edit");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn source_replacement_updates_revision_preserves_mode_and_keeps_other_hard_links() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.txt");
        let alias = dir.path().join("alias.txt");
        std::fs::write(&source, b"old").unwrap();
        std::fs::set_permissions(&source, std::fs::Permissions::from_mode(0o640)).unwrap();
        std::fs::hard_link(&source, &alias).unwrap();
        let original = FileSource::capture(&source).unwrap();
        let saved = original.write(&source, b"new bytes").unwrap();
        assert_ne!(saved, original);
        assert_eq!(std::fs::read(&source).unwrap(), b"new bytes");
        assert_eq!(std::fs::read(&alias).unwrap(), b"old");
        assert_eq!(
            std::fs::metadata(&source).unwrap().permissions().mode() & 0o777,
            0o640
        );
        saved.write(&source, b"second save").unwrap();
    }

    #[test]
    fn external_source_change_is_rejected_but_save_as_retains_both_files() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.txt");
        let output = dir.path().join("new.txt");
        std::fs::write(&source, b"old").unwrap();
        let original = FileSource::capture(&source).unwrap();
        std::fs::write(&source, b"external").unwrap();
        assert!(original.write(&source, b"edited").is_err());
        assert_eq!(std::fs::read(&source).unwrap(), b"external");
        let saved = original.write(&output, b"edited").unwrap();
        assert_eq!(std::fs::read(&output).unwrap(), b"edited");
        assert_eq!(std::fs::read(&source).unwrap(), b"external");
        saved.write(&output, b"next").unwrap();
    }

    #[test]
    fn save_as_never_replaces_an_existing_file_or_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.txt");
        let output = dir.path().join("existing.txt");
        let alias = dir.path().join("link.txt");
        std::fs::write(&source, b"source").unwrap();
        std::fs::write(&output, b"existing").unwrap();
        std::os::unix::fs::symlink(&output, &alias).unwrap();
        let original = FileSource::capture(&source).unwrap();
        assert!(original.write(&output, b"edited").is_err());
        assert!(original.write(&alias, b"edited").is_err());
        assert_eq!(std::fs::read(&output).unwrap(), b"existing");
        assert!(
            std::fs::symlink_metadata(&alias)
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }

    #[test]
    fn bounded_reads_distinguish_prefixes_whole_files_and_symlink_policy() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.txt");
        let alias = dir.path().join("link.txt");
        std::fs::write(&source, b"abcdef").unwrap();
        std::os::unix::fs::symlink(&source, &alias).unwrap();
        assert_eq!(read_file_bytes(&source, 3, false, false).unwrap(), b"abc");
        assert_eq!(
            read_file_bytes(&source, usize::MAX, true, false).unwrap(),
            b"abcdef"
        );
        assert_eq!(
            crate::kernel_interface::read_content_bounded(&source, usize::MAX).unwrap(),
            b"abcdef"
        );
        assert!(read_file_bytes(&source, 3, true, false).is_err());
        assert!(read_file_bytes(&alias, 6, true, false).is_err());
        assert_eq!(read_file_bytes(&alias, 6, true, true).unwrap(), b"abcdef");
        assert!(read_file_bytes(dir.path(), 6, true, true).is_err());
    }
}
