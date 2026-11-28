//! Local receipts reconcile interrupted copies and deletions before comparing a pair.
use super::*;
use crate::{StorageIdentity, root::CopyStage};
use rusqlite::{Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, fs::File, os::unix::fs::FileExt, time::Duration};

mod deletion;
pub(super) use deletion::{delete, delete_directory};

const KIND: &str = "sync-stage";
// Descriptor-relative paths may be deep and JSON escapes can expand them.
const MAX_STAGE_BYTES: u64 = 512 * 1024;
#[derive(Serialize, Deserialize)]
struct Pending {
    drive: String,
    evidence: String,
    pair: String,
    portable: bool,
    #[serde(with = "little_clip_core::path_serde")]
    path: PathBuf,
    local_identity: Option<StorageIdentity>,
    // Keep the full unsigned filesystem ID exact in both JSON and SQLite.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    portable_filesystem: Option<String>,
    size: u64,
    hash: String,
    created: bool,
    /// A user file was moved aside for a deletion. Return it to its original
    /// name before comparing either side again. Older readers see created=false
    /// and refuse to remove an unverified staging candidate.
    #[serde(default)]
    rollback_deletion: bool,
    /// An ordinary write may have superseded this pair's common baseline.
    #[serde(default)]
    common_mutation: Option<bool>,
}
fn names(id: &str) -> Result<(String, String)> {
    let id = uuid::Uuid::parse_str(id).map_err(|_| "Invalid staging receipt identifier")?;
    Ok((
        format!(".little-clip-stage-{id}"),
        format!(".little-clip-delete-{id}"),
    ))
}

pub(super) struct Copy<'a> {
    db: &'a Store,
    id: String,
    pending: Pending,
    track_baseline: bool,
    digest: Sha256,
    bytes: u64,
    buffer: Vec<u8>,
}
impl<'a> Copy<'a> {
    pub fn new(
        owner: &Reconcile<'a>,
        to: &Root,
        target: &Path,
        entry: &Entry,
        track_baseline: bool,
    ) -> Result<Self> {
        if owner.retained_links.contains(&to.path.join(target)) {
            return Err(crate::Error::RetainedSyncLink);
        }
        Ok(Self {
            db: owner.db,
            id: uuid::Uuid::new_v4().to_string(),
            pending: Pending::new(owner, to, target, entry)?,
            track_baseline,
            digest: Sha256::new(),
            bytes: 0,
            buffer: Vec::new(),
        })
    }
    pub fn finish(&self) -> Result<()> {
        retire(self.db, &self.id, None)
    }
    pub fn id(&self) -> &str {
        &self.id
    }

    fn proof(&self) -> Result<()> {
        self.db.0.execute(
            "INSERT INTO sync_stage_proofs VALUES(?1,?2,?3)",
            params![
                self.id,
                self.bytes,
                format!("{:x}", self.digest.clone().finalize())
            ],
        )?;
        Ok(())
    }
}
impl CopyStage for Copy<'_> {
    fn create(&mut self, parent: &File) -> Result<tempfile::NamedTempFile> {
        // Commit a name before creating it. A crash in the creation/receipt gap
        // leaves an uncertain candidate, never permission to delete a user file.
        self.pending.persist(self.db, &self.id)?;
        let (name, _) = names(&self.id)?;
        let file = tempfile::Builder::new()
            .prefix(&name)
            .rand_bytes(0)
            .tempfile_in(anchor(parent))?;
        self.buffer.resize(256 * 1024, 0);
        self.pending.created = true;
        let transaction = self.db.0.unchecked_transaction()?;
        self.db.put(KIND, &self.id, &self.pending)?;
        self.proof()?;
        transaction.commit()?;
        Ok(file)
    }
    fn create_link(&mut self, root: &Root, parent: &File, link: &Path) -> Result<PathBuf> {
        self.pending.persist(self.db, &self.id)?;
        let (name, _) = names(&self.id)?;
        let name = std::ffi::OsStr::new(&name);
        let staged = anchor(parent).join(name);
        symlink(link, &staged)?;
        self.pending.created = true;
        self.db.put(KIND, &self.id, &self.pending)?;
        // A filesystem can accept symlink() but rewrite its target. Check
        // before recording an intent to change the common version.
        if !link_target_matches(&root.pin_child(parent, name)?, link)? {
            return Err(crate::Error::UnsupportedSymlink);
        }
        Ok(staged)
    }
    fn progress(&mut self, file: &File, bytes: u64) -> Result<()> {
        let end = self
            .bytes
            .checked_add(bytes)
            .ok_or("Staging proof length overflow")?;
        if end > self.pending.size {
            return Err("Staging contents exceed the admitted source length".into());
        }
        while self.bytes < end {
            let amount = (end - self.bytes).min(self.buffer.len() as u64) as usize;
            file.read_exact_at(&mut self.buffer[..amount], self.bytes)?;
            self.digest.update(&self.buffer[..amount]);
            self.bytes += amount as u64;
        }
        // Persist every acknowledged prefix before the next payload write. Only
        // hashes are stored locally; RAM-first payload bytes remain in RAM.
        self.proof()
    }

    fn prepare_install(&mut self) -> Result<()> {
        if self.track_baseline {
            self.pending.common_mutation = Some(true);
            self.pending.persist(self.db, &self.id)?;
        }
        Ok(())
    }
}
fn retire(db: &Store, id: &str, forget_baseline: Option<(&str, &Path)>) -> Result<()> {
    let transaction = db.0.unchecked_transaction()?;
    if let Some((pair, path)) = forget_baseline {
        save_baseline(db, pair, path, None)?;
    }
    retire_in_transaction(db, id)?;
    transaction.commit()?;
    Ok(())
}

pub(super) fn retire_in_transaction(db: &Store, id: &str) -> Result<()> {
    db.0.execute("DELETE FROM sync_stage_proofs WHERE id=?1", [id])?;
    db.remove(KIND, id)
}
pub(super) fn portable_filesystem(pair: &SyncPair, portable: &Root) -> Result<Option<String>> {
    if let Some(identity) = &pair.portable_identity {
        return Ok(Some(identity.filesystem.to_string()));
    }
    // Older pairs can still encounter receipts from another pair on this view.
    portable
        .is_btrfs()?
        .then(|| {
            portable
                .storage_identity()
                .map(|id| id.filesystem.to_string())
        })
        .transpose()
}

pub(super) fn pending(db: &Store, pair: &SyncPair, filesystem: Option<&str>) -> Result<bool> {
    Ok(db.0.query_row(
        "SELECT EXISTS(SELECT 1 FROM entities WHERE kind=?1 AND CASE
            WHEN NOT json_valid(json) THEN 1
            WHEN json_extract(json,'$.drive') IS NOT ?2 THEN 0
            WHEN json_extract(json,'$.portable') = 0 THEN json_extract(json,'$.pair') = ?3
            WHEN json_type(json,'$.portable_filesystem') IS NOT 'text' THEN 1
            ELSE json_extract(json,'$.portable_filesystem') = ?4
        END)",
        params![KIND, pair.drive, pair.id, filesystem],
        |row| row.get(0),
    )?)
}

#[derive(Default)]
pub(super) struct RetainedLinks {
    destinations: BTreeSet<PathBuf>,
    first_artifact: Option<PathBuf>,
    count: u64,
}

impl RetainedLinks {
    fn record(
        &mut self,
        db: &Store,
        pair: &str,
        root: &Root,
        target: &Path,
        artifact: &Path,
    ) -> Result<()> {
        blocked::retain_stage(db, pair, artifact)?;
        blocked::retain_stage(db, pair, target)?;
        self.destinations.insert(root.path.join(target));
        self.first_artifact
            .get_or_insert_with(|| root.path.join(artifact));
        self.count += 1;
        Ok(())
    }

    fn contains(&self, path: &Path) -> bool {
        self.destinations.contains(path)
    }

    pub(super) fn message(&self) -> Option<String> {
        self.first_artifact.as_ref().map(|artifact| {
            let first = little_clip_core::path_address::display_path(artifact);
            format!(
                "Unverified interrupted symlink staging candidate retained. Review {first}. Retained stages: {}. Completed copies were retained.",
                self.count,
            )
        })
    }
}

/// Called only after enrollment/clone/root validation, before any user inventory.
pub(super) fn recover(
    db: &Store,
    pair: &SyncPair,
    roots: (&Root, &Root),
    portable_filesystem: Option<&str>,
    cancel: &AtomicBool,
) -> Result<RetainedLinks> {
    if !pending(db, pair, portable_filesystem)? {
        return Ok(RetainedLinks::default());
    }
    let mut recovery = Recovery {
        db,
        pair,
        roots,
        portable_filesystem,
        cancel,
        scans: [None, None],
        retained_links: RetainedLinks::default(),
    };
    let result = recovery.run();
    for scan in recovery.scans.into_iter().flatten() {
        db.clear_scan(&scan)?;
    }
    result.map(|()| recovery.retained_links)
}

/// Own the two metadata snapshots for the entire bounded receipt walk, including
/// failure cleanup. Individual receipts cannot retire another side's snapshot.
struct Recovery<'a> {
    db: &'a Store,
    pair: &'a SyncPair,
    roots: (&'a Root, &'a Root),
    portable_filesystem: Option<&'a str>,
    cancel: &'a AtomicBool,
    scans: [Option<String>; 2],
    retained_links: RetainedLinks,
}
impl Recovery<'_> {
    fn run(&mut self) -> Result<()> {
        let mut after = String::new();
        loop {
            let ids = self.db.ids(KIND, &after, 128)?;
            if ids.is_empty() {
                return Ok(());
            }
            for id in ids {
                self.record(&id)?;
                after = id;
            }
        }
    }
    fn record(&mut self, id: &str) -> Result<()> {
        let record: Pending = self
            .db
            .get_bounded(KIND, id, MAX_STAGE_BYTES)?
            .ok_or("Staging receipt disappeared")?;
        let Some((index, relative)) =
            record.side(self.pair, self.roots.1, self.portable_filesystem)?
        else {
            return Ok(());
        };
        // Directory installs and empty removals journal intent only. They
        // leave no temporary name to locate, including after a remount.
        if record.hash == "directory" {
            return self.retire_record(id, &record, relative, false);
        }
        let root = [self.roots.0, self.roots.1][index];
        if self.scans[index].is_none() {
            self.scans[index] = Some(inventory(self.db, self.pair, root, index, self.cancel)?);
        }
        let scan = self.scans[index]
            .as_ref()
            .ok_or("Missing staging inventory")?;
        match recover_one(self.db, root, scan, id, &record, relative, self.cancel)? {
            StageRecovery::Absent => self.retire_record(id, &record, relative, false),
            StageRecovery::Resolved => self.retire_record(id, &record, relative, true),
            StageRecovery::RetainedLink(path) => {
                self.retained_links
                    .record(self.db, &self.pair.id, root, relative, &path)
            }
        }
    }

    fn retire_record(
        &self,
        id: &str,
        record: &Pending,
        relative: &Path,
        found: bool,
    ) -> Result<()> {
        if !found && !record.missing_stage_is_conclusive(self.pair, self.portable_filesystem) {
            return Ok(());
        }
        // Older journals cannot distinguish a missing stage that was installed
        // from one that was dropped before the rename.
        let uncertain = record
            .common_mutation
            .unwrap_or(!found && (record.created || record.rollback_deletion));
        if uncertain && record.pair != self.pair.id {
            // Another covering view can clean the artifact, but the original
            // pair owns the comparison path and must retire its old baseline.
            return Ok(());
        }
        // A verified rollback keeps its comparison point. Otherwise let
        // ordinary union preserve the surviving entries without the old one.
        let forget_baseline = (uncertain && !(found && record.rollback_deletion))
            .then_some((record.pair.as_str(), relative));
        retire(self.db, id, forget_baseline)
    }
}

enum StageRecovery {
    Absent,
    Resolved,
    RetainedLink(PathBuf),
}

fn recover_one(
    db: &Store,
    root: &Root,
    scan: &str,
    id: &str,
    record: &Pending,
    relative: &Path,
    cancel: &AtomicBool,
) -> Result<StageRecovery> {
    let (stage, quarantine) = names(id)?;
    let mut statement = db.0.prepare(
        "SELECT json FROM entries WHERE scan=?1 AND lower(CAST(name AS TEXT)) IN (?2,?3) LIMIT 2",
    )?;
    let candidates = statement
        .query_map(params![scan, stage, quarantine], |row| {
            row.get::<_, String>(0)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if candidates.len() > 1 {
        return Err("Ambiguous interrupted staging names; files retained".into());
    }
    let Some(json) = candidates.first() else {
        return Ok(StageRecovery::Absent);
    };
    let candidate: Entry = serde_json::from_str(json)?;
    let with_path = |error: crate::Error| {
        crate::Error::Message(format!(
            "{error}. Review {}",
            little_clip_core::path_address::display_path(&root.path.join(&candidate.path))
        ))
    };
    if record.rollback_deletion {
        record
            .restore(root, relative, &candidate.path, &quarantine, cancel)
            .map_err(with_path)?;
        return Ok(StageRecovery::Resolved);
    }
    // Persist the alternate name before the atomic quarantine. A second removal
    // during cleanup can therefore recover either name on the next mount.
    let alternate = if candidate.path.file_name().is_some_and(|name| {
        name.as_encoded_bytes()
            .eq_ignore_ascii_case(stage.as_bytes())
    }) {
        &quarantine
    } else {
        &stage
    };
    match record.remove_stage(
        db,
        root,
        id,
        &candidate,
        std::ffi::OsStr::new(alternate),
        cancel,
    ) {
        Ok(()) => Ok(StageRecovery::Resolved),
        Err(crate::Error::RetainedSyncLink) => Ok(StageRecovery::RetainedLink(candidate.path)),
        Err(error) => Err(with_path(error)),
    }
}

fn inventory(
    db: &Store,
    pair: &SyncPair,
    root: &Root,
    index: usize,
    cancel: &AtomicBool,
) -> Result<String> {
    let id = format!("staging-recovery:{}:{index}", pair.id);
    let limits = Limits {
        hashes: false,
        entries: 1_000_000,
        bytes: 128 * 1024 * 1024,
        timeout: Duration::from_secs(30),
        ..Default::default()
    };
    let coverage = scan::scan(db, root, &id, &limits, cancel, &mut |_, _| {})?;
    if !coverage.complete {
        db.clear_scan(&id)?;
        return Err(format!(
            "Interrupted staging requires complete metadata coverage: {}; files retained",
            coverage.message
        )
        .into());
    }
    Ok(id)
}
impl Pending {
    fn new(owner: &Reconcile<'_>, to: &Root, target: &Path, entry: &Entry) -> Result<Self> {
        let (portable, root) = if to.path.starts_with(&owner.portable.path) {
            (true, owner.portable)
        } else if to.path.starts_with(&owner.local.path) {
            (false, owner.local)
        } else {
            return Err("Staging destination is outside the enrolled sync roots".into());
        };
        let relative = to
            .path
            .strip_prefix(&root.path)
            .map_err(|_| "Invalid staging root")?
            .join(target);
        if !crate::valid_relative(&relative) {
            return Err("Invalid staging destination".into());
        }
        Ok(Self {
            drive: owner.pair.drive.clone(),
            evidence: owner.pair.evidence.clone(),
            pair: owner.pair.id.clone(),
            portable,
            path: if portable {
                owner.pair.relative.join(relative)
            } else {
                relative
            },
            local_identity: if portable {
                None
            } else {
                Some(root.storage_identity()?)
            },
            portable_filesystem: owner
                .portable_filesystem
                .as_ref()
                .filter(|_| portable)
                .cloned(),
            size: entry.size,
            hash: signature(entry)?,
            created: false,
            rollback_deletion: false,
            common_mutation: Some(false),
        })
    }

    fn persist(&self, db: &Store, id: &str) -> Result<()> {
        // Checking an existing proof table can start a read snapshot. Reserve
        // the write first so its version and ownership updates can follow.
        let transaction = Transaction::new_unchecked(&db.0, TransactionBehavior::Immediate)?;
        db.0.execute("CREATE TABLE IF NOT EXISTS sync_stage_proofs (id TEXT NOT NULL,bytes INTEGER NOT NULL,hash TEXT NOT NULL,PRIMARY KEY(id,bytes))", [])?;
        let version = if self.common_mutation == Some(true) {
            7
        } else if self.portable_filesystem.is_some() {
            5
        } else {
            4
        };
        db.0.execute(
            "UPDATE version SET value=max(value,?1) WHERE id=1",
            [version],
        )?;
        db.put(KIND, id, self)?;
        transaction.commit()?;
        Ok(())
    }

    fn side(
        &self,
        pair: &SyncPair,
        local: &Root,
        portable_filesystem: Option<&str>,
    ) -> Result<Option<(usize, &Path)>> {
        if self.drive != pair.drive
            || (!self.portable && self.pair != pair.id)
            || (self.portable_filesystem.is_some()
                && self.portable_filesystem.as_deref() != portable_filesystem)
        {
            return Ok(None);
        }
        if self.evidence != pair.evidence || !crate::valid_relative(&self.path) {
            return Err(
                "Interrupted staging belongs to different drive evidence; files retained".into(),
            );
        }
        if self.portable {
            return Ok(self
                .path
                .strip_prefix(&pair.relative)
                .ok()
                .map(|relative| (0, relative)));
        }
        if self.local_identity != Some(local.storage_identity()?) {
            return Err("Interrupted staging local root was replaced; files retained".into());
        }
        Ok(Some((1, &self.path)))
    }
    fn missing_stage_is_conclusive(&self, pair: &SyncPair, filesystem: Option<&str>) -> bool {
        // Another pair may recover a verified candidate, but only the original
        // Btrfs view can establish that a stage is gone.
        !self.portable
            || filesystem.is_none()
            || (self.pair == pair.id
                && (self.portable_filesystem.is_some() || pair.portable_identity.is_some()))
    }

    fn remove_stage(
        &self,
        db: &Store,
        root: &Root,
        id: &str,
        candidate: &Entry,
        quarantine: &std::ffi::OsStr,
        cancel: &AtomicBool,
    ) -> Result<()> {
        if self.hash.starts_with("link:") {
            let target = candidate
                .link
                .as_deref()
                .ok_or("Missing staged symlink target")?;
            if !self.created || signature(candidate)? != self.hash {
                return Err(crate::Error::RetainedSyncLink);
            }
            return root.delete_symlink_as(
                &candidate.path,
                target,
                (candidate.device, candidate.inode),
                cancel,
                quarantine,
            );
        }
        let expected = self.verify_file(db, root, id, candidate, cancel)?;
        root.delete_file_as(&candidate.path, &expected, cancel, Some(quarantine))
    }

    fn verify_file(
        &self,
        db: &Store,
        root: &Root,
        id: &str,
        candidate: &Entry,
        cancel: &AtomicBool,
    ) -> Result<String> {
        if !self.created || candidate.kind != "file" || candidate.size > self.size {
            return Err("Unverified interrupted staging candidate; files retained".into());
        }
        let proof: Option<String> =
            db.0.query_row(
                "SELECT hash FROM sync_stage_proofs WHERE id=?1 AND bytes=?2",
                params![id, candidate.size],
                |row| row.get(0),
            )
            .optional()?;
        let expected = proof
            .or_else(|| (candidate.size == self.size).then(|| self.hash.clone()))
            .ok_or("Interrupted staging has no proof for its persisted length; files retained")?;
        if root.digest(&candidate.path, self.size, cancel)? != expected {
            return Err("Interrupted staging was changed; files retained".into());
        }
        Ok(expected)
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use tests::interrupt_portable_copy;
