//! Baseline-based union reconciliation; incomplete scans never authorize deletions.
use crate::{
    DriveConflict, Result, SyncPair, cancelled,
    root::{CopyMode, CopySpec, Root, anchor},
    scan::{self, Entry, Limits},
    store::Store,
};
use rusqlite::{OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::unix::{ffi::OsStrExt, fs::symlink},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

pub(crate) fn signature(entry: &Entry) -> Result<String> {
    match entry.kind.as_str() {
        "file" => entry
            .hash
            .clone()
            .ok_or_else(|| "Missing content fingerprint".into()),
        "directory" => Ok("directory".into()),
        "symlink" => Ok(format!(
            "link:{:x}",
            Sha256::digest(
                entry
                    .link
                    .as_ref()
                    .ok_or("Missing symlink target")?
                    .as_os_str()
                    .as_bytes()
            )
        )),
        _ => Err("Unverified tree entry cannot authorize synchronization".into()),
    }
}
#[derive(Default)]
pub(crate) struct InstallOptions<'a> {
    pub staging: Option<&'a mut dyn crate::root::CopyStage>,
}
pub(crate) fn install(
    from: &Root,
    to: &Root,
    entry: &Entry,
    target: &Path,
    existing: Option<&Entry>,
    cancel: &AtomicBool,
    options: InstallOptions<'_>,
) -> Result<u64> {
    match entry.kind.as_str() {
        "directory" => {
            if let Some(staging) = options.staging {
                staging.prepare_install()?;
            }
            to.ensure_directory(target)?;
            Ok(0)
        }
        "file" => to.copy(
            from,
            CopySpec {
                source: &entry.path,
                destination: target,
                destination_hash: existing.and_then(|e| e.hash.as_deref()),
                mode: CopyMode::Transfer {
                    source_hash: entry.hash.as_deref(),
                    staging: options.staging,
                },
            },
            cancel,
        ),
        "symlink" => install_link(from, to, entry, target, existing, cancel, options.staging),
        _ => Err("Special or excluded files cannot be synchronized".into()),
    }
}
fn install_link(
    from: &Root,
    to: &Root,
    entry: &Entry,
    target: &Path,
    existing: Option<&Entry>,
    cancel: &AtomicBool,
    mut staging: Option<&mut dyn crate::root::CopyStage>,
) -> Result<u64> {
    cancelled(cancel)?;
    let link = entry.link.as_deref().ok_or("Missing source link")?;
    let (parent, _) = to.parent(target, true)?;
    let staged = StagedLink::new(to, &parent, link, staging.as_deref_mut())?;
    #[cfg(test)]
    crate::root::copy_gate::link_staged(to, target, &staged.path)?;
    cancelled(cancel)?;
    prepare_link_install((from, to), &parent, entry, target, existing, staging)?;
    staged.install(to, &parent, target, link, existing.is_some())?;
    std::fs::File::open(anchor(&parent))?
        .sync_all()
        .map(|()| 0)
        .map_err(Into::into)
}

struct StagedLink {
    path: PathBuf,
    _temporary: Option<tempfile::TempDir>,
}
impl StagedLink {
    fn new<'journal>(
        root: &Root,
        parent: &std::fs::File,
        link: &Path,
        journal: Option<&mut (dyn crate::root::CopyStage + 'journal)>,
    ) -> Result<Self> {
        if let Some(stage) = journal {
            return Ok(Self {
                path: stage.create_link(root, parent, link)?,
                _temporary: None,
            });
        }
        let directory = tempfile::tempdir_in(anchor(parent))?;
        let path = directory.path().join("link");
        symlink(link, &path)?;
        Ok(Self {
            path,
            _temporary: Some(directory),
        })
    }

    fn install(
        self,
        root: &Root,
        parent: &fs::File,
        target: &Path,
        link: &Path,
        replace: bool,
    ) -> Result<()> {
        if fs::read_link(&self.path)?.as_os_str() != link.as_os_str() {
            let path = little_clip_core::path_address::display_path(target);
            return Err(
                format!("Staged symbolic link target differs from the source at {path}.").into(),
            );
        }
        let name = target.file_name().ok_or("Missing symlink filename")?;
        let destination = anchor(parent).join(name);
        if replace {
            fs::rename(&self.path, &destination)?;
        } else {
            self.install_new(&destination)?;
        }
        let installed = root.pin_child(parent, name)?;
        if !link_target_matches(&installed, link)? {
            return Err("Installed symbolic link target changed".into());
        }
        Ok(())
    }

    fn install_new(&self, destination: &Path) -> std::io::Result<()> {
        use rustix::fs::{AtFlags, CWD, linkat};
        match little_clip_core::file_source::rename_noreplace(&self.path, destination) {
            Err(error)
                if matches!(
                    error.raw_os_error(),
                    Some(libc::EINVAL | libc::ENOSYS | libc::EOPNOTSUPP)
                ) =>
            {
                // Some FUSE drivers reject RENAME_NOREPLACE. Link the symlink
                // inode itself atomically, without dereferencing its target.
                linkat(CWD, &self.path, CWD, destination, AtFlags::empty())?;
                fs::remove_file(&self.path)
            }
            result => result,
        }
    }
}

fn prepare_link_install(
    (from, to): (&Root, &Root),
    parent: &std::fs::File,
    entry: &Entry,
    target: &Path,
    existing: Option<&Entry>,
    staging: Option<&mut dyn crate::root::CopyStage>,
) -> Result<()> {
    use little_clip_core::kernel_interface::MountIdentity;
    let (source, _) = from.parent(&entry.path, false)?;
    if let Some(journal) = staging {
        journal.prepare_install()?;
    }
    check_link(from, &source, &entry.path, entry)?;
    let (current, _) = to.parent(target, false)?;
    if MountIdentity::pinned(&current)? != MountIdentity::pinned(parent)? {
        return Err("Symlink destination parent changed".into());
    }
    if let Some(previous) = existing {
        check_link(to, &current, target, previous)?;
    }
    Ok(())
}

fn check_link(root: &Root, parent: &std::fs::File, path: &Path, expected: &Entry) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    let name = path.file_name().ok_or("Missing symlink filename")?;
    let pin = root.pin_child(parent, name)?;
    let metadata = pin.metadata()?;
    let target = expected
        .link
        .as_deref()
        .ok_or("Missing observed symlink target")?;
    if !metadata.file_type().is_symlink()
        || (metadata.dev(), metadata.ino()) != (expected.device, expected.inode)
        || !link_target_matches(&pin, target)?
    {
        return Err("Symlink changed".into());
    }
    Ok(())
}
fn link_target_matches(pin: &fs::File, target: &Path) -> Result<bool> {
    Ok(rustix::fs::readlinkat(pin, "", Vec::new())?.as_bytes() == target.as_os_str().as_bytes())
}
fn baseline(db: &Store, pair: &str, path: &Path) -> Result<Option<String>> {
    Ok(db
        .0
        .query_row(
            "SELECT hash FROM baseline WHERE pair=?1 AND path=?2",
            params![pair, path.as_os_str().as_bytes()],
            |r| r.get(0),
        )
        .optional()?)
}
fn save_baseline(db: &Store, pair: &str, path: &Path, hash: Option<&str>) -> Result<()> {
    if let Some(hash) = hash {
        db.0.execute("INSERT INTO baseline VALUES(?1,?2,?3) ON CONFLICT(pair,path) DO UPDATE SET hash=excluded.hash",params![pair,path.as_os_str().as_bytes(),hash])?;
    } else {
        db.0.execute(
            "DELETE FROM baseline WHERE pair=?1 AND path=?2",
            params![pair, path.as_os_str().as_bytes()],
        )?;
    }
    Ok(())
}
mod blocked;
mod completion;
mod conflicts;
pub(crate) use conflicts::migrate_conflict_paths;
pub(crate) mod fingerprints;
mod names;
mod receipt_journal;
mod staging;
#[cfg(test)]
pub(crate) use staging::interrupt_portable_copy;

pub(crate) fn recover_interrupted_sync(db: &Store) -> Result<()> {
    completion::recover(db, None)?;
    conflicts::recover_interrupted_conflicts(db)
}

#[derive(Default)]
pub(crate) struct SyncReport {
    pub files: u64,
    pub bytes: u64,
    pub conflicts: u64,
}
struct Reconcile<'a> {
    db: &'a Store,
    pair: &'a SyncPair,
    portable: &'a Root,
    local: &'a Root,
    cancel: &'a AtomicBool,
    report: SyncReport,
    unsupported_links: Option<SkippedPaths>,
    oversized_files: Option<SkippedPaths>,
    name_collisions: Option<SkippedPaths>,
    unsupported_names: Option<SkippedPaths>,
    portable_file_limit: u64,
    local_file_limit: u64,
    retained_links: staging::RetainedLinks,
    operation: Option<&'a str>,
    portable_filesystem: Option<String>,
}
struct SkippedPaths {
    count: u64,
    first: PathBuf,
    detail: Option<String>,
}
impl SkippedPaths {
    fn describe(&self, reason: &str) -> String {
        let noun = if self.count == 1 { "path" } else { "paths" };
        let count = self.count;
        match &self.detail {
            Some(detail) => format!("{count} {noun} {reason}. {detail}"),
            None => {
                let first = little_clip_core::path_address::display_path(&self.first);
                format!("{count} {noun} {reason}. First affected path {first}.")
            }
        }
    }
}
struct Installed<'a> {
    bytes: u64,
    stage: Option<staging::Copy<'a>>,
}
impl Installed<'_> {
    fn finish(self) -> Result<u64> {
        if let Some(stage) = self.stage {
            stage.finish()?;
        }
        Ok(self.bytes)
    }
}
impl<'a> Reconcile<'a> {
    fn new(
        db: &'a Store,
        pair: &'a SyncPair,
        roots: (&'a Root, &'a Root),
        cancel: &'a AtomicBool,
        operation: Option<&'a str>,
    ) -> Result<Self> {
        let (portable, local) = roots;
        Ok(Self {
            db,
            pair,
            portable,
            local,
            cancel,
            report: SyncReport::default(),
            unsupported_links: None,
            oversized_files: None,
            name_collisions: None,
            unsupported_names: None,
            portable_file_limit: portable.max_file_bytes()?.unwrap_or(u64::MAX),
            local_file_limit: local.max_file_bytes()?.unwrap_or(u64::MAX),
            retained_links: staging::RetainedLinks::default(),
            operation,
            portable_filesystem: staging::portable_filesystem(pair, portable)?,
        })
    }

    fn install(
        &self,
        from: &Root,
        to: &Root,
        entry: &Entry,
        target: &Path,
        existing: Option<&Entry>,
        track_baseline: bool,
    ) -> Result<Installed<'a>> {
        if entry.kind == "symlink" {
            to.require_symlink_support()?;
        }
        let mut stage = (track_baseline || matches!(entry.kind.as_str(), "file" | "symlink"))
            .then(|| staging::Copy::new(self, to, target, entry, track_baseline))
            .transpose()?;
        let bytes = install(
            from,
            to,
            entry,
            target,
            existing,
            self.cancel,
            InstallOptions {
                staging: stage
                    .as_mut()
                    .map(|stage| stage as &mut dyn crate::root::CopyStage),
            },
        )?;
        Ok(Installed { bytes, stage })
    }

    fn reconcile_path(&mut self, path: &Path, a: Option<Entry>, b: Option<Entry>) -> Result<()> {
        let (issue, detail) = match self.path(path, a, b) {
            Err(crate::Error::UnsupportedSymlink) => (&mut self.unsupported_links, None),
            Err(crate::Error::UnsupportedFileSize) => (&mut self.oversized_files, None),
            Err(crate::Error::SyncNameCollision) => (&mut self.name_collisions, None),
            Err(crate::Error::UnsupportedName(detail)) => {
                blocked::descendants(self.db, &self.pair.id, path)?;
                (&mut self.unsupported_names, Some(detail))
            }
            Err(crate::Error::RetainedSyncLink) => return Ok(()),
            result => return result,
        };
        issue
            .get_or_insert_with(|| SkippedPaths {
                count: 0,
                first: path.to_owned(),
                detail,
            })
            .count += 1;
        Ok(())
    }

    fn result(self) -> Result<SyncReport> {
        let notes = [
            self.retained_links.message(),
            self.unsupported_names
                .map(|paths| paths.describe("with unsupported names")),
            self.name_collisions
                .map(|paths| paths.describe("with occupied or equivalent names")),
            self.unsupported_links
                .map(|paths| paths.describe("with unsupported symbolic links")),
            self.oversized_files.map(|paths| {
                paths.describe("exceeding the FAT32 file-size limit (4 GiB minus one byte)")
            }),
        ];
        let details = notes.into_iter().flatten().collect::<Vec<_>>();
        if details.is_empty() {
            return Ok(self.report);
        }
        Err(format!(
            "Synchronization incomplete. {} Completed copies were retained.",
            details.join(" ")
        )
        .into())
    }

    fn check_inputs(
        &self,
        path: &Path,
        portable: Option<&Entry>,
        local: Option<&Entry>,
    ) -> Result<()> {
        cancelled(self.cancel)?;
        self.portable.validate()?;
        self.local.validate()?;
        let exceeds_limit = |entry: Option<&Entry>, maximum| {
            entry.is_some_and(|entry| entry.kind == "file" && entry.size > maximum)
        };
        if exceeds_limit(portable, self.local_file_limit)
            || exceeds_limit(local, self.portable_file_limit)
        {
            // A conflicting directory may have live children at the same address.
            blocked::descendants(self.db, &self.pair.id, path)?;
            return Err(crate::Error::UnsupportedFileSize);
        }
        names::check_missing(self, path, portable.is_some(), local.is_some())
    }

    fn path(&mut self, path: &Path, a: Option<Entry>, b: Option<Entry>) -> Result<()> {
        if blocked::contains(self.db, &self.pair.id, path)? {
            return Ok(());
        }
        self.check_inputs(path, a.as_ref(), b.as_ref())?;
        let old = baseline(self.db, &self.pair.id, path)?;
        let ah = a.as_ref().map(signature).transpose()?;
        let bh = b.as_ref().map(signature).transpose()?;
        if ah == bh {
            if old != ah {
                save_baseline(self.db, &self.pair.id, path, ah.as_deref())?;
            }
            conflicts::resolve_converged(self.db, &self.pair.id, path)?;
            return Ok(());
        }
        let direction = match (&a, &b) {
            (Some(_), None) => Some(true),
            (None, Some(_)) => Some(false),
            (Some(_), Some(_)) if old == ah => Some(false),
            (Some(_), Some(_)) if old == bh => Some(true),
            (Some(a), Some(b)) => {
                self.preserve_conflict(a, b)?;
                None
            }
            _ => None,
        };
        if let Some(portable_to_local) = direction {
            let (from, to, entry, existing, hash) = if portable_to_local {
                (
                    self.portable,
                    self.local,
                    a.as_ref().unwrap(),
                    b.as_ref(),
                    ah.as_deref(),
                )
            } else {
                (
                    self.local,
                    self.portable,
                    b.as_ref().unwrap(),
                    a.as_ref(),
                    bh.as_deref(),
                )
            };
            if existing.is_none()
                && self.pair.deletions
                && old.as_deref() == Some("directory")
                && entry.kind == "directory"
            {
                self.db.0.execute(
                    "INSERT OR IGNORE INTO sync_dirs VALUES(?1,?2)",
                    params![self.pair.id, path.as_os_str().as_bytes()],
                )?;
                return Ok(());
            }
            if existing.is_none()
                && self.pair.deletions
                && old.as_deref() == hash
                && entry.kind != "directory"
            {
                staging::delete(self, from, entry, portable_to_local)?;
            } else {
                let conflict = (existing.is_none() && old.is_some() && old.as_deref() != hash)
                    .then(|| self.deleted_edit(path, entry, portable_to_local))
                    .transpose()?;
                let installed = self.install(from, to, entry, path, existing, old.is_some())?;
                let conflict_count = u64::from(conflict.is_some());
                self.commit(
                    path,
                    hash,
                    [(!portable_to_local, Some(installed.bytes))],
                    installed.stage.as_ref().map(staging::Copy::id),
                    conflict.as_ref(),
                )?;
                self.report.bytes += installed.bytes;
                self.report.files += 1;
                self.report.conflicts += conflict_count;
            }
        }
        Ok(())
    }
}
/// Reconcile only named file changes while both retained root identities are current.
/// Directory changes and unknown coverage deliberately take the complete scan path.
fn comparison_limits(pair: &SyncPair, local: &Root) -> Result<Limits> {
    let mut limits = Limits::default();
    if pair.ram {
        let stats = rustix::fs::fstatvfs(local.directory(Path::new(""), false)?)?;
        limits.hash_bytes = stats.f_blocks.saturating_mul(stats.f_frsize);
    }
    Ok(limits)
}
pub(crate) fn changed(
    db: &Store,
    pair: &SyncPair,
    portable: &Root,
    local: &Root,
    paths: &std::collections::HashSet<PathBuf>,
    cancel: &AtomicBool,
    options: Options<'_>,
) -> Result<SyncReport> {
    // Named event coverage cannot authorize reuse when falling back to a whole tree.
    let options = Options {
        reuse: false,
        ..options
    };
    let mut reconcile = Reconcile::new(db, pair, (portable, local), cancel, options.operation)?;
    if staging::pending(db, pair, reconcile.portable_filesystem.as_deref())? {
        return synchronize_with(db, pair, (portable, local), cancel, |_, _| {}, options);
    }
    completion::begin(db, &pair.id, options.operation)?;
    let Some(relative) = names::named_paths((portable, local), paths, cancel)? else {
        return synchronize_with(db, pair, (portable, local), cancel, |_, _| {}, options);
    };
    let mut entries = Vec::new();
    let max_bytes = comparison_limits(pair, local)?.hash_bytes;
    let mut remaining = max_bytes.saturating_mul(2);
    for path in relative {
        let mut observe = |root: &Root, max_file_bytes| -> Result<Option<Entry>> {
            let entry = scan::observe_with_hash_limit(
                root,
                &path,
                Some(max_file_bytes),
                remaining.min(max_bytes),
                cancel,
            )?;
            if let Some(file) = entry.as_ref().filter(|e| e.hash.is_some()) {
                remaining = remaining.saturating_sub(file.size);
            }
            Ok(entry)
        };
        let a = observe(portable, reconcile.local_file_limit)?;
        let b = observe(local, reconcile.portable_file_limit)?;
        if baseline(db, &pair.id, &path)?.as_deref() == Some("directory")
            || a.as_ref().is_some_and(|e| e.kind == "directory")
            || b.as_ref().is_some_and(|e| e.kind == "directory")
        {
            return synchronize_with(db, pair, (portable, local), cancel, |_, _| {}, options);
        }
        entries.push((path, a, b));
    }
    blocked::prepare(db, &pair.id)?;
    let cache_updates = fingerprints::existing(db, pair, portable).map(|provenance| {
        (
            provenance,
            entries
                .iter()
                .map(|(path, a, _)| (path.clone(), a.clone()))
                .collect::<Vec<_>>(),
        )
    });
    for (path, a, b) in entries {
        reconcile.reconcile_path(&path, a, b)?;
    }
    portable.validate()?;
    local.validate()?;
    if let Some((provenance, entries)) = cache_updates {
        fingerprints::refresh(db, pair, portable, &provenance, entries)?;
    }
    reconcile.result()
}
#[cfg(test)]
pub(crate) fn synchronize(
    db: &Store,
    pair: &SyncPair,
    portable: &Root,
    local: &Root,
    cancel: &AtomicBool,
    progress: impl FnMut(u64, u64),
) -> Result<SyncReport> {
    synchronize_with(
        db,
        pair,
        (portable, local),
        cancel,
        progress,
        Options::default(),
    )
}
#[derive(Clone, Copy, Default)]
pub(crate) struct Options<'a> {
    pub reuse: bool,
    pub operation: Option<&'a str>,
}

pub(crate) fn synchronize_with(
    db: &Store,
    pair: &SyncPair,
    roots: (&Root, &Root),
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64, u64),
    options: Options<'_>,
) -> Result<SyncReport> {
    let (portable, local) = roots;
    if portable.overlap(local) {
        return Err("Sync roots overlap".into());
    }
    let mut reconcile = Reconcile::new(db, pair, roots, cancel, options.operation)?;
    blocked::prepare(db, &pair.id)?;
    reconcile.retained_links = staging::recover(
        db,
        pair,
        roots,
        reconcile.portable_filesystem.as_deref(),
        cancel,
    )?;
    let a = format!("{}:portable:next", pair.id);
    let b = format!("{}:local:next", pair.id);
    let provenance = fingerprints::Provenance::capture(pair, portable).ok();
    let mut limits = comparison_limits(pair, local)?;
    for (root, id, destination_max) in [
        (portable, &a, reconcile.local_file_limit),
        (local, &b, reconcile.portable_file_limit),
    ] {
        limits.max_hash_file_bytes = destination_max;
        limits.reuse_scan = (options.reuse && root.reliable_revision_cache()?)
            .then(|| id.strip_suffix(":next").unwrap_or(id).to_owned());
        limits.reuse_generation = None;
        limits.capture_generation = None;
        if id == &a {
            limits.capture_generation = provenance
                .as_ref()
                .map(fingerprints::Provenance::generation);
            fingerprints::admit_reuse(db, pair, provenance.as_ref(), &mut limits);
        }
        let coverage = scan::scan(db, root, id, &limits, cancel, &mut progress)?;
        if !coverage.complete {
            return Err(format!(
                "Synchronization requires complete coverage: {}",
                coverage.message
            )
            .into());
        }
    }
    completion::begin(db, &pair.id, options.operation)?;
    db.0.execute("DELETE FROM sync_dirs WHERE pair=?1", [&pair.id])?;
    let mut after = Vec::new();
    loop {
        let paths = {
            let mut statement=db.0.prepare("SELECT path FROM entries WHERE scan IN (?1,?2) AND path>?4 UNION SELECT path FROM baseline WHERE pair=?3 AND path>?4 ORDER BY path LIMIT 128")?;
            statement
                .query_map(params![a, b, pair.id, &after], |r| r.get::<_, Vec<u8>>(0))?
                .collect::<std::result::Result<Vec<_>, _>>()?
        };
        if paths.is_empty() {
            break;
        }
        for bytes in paths {
            use std::os::unix::ffi::OsStringExt;
            let path = PathBuf::from(std::ffi::OsString::from_vec(bytes.clone()));
            reconcile.reconcile_path(
                &path,
                scan::entry(db, &a, &path)?,
                scan::entry(db, &b, &path)?,
            )?;
            after = bytes;
            progress(reconcile.report.files, reconcile.report.bytes);
        }
    }
    reconcile.finish_directories((&a, &b))?;
    portable.validate()?;
    local.validate()?;
    for id in [&a, &b] {
        let previous = id.strip_suffix(":next").ok_or("Invalid scan generation")?;
        let transaction = db.0.unchecked_transaction()?;
        db.clear_scan(previous)?;
        db.0.execute(
            "UPDATE entries SET scan=?1 WHERE scan=?2",
            params![previous, id],
        )?;
        if id == &a {
            fingerprints::publish(db, previous, pair, portable, provenance.as_ref())?;
        }
        transaction.commit()?;
    }
    reconcile.result()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pair() -> SyncPair {
        SyncPair {
            local_identity: None,
            portable_identity: None,
            id: "pair".into(),
            drive: "drive".into(),
            evidence: "test".into(),
            relative: PathBuf::new(),
            local: PathBuf::new(),
            paused: false,
            deletions: false,
            ram: false,
            last_success: None,
            status: String::new(),
        }
    }
    #[test]
    fn union_offline_conflicts_and_confirmed_deletions_preserve_data() {
        let temp = tempfile::tempdir().unwrap();
        let a = temp.path().join("portable");
        let b = temp.path().join("local");
        fs::create_dir(&a).unwrap();
        fs::create_dir(&b).unwrap();
        fs::write(a.join("one"), b"one").unwrap();
        fs::write(b.join("two"), b"two").unwrap();
        let db = Store::open(&temp.path().join("db")).unwrap();
        let cancel = AtomicBool::new(false);
        let mut pair = pair();
        let run = |pair: &SyncPair| {
            synchronize(
                &db,
                pair,
                &Root::open(&a).unwrap(),
                &Root::open(&b).unwrap(),
                &cancel,
                |_, _| {},
            )
            .unwrap()
        };
        run(&pair);
        assert_eq!(fs::read(b.join("one")).unwrap(), b"one");
        assert_eq!(fs::read(a.join("two")).unwrap(), b"two");
        fs::write(a.join("one"), b"portable edit").unwrap();
        fs::write(b.join("one"), b"local edit").unwrap();
        assert_eq!(run(&pair).conflicts, 1);
        let conflicts: Vec<DriveConflict> = db.list("conflict", 0, 100).unwrap();
        assert_eq!(conflicts.len(), 1);
        for root in [&a, &b] {
            assert_eq!(
                fs::read(root.join(&conflicts[0].portable)).unwrap(),
                b"portable edit"
            );
            assert_eq!(
                fs::read(root.join(&conflicts[0].local)).unwrap(),
                b"local edit"
            );
        }
        run(&pair);
        assert_eq!(
            db.list::<DriveConflict>("conflict", 0, 100).unwrap().len(),
            1
        );
        fs::remove_file(a.join("two")).unwrap();
        run(&pair);
        assert!(a.join("two").exists());
        pair.deletions = true;
        fs::remove_file(a.join("two")).unwrap();
        run(&pair);
        assert!(!b.join("two").exists());
    }
    #[test]
    fn same_size_same_timestamp_edits_still_conflict() {
        let temp = tempfile::tempdir().unwrap();
        let a = temp.path().join("a");
        let b = temp.path().join("b");
        fs::create_dir(&a).unwrap();
        fs::create_dir(&b).unwrap();
        fs::write(a.join("x"), b"0000").unwrap();
        let db = Store::open(&temp.path().join("db")).unwrap();
        let cancel = AtomicBool::new(false);
        let pair = pair();
        let run = || {
            synchronize(
                &db,
                &pair,
                &Root::open(&a).unwrap(),
                &Root::open(&b).unwrap(),
                &cancel,
                |_, _| {},
            )
            .unwrap()
        };
        run();
        let time = fs::metadata(a.join("x")).unwrap().modified().unwrap();
        fs::write(a.join("x"), b"1111").unwrap();
        fs::write(b.join("x"), b"2222").unwrap();
        for root in [&a, &b] {
            fs::File::options()
                .write(true)
                .open(root.join("x"))
                .unwrap()
                .set_times(fs::FileTimes::new().set_modified(time))
                .unwrap();
        }
        assert_eq!(run().conflicts, 1);
    }
}
