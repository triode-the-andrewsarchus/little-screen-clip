//! Bind candidate contents to the captured revision and completed backup owner.
use super::*;
use crate::discovery;
use std::{os::unix::fs::MetadataExt, time::Instant};

pub(super) enum ProviderIdentity {
    Original,
    Files(Backup),
    Image(backup::ImageMount),
}
impl ProviderIdentity {
    fn validate(&self, root: &Root) -> Result<()> {
        match self {
            Self::Original => root.validate(),
            Self::Files(version) if Some(root.storage_identity()?) == version.identity => Ok(()),
            Self::Files(_) => Err("Backup directory identity changed".into()),
            Self::Image(mount) => mount.validate(root),
        }
    }

    pub(super) fn open(
        &self,
        root: Root,
        view: &ProviderResolver,
        entry: &Entry,
        image_entry: impl FnOnce() -> Option<Entry>,
    ) -> Result<Option<OpenFile>> {
        let lease = match self {
            Self::Files(_) => Some(backup::provider_lease(&root, false)?),
            _ => None,
        };
        self.validate(&root)?;
        let expected = match self {
            Self::Files(version) if entry.hash.is_none() => view.backup_entry(version, entry)?,
            _ => entry.clone(),
        };
        let Ok(file) = root.input(&entry.path) else {
            return Ok(None);
        };
        let (expected, rounded_image) = self.image_revision(view, &file, expected, image_entry)?;
        let mut open = OpenFile::validated(root, file, &expected, rounded_image)?;
        if matches!(self, Self::Original) && entry.hash.is_none() {
            view.validate_original(&open, entry)?;
        }
        open._provider_lease = lease;
        Ok(Some(open))
    }

    fn image_revision(
        &self,
        view: &ProviderResolver,
        file: &File,
        entry: Entry,
        image_entry: impl FnOnce() -> Option<Entry>,
    ) -> Result<(Entry, bool)> {
        if !matches!(self, Self::Image(_)) || !view.exfat_rounding(file, &entry)? {
            return Ok((entry, false));
        }
        let proven = if entry.hash.is_none() {
            image_entry()
        } else {
            None
        };
        Ok((proven.unwrap_or(entry), true))
    }
}

pub(super) struct ProviderResolver {
    state: PathBuf,
    catalog: Catalog,
    #[cfg(test)]
    pub(super) fixture_original: Option<PathBuf>,
}

impl ProviderResolver {
    pub(super) fn new(state: PathBuf, catalog: Catalog) -> Self {
        Self {
            state,
            catalog,
            #[cfg(test)]
            fixture_original: None,
        }
    }

    fn original_providers(&self) -> Vec<(PathBuf, ProviderIdentity)> {
        #[cfg(test)]
        if let Some(path) = &self.fixture_original {
            return vec![(path.clone(), ProviderIdentity::Original)];
        }
        discovery::discover()
            .unwrap_or_default()
            .into_iter()
            .filter(|drive| {
                drive.id == self.catalog.drive
                    && drive.evidence == self.catalog.evidence
                    && !drive.ambiguous
            })
            .filter_map(|drive| drive.mount.map(|mount| (mount, ProviderIdentity::Original)))
            .collect()
    }

    fn provider_candidates(&self) -> Result<Vec<(PathBuf, ProviderIdentity)>> {
        let state_db = Store::existing(&self.state.join("drives.sqlite"), true)?;
        let mut providers = self.original_providers();
        let mut offset = 0;
        loop {
            let versions: Vec<Backup> = state_db.list("backup", offset, 128)?;
            if versions.is_empty() {
                break;
            }
            for version in versions {
                if version.drive != self.catalog.drive || version.evidence != self.catalog.evidence
                {
                    continue;
                }
                let provider = match version.kind {
                    crate::BackupKind::Files => version
                        .identity
                        .is_some()
                        .then(|| (version.path.clone(), ProviderIdentity::Files(version))),
                    crate::BackupKind::Image => version.mount.clone().and_then(|mount| {
                        backup::ImageMount::load(&state_db, &version)
                            .ok()
                            .flatten()
                            .map(|observed| (mount, ProviderIdentity::Image(observed)))
                    }),
                };
                providers.extend(provider);
            }
            offset += 128;
            if providers.len() >= 128 {
                break;
            }
        }
        Ok(providers)
    }
    pub(super) fn resolve(&self, entry: &Entry) -> Result<OpenFile> {
        let providers = self.provider_candidates()?;
        let catalog_mounts = crate::mounts::inventory()?
            .into_iter()
            .filter(|mount| {
                mount
                    .source
                    .as_os_str()
                    .as_bytes()
                    .starts_with(b"little-clip-catalog:")
            })
            .map(|mount| mount.target)
            .collect::<Vec<_>>();
        let managed_mounts = self.state.join("mounts");
        let recursive = |path: &Path| {
            path.starts_with(&managed_mounts)
                || catalog_mounts.iter().any(|mount| path.starts_with(mount))
        };
        let admit = |path: &Path| {
            // Reject our own FUSE paths before opening even their directory metadata.
            if recursive(path) {
                return None;
            }
            let root = Root::open(path).ok()?;
            if recursive(&root.path) {
                return None;
            }
            Some(root)
        };
        let original_entry = self.original_entry(entry, &providers, admit);
        let mut image_entry = None;
        let mut stale = false;
        for (path, identity) in &providers {
            let Some(root) = admit(path) else { continue };
            let expected = if matches!(identity, ProviderIdentity::Original) {
                original_entry.as_ref().unwrap_or(entry)
            } else {
                entry
            };
            match identity.open(root, self, expected, || {
                image_entry
                    .get_or_insert_with(|| self.image_entry(entry, &providers, admit))
                    .clone()
            }) {
                Ok(Some(open)) => return Ok(open),
                Ok(None) => {}
                Err(_) => stale = true,
            }
        }
        Err(if stale {
            "Catalog entry is stale; refresh its catalog"
        } else {
            "File contents unavailable: insert the drive or make a matching backup available"
        }
        .into())
    }

    fn exfat_rounding(&self, file: &File, entry: &Entry) -> Result<bool> {
        let filesystem = self
            .catalog
            .details
            .as_ref()
            .and_then(|value| value.filesystem.as_deref());
        if filesystem != Some("exfat") || entry.nanos <= 0 {
            return Ok(false);
        }
        let observed = file.metadata()?;
        Ok(observed.len() == entry.size
            && observed.mtime() == entry.modified
            && observed.mtime_nsec() == 0
            && rustix::fs::fstatfs(file)?.f_type as u32 == 0x65735546)
    }

    pub(super) fn image_entry(
        &self,
        entry: &Entry,
        providers: &[(PathBuf, ProviderIdentity)],
        admit: impl Fn(&Path) -> Option<Root>,
    ) -> Option<Entry> {
        let limits = self
            .catalog
            .limits
            .unwrap_or_else(|| crate::CatalogLimits::from(&DriveConfig::default()));
        let mut bytes = limits.bytes;
        let timeout = Duration::from_secs(limits.timeout_seconds);
        let start = Instant::now();
        for (_, owner) in providers {
            let remaining = timeout.saturating_sub(start.elapsed());
            if remaining.is_zero() || bytes == 0 {
                break;
            }
            if let ProviderIdentity::Files(version) = owner
                && let Some(proven) =
                    self.image_manifest_entry(version, entry, &admit, &mut bytes, remaining)
            {
                return Some(proven);
            }
        }
        None
    }

    fn image_manifest_entry(
        &self,
        version: &Backup,
        entry: &Entry,
        admit: &impl Fn(&Path) -> Option<Root>,
        bytes: &mut u64,
        timeout: Duration,
    ) -> Option<Entry> {
        let manifest = backup::completed_manifest(version)?;
        let parent = admit(manifest.parent()?)?;
        let pin = parent.directory(Path::new(""), false).ok()?;
        let path = crate::root::anchor(&pin).join(manifest.file_name()?);
        let proven = self
            .manifest_entry(version, entry, &path, bytes, timeout)
            .ok()?;
        parent.validate().ok()?;
        Some(proven)
    }

    pub(super) fn original_entry(
        &self,
        entry: &Entry,
        providers: &[(PathBuf, ProviderIdentity)],
        admit: impl Fn(&Path) -> Option<Root>,
    ) -> Option<Entry> {
        if entry.hash.is_some()
            || !providers
                .iter()
                .any(|(_, owner)| matches!(owner, ProviderIdentity::Original))
        {
            return None;
        }
        // Reuse the same bounded candidates and verified manifest mechanism as
        // file providers. Coarse source metadata can hide a same-size rewrite.
        providers.iter().find_map(|(path, owner)| match owner {
            ProviderIdentity::Files(version) => {
                let root = admit(path)?;
                let expected = self.backup_entry(version, entry).ok()?;
                root.validate().ok()?;
                Some(expected)
            }
            _ => None,
        })
    }

    fn validate_original(&self, open: &OpenFile, entry: &Entry) -> Result<()> {
        let captured = &self
            .catalog
            .details
            .as_ref()
            .ok_or("Catalog original source identity is stale or unknown")?
            .source_mount;
        let pin = open.root.directory(Path::new(""), false)?;
        let current = little_clip_core::kernel_interface::MountIdentity::pinned(&pin)?;
        let observed = Entry::from_metadata(&entry.path, &open.file.metadata()?);
        if captured.device != current.device
            || captured.inode != current.inode
            || !entry.same_revision(&observed)
        {
            return Err("Catalog original source revision is stale".into());
        }
        // Close the interval between OpenFile's initial capture and this fuller
        // metadata check; both observations describe the same retained handle.
        open.source.check_file(&open.file)?;
        open.root.validate()
    }

    fn backup_entry(&self, version: &Backup, entry: &Entry) -> Result<Entry> {
        let path = backup::completed_manifest(version).ok_or("Backup manifest is unavailable")?;
        let mut bytes = u64::MAX;
        self.manifest_entry(version, entry, path, &mut bytes, Duration::MAX)
    }

    fn manifest_entry(
        &self,
        version: &Backup,
        entry: &Entry,
        path: &Path,
        bytes: &mut u64,
        timeout: Duration,
    ) -> Result<Entry> {
        backup::read_manifest(
            version,
            path,
            &AtomicBool::new(false),
            bytes,
            timeout,
            |manifest| {
                self.verify_manifest_source(manifest)?;
                let saved = scan::entry(manifest, &format!("backup:{}", version.id), &entry.path)?
                    .ok_or("Backup does not contain the captured entry")?;
                if saved.path != entry.path || !saved.same_revision(entry) {
                    return Err("Backup source revision is stale".into());
                }
                let hash = saved
                    .hash
                    .filter(|hash| {
                        hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
                    })
                    .ok_or("Backup has no verified content fingerprint")?;
                let mut expected = entry.clone();
                expected.hash = Some(hash.to_ascii_lowercase());
                Ok(expected)
            },
        )
    }

    fn verify_manifest_source(&self, manifest: &Store) -> Result<()> {
        let source: Entry = manifest
            .get_bounded("source", "root", 64 * 1024)?
            .ok_or("Backup source identity is unknown")?;
        let details = self
            .catalog
            .details
            .as_ref()
            .ok_or("Catalog source identity is unknown")?;
        if source.kind != "directory"
            || !source.path.as_os_str().is_empty()
            || source.device != details.source_mount.device
            || source.inode != details.source_mount.inode
        {
            return Err("Backup belongs to a different captured root".into());
        }
        Ok(())
    }
}
