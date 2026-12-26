//! Resolve recorded provider directories without entering another catalog.
use crate::{
    Result,
    root::{anchor, pin_recorded_directory},
};
use little_clip_core::{
    catalog_metadata::CATALOG_FS_SUBTYPE,
    kernel_interface::path_descriptor_mount_id,
    mount_inventory::{Mount, Snapshot, Watcher},
};
use rustix::fs::{Mode, OFlags, ResolveFlags, openat2};
use std::{
    fs::{self, File},
    path::{Component, Path, PathBuf},
    sync::Arc,
};

pub(crate) struct ProviderRoots {
    mounts: Watcher,
    observed: Arc<Snapshot>,
    managed: PathBuf,
}

impl ProviderRoots {
    pub(crate) fn observe(state: &Path) -> Result<Self> {
        let mut mounts = Watcher::new()?;
        let observed = mounts.observe()?;
        Ok(Self {
            mounts,
            observed,
            managed: state.join("mounts"),
        })
    }

    pub(crate) fn pin(&mut self, path: &Path) -> Result<File> {
        let root = Path::new("/");
        let relative = path
            .strip_prefix(root)
            .map_err(|_| "Catalog provider path must be absolute")?;
        if path.as_os_str().len() >= libc::PATH_MAX as usize {
            return Err(rustix::io::Errno::NAMETOOLONG.into());
        }
        self.check_address(path)?;
        let mut directory = pin_recorded_directory(root)?;
        self.check_mount(&directory)?;
        for part in relative.components() {
            let Component::Normal(name) = part else {
                return Err("Catalog provider path is not a recorded directory spelling".into());
            };
            let open = |flags| {
                openat2(
                    &directory,
                    name,
                    OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
                    Mode::empty(),
                    flags,
                )
                .map(File::from)
            };
            let within = ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS;
            directory = match open(within | ResolveFlags::NO_XDEV) {
                Err(rustix::io::Errno::XDEV) => {
                    // This is exactly one component. Inspect the mount of its
                    // O_PATH pin before descending or asking for attributes.
                    let child = open(within)?;
                    self.check_mount(&child)?;
                    child
                }
                other => other?,
            };
        }
        self.check_mount(&directory)?;
        let retained = anchor(&directory);
        self.check_address(&fs::read_link(&retained)?)?;
        Ok(directory)
    }

    fn check_address(&self, path: &Path) -> Result<()> {
        if path.starts_with(&self.managed)
            || self
                .observed
                .mounts
                .iter()
                .any(|mount| path.starts_with(&mount.target) && is_catalog(mount))
        {
            return Err("Catalog mounts cannot provide catalog contents".into());
        }
        Ok(())
    }

    fn check_mount(&mut self, directory: &File) -> Result<()> {
        let id = path_descriptor_mount_id(directory)?;
        self.observed = self.mounts.observe()?;
        let mount = self
            .observed
            .mounts
            .binary_search_by_key(&id, |mount| mount.id)
            .map(|index| &self.observed.mounts[index])
            .map_err(|_| "Catalog provider mount is no longer observable")?;
        if is_catalog(mount) {
            return Err("Catalog mounts cannot provide catalog contents".into());
        }
        Ok(())
    }
}

fn is_catalog(mount: &Mount) -> bool {
    mount.filesystem.strip_prefix("fuse.") == Some(CATALOG_FS_SUBTYPE)
        || mount
            .source
            .as_os_str()
            .as_encoded_bytes()
            .starts_with(b"little-clip-catalog:")
}
