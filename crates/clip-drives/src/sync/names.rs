//! Synchronization compares stored names rather than filesystem lookup aliases.
use super::*;
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    ffi::OsStr,
};

/// An exact inventory path missing on one side may still resolve there under
/// another spelling. Refuse both writes and deletions at that address.
pub(super) fn check_missing(
    owner: &Reconcile<'_>,
    path: &Path,
    portable_present: bool,
    local_present: bool,
) -> Result<()> {
    let missing = match (portable_present, local_present) {
        (false, true) => owner.portable,
        (true, false) => owner.local,
        _ => return Ok(()),
    };
    if missing.metadata(path)?.is_some() {
        if is_listed(missing, path, owner.cancel)? {
            return Err("Destination appeared during synchronization".into());
        }
        blocked::descendants(owner.db, &owner.pair.id, path)?;
        return Err(crate::Error::SyncNameCollision);
    }
    Ok(())
}

pub(super) fn named_paths(
    roots: (&Root, &Root),
    events: &HashSet<PathBuf>,
    cancel: &AtomicBool,
) -> Result<Option<BTreeSet<PathBuf>>> {
    let mut paths = BTreeSet::new();
    for event in events {
        for root in [roots.0, roots.1] {
            if let Ok(path) = event.strip_prefix(&root.path) {
                paths.insert(path.to_owned());
            }
        }
    }
    if paths.contains(Path::new("")) {
        return Ok(None);
    }
    match requires_full_scan(roots, &paths, cancel) {
        Ok(false) => Ok(Some(paths)),
        Ok(true) | Err(crate::Error::UnsupportedName(_)) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Named observations lack a complete inventory. Verify the byte spellings of
/// their existing path components in a single listing per affected directory.
/// If an address resolves via an alias, use the normal full comparison.
fn requires_full_scan(
    roots: (&Root, &Root),
    paths: &BTreeSet<PathBuf>,
    cancel: &AtomicBool,
) -> Result<bool> {
    let mut directories = BTreeMap::<&Path, BTreeSet<&OsStr>>::new();
    for path in paths {
        for entry in path.ancestors() {
            if let (Some(parent), Some(name)) = (entry.parent(), entry.file_name()) {
                directories.entry(parent).or_default().insert(name);
            }
        }
    }
    for root in [roots.0, roots.1] {
        for (&parent, requested) in &directories {
            cancelled(cancel)?;
            let Some(metadata) = root.metadata(parent)? else {
                continue;
            };
            if !metadata.is_dir() || has_unlisted_lookup(root, parent, requested, cancel)? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn has_unlisted_lookup(
    root: &Root,
    parent: &Path,
    requested: &BTreeSet<&OsStr>,
    cancel: &AtomicBool,
) -> Result<bool> {
    let mut remaining = BTreeSet::new();
    for &name in requested {
        cancelled(cancel)?;
        if root.metadata(&parent.join(name))?.is_some() {
            remaining.insert(name);
        }
    }
    if remaining.is_empty() {
        return Ok(false);
    }
    Ok(!includes_names(root, parent, remaining, cancel)?)
}

pub(super) fn is_listed(root: &Root, path: &Path, cancel: &AtomicBool) -> Result<bool> {
    let parent = path.parent().ok_or("Missing path parent")?;
    let name = path.file_name().ok_or("Missing filename")?;
    includes_names(root, parent, BTreeSet::from([name]), cancel)
}

fn includes_names(
    root: &Root,
    parent: &Path,
    mut remaining: BTreeSet<&OsStr>,
    cancel: &AtomicBool,
) -> Result<bool> {
    let directory = root.directory(parent, false)?;
    for entry in fs::read_dir(anchor(&directory))? {
        cancelled(cancel)?;
        remaining.remove(entry?.file_name().as_os_str());
        if remaining.is_empty() {
            return Ok(true);
        }
    }
    Ok(false)
}
