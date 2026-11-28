//! Daemon-owned portable media synchronization, backup and offline catalog services.
mod backup;
mod catalog;
mod device;
mod discovery;
mod mounts;
mod ram;
mod root;
mod scan;
mod service;
mod storage;
mod store;
mod sync;
#[cfg(test)]
mod test_child;
mod watch;

pub use catalog::mount_catalog;
pub use discovery::discover;
pub use little_clip_core::drives::*;
#[cfg(feature = "test-support")]
pub use root::copy_gate::{hold_fixture_backup, hold_fixture_image};
pub use service::{Service, authorized_partition_mount, authorized_partition_unmount};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Destination filesystem cannot preserve this symbolic link")]
    UnsupportedSymlink,
    #[error("FAT32 cannot store a file larger than 4 GiB minus one byte (4294967295 bytes)")]
    UnsupportedFileSize,
    #[error("The destination already has an occupied or equivalent name")]
    SyncNameCollision,
    #[error("{0}")]
    UnsupportedName(String),
    #[error("Unverified interrupted symbolic link staging candidate")]
    RetainedSyncLink,
    #[error("Catalog entry is stale. Refresh the catalog.")]
    CatalogEntryStale,
    #[error("File contents unavailable. Insert the drive or make a matching backup available.")]
    CatalogContentsUnavailable,
    #[error("{0}")]
    SourceChanged(String),
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Sql(#[from] rusqlite::Error),
    #[error("{0}")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Message(String),
}
impl From<String> for Error {
    fn from(value: String) -> Self {
        Self::Message(value)
    }
}
impl From<&str> for Error {
    fn from(value: &str) -> Self {
        Self::Message(value.into())
    }
}
pub type Result<T> = std::result::Result<T, Error>;
impl Error {
    pub(crate) fn recovery_cause(&self) -> RecoveryCause {
        match self {
            Self::Io(error) if error.kind() == std::io::ErrorKind::NotFound => {
                RecoveryCause::Unavailable
            }
            Self::Io(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
                RecoveryCause::PermissionDenied
            }
            Self::Io(_) | Self::Sql(_) => RecoveryCause::Storage,
            _ => RecoveryCause::ChangedIdentityOrContent,
        }
    }
}
#[cfg(test)]
pub(crate) fn raw_errno(error: Error) -> Option<i32> {
    match error {
        Error::Io(error) => error.raw_os_error(),
        error => panic!("Expected an I/O error, got {error}"),
    }
}
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn require_disposable_guest() {
    assert_eq!(std::env::var("LITTLE_CLIP_DRIVE_VM").unwrap(), "1");
    assert!(std::path::Path::new("/work/.owned-vm-fixture").is_file());
    assert_ne!(
        std::fs::read_to_string("/proc/sys/kernel/random/boot_id")
            .unwrap()
            .trim(),
        std::env::var("LITTLE_CLIP_HOST_BOOT_ID").unwrap()
    );
}
pub(crate) fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
pub(crate) fn cancelled(token: &std::sync::atomic::AtomicBool) -> Result<()> {
    if token.load(std::sync::atomic::Ordering::Relaxed) {
        Err("Cancelled; completed writes have been retained".into())
    } else {
        Ok(())
    }
}

impl From<rustix::io::Errno> for Error {
    fn from(value: rustix::io::Errno) -> Self {
        Self::Io(value.into())
    }
}

#[cfg(test)]
mod sync_edge_tests;
