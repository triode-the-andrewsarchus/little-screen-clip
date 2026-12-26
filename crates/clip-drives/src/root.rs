//! Descriptor-relative ordinary content traversal with no symlink or mount escapes.
use crate::{Result, cancelled};
use little_clip_core::{
    drives::valid_relative,
    file_source::FileSource,
    kernel_interface::{self, MountIdentity, Namespace},
};
use std::{
    fs::{self, File, Metadata},
    os::{fd::AsRawFd, unix::fs::MetadataExt},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};
pub(crate) mod catalog_paths;
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod copy_gate;
mod staging;
use staging::Temporary;

pub(crate) struct CopySpec<'a, 's> {
    pub source: &'a Path,
    pub destination: &'a Path,
    pub destination_hash: Option<&'a str>,
    pub mode: CopyMode<'a, 's>,
}

pub(crate) enum CopyMode<'a, 's> {
    Transfer {
        source_hash: Option<&'a str>,
        staging: Option<&'s mut dyn CopyStage>,
    },
    Backup {
        source_hash: &'a str,
        require_reflink: bool,
    },
}

/// A caller-owned journal; root traversal and payload admission remain here.
pub(crate) trait CopyStage {
    fn create(&mut self, parent: &File) -> Result<tempfile::NamedTempFile>;
    fn create_link(&mut self, root: &Root, parent: &File, link: &Path) -> Result<PathBuf>;
    fn progress(&mut self, file: &File, bytes: u64) -> Result<()>;
    fn prepare_install(&mut self) -> Result<()>;
}

pub(crate) struct Root {
    pub path: PathBuf,
    file: File,
    identity: MountIdentity,
    namespace: Namespace,
    physical: Option<PathBuf>,
    read_only_required: bool,
    catalog_state: Option<PathBuf>,
}
/// Scheduling evidence only: this never authorizes content access or keeps a mount busy.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Scope {
    path: PathBuf,
    identity: MountIdentity,
    namespace: Namespace,
    physical: Option<PathBuf>,
    object: bool,
}
impl Scope {
    pub fn overlap(&self, other: &Self) -> bool {
        if self.namespace != other.namespace
            || self.path.starts_with(&other.path)
            || other.path.starts_with(&self.path)
            || (self.identity.device == other.identity.device
                && self.identity.inode == other.identity.inode
                && self.object == other.object)
        {
            return true;
        }
        if self.identity.device != other.identity.device {
            return false;
        }
        match (&self.physical, &other.physical) {
            (Some(a), Some(b)) => a.starts_with(b) || b.starts_with(a),
            _ => true,
        }
    }
}
pub(crate) fn anchor(file: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()))
}
/// Pin a recorded ordinary directory spelling without following substitutions.
pub(crate) fn pin_recorded_directory(path: &Path) -> std::io::Result<File> {
    use rustix::fs::{CWD, Mode, OFlags, ResolveFlags, openat2};
    Ok(File::from(openat2(
        CWD,
        path,
        OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::NO_SYMLINKS,
    )?))
}
impl Root {
    pub fn open(path: &Path) -> Result<Self> {
        Self::open_with_read_only(path, false)
    }
    pub fn open_catalog_provider(state: &Path, path: &Path) -> Result<Self> {
        let provider = catalog_paths::ProviderRoots::observe(state)?.pin(path)?;
        let mut root = Self::open(&anchor(&provider))?;
        root.catalog_state = Some(state.to_owned());
        Ok(root)
    }
    pub fn open_with_read_only(path: &Path, read_only_required: bool) -> Result<Self> {
        let file = kernel_interface::pin_content_directory(path)?.into_file();
        let path = fs::read_link(anchor(&file))?;
        let identity = MountIdentity::pinned(&file)?;
        let namespace = Namespace::current();
        if !namespace.known() {
            return Err("Cannot establish filesystem namespace".into());
        }
        let physical = crate::mounts::inventory().ok().and_then(|mounts| {
            mounts
                .into_iter()
                .find(|mount| mount.id == identity.mount)
                .and_then(|mount| mount.project(&path))
        });
        let root = Self {
            path,
            file,
            identity,
            namespace,
            physical,
            read_only_required,
            catalog_state: None,
        };
        if read_only_required {
            root.validate()?;
        }
        Ok(root)
    }
    pub fn read_only_required(&self) -> bool {
        self.read_only_required
    }
    pub fn create(path: &Path) -> Result<Self> {
        let file = kernel_interface::create_content_directory(path)?;
        Self::open(&anchor(&file))
    }
    pub fn is_btrfs(&self) -> Result<bool> {
        let pin = self.directory(Path::new(""), false)?;
        Ok(rustix::fs::fstatfs(&pin)?.f_type as u32 == libc::BTRFS_SUPER_MAGIC as u32)
    }
    pub fn storage_identity(&self) -> Result<little_clip_core::drives::StorageIdentity> {
        // Linux's FUSE statfs protocol omits f_fsid, even when the server supplies it.
        // Our owned RAM mount has a persistent session namespace; callers additionally
        // validate its retained tmpfs image and live mount before authorizing writes.
        if rustix::fs::fstatvfs(&self.file)?.f_fsid == 0 {
            let mount = crate::mounts::inventory()?
                .into_iter()
                .find(|m| m.id == self.identity.mount && m.filesystem == "fuse.clip-ram")
                .ok_or("Filesystem has no persistent identity")?;
            let id = mount
                .source
                .to_str()
                .and_then(|s| s.strip_prefix("little-clip-ram:"))
                .and_then(|s| uuid::Uuid::parse_str(s).ok())
                .ok_or("Unknown RAM mount identity")?;
            use sha2::{Digest, Sha256};
            let digest = Sha256::digest(id.as_bytes());
            return Ok(little_clip_core::drives::StorageIdentity {
                filesystem: u64::from_le_bytes(
                    digest[..8]
                        .try_into()
                        .map_err(|_| "Invalid identity digest")?,
                )
                .max(1),
                inode: self.file.metadata()?.ino(),
                birth: None,
            });
        }
        Ok(little_clip_core::drives::StorageIdentity::pinned(
            &self.file,
        )?)
    }
    pub fn validate(&self) -> Result<()> {
        if Namespace::current() != self.namespace || fs::read_link(anchor(&self.file))? != self.path
        {
            return Err("Directory or mount was replaced or removed".into());
        }
        let current = match &self.catalog_state {
            Some(state) => {
                let provider = catalog_paths::ProviderRoots::observe(state)?.pin(&self.path)?;
                MountIdentity::pinned(&provider)?
            }
            None => MountIdentity::directory(&self.path)?,
        };
        if current != self.identity {
            return Err("Directory or mount was replaced or removed".into());
        }
        if self.read_only_required {
            self.validate_read_only()?;
        }
        Ok(())
    }
    fn validate_read_only(&self) -> Result<()> {
        let mounted_read_only = rustix::fs::fstatvfs(&self.file)?
            .f_flag
            .contains(rustix::fs::StatVfsMountFlags::RDONLY);
        let mount = crate::mounts::inventory()?
            .into_iter()
            .find(|mount| mount.id == self.identity.mount)
            .ok_or("Read-only collection mount is no longer present")?;
        if !mounted_read_only || !mount.super_read_only {
            return Err("Read-only collection requires the source filesystem to remain read-only; its current mount or backing filesystem is writable".into());
        }
        Ok(())
    }
    /// Only known local filesystems provide sufficiently precise change metadata.
    /// Removable FAT/NTFS, network and arbitrary FUSE sources require fresh hashes.
    pub fn reliable_revision_cache(&self) -> Result<bool> {
        Ok(reliable_change_metadata(
            rustix::fs::fstatfs(&self.file)?.f_type as u64,
        ))
    }
    /// Stronger eligibility for importing fingerprints without event coverage.
    /// Keep the conservative kernel/driver allowlist separate from nanosecond
    /// storage precision. Legacy/coarse inode timestamps are rejected per entry.
    pub fn queried_change_tracking(&self) -> Result<bool> {
        if !self.reliable_revision_cache()? {
            return Ok(false);
        }
        let filesystem = crate::mounts::inventory()?
            .into_iter()
            .find(|mount| mount.id == self.identity.mount)
            .map(|mount| mount.filesystem);
        let uname = rustix::system::uname();
        Ok(filesystem.is_some_and(|filesystem| {
            queried_change_metadata(uname.release().to_bytes(), &filesystem)
        }))
    }
    pub fn matches_mount(&self, mount: &crate::mounts::Mount) -> bool {
        self.identity.mount == mount.id && self.path == mount.target
    }
    pub fn same_root(&self, other: &Self) -> bool {
        self.identity == other.identity && self.namespace == other.namespace
    }
    pub fn overlap(&self, other: &Self) -> bool {
        self.scope().overlap(&other.scope())
    }
    pub fn scope(&self) -> Scope {
        Scope {
            path: self.path.clone(),
            identity: self.identity,
            namespace: self.namespace.clone(),
            physical: (fs::read_link(anchor(&self.file)).ok().as_ref() == Some(&self.path))
                .then(|| self.physical.clone())
                .flatten(),
            object: true,
        }
    }
    /// Plans a destination region without creating it or authorizing a write.
    /// Missing siblings share uncertain parent-name semantics until created.
    pub fn planned_scope(path: &Path) -> Result<Scope> {
        let absolute = std::path::absolute(path)?;
        for ancestor in absolute.ancestors() {
            let root = match Self::open(ancestor) {
                Ok(root) => root,
                Err(crate::Error::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => {
                    continue;
                }
                Err(error) => return Err(error),
            };
            let relative = absolute
                .strip_prefix(ancestor)
                .map_err(|_| "Invalid destination ancestry")?;
            if !valid_relative(relative) {
                return Err("Invalid future destination address".into());
            }
            root.ordinary_names(relative)?;
            let mut scope = root.scope();
            if !relative.as_os_str().is_empty() {
                scope.path.push(relative);
                scope.physical = scope.physical.map(|path| path.join(relative));
                scope.object = false;
            }
            root.validate()?;
            return Ok(scope);
        }
        Err("No ordinary destination ancestor is available".into())
    }
    fn ordinary_names(&self, relative: &Path) -> Result<()> {
        let bytes = relative.as_os_str().as_encoded_bytes();
        let trailing = relative.components().any(|part| {
            matches!(
                part.as_os_str().as_encoded_bytes().last(),
                Some(b'.' | b' ')
            )
        });
        if !trailing && !bytes.iter().copied().any(reserved_fat_byte) {
            return Ok(());
        }
        self.validate()?;
        let fat = self.native_fat_family()?;
        if !fat && !bytes.contains(&b':') {
            return Ok(());
        }
        let mount = crate::mounts::inventory()?
            .into_iter()
            .find(|mount| mount.id == self.identity.mount)
            .ok_or("Cannot establish filesystem name semantics; data retained")?;
        if fat {
            return check_fat_name(relative, trailing, &mount.super_options);
        }
        if self.ntfs_stream_paths(&mount)? {
            return Err(unsupported_name("NTFS alternate-stream syntax", relative));
        }
        Ok(())
    }

    pub(crate) fn ntfs_stream_paths(&self, mount: &crate::mounts::Mount) -> Result<bool> {
        let filesystem = mount.filesystem.as_str();
        if filesystem == "ntfs" {
            // The kernel driver exposes the path interface in the mounted
            // superblock options. Versions predating it use literal colons.
            let mode = mount
                .super_options
                .split(|byte| *byte == b',')
                .find_map(|option| option.strip_prefix(b"streams_interface="));
            return match mode {
                Some(b"windows") => Ok(true),
                None | Some(b"none") => Ok(false),
                Some(_) => Err("Cannot identify the NTFS stream pathname interface".into()),
            };
        }
        if matches!(filesystem, "ntfs3" | "ntfs3_64") {
            return Ok(true);
        }
        if !matches!(filesystem, "fuseblk" | "fuse.ntfs-3g") && !filesystem.starts_with("fuseblk.")
        {
            return Ok(false);
        }
        let pinned = anchor(&self.file);
        // The ntfs-3g Windows interface exposes the attribute even with zero
        // streams. The NTFS attribute word confirms the driver exposes this
        // interface's metadata when the stream-list query is unsupported.
        match rustix::fs::getxattr_query(&pinned, "ntfs.streams.list") {
            Ok(_) => Ok(true),
            Err(rustix::io::Errno::OPNOTSUPP)
                if rustix::fs::getxattr_query(&pinned, "system.ntfs_attrib") == Ok(4) =>
            {
                Ok(false)
            }
            _ => Err(
                "Cannot verify colon filename semantics on this FUSE mount; data retained".into(),
            ),
        }
    }
    pub fn directory(&self, relative: &Path, create: bool) -> Result<File> {
        if !valid_relative(relative) {
            return Err("Invalid relative directory".into());
        }
        self.validate()?;
        self.ordinary_names(relative)?;
        let mut held = self.file.try_clone()?;
        for component in relative.components() {
            let child = anchor(&held).join(component.as_os_str());
            if create {
                match fs::create_dir(&child) {
                    Ok(()) => {
                        File::open(anchor(&held))?.sync_all()?;
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
                    Err(e) => return Err(e.into()),
                }
            }
            let pin = self.pin_child(&held, component.as_os_str())?;
            let id = MountIdentity::pinned(&pin)?;
            if !pin.metadata()?.is_dir()
                || kernel_interface::classify_handle(&pin)?.protected()
                || id.device != self.identity.device
                || id.mount != self.identity.mount
            {
                return Err("Symlink, special filesystem or nested mount in drive tree".into());
            }
            held = pin;
        }
        Ok(held)
    }
    /// Selects a pinned ordinary subtree through the existing no-crossing walk.
    pub fn subtree(&self, relative: &Path) -> Result<Self> {
        let directory = self.directory(relative, false)?;
        Self::open_with_read_only(&anchor(&directory), self.read_only_required)
    }
    /// Refuse mount crossings during lookup, before foreign getattr/open hooks.
    /// Keep the resulting pin through guarded reopen instead of resolving its name.
    pub(crate) fn pin_child(&self, parent: &File, name: &std::ffi::OsStr) -> std::io::Result<File> {
        use rustix::fs::{Mode, OFlags, ResolveFlags, openat2};
        Ok(File::from(openat2(
            parent,
            name,
            OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
            ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
        )?))
    }
    pub fn parent(&self, relative: &Path, create: bool) -> Result<(File, PathBuf)> {
        if !valid_relative(relative) || relative.as_os_str().is_empty() {
            return Err("Invalid file address".into());
        }
        self.ordinary_names(relative)?;
        let parent = self.directory(relative.parent().unwrap_or(Path::new("")), create)?;
        let path = anchor(&parent).join(relative.file_name().ok_or("Missing filename")?);
        Ok((parent, path))
    }
    /// Retains the directory used for effective-user access and read-only checks.
    /// Mutations still revalidate their own held parents at execution.
    pub fn writable_directory(&self) -> Result<(File, rustix::fs::StatVfs)> {
        let pin = self.directory(Path::new(""), false)?;
        let stats = rustix::fs::fstatvfs(&pin)?;
        if stats.f_flag.contains(rustix::fs::StatVfsMountFlags::RDONLY) {
            return Err("Directory is read-only".into());
        }
        rustix::fs::accessat(
            &pin,
            ".",
            rustix::fs::Access::WRITE_OK | rustix::fs::Access::EXEC_OK,
            rustix::fs::AtFlags::EACCESS,
        )?;
        Ok((pin, stats))
    }
    pub fn metadata(&self, relative: &Path) -> Result<Option<Metadata>> {
        if relative.as_os_str().is_empty() {
            self.validate()?;
            return Ok(Some(self.file.metadata()?));
        }
        let (parent, _) = match self.parent(relative, false) {
            Ok(value) => value,
            Err(crate::Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(None);
            }
            Err(e) => return Err(e),
        };
        match self
            .pin_child(&parent, relative.file_name().ok_or("Missing filename")?)
            .and_then(|file| file.metadata())
        {
            Ok(m) => Ok(Some(m)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
    pub fn input(&self, relative: &Path) -> Result<File> {
        let (parent, _) = self.parent(relative, false)?;
        let pin = self.pin_child(&parent, relative.file_name().ok_or("Missing filename")?)?;
        if !pin.metadata()?.is_file() {
            return Err(
                "Drive content inputs must be ordinary files, not links or special entries".into(),
            );
        }
        let file = kernel_interface::open_content(&anchor(&pin), true)?;
        let identity = MountIdentity::pinned(&file)?;
        if identity.device != self.identity.device || identity.mount != self.identity.mount {
            return Err("Nested file mount in drive tree; refusing content access".into());
        }
        Ok(file)
    }
    pub fn digest(&self, relative: &Path, max_bytes: u64, cancel: &AtomicBool) -> Result<String> {
        let file = self.input(relative)?;
        let source = FileSource::capture_file(&file)?;
        if file.metadata()?.len() > max_bytes {
            return Err("File exceeds the permitted fingerprint byte budget; data retained".into());
        }
        Ok(source.sha256(&file, cancel, std::time::Duration::MAX)?)
    }
    pub fn flush(&self) -> Result<()> {
        self.validate()?;
        let directory = File::open(anchor(&self.file))?;
        rustix::fs::syncfs(&directory)?;
        self.validate()
    }
    pub fn ensure_directory(&self, relative: &Path) -> Result<()> {
        let directory = self.directory(relative, true)?;
        File::open(anchor(&directory))?.sync_all()?;
        Ok(())
    }
    pub fn check_file_size(&self, bytes: u64) -> Result<()> {
        self.validate()?;
        if bytes > u32::MAX as u64
            && self
                .max_file_bytes()?
                .is_some_and(|maximum| bytes > maximum)
        {
            return Err(crate::Error::UnsupportedFileSize);
        }
        Ok(())
    }
    pub(crate) fn max_file_bytes(&self) -> Result<Option<u64>> {
        let filesystem = rustix::fs::fstatfs(&self.file)?.f_type as u32;
        Ok((filesystem == 0x4d44).then_some(u32::MAX as u64))
    }
    fn native_fat_family(&self) -> Result<bool> {
        const MSDOS_MAGIC: u32 = libc::MSDOS_SUPER_MAGIC as u32;
        const EXFAT_MAGIC: u32 = 0x2011bab0;
        let filesystem = rustix::fs::fstatfs(&self.file)?.f_type as u32;
        Ok(matches!(filesystem, MSDOS_MAGIC | EXFAT_MAGIC))
    }
    pub(crate) fn require_symlink_support(&self) -> Result<()> {
        if self.native_fat_family()? {
            return Err(crate::Error::UnsupportedSymlink);
        }
        Ok(())
    }
    pub fn copy(&self, from: &Root, spec: CopySpec<'_, '_>, cancel: &AtomicBool) -> Result<u64> {
        let CopySpec {
            source: path,
            destination: target,
            destination_hash: expected,
            mode,
        } = spec;
        let (source_hash, backup_hash, staging, require_reflink) = match mode {
            CopyMode::Transfer {
                source_hash,
                staging,
            } => (source_hash, None, staging, false),
            CopyMode::Backup {
                source_hash,
                require_reflink,
            } => (Some(source_hash), Some(source_hash), None, require_reflink),
        };
        cancelled(cancel)?;
        from.validate()?;
        let mut input = from.input(path)?;
        let observed = FileSource::capture_file(&input)?;
        let metadata = input.metadata()?;
        self.check_file_size(metadata.len())?;
        let (parent, destination) = self.parent(target, true)?;
        let previous = self.metadata(target)?;
        if previous.as_ref().is_some_and(|m| !m.is_file()) {
            return Err("Destination type conflict".into());
        }
        let old = previous.as_ref().map(|_| self.input(target)).transpose()?;
        let old_source = old.as_ref().map(FileSource::capture_file).transpose()?;
        if let Some(expected) = expected {
            if self.digest(target, u64::MAX, cancel)? != expected {
                return Err("Destination changed during synchronization".into());
            }
        } else if previous.is_some() {
            return Err("Destination appeared during synchronization".into());
        }
        let mut temporary = Temporary::new(self, target, &parent, staging)?;
        let clone_from = old.as_ref().filter(|_| require_reflink);
        let stats = temporary.stream(&mut input, cancel, clone_from, source_hash)?;
        cancelled(cancel)?;
        if backup_hash.is_none() {
            temporary.file.set_permissions(metadata.permissions())?;
            temporary
                .file
                .set_times(fs::FileTimes::new().set_modified(metadata.modified()?))?;
        }
        temporary.prepare_install()?;
        if let Some(expected) = expected
            && self.digest(target, u64::MAX, cancel)? != expected
        {
            return Err("Destination changed before installation".into());
        }
        observed.check_file(&input)?;
        if let (Some(old), Some(source)) = (&old, &old_source) {
            source.check_file(old)?;
        }
        self.validate()?;
        from.validate()?;
        let installed = temporary.install(&destination, old.is_some())?;
        if let Some(hash) = backup_hash {
            staging::verify_backup(self, target, &installed, hash, cancel)?;
        }
        File::open(anchor(&parent))?.sync_all()?;
        Ok(stats.written)
    }
    pub(crate) fn remove_verified(
        &self,
        relative: &Path,
        cancel: &AtomicBool,
        quarantine_name: Option<&std::ffi::OsStr>,
        verify: impl Fn(&Path) -> Result<()>,
    ) -> Result<()> {
        let (parent, path) = self.parent(relative, false)?;
        verify(&path)?;
        cancelled(cancel)?;
        let name = deletion_name(quarantine_name)?;
        let quarantine = anchor(&parent).join(&name);
        little_clip_core::file_source::rename_noreplace(&path, &quarantine)
            .map_err(deletion_rename_error)?;
        let result: Result<()> = (|| {
            #[cfg(test)]
            copy_gate::quarantined(self, relative, &parent, &quarantine)?;
            self.validate()?;
            cancelled(cancel)?;
            verify(&quarantine)?;
            fs::remove_file(&quarantine)?;
            Ok(())
        })();
        if let Err(error) = result {
            let recovery =
                if little_clip_core::file_source::rename_noreplace(&quarantine, &path).is_ok() {
                    "original restored".into()
                } else {
                    format!(
                        "retained at {}",
                        self.path
                            .join(relative.parent().unwrap_or(Path::new("")))
                            .join(name)
                            .display()
                    )
                };
            return Err(format!("Deletion stopped: {error}; {recovery}").into());
        }
        File::open(anchor(&parent))?.sync_all()?;
        Ok(())
    }
    pub fn delete_file(&self, relative: &Path, expected: &str, cancel: &AtomicBool) -> Result<()> {
        self.delete_file_as(relative, expected, cancel, None)
    }
    pub fn delete_file_as(
        &self,
        relative: &Path,
        expected: &str,
        cancel: &AtomicBool,
        quarantine: Option<&std::ffi::OsStr>,
    ) -> Result<()> {
        let file = self.input(relative)?;
        let identity = file.metadata()?;
        self.remove_verified(relative, cancel, quarantine, |path| {
            let held = kernel_interface::open_content(path, false)?;
            let metadata = held.metadata()?;
            if metadata.dev() != identity.dev()
                || metadata.ino() != identity.ino()
                || FileSource::capture_file(&held)?.sha256(
                    &held,
                    cancel,
                    std::time::Duration::MAX,
                )? != expected
            {
                return Err("Deletion target changed".into());
            }
            Ok(())
        })
    }
    pub fn delete_symlink_as(
        &self,
        relative: &Path,
        target: &Path,
        identity: (u64, u64),
        cancel: &AtomicBool,
        quarantine: &std::ffi::OsStr,
    ) -> Result<()> {
        self.remove_verified(relative, cancel, Some(quarantine), |path| {
            let metadata = fs::symlink_metadata(path)?;
            if !metadata.file_type().is_symlink()
                || (metadata.dev(), metadata.ino()) != identity
                || fs::read_link(path)?.as_os_str() != target.as_os_str()
            {
                return Err("Symlink deletion target changed".into());
            }
            Ok(())
        })
    }
    pub fn same_file(&self, relative: &Path, dev: u64, ino: u64) -> Result<bool> {
        Ok(self
            .metadata(relative)?
            .is_some_and(|m| m.dev() == dev && m.ino() == ino))
    }
}

fn reserved_fat_byte(byte: u8) -> bool {
    byte < 0x20 || b"\"*:<>?\\|".contains(&byte)
}

fn check_fat_name(relative: &Path, trailing: bool, options: &[u8]) -> Result<()> {
    if trailing {
        return Err(unsupported_name(
            "FAT and exFAT normalize trailing dots or spaces",
            relative,
        ));
    }
    let has = |value| {
        options
            .split(|&byte| byte == b',')
            .any(|option| option == value)
    };
    let independent = has(b"utf8".as_slice())
        || has(b"iocharset=utf8")
        || has(b"iocharset=ascii")
        || has(b"iocharset=iso8859-1");
    let unicode_escape = has(b"uni_xlate");
    for component in relative.components() {
        let ascii = component
            .as_os_str()
            .as_encoded_bytes()
            .iter()
            .copied()
            .take_while(|byte| independent || byte.is_ascii());
        // Legacy codepages can consume an ASCII-range byte as part of a
        // multibyte character. VFAT uni_xlate can consume a colon escape.
        if ascii
            .filter(|&byte| !(unicode_escape && byte == b':'))
            .any(reserved_fat_byte)
        {
            return Err(unsupported_name(
                "FAT and exFAT reject the characters in this name",
                relative,
            ));
        }
    }
    Ok(())
}

fn unsupported_name(reason: &str, relative: &Path) -> crate::Error {
    let name = little_clip_core::path_address::display_path(relative);
    crate::Error::UnsupportedName(format!(
        "{reason} at {name}. Rename this item before synchronizing."
    ))
}

fn deletion_rename_error(error: std::io::Error) -> crate::Error {
    match error.raw_os_error() {
        Some(libc::EINVAL | libc::ENOSYS | libc::EOPNOTSUPP) => format!(
            "The filesystem refused the atomic no-overwrite rename required for safe deletion: {error}"
        ).into(),
        _ => error.into(),
    }
}

fn deletion_name(requested: Option<&std::ffi::OsStr>) -> Result<std::ffi::OsString> {
    let name = requested
        .map(std::ffi::OsString::from)
        .unwrap_or_else(|| format!(".little-clip-delete-{}", uuid::Uuid::new_v4()).into());
    if Path::new(&name).file_name() != Some(name.as_os_str()) || !valid_relative(Path::new(&name)) {
        return Err("Invalid deletion quarantine name".into());
    }
    Ok(name)
}

fn reliable_change_metadata(filesystem: u64) -> bool {
    matches!(
        filesystem as u32,
        0xef53 | 0x9123683e | 0x58465342 | 0x01021994
    )
}
fn queried_change_metadata(release: &[u8], filesystem: &str) -> bool {
    let version = std::str::from_utf8(release).ok().and_then(|release| {
        let (major, rest) = release.split_once('.')?;
        let minor = rest.split('.').next()?.parse::<u32>().ok()?;
        Some((major.parse::<u32>().ok()?, minor))
    });
    version.is_some_and(|(major, _)| major >= 7)
        && matches!(filesystem, "ext4" | "btrfs" | "xfs" | "tmpfs")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn future_destination_scopes_never_create_paths_or_invent_object_identity() {
        let temp = tempfile::tempdir().unwrap();
        let first = temp.path().join("first/new");
        let second = temp.path().join("second/new");
        let planned = Root::planned_scope(&first).unwrap();
        let sibling = Root::planned_scope(&second).unwrap();
        assert!(!first.parent().unwrap().exists());
        assert!(!second.parent().unwrap().exists());
        assert!(
            planned.overlap(&sibling),
            "Uncreated sibling names have uncertain equivalence"
        );
        assert!(planned.overlap(&Root::open(temp.path()).unwrap().scope()));
        fs::create_dir_all(&first).unwrap();
        let installed = Root::open(&first).unwrap().scope();
        assert!(planned.overlap(&installed));
        assert!(
            !installed.overlap(&sibling),
            "An existing disjoint sibling is not its parent object"
        );
    }
    #[test]
    #[ignore = "requires an owned FAT32 source inside the disposable native-filesystem guest"]
    fn native_short_name_future_destination_overlaps_its_retired_parent_scope() {
        use crate::sync_edge_tests::native_fs::guest_partition;
        let drive = guest_partition();
        if drive.filesystem != "vfat" {
            eprintln!(
                "FAT short-name scope scenario is not applicable to {}",
                drive.filesystem
            );
            return;
        }
        let temp = tempfile::tempdir_in(drive.mount.unwrap()).unwrap();
        let actual = temp.path().join("LongFolderName");
        fs::create_dir(&actual).unwrap();
        fs::write(actual.join("owned"), b"keep original").unwrap();
        let parent = {
            let root = Root::open(&actual).unwrap();
            root.scope()
        };
        // Discover the kernel's alias by identity; no candidate spelling is
        // trusted merely because it resembles a generated DOS short name.
        let alias = (1..=9)
            .map(|index| temp.path().join(format!("LONGFO~{index}")))
            .find(|candidate| {
                fs::metadata(candidate).is_ok_and(|metadata| {
                    metadata.dev() == parent.identity.device
                        && metadata.ino() == parent.identity.inode
                })
            })
            .expect("Owned VFAT fixture did not expose a verified short-name alias");
        let planned = Root::planned_scope(&alias.join("Future/nested")).unwrap();
        eprintln!(
            "Short-name scope: actual={:?} planned={:?} actual_physical={:?} planned_physical={:?}",
            parent.path, planned.path, parent.physical, planned.physical
        );
        assert!(parent.object && !planned.object);
        assert_eq!(parent.identity.device, planned.identity.device);
        assert_eq!(parent.identity.inode, planned.identity.inode);
        assert!(parent.overlap(&planned) && planned.overlap(&parent));
        assert!(!actual.join("Future").exists());
        assert_eq!(fs::read(actual.join("owned")).unwrap(), b"keep original");
        let unrelated = Root::create(&temp.path().join("Unrelated")).unwrap();
        assert!(!parent.overlap(&unrelated.scope()));
    }

    #[test]
    fn future_destination_scopes_resolve_existing_aliases_and_reject_files() {
        let temp = tempfile::tempdir().unwrap();
        let actual = temp.path().join("actual");
        fs::create_dir(&actual).unwrap();
        let alias = temp.path().join("alias");
        std::os::unix::fs::symlink(&actual, &alias).unwrap();
        let planned = Root::planned_scope(&alias.join("future")).unwrap();
        assert!(planned.overlap(&Root::planned_scope(&actual.join("future")).unwrap()));
        assert!(!actual.join("future").exists());
        fs::write(actual.join("file"), b"ordinary bytes").unwrap();
        assert!(Root::planned_scope(&actual.join("file/child")).is_err());
        assert_eq!(fs::read(actual.join("file")).unwrap(), b"ordinary bytes");
    }
    #[test]
    fn queried_change_tracking_requires_a_known_kernel_and_opted_in_driver() {
        for filesystem in ["ext4", "btrfs", "xfs", "tmpfs"] {
            for release in [b"7.0.0".as_slice(), b"7.3.4-custom", b"8.1.0"] {
                assert!(queried_change_metadata(release, filesystem));
            }
            for release in [
                b"6.12.0".as_slice(),
                b"6.19.2",
                b"7.invalid",
                b"7",
                b"",
                b"\xff",
            ] {
                assert!(!queried_change_metadata(release, filesystem));
            }
        }
        for filesystem in [
            "ext2",
            "ext3",
            "vfat",
            "exfat",
            "ntfs3",
            "fuse.ntfs",
            "nfs",
            "cifs",
            "unknown",
        ] {
            assert!(!queried_change_metadata(b"7.3.4", filesystem));
        }
    }
    #[test]
    fn leaf_links_remain_metadata_without_authorizing_content_reads() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let root = Root::open(temp.path()).unwrap();
        fs::write(temp.path().join("payload"), b"ordinary bytes").unwrap();
        for (name, target) in [
            ("relative", PathBuf::from("payload")),
            ("absolute", temp.path().join("payload")),
            ("outside", PathBuf::from("/proc/self/status")),
            ("missing", PathBuf::from("no-such-file")),
        ] {
            symlink(target, temp.path().join(name)).unwrap();
            assert!(
                root.metadata(Path::new(name))
                    .unwrap()
                    .unwrap()
                    .is_symlink()
            );
            assert!(root.input(Path::new(name)).is_err());
        }
        let mut bytes = [0; 14];
        use std::os::unix::fs::FileExt;
        root.input(Path::new("payload"))
            .unwrap()
            .read_exact_at(&mut bytes, 0)
            .unwrap();
        assert_eq!(&bytes, b"ordinary bytes");
        assert!(root.metadata(Path::new("absent")).unwrap().is_none());
    }
    #[test]
    fn read_only_collection_refuses_an_ordinary_writable_source() {
        let temp = tempfile::tempdir().unwrap();
        let error = Root::open_with_read_only(temp.path(), true)
            .err()
            .expect("writable source refused");
        assert!(
            error.to_string().contains("Read-only collection requires"),
            "{error}"
        );
        Root::open(temp.path()).unwrap().validate().unwrap();
    }
    #[test]
    fn fat_name_checks_respect_the_live_character_encoding() {
        use std::os::unix::ffi::OsStrExt;
        let legacy = Path::new(std::ffi::OsStr::from_bytes(b"name-\x83\\.txt"));
        assert!(check_fat_name(legacy, false, b"rw,iocharset=cp932").is_ok());
        assert!(check_fat_name(legacy, false, b"rw,iocharset=utf8").is_err());
        let escaped = Path::new("name-:3001.txt");
        assert!(check_fat_name(escaped, false, b"rw,iocharset=ascii,uni_xlate").is_ok());
        assert!(check_fat_name(escaped, false, b"rw,iocharset=ascii").is_err());
        assert!(check_fat_name(Path::new("a/b*"), false, b"rw,iocharset=cp932").is_err());
        assert!(check_fat_name(Path::new("a/b"), false, b"rw,iocharset=cp932").is_ok());
    }

    #[test]
    fn kernel_ntfs_colons_follow_superblock_stream_mode() {
        let temp = tempfile::tempdir().unwrap();
        let root = Root::open(temp.path()).unwrap();
        let mut mount = crate::mounts::inventory()
            .unwrap()
            .into_iter()
            .find(|mount| mount.id == root.identity.mount)
            .unwrap();
        mount.filesystem = "ntfs".into();
        for (options, stream_address) in [
            (b"rw,case_sensitive".as_slice(), false),
            (b"rw,streams_interface=none,nocase", false),
            (b"rw,streams_interface=windows,iocharset=utf8", true),
        ] {
            mount.super_options = options.to_vec();
            assert_eq!(root.ntfs_stream_paths(&mount).unwrap(), stream_address);
        }
        mount.super_options = b"rw,streams_interface=unknown".to_vec();
        assert!(root.ntfs_stream_paths(&mount).is_err());
    }

    #[test]
    fn ordinary_unix_colon_names_remain_data_paths() {
        let temp = tempfile::tempdir().unwrap();
        let root = Root::open(temp.path()).unwrap();
        fs::write(temp.path().join("literal:name.txt"), b"ordinary content").unwrap();
        assert!(
            root.metadata(Path::new("literal:name.txt"))
                .unwrap()
                .is_some()
        );
        assert_eq!(
            root.input(Path::new("literal:name.txt"))
                .unwrap()
                .metadata()
                .unwrap()
                .len(),
            16
        );
        root.ensure_directory(Path::new("folder:part")).unwrap();
        assert!(temp.path().join("folder:part").is_dir());
        for name in ["trailing-dot.", "trailing-space "] {
            root.ensure_directory(Path::new(name)).unwrap();
            assert!(temp.path().join(name).is_dir());
        }
    }

    #[test]
    fn bind_subtrees_project_into_the_original_filesystem_coordinates() {
        let mount = crate::mounts::Mount {
            device: 0,
            id: 1,
            target: "/alias".into(),
            root: "/original/child".into(),
            source: "/dev/fixture".into(),
            filesystem: "ext4".into(),
            read_only: false,
            super_read_only: false,
            super_options: Vec::new(),
        };
        assert_eq!(
            mount.project(Path::new("/alias/nested")),
            Some(PathBuf::from("/original/child/nested"))
        );
        assert!(mount.project(Path::new("/elsewhere")).is_none());
        let namespace = Namespace::current();
        let source = Scope {
            path: "/mounted".into(),
            identity: MountIdentity {
                device: 7,
                inode: 1,
                mount: 1,
            },
            namespace: namespace.clone(),
            physical: Some("/original".into()),
            object: true,
        };
        let alias = Scope {
            path: "/alias/nested".into(),
            identity: MountIdentity {
                device: 7,
                inode: 2,
                mount: 2,
            },
            physical: mount.project(Path::new("/alias/nested")),
            namespace,
            object: true,
        };
        assert!(source.overlap(&alias));
        let unrelated = Scope {
            path: "/other".into(),
            physical: Some("/unrelated".into()),
            ..alias.clone()
        };
        assert!(!source.overlap(&unrelated));
        let uncertain = Scope {
            physical: None,
            ..unrelated
        };
        assert!(source.overlap(&uncertain));
    }
    #[test]
    fn coarse_or_external_filesystems_never_authorize_fingerprint_cache_reuse() {
        for magic in [
            0x4d44, 0x2011bab0, 0x5346544e, 0x7366746e, 0xff534d42, 0x65735546, 0,
        ] {
            assert!(!reliable_change_metadata(magic));
        }
        for magic in [0xef53, 0x9123683e, 0x58465342, 0x01021994] {
            assert!(reliable_change_metadata(magic));
        }
    }
    #[test]
    fn directory_replacement_and_symlink_escapes_are_rejected() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path().join("data");
        fs::create_dir(&data).unwrap();
        let root = Root::open(&data).unwrap();
        fs::create_dir(data.join("actual")).unwrap();
        symlink("actual", data.join("alias")).unwrap();
        assert!(root.directory(Path::new("alias"), false).is_err());
        assert!(root.subtree(Path::new("alias")).is_err());
        assert!(root.subtree(Path::new("../outside")).is_err());
        assert_eq!(
            root.subtree(Path::new("actual")).unwrap().path,
            data.join("actual")
        );
        assert!(root.directory(Path::new("../outside"), true).is_err());
        fs::rename(&data, temp.path().join("old")).unwrap();
        symlink(temp.path().join("old"), &data).unwrap();
        assert!(
            root.validate().is_err(),
            "a new symlink cannot preserve the old root's named authorization"
        );
        let unrelated = Root::create(&temp.path().join("unrelated")).unwrap();
        assert!(
            root.scope().overlap(&unrelated.scope()),
            "a moved root has uncertain coordinates until its task retires"
        );
        fs::remove_file(&data).unwrap();
        fs::create_dir(&data).unwrap();
        assert!(root.validate().is_err());
    }
    #[test]
    fn atomic_copy_checks_existing_destinations_and_preserves_old_open_handles() {
        let temp = tempfile::tempdir().unwrap();
        let a = temp.path().join("a");
        let b = temp.path().join("b");
        fs::create_dir(&a).unwrap();
        fs::create_dir(&b).unwrap();
        let source = Root::open(&a).unwrap();
        let target = Root::open(&b).unwrap();
        let cancel = AtomicBool::new(false);
        let name = Path::new("file");
        fs::write(a.join(name), b"original").unwrap();
        target
            .copy(
                &source,
                CopySpec {
                    source: name,
                    destination: name,
                    destination_hash: None,
                    mode: CopyMode::Transfer {
                        source_hash: None,
                        staging: None,
                    },
                },
                &cancel,
            )
            .unwrap();
        let hash = target.digest(name, u64::MAX, &cancel).unwrap();
        let old = fs::read(b.join(name)).unwrap();
        fs::write(a.join(name), b"replacement").unwrap();
        assert!(
            target
                .copy(
                    &source,
                    CopySpec {
                        source: name,
                        destination: name,
                        destination_hash: None,
                        mode: CopyMode::Transfer {
                            source_hash: None,
                            staging: None,
                        },
                    },
                    &cancel
                )
                .is_err()
        );
        assert_eq!(fs::read(b.join(name)).unwrap(), old);
        target
            .copy(
                &source,
                CopySpec {
                    source: name,
                    destination: name,
                    destination_hash: Some(&hash),
                    mode: CopyMode::Transfer {
                        source_hash: None,
                        staging: None,
                    },
                },
                &cancel,
            )
            .unwrap();
        assert_eq!(fs::read(b.join(name)).unwrap(), b"replacement");
    }
}
