//! Complete, resumable preservation of conflicting files and directory trees.
use super::*;
mod receipts;
use receipts::{Copy, Side};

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
fn tree_hash(db: &Store, id: &str) -> Result<String> {
    let mut digest = Sha256::new();
    digest.update(b"directory\0");
    for entry in scan::Cursor::new(db, id) {
        let entry = entry?;
        let path = entry.path.as_os_str().as_bytes();
        digest.update((path.len() as u64).to_le_bytes());
        digest.update(path);
        digest.update(signature(&entry)?.as_bytes());
    }
    Ok(format!("{:x}", digest.finalize()))
}
fn tree_scan(
    db: &Store,
    source: &Root,
    path: &Path,
    cancel: &AtomicBool,
) -> Result<(Root, String, String)> {
    let held = source.directory(path, false)?;
    let root = Root::open(&anchor(&held))?;
    let id = format!("conflict-tree:{}", uuid::Uuid::new_v4());
    let coverage = scan::scan(db, &root, &id, &Limits::default(), cancel, |_, _| {})?;
    if !coverage.complete {
        return Err("Cannot preserve a directory with incomplete coverage".into());
    }
    let hash = tree_hash(db, &id)?;
    Ok((root, id, hash))
}
struct PreservedTree {
    root: Root,
    scan: String,
    hash: String,
}
fn content_key(
    db: &Store,
    root: &Root,
    entry: &Entry,
    cancel: &AtomicBool,
) -> Result<(String, Option<PreservedTree>)> {
    if entry.kind == "directory" {
        let (root, scan, hash) = tree_scan(db, root, &entry.path, cancel)?;
        Ok((hash.clone(), Some(PreservedTree { root, scan, hash })))
    } else {
        let hash = signature(entry)?;
        Ok((format!("{:x}", Sha256::digest(hash.as_bytes())), None))
    }
}
fn matches_variant(
    db: &Store,
    root: &Root,
    name: &Path,
    entry: &Entry,
    tree: Option<&PreservedTree>,
    cancel: &AtomicBool,
) -> Result<bool> {
    let Some(metadata) = root.metadata(name)? else {
        return Ok(true);
    };
    match entry.kind.as_str() {
        "file" => Ok(metadata.is_file()
            && metadata.len() == entry.size
            && root.digest(name, entry.size, cancel)? == signature(entry)?),
        "symlink" => {
            if !metadata.file_type().is_symlink() {
                return Ok(false);
            }
            let (_p, path) = root.parent(name, false)?;
            Ok(Some(fs::read_link(path)?) == entry.link)
        }
        "directory" => {
            if !metadata.is_dir() {
                return Ok(false);
            }
            let (_, scan, hash) = tree_scan(db, root, name, cancel)?;
            db.clear_scan(&scan)?;
            Ok(tree.is_some_and(|tree| tree.hash == hash))
        }
        _ => Ok(false),
    }
}
impl Reconcile<'_> {
    fn choose_variant(
        &self,
        entry: &Entry,
        side: &str,
        key: &str,
        tree: Option<&PreservedTree>,
    ) -> Result<PathBuf> {
        let preferred = variant(&entry.path, side, None);
        if !blocked::contains(self.db, &self.pair.id, &preferred)?
            && self.portable.metadata(&preferred)?.is_none()
            && self.local.metadata(&preferred)?.is_none()
        {
            return Ok(preferred);
        }
        for attempt in 0..64 {
            let side = if attempt == 0 {
                side.into()
            } else {
                format!("{side}-{attempt}")
            };
            let name = variant(&entry.path, &side, Some(key));
            if blocked::contains(self.db, &self.pair.id, &name)? {
                continue;
            }
            if matches_variant(self.db, self.portable, &name, entry, tree, self.cancel)?
                && matches_variant(self.db, self.local, &name, entry, tree, self.cancel)?
            {
                return Ok(name);
            }
        }
        Err("Too many occupied conflict names; existing files retained".into())
    }
    fn preserve(&self, copy: Copy<'_>, entry: &Entry, tree: Option<&PreservedTree>) -> Result<()> {
        let to = copy.target.root(self);
        let name = copy.name;
        let Some(tree) = tree else {
            return self.preserve_entry(&copy, copy.origin.root(self), to, entry, name, name);
        };
        let target = self.variant_directory(to, &copy)?;
        for child in scan::Cursor::new(self.db, &tree.scan) {
            let child = child?;
            self.preserve_entry(
                &copy,
                &tree.root,
                &target,
                &child,
                &child.path,
                &name.join(&child.path),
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
        receipt_path: &Path,
    ) -> Result<()> {
        if let Some(existing) = scan::observe(to, name, true, u64::MAX, self.cancel)? {
            if signature(&existing)? != signature(entry)? {
                return Err("A preserved variant was edited; both originals retained".into());
            }
            return Ok(());
        }
        let bytes = self.install(from, to, entry, name, None)?;
        copy.confirm(self, entry, receipt_path, bytes)
    }
    pub(super) fn resolve_converged(&self, path: &Path) -> Result<()> {
        let mut statement = self
            .db
            .0
            .prepare("SELECT id FROM conflict_paths WHERE pair=?1 AND path=?2")?;
        let ids = statement.query_map(params![self.pair.id, path.as_os_str().as_bytes()], |r| {
            r.get::<_, String>(0)
        })?;
        for id in ids {
            let id = id?;
            if let Some(mut conflict) = self.db.get::<DriveConflict>("conflict", &id)?
                && conflict.complete
                && !conflict.resolved
            {
                conflict.resolved = true;
                self.db.put("conflict", &id, &conflict)?;
            }
        }
        Ok(())
    }
    pub(super) fn preserve_conflict(&mut self, a: &Entry, b: &Entry) -> Result<()> {
        let (ah, at) = content_key(self.db, self.portable, a, self.cancel)?;
        let (bh, bt) = content_key(self.db, self.local, b, self.cancel)?;
        let mut digest = Sha256::new();
        digest.update(self.pair.id.as_bytes());
        digest.update(a.path.as_os_str().as_bytes());
        digest.update(ah.as_bytes());
        digest.update(bh.as_bytes());
        let id = format!("{:x}", digest.finalize());
        if a.kind == "directory" || b.kind == "directory" {
            blocked::descendants(self.db, &self.pair.id, &a.path)?;
        }
        let mut conflict = if let Some(conflict) = self.db.get::<DriveConflict>("conflict", &id)? {
            conflict
        } else {
            let portable = self.choose_variant(a, "portable", &ah, at.as_ref())?;
            let local = self.choose_variant(b, "local", &bh, bt.as_ref())?;
            let record=DriveConflict{complete:false,id:id.clone(),pair:self.pair.id.clone(),path:a.path.clone(),portable,local,message:"Preserving both sides; originals remain unchanged until both variants are complete".into(),resolved:false};
            self.db.put("conflict", &id, &record)?;
            record
        };
        if !conflict.complete {
            self.preserve_outputs(&mut conflict, (a, at.as_ref()), (b, bt.as_ref()))?;
        }
        self.db.0.execute(
            "INSERT OR IGNORE INTO conflict_paths VALUES(?1,?2,?3)",
            params![self.pair.id, a.path.as_os_str().as_bytes(), id],
        )?;
        if !conflict.resolved {
            self.report.conflicts += 1;
        }
        if let Some(tree) = at {
            self.db.clear_scan(&tree.scan)?;
        }
        if let Some(tree) = bt {
            self.db.clear_scan(&tree.scan)?;
        }
        Ok(())
    }
    fn preserve_outputs(
        &self,
        conflict: &mut DriveConflict,
        (a, at): (&Entry, Option<&PreservedTree>),
        (b, bt): (&Entry, Option<&PreservedTree>),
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
        &mut self,
        path: &Path,
        entry: &Entry,
        from_portable: bool,
    ) -> Result<()> {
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
        let conflict = DriveConflict {
            complete: true,
            id: id.clone(),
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
        };
        self.db.put("conflict", &id, &conflict)?;
        self.report.conflicts += 1;
        Ok(())
    }
    pub(super) fn finish_directories(&mut self) -> Result<()> {
        let mut statement = self
            .db
            .0
            .prepare("SELECT path FROM sync_dirs WHERE pair=?1 ORDER BY path DESC")?;
        let rows = statement.query_map([&self.pair.id], |r| r.get::<_, Vec<u8>>(0))?;
        for row in rows {
            cancelled(self.cancel)?;
            use std::os::unix::ffi::OsStringExt;
            let path = PathBuf::from(std::ffi::OsString::from_vec(row?));
            let mut retained = false;
            let mut removed = Vec::new();
            for (portable, root) in [(true, self.portable), (false, self.local)] {
                if root.metadata(&path)?.is_some() {
                    let held = root.directory(&path, false)?;
                    if fs::read_dir(anchor(&held))?.next().is_none() {
                        let (parent, target) = root.parent(&path, false)?;
                        root.validate()?;
                        fs::remove_dir(target)?;
                        std::fs::File::open(anchor(&parent))?.sync_all()?;
                        removed.push(portable);
                    } else {
                        retained = true;
                    }
                }
            }
            if retained {
                self.portable.ensure_directory(&path)?;
                self.local.ensure_directory(&path)?;
                save_baseline(self.db, &self.pair.id, &path, Some("directory"))?;
            } else {
                self.commit(
                    &path,
                    None,
                    removed.into_iter().map(|portable| (portable, None)),
                )?;
            }
        }
        self.db
            .0
            .execute("DELETE FROM sync_dirs WHERE pair=?1", [&self.pair.id])?;
        Ok(())
    }
}
