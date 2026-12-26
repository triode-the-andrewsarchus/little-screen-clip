//! Bind candidate contents to the captured revision and completed backup owner.
use super::backup_history::BackupHistory;
use super::*;
use crate::discovery;
use std::{ops::ControlFlow, os::unix::fs::MetadataExt, time::Instant};

pub(super) enum ProviderIdentity {
    Original,
    Files(Backup),
    Image(Box<backup::ImageMount>, Backup),
}
impl ProviderIdentity {
    fn validate(&self, root: &Root) -> Result<()> {
        match self {
            Self::Original => root.validate(),
            Self::Files(version) if Some(root.storage_identity()?) == version.identity => Ok(()),
            Self::Files(_) => Err("Backup directory identity changed".into()),
            Self::Image(mount, _) => mount.validate(root),
        }
    }

    pub(super) fn open(
        &self,
        root: Root,
        view: &ProviderResolver,
        entry: &Entry,
        image_entry: impl FnOnce() -> Option<Entry>,
    ) -> Result<Option<OpenFile>> {
        let (lease, image) = match self {
            Self::Original => (None, None),
            Self::Files(_) => (Some(backup::provider_lease(&root, false)?), None),
            Self::Image(_, version) => (
                None,
                Some(backup::ImageProvider::open(&view.state, version)?),
            ),
        };
        self.validate(&root)?;
        let expected = match self {
            Self::Files(version) if entry.hash.is_none() => view.backup_entry(version, entry)?,
            _ => entry.clone(),
        };
        let Some(file) = provider_file(&root, &entry.path)? else {
            return Ok(None);
        };
        let (expected, rounded_image) = self.image_revision(view, &file, expected, image_entry)?;
        let mut open = OpenFile::validated(root, file, &expected, rounded_image)?;
        if matches!(self, Self::Original) && entry.hash.is_none() {
            view.validate_original(&open, entry)?;
        }
        open.image = image;
        open.validate()?;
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
        if !matches!(self, Self::Image(..)) || !view.exfat_rounding(file, &entry)? {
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

    fn history<'a>(&'a self, state: &'a Store) -> BackupHistory<'a> {
        BackupHistory::new(state, &self.catalog.drive, &self.catalog.evidence)
    }

    pub(super) fn resolve(&self, entry: &Entry) -> Result<OpenFile> {
        let state = Store::existing(&self.state.join("drives.sqlite"), true)?;
        let mut image_entry = None;
        let mut stale = false;
        let mut attempt = |path: &Path, identity: ProviderIdentity, expected: &Entry| {
            let root = self.open_root(path).ok()?;
            match identity.open(root, self, expected, || {
                image_entry
                    .get_or_insert_with(|| self.image_entry(&state, entry))
                    .clone()
            }) {
                Ok(open) => open,
                Err(_) => {
                    stale = true;
                    None
                }
            }
        };

        let originals = self.original_providers();
        if !originals.is_empty() {
            let proof = self.original_entry(&state, entry);
            let expected = proof.as_ref().unwrap_or(entry);
            for (path, owner) in originals {
                if let Some(open) = attempt(&path, owner, expected) {
                    return Ok(open);
                }
            }
        }
        let mut history = self.history(&state);
        while let Some(versions) = history.next_page()? {
            for version in versions {
                if let Some((path, owner)) = backup_provider(&state, version)
                    && let Some(open) = attempt(&path, owner, entry)
                {
                    return Ok(open);
                }
            }
        }
        Err(if stale {
            crate::Error::CatalogEntryStale
        } else {
            crate::Error::CatalogContentsUnavailable
        })
    }

    fn open_root(&self, path: &Path) -> Result<Root> {
        Root::open_catalog_provider(&self.state, path)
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

    fn image_entry(&self, state: &Store, entry: &Entry) -> Option<Entry> {
        let limits = self
            .catalog
            .limits
            .unwrap_or_else(|| crate::CatalogLimits::from(&DriveConfig::default()));
        let mut bytes = limits.bytes;
        let timeout = Duration::from_secs(limits.timeout_seconds);
        let start = Instant::now();
        self.file_backup_evidence(state, |version| {
            let remaining = timeout.saturating_sub(start.elapsed());
            if remaining.is_zero() || bytes == 0 {
                return ControlFlow::Break(None);
            }
            match self.manifest_entry(version, entry, &mut bytes, remaining) {
                Ok(proven) => ControlFlow::Break(Some(proven)),
                Err(_) => ControlFlow::Continue(()),
            }
        })
    }

    fn original_entry(&self, state: &Store, entry: &Entry) -> Option<Entry> {
        if entry.hash.is_some() {
            return None;
        }
        // Coarse source metadata can hide a same-size rewrite.
        self.file_backup_evidence(state, |version| {
            let proof = (|| {
                let root = self.open_root(&version.path).ok()?;
                let expected = self.backup_entry(version, entry).ok()?;
                root.validate().ok()?;
                Some(expected)
            })();
            match proof {
                Some(proven) => ControlFlow::Break(Some(proven)),
                None => ControlFlow::Continue(()),
            }
        })
    }

    fn file_backup_evidence(
        &self,
        state: &Store,
        mut check: impl FnMut(&Backup) -> ControlFlow<Option<Entry>>,
    ) -> Option<Entry> {
        let mut history = self.history(state);
        while let Some(versions) = history.next_page().ok()? {
            for version in versions {
                if version.kind == crate::BackupKind::Files
                    && version.identity.is_some()
                    && let ControlFlow::Break(proof) = check(&version)
                {
                    return proof;
                }
            }
        }
        None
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
        let mut bytes = u64::MAX;
        self.manifest_entry(version, entry, &mut bytes, Duration::MAX)
    }

    fn manifest_entry(
        &self,
        version: &Backup,
        entry: &Entry,
        bytes: &mut u64,
        timeout: Duration,
    ) -> Result<Entry> {
        let manifest =
            backup::completed_manifest(version).ok_or("Backup manifest is unavailable")?;
        backup::read_manifest_with_parent(
            version,
            manifest,
            &AtomicBool::new(false),
            bytes,
            timeout,
            |path| self.open_root(path),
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

fn provider_file(root: &Root, path: &Path) -> Result<Option<File>> {
    let changed = match root.input(path) {
        Ok(file) => return Ok(Some(file)),
        Err(crate::Error::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => true,
        Err(_) => root
            .metadata(path)
            .is_ok_and(|metadata| metadata.is_none_or(|metadata| !metadata.is_file())),
    };
    // A missing entry or different leaf type is evidence of a changed
    // provider only while the pinned directory still covers the lookup.
    if changed && root.validate().is_ok() {
        return Err(crate::Error::CatalogEntryStale);
    }
    Ok(None)
}

fn backup_provider(state: &Store, version: Backup) -> Option<(PathBuf, ProviderIdentity)> {
    match version.kind {
        crate::BackupKind::Files => version
            .identity
            .is_some()
            .then(|| (version.path.clone(), ProviderIdentity::Files(version))),
        crate::BackupKind::Image => {
            let mount = version.mount.clone()?;
            let observed = backup::ImageMount::load(state, &version).ok()??;
            Some((mount, ProviderIdentity::Image(Box::new(observed), version)))
        }
    }
}
