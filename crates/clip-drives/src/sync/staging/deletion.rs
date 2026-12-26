//! Recover user files from verified deletion quarantines before fresh synchronization.
use super::*;
use little_clip_core::{file_source::rename_noreplace, kernel_interface::MountIdentity};
use std::ffi::OsStr;

pub(in crate::sync) fn delete(
    owner: &Reconcile<'_>,
    root: &Root,
    entry: &Entry,
    portable: bool,
) -> Result<()> {
    let mut pending = Pending::new(owner, root, &entry.path, entry)?;
    let id = pending.arm_deletion(owner.db, true)?;
    let (_, quarantine) = names(&id)?;
    let quarantine = OsStr::new(&quarantine);
    match entry.kind.as_str() {
        "file" => root.delete_file_as(&entry.path, &pending.hash, owner.cancel, Some(quarantine)),
        "symlink" => root.delete_symlink_as(
            &entry.path,
            entry.link.as_deref().ok_or("Missing link")?,
            (entry.device, entry.inode),
            owner.cancel,
            quarantine,
        ),
        _ => Err("Unsupported sync deletion target".into()),
    }?;
    owner.commit(&entry.path, None, [(portable, None)], Some(&id), None)
}

pub(in crate::sync) fn delete_directory(
    owner: &Reconcile<'_>,
    entry: &Entry,
    portable: bool,
) -> Result<()> {
    let (root, missing) = if portable {
        (owner.portable, owner.local)
    } else {
        (owner.local, owner.portable)
    };
    let path = &entry.path;
    if missing.metadata(path)?.is_some() || root.metadata(path)?.is_none() {
        return save_baseline(owner.db, &owner.pair.id, path, None);
    }
    let held = root.directory(path, false)?;
    let identity = MountIdentity::pinned(&held)?;
    if (identity.device, identity.inode) != (entry.device, entry.inode) {
        return Err("Directory deletion target changed; retry synchronization".into());
    }
    if fs::read_dir(anchor(&held))?.next().transpose()?.is_some() {
        // A retained child defeats the parent deletion. Leave the observed
        // directory in place and restore its peer if still absent.
        missing.ensure_directory(path)?;
        return save_baseline(owner.db, &owner.pair.id, path, Some("directory"));
    }
    remove_observed_empty_directory(owner, (root, missing), entry, portable, &held)
}

fn remove_observed_empty_directory(
    owner: &Reconcile<'_>,
    (root, missing): (&Root, &Root),
    entry: &Entry,
    portable: bool,
    held: &File,
) -> Result<()> {
    let path = &entry.path;
    let id = Pending::new(owner, root, path, entry)?.arm_deletion(owner.db, false)?;
    if missing.metadata(path)?.is_some() {
        return retire(owner.db, &id, Some((&owner.pair.id, path)));
    }
    let (parent, target) = root.parent(path, false)?;
    let name = target.file_name().ok_or("Missing directory name")?;
    let current = root.pin_child(&parent, name)?;
    if MountIdentity::pinned(&current)? != MountIdentity::pinned(held)? {
        return Err("Directory deletion target changed; retry synchronization".into());
    }
    cancelled(owner.cancel)?;
    fs::remove_dir(target)?;
    File::open(anchor(&parent))?.sync_all()?;
    owner.commit(path, None, [(portable, None)], Some(&id), None)
}

impl Pending {
    fn arm_deletion(&mut self, db: &Store, rollback: bool) -> Result<String> {
        self.rollback_deletion = rollback;
        self.common_mutation = Some(true);
        let id = uuid::Uuid::new_v4().to_string();
        self.persist(db, &id)?;
        Ok(id)
    }

    pub(super) fn restore(
        &self,
        root: &Root,
        original: &Path,
        candidate: &Path,
        quarantine: &str,
        cancel: &AtomicBool,
    ) -> Result<()> {
        let directory = original
            .parent()
            .ok_or("Missing original deletion parent")?;
        let name = candidate.file_name().ok_or("Missing quarantine filename")?;
        if candidate.parent() != Some(directory)
            || !name
                .as_encoded_bytes()
                .eq_ignore_ascii_case(quarantine.as_bytes())
        {
            return Err("Interrupted deletion quarantine moved; files retained".into());
        }
        let (parent, destination) = root.parent(original, false)?;
        let _held = self.verify_restore(root, candidate, &parent, name, cancel)?;
        cancelled(cancel)?;
        rename_noreplace(&anchor(&parent).join(name), &destination).map_err(|error| {
            format!(
                "Cannot restore interrupted deletion to {}: {error}",
                little_clip_core::path_address::display_path(&root.path.join(original))
            )
        })?;
        File::open(anchor(&parent))?.sync_all()?;
        Ok(())
    }

    fn verify_restore(
        &self,
        root: &Root,
        candidate: &Path,
        parent: &File,
        name: &OsStr,
        cancel: &AtomicBool,
    ) -> Result<File> {
        // Keep the candidate inode alive through validation. A later lookup
        // must still address that inode through the original held directory.
        let held = root.pin_child(parent, name)?;
        let identity = MountIdentity::pinned(&held)?;
        let entry = scan::observe(root, candidate, true, self.size, cancel)?
            .ok_or("Deletion quarantine disappeared")?;
        let expected = (
            identity.device,
            identity.inode,
            self.size,
            self.hash.as_str(),
        );
        if (
            entry.device,
            entry.inode,
            entry.size,
            signature(&entry)?.as_str(),
        ) != expected
        {
            return Err("Interrupted deletion quarantine changed; files retained".into());
        }
        let current_parent = root.directory(candidate.parent().unwrap_or(Path::new("")), false)?;
        let current = root.pin_child(parent, name)?;
        if [
            MountIdentity::pinned(&current_parent)?,
            MountIdentity::pinned(&current)?,
        ] != [MountIdentity::pinned(parent)?, identity]
        {
            return Err("Interrupted deletion quarantine was replaced; files retained".into());
        }
        Ok(held)
    }
}
