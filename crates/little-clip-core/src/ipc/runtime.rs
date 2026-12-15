use std::{
    fs::{DirBuilder, File, OpenOptions},
    io,
    os::{
        fd::AsRawFd,
        unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
};

const SOCKET_NAME: &str = "little-screen-clip.sock";

fn runtime_path() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|directory| !directory.is_empty())
        .map_or_else(
            || {
                PathBuf::from(format!(
                    "/tmp/little-screen-clip-{}",
                    rustix::process::geteuid().as_raw()
                ))
            },
            PathBuf::from,
        )
}

/// Returns the display path of the per-user socket. Use a pinned runtime directory for I/O.
pub fn socket_path() -> PathBuf {
    runtime_path().join(SOCKET_NAME)
}

/// Retains a runtime directory owned exclusively by the effective user.
pub struct RuntimeDirectory(File);

impl RuntimeDirectory {
    /// Opens the user's existing private directory for client requests.
    pub fn open() -> io::Result<Self> {
        Self::open_path(&runtime_path(), false)
    }

    /// Opens or creates the daemon's private directory.
    pub fn create() -> io::Result<Self> {
        Self::open_path(&runtime_path(), true)
    }

    fn open_path(path: &Path, create: bool) -> io::Result<Self> {
        if !path.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Runtime directory must be absolute",
            ));
        }
        if create {
            match DirBuilder::new().mode(0o700).create(path) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
            .open(path)?;
        let metadata = file.metadata()?;
        if metadata.uid() != rustix::process::geteuid().as_raw() || metadata.mode() & 0o777 != 0o700
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!(
                    "Runtime directory {} must be owned by the current user with mode 0700",
                    path.display()
                ),
            ));
        }
        Ok(Self(file))
    }

    /// Pins an immediate, private child in the same runtime directory.
    pub fn open_child(&self, path: &Path) -> io::Result<Self> {
        let name = path
            .file_name()
            .filter(|_| path.parent() == Some(runtime_path().as_path()))
            .ok_or_else(|| io::Error::other("Invalid runtime child"))?;
        Self::open_path(&self.anchor().join(name), false)
    }

    /// Links the validated file itself, even if its original name is replaced.
    /// Only regular files owned by this user can cross the IPC boundary.
    pub fn link_file(&self, name: &Path, target: &Path) -> io::Result<u64> {
        use rustix::fs::{AtFlags, CWD, linkat};
        if name.file_name() != Some(name.as_os_str()) {
            return Err(io::Error::other("Expected a single runtime filename"));
        }
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_PATH | libc::O_NOFOLLOW)
            .open(self.anchor().join(name))?;
        let metadata = file.metadata()?;
        if !metadata.is_file() || metadata.uid() != rustix::process::geteuid().as_raw() {
            return Err(io::Error::other("Invalid shared runtime file"));
        }
        let source = format!("/proc/self/fd/{}", file.as_raw_fd());
        linkat(CWD, source, CWD, target, AtFlags::SYMLINK_FOLLOW)?;
        Ok(metadata.len())
    }

    /// Returns an I/O path valid while this directory handle is retained.
    pub fn anchor(&self) -> PathBuf {
        PathBuf::from(format!("/proc/self/fd/{}", self.0.as_raw_fd()))
    }

    /// Returns the socket path anchored to the directory that passed validation.
    pub fn socket_path(&self) -> PathBuf {
        self.anchor().join(SOCKET_NAME)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn runtime_directory_is_created_private_and_refuses_unsafe_existing_entries() {
        let scratch = tempfile::tempdir().unwrap();
        let path = scratch.path().join("runtime");
        let runtime = RuntimeDirectory::open_path(&path, true).unwrap();
        assert_eq!(runtime.0.metadata().unwrap().mode() & 0o777, 0o700);
        let alias = scratch.path().join("alias");
        symlink(&path, &alias).unwrap();
        assert!(RuntimeDirectory::open_path(&alias, true).is_err());

        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        let error = RuntimeDirectory::open_path(&path, true).err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(fs::metadata(path).unwrap().mode() & 0o777, 0o755);
    }
}
