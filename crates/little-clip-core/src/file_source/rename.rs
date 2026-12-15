//! Atomic Linux rename primitives; callers own source/destination admission.
use std::{
    ffi::{CString, OsStr},
    os::unix::ffi::OsStrExt,
    path::Path,
};

/// Renames without overwriting an existing destination.
///
/// Callers must perform ordinary-source and destination safety admission and
/// retain any required pins; this syscall primitive supplies no such admission.
///
/// # Errors
/// Returns invalid-name or kernel rename errors, including an occupied target.
pub fn rename_noreplace(source: &Path, destination: &Path) -> std::io::Result<()> {
    rename_raw(
        libc::AT_FDCWD,
        source.as_os_str(),
        libc::AT_FDCWD,
        destination.as_os_str(),
    )
}

/// Renames one direct child between held ordinary directories without overwriting.
/// Source payload admission remains the caller's responsibility.
///
/// # Errors
/// Rejects non-child names, occupied targets and kernel rename errors.
pub fn rename_at_noreplace(
    from: &crate::kernel_interface::PinnedContentDir,
    source: &OsStr,
    to: &crate::kernel_interface::PinnedContentDir,
    destination: &OsStr,
) -> std::io::Result<()> {
    use std::os::fd::AsRawFd;
    for name in [source, destination] {
        if Path::new(name).file_name() != Some(name) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Expected a single filename",
            ));
        }
    }
    rename_raw(from.as_raw_fd(), source, to.as_raw_fd(), destination)
}

fn rename_raw(
    source_fd: i32,
    source: &OsStr,
    destination_fd: i32,
    destination: &OsStr,
) -> std::io::Result<()> {
    let source = CString::new(source.as_bytes())
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;
    let destination = CString::new(destination.as_bytes())
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;
    // SAFETY: both names are NUL-terminated and each descriptor is borrowed from
    // a live directory or is AT_FDCWD. Linux refuses any existing destination.
    let result = unsafe {
        libc::renameat2(
            source_fd,
            source.as_ptr(),
            destination_fd,
            destination.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if result < 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel_interface::pin_content_directory;

    #[test]
    fn held_rename_rejects_paths_and_never_overwrites() {
        let root = tempfile::tempdir().unwrap();
        let dir = pin_content_directory(root.path()).unwrap();
        let from = root.path().join("from");
        std::fs::write(&from, b"source").unwrap();
        for invalid in [
            "",
            ".",
            "..",
            "../escape",
            "nested/child",
            "/absolute",
            "child/",
        ] {
            let error = rename_at_noreplace(&dir, OsStr::new("from"), &dir, OsStr::new(invalid))
                .unwrap_err();
            assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
        }
        let to = root.path().join("to");
        std::fs::write(&to, b"original").unwrap();
        let error =
            rename_at_noreplace(&dir, OsStr::new("from"), &dir, OsStr::new("to")).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&from).unwrap(), b"source");
        assert_eq!(std::fs::read(&to).unwrap(), b"original");
    }
}
