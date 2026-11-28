//! Complete, resumable preservation of conflicting files and directory trees.
use super::*;
mod receipts;
mod registry;
pub(super) use receipts::recover as recover_confirmed_copies;
use receipts::{Copy, Side};
pub(crate) use registry::migrate_conflict_paths;
pub(super) use registry::resolve_converged;

fn variant(path: &Path, side: &str, hash: Option<&str>) -> PathBuf {
    let mut name = path.file_stem().unwrap_or_default().to_os_string();
    name.push(".");
    name.push(side);
    if let Some(hash) = hash {
        name.push("-");
        name.push(&hash[..12]);
    }
    if let Some(extension) = path.extension() {
        name.push(".");
        name.push(extension);
    }
    path.with_file_name(name)
}
fn tree_hash(db: &Store, id: &str) -> Result<(String, bool)> {
    let mut digest = Sha256::new();
    let mut has_links = false;
    digest.update(b"directory\0");
    for entry in scan::Cursor::new(db, id) {
        let entry = entry?;
        has_links |= entry.kind == "symlink";
        let path = entry.path.as_os_str().as_bytes();
        digest.update((path.len() as u64).to_le_bytes());
        digest.update(path);
        digest.update(signature(&entry)?.as_bytes());
    }
    Ok((format!("{:x}", digest.finalize()), has_links))
}
const SCRATCH_PREFIX: &str = "conflict-tree:";

// The coordinator holds the state-directory lock before restarting workers.
pub(crate) fn recover_interrupted_conflicts(db: &Store) -> Result<()> {
    db.0.execute(
        "DELETE FROM entries WHERE scan GLOB ?1",
        [format!("{SCRATCH_PREFIX}*")],
    )?;
    recover_confirmed_copies(db, None)
}

struct PreservedTree<'a> {
    db: &'a Store,
    root: Root,
    scan: String,
    has_links: bool,
}
impl Drop for PreservedTree<'_> {
    fn drop(&mut self) {
        // If cleanup fails, the same pair and side reuse this key on retry.
        let _ = self.db.clear_scan(&self.scan);
    }
}

impl<'a> PreservedTree<'a> {
    fn capture(
        owner: &Reconcile<'a>,
        root: Root,
        label: &str,
        limits: &Limits,
    ) -> Result<(Self, u64)> {
        let tree = Self {
            db: owner.db,
            root,
            scan: format!("{SCRATCH_PREFIX}{}:{label}", owner.pair.id),
            has_links: false,
        };
        let coverage = scan::scan(
            tree.db,
            &tree.root,
            &tree.scan,
            limits,
            owner.cancel,
            |_, _| {},
        )?;
        if !coverage.complete {
            return Err("Cannot preserve a directory with incomplete coverage".into());
        }
        Ok((tree, coverage.largest_file_bytes))
    }
}

fn content_key<'a>(
    owner: &Reconcile<'a>,
    side: Side,
    entry: &Entry,
) -> Result<(String, Option<PreservedTree<'a>>)> {
    if entry.kind != "directory" {
        let hash = signature(entry)?;
        return Ok((format!("{:x}", Sha256::digest(hash.as_bytes())), None));
    }
    let held = side.root(owner).directory(&entry.path, false)?;
    let max_hash_file_bytes = owner.portable_file_limit.min(owner.local_file_limit);
    let limits = Limits {
        max_hash_file_bytes,
        ..Default::default()
    };
    let (mut tree, largest_file_bytes) =
        PreservedTree::capture(owner, Root::open(&anchor(&held))?, side.label(), &limits)?;
    if largest_file_bytes > max_hash_file_bytes {
        return Err(crate::Error::UnsupportedFileSize);
    }
    let (key, has_links) = tree_hash(tree.db, &tree.scan)?;
    tree.has_links = has_links;
    Ok((key, Some(tree)))
}

impl Reconcile<'_> {
    fn choose_variant(&self, path: &Path, side: &str, key: &str) -> Result<PathBuf> {
        let available = |name: &Path| -> Result<bool> {
            Ok(!blocked::contains(self.db, &self.pair.id, name)?
                && self.portable.metadata(name)?.is_none()
                && self.local.metadata(name)?.is_none())
        };
        let preferred = variant(path, side, None);
        if available(&preferred)? {
            return Ok(preferred);
        }
        for attempt in 0..64 {
            let side = if attempt == 0 {
                side.into()
            } else {
                format!("{side}-{attempt}")
            };
            let name = variant(path, &side, Some(key));
            if available(&name)? {
                return Ok(name);
            }
        }
        Err("Too many occupied conflict names; existing files retained".into())
    }
    fn preserve(
        &self,
        copy: Copy<'_>,
        entry: &Entry,
        tree: Option<&PreservedTree<'_>>,
    ) -> Result<()> {
        let to = copy.target.root(self);
        let name = copy.name;
        let Some(tree) = tree else {
            return self.preserve_entry(&copy, copy.origin.root(self), to, entry, name, None);
        };
        let target = self.variant_directory(to, &copy)?;
        // A literal target already present when the pass began can be reused.
        // A different spelling introduced by an earlier source path can never
        // count as a completed entry. One inventory covers the entire variant.
        let limits = Limits {
            hashes: false,
            ..Default::default()
        };
        let (snapshot, _) = PreservedTree::capture(self, target, "output", &limits)?;
        for child in scan::Cursor::new(self.db, &tree.scan) {
            let child = child?;
            self.preserve_entry(
                &copy,
                &tree.root,
                &snapshot.root,
                &child,
                &child.path,
                Some(&snapshot.scan),
            )?;
        }
        Ok(())
    }

    fn variant_directory(&self, to: &Root, copy: &Copy<'_>) -> Result<Root> {
        let owner = copy.directory_owner();
        let recorded = self
            .db
            .get::<crate::StorageIdentity>("conflict-owner", &owner)?;
        if recorded.is_none() && to.metadata(copy.name)?.is_none() {
            to.ensure_directory(copy.name)?;
        }
        if !names::is_listed(to, copy.name, self.cancel)? {
            return Err(crate::Error::SyncNameCollision);
        }
        let target = to.subtree(copy.name)?;
        let identity = target.storage_identity()?;
        match recorded {
            Some(key) if key != identity => Err("Preserved conflict directory was replaced".into()),
            Some(_) => Ok(target),
            None => {
                self.db.put("conflict-owner", &owner, &identity)?;
                Ok(target)
            }
        }
    }

    fn preserve_entry(
        &self,
        copy: &Copy<'_>,
        from: &Root,
        to: &Root,
        entry: &Entry,
        name: &Path,
        inventory: Option<&str>,
    ) -> Result<()> {
        if to.metadata(name)?.is_some() {
            let exact = match inventory {
                Some(scan) => scan::entry(self.db, scan, name)?.is_some(),
                None => names::is_listed(to, name, self.cancel)?,
            };
            if !exact {
                return Err(crate::Error::SyncNameCollision);
            }
            let existing = scan::observe(to, name, true, u64::MAX, self.cancel)?
                .ok_or("A preserved variant disappeared; both originals retained")?;
            if signature(&existing)? != signature(entry)? {
                return Err("A preserved variant was edited; both originals retained".into());
            }
            return Ok(());
        }
        let installed = self.install(from, to, entry, name, None, false)?;
        let receipt_path = if inventory.is_some() {
            copy.name.join(name)
        } else {
            name.to_path_buf()
        };
        copy.confirm(self, entry, &receipt_path, installed.bytes)?;
        installed.finish().map(|_| ())
    }
    pub(super) fn preserve_conflict(&mut self, a: &Entry, b: &Entry) -> Result<()> {
        if a.kind == "directory" || b.kind == "directory" {
            blocked::descendants(self.db, &self.pair.id, &a.path)?;
        }
        let (ah, at) = content_key(self, Side::Portable, a)?;
        let (bh, bt) = content_key(self, Side::Local, b)?;
        let mut digest = Sha256::new();
        digest.update(self.pair.id.as_bytes());
        digest.update(a.path.as_os_str().as_bytes());
        digest.update(ah.as_bytes());
        digest.update(bh.as_bytes());
        let fingerprint = format!("{:x}", digest.finalize());
        self.require_conflict_link_support([(a, at.as_ref()), (b, bt.as_ref())])?;
        let mut conflict = if let Some(conflict) =
            registry::active(self.db, &self.pair.id, &a.path, &fingerprint)?
        {
            conflict
        } else {
            let portable = self.choose_variant(&a.path, "portable", &ah)?;
            let local = self.choose_variant(&b.path, "local", &bh)?;
            let record = DriveConflict {
                complete: false,
                id: format!("{fingerprint}:{}", uuid::Uuid::new_v4()),
                pair: self.pair.id.clone(),
                path: a.path.clone(),
                portable,
                local,
                message: "Preserving both sides; originals remain unchanged until both variants are complete".into(),
                resolved: false,
            };
            registry::register(self.db, &record)?;
            record
        };
        if !conflict.complete {
            self.preserve_outputs(&mut conflict, (a, at.as_ref()), (b, bt.as_ref()))?;
        }
        if !conflict.resolved {
            self.report.conflicts += 1;
        }
        Ok(())
    }
    fn require_conflict_link_support(
        &self,
        sides: [(&Entry, Option<&PreservedTree<'_>>); 2],
    ) -> Result<()> {
        if sides
            .into_iter()
            .any(|(entry, tree)| entry.kind == "symlink" || tree.is_some_and(|tree| tree.has_links))
        {
            self.portable.require_symlink_support()?;
            self.local.require_symlink_support()?;
        }
        Ok(())
    }
    fn preserve_outputs(
        &self,
        conflict: &mut DriveConflict,
        (a, at): (&Entry, Option<&PreservedTree<'_>>),
        (b, bt): (&Entry, Option<&PreservedTree<'_>>),
    ) -> Result<()> {
        blocked::reserve_outputs(self.db, conflict)?;
        for target in [Side::Portable, Side::Local] {
            for (origin, entry, tree, name) in [
                (Side::Portable, a, at, &conflict.portable),
                (Side::Local, b, bt, &conflict.local),
            ] {
                self.preserve(
                    Copy {
                        conflict: &conflict.id,
                        name,
                        origin,
                        target,
                    },
                    entry,
                    tree,
                )?;
            }
        }
        conflict.complete = true;
        conflict.message="Both sides changed. Complete portable/local variants were preserved on both sides. Choose the same original on both sides to resolve; preserved variants remain available.".into();
        self.db.put("conflict", &conflict.id, conflict)
    }
    pub(super) fn deleted_edit(
        &self,
        path: &Path,
        entry: &Entry,
        from_portable: bool,
    ) -> Result<DriveConflict> {
        let mut digest = Sha256::new();
        digest.update(self.pair.id.as_bytes());
        digest.update(path.as_os_str().as_bytes());
        digest.update(signature(entry)?.as_bytes());
        digest.update(if from_portable {
            b"deleted-local".as_slice()
        } else {
            b"deleted-portable".as_slice()
        });
        let id = format!("{:x}", digest.finalize());
        Ok(DriveConflict {
            complete: true,
            id,
            pair: self.pair.id.clone(),
            path: path.into(),
            portable: path.into(),
            local: path.into(),
            message: format!(
                "{} deleted this path while the other side edited it. The edit was restored to both folders.",
                if from_portable {
                    "Local folder"
                } else {
                    "Portable drive"
                }
            ),
            resolved: false,
        })
    }
    pub(super) fn finish_directories(&self, (portable, local): (&str, &str)) -> Result<()> {
        let mut statement = self
            .db
            .0
            .prepare("SELECT path FROM sync_dirs WHERE pair=?1 ORDER BY path DESC")?;
        let rows = statement.query_map([&self.pair.id], |r| r.get::<_, Vec<u8>>(0))?;
        for row in rows {
            cancelled(self.cancel)?;
            use std::os::unix::ffi::OsStringExt;
            let path = PathBuf::from(std::ffi::OsString::from_vec(row?));
            let (entry, target_portable) = match (
                scan::entry(self.db, portable, &path)?,
                scan::entry(self.db, local, &path)?,
            ) {
                (Some(entry), None) => (entry, true),
                (None, Some(entry)) => (entry, false),
                _ => return Err("Directory deletion has no unique observed target".into()),
            };
            staging::delete_directory(self, &entry, target_portable)?;
        }
        self.db
            .0
            .execute("DELETE FROM sync_dirs WHERE pair=?1", [&self.pair.id])?;
        Ok(())
    }
}
