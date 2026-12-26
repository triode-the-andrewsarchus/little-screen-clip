//! Persistent rule addresses are independent of device-node and spelling aliases.
use super::*;

mod aliases;
pub(super) use aliases::Aliases;

pub(super) fn relative(path: &Path) -> Result<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    if !valid_relative(path) || path.as_os_str().as_bytes().contains(&0) {
        return Err("Invalid rule subtree".into());
    }
    Ok(path.components().collect())
}

pub(super) fn owner(drives: &[Drive], selector: &str) -> Result<String> {
    let id = discovery::persistent_id(drives.to_vec(), selector)?;
    if id.starts_with("device:")
        || id.starts_with("/dev/")
        || drives.iter().any(|drive| {
            drive.id == id && drive.part_uuid.is_none() && drive.filesystem_uuid.is_none()
        })
    {
        return Err("Catalog and indexing policy requires a persistent media identity (partition or filesystem UUID)".into());
    }
    Ok(id)
}

pub(super) fn read(
    db: &Store,
    drives: Vec<Drive>,
    selector: &str,
    path: &Path,
) -> Result<Option<DriveRule>> {
    let drive = owner(&drives, selector)?;
    let relative = relative(path)?;
    if let Some(aliases) = Aliases::observe(db, &drives, &drive, &relative)? {
        return Ok(aliases.effective(drive, relative));
    }
    get(db, &drive, &relative)
}

pub(super) fn get(db: &Store, drive: &str, path: &Path) -> Result<Option<DriveRule>> {
    let path = relative(path)?;
    let id = rule_id(drive, &path);
    let rule: Option<DriveRule> = db.get("rule", &id)?;
    if rule
        .as_ref()
        .is_some_and(|rule| rule.id != id || rule.drive != drive || rule.relative != path)
    {
        return Err("Saved rule address does not match its key".into());
    }
    Ok(rule)
}

pub(super) fn apply(db: &Store, request: DriveRequest, aliases: Option<Aliases>) -> Result<String> {
    match request {
        DriveRequest::Rule {
            drive,
            relative,
            catalog,
            index,
        } => {
            let id = rule_id(&drive, &relative);
            save(
                db,
                DriveRule {
                    id,
                    drive,
                    relative,
                    catalog,
                    index,
                },
                aliases,
            )?;
            Ok(if catalog {
                "Catalog and indexing policy updated; saved catalogs retain their capture date"
            } else {
                "Catalog exclusion saved; catalog status shows metadata cleanup progress and errors. Existing views retain their snapshot until unmounted"
            }.into())
        }
        DriveRequest::RemoveRule { rule } => {
            remove(db, &rule)?;
            Ok("Saved policy removed; other saved exclusions still apply. Previously redacted metadata is not restored".into())
        }
        _ => Err("Request is not a policy update".into()),
    }
}

pub(super) fn save(db: &Store, rule: DriveRule, aliases: Option<Aliases>) -> Result<()> {
    owner(&[], &rule.drive)?;
    if let Some(aliases) = aliases {
        return aliases.write(db, rule);
    }
    get(db, &rule.drive, &rule.relative)?;
    catalog::redaction::set_rule(db, &rule)
}

pub(super) fn remove(db: &Store, expected: &DriveRule) -> Result<()> {
    let transaction = db
        .0
        .is_autocommit()
        .then(|| {
            rusqlite::Transaction::new_unchecked(&db.0, rusqlite::TransactionBehavior::Immediate)
        })
        .transpose()?;
    if get(db, &expected.drive, &expected.relative)?.as_ref() != Some(expected) {
        return Err("Saved policy changed; review it again before removal".into());
    }
    db.remove("rule", &expected.id)?;
    if let Some(transaction) = transaction {
        transaction.commit()?;
    }
    Ok(())
}

pub(super) fn migrate(db: &Store) -> Result<()> {
    match db.get::<u32>("migration", "rule-address")? {
        Some(1) => return Ok(()),
        Some(_) => return Err("Unsupported rule address migration".into()),
        None => (),
    }
    let transaction = db.0.unchecked_transaction()?;
    db.visit::<DriveRule>("rule", |old| migrate_rule(db, old))?;
    db.put("migration", "rule-address", &1_u32)?;
    transaction.commit()?;
    Ok(())
}

// Keep the per-record merge separate from the atomic migration boundary.
fn migrate_rule(db: &Store, old: DriveRule) -> Result<()> {
    let path = relative(&old.relative)?;
    let id = rule_id(&old.drive, &path);
    if id == old.id && path.as_os_str() == old.relative.as_os_str() {
        return Ok(());
    }
    let stored: DriveRule = db
        .get("rule", &old.id)?
        .ok_or("Saved rule key is missing")?;
    if stored.drive != old.drive || stored.relative != old.relative {
        return Err("Saved rule address does not match its key".into());
    }
    let mut rule = DriveRule {
        id: id.clone(),
        relative: path,
        ..old.clone()
    };
    if let Some(existing) = get(db, &rule.drive, &rule.relative)? {
        // Legacy aliases may disagree. Preserve every existing exclusion
        // until the person explicitly saves a replacement policy.
        rule.catalog &= existing.catalog;
        rule.index &= existing.index;
    }
    db.put("rule", &id, &rule)?;
    if id != old.id {
        db.remove("rule", &old.id)?;
    }
    Ok(())
}

// Ephemeral routing only; persisted ownership remains in the shared policy file.
#[derive(Default)]
pub(super) struct IndexSources {
    views: HashMap<String, Vec<crate::mounts::Mount>>,
    roots: HashMap<String, Vec<PathBuf>>,
}
impl IndexSources {
    pub(super) fn observed(drives: &[Drive], mounts: &[crate::mounts::Mount]) -> Self {
        use std::os::unix::fs::{FileTypeExt, MetadataExt};
        let mut result = Self::default();
        for drive in drives {
            let views = if matches!(
                drive.filesystem.as_str(),
                "vfat" | "exfat" | "ntfs" | "ntfs3"
            ) {
                std::fs::metadata(&drive.device)
                    .ok()
                    .filter(|m| m.file_type().is_block_device())
                    .map(|m| {
                        discovery::device_mounts(mounts, m.rdev())
                            .cloned()
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            if views.is_empty() {
                result
                    .roots
                    .entry(drive.id.clone())
                    .or_default()
                    .extend(drive.mount.clone());
            } else {
                result
                    .views
                    .entry(drive.id.clone())
                    .or_default()
                    .extend(views);
            }
        }
        result
    }
    pub(super) fn requests(&self, rule: &DriveRule) -> Vec<(String, Option<PathBuf>)> {
        if rule.index {
            return Vec::new();
        }
        let owner = format!("rule:{}", rule.id);
        let physical = Path::new("/").join(&rule.relative);
        let views = self.views.get(&rule.drive).into_iter().flatten();
        let whole = views.clone().any(|mount| mount.root == Path::new("/"));
        let mut paths = views
            .filter_map(|mount| {
                mount.exclusion(&physical).or_else(|| {
                    // With no whole-volume view, the parent of a subtree root
                    // cannot be looked up to disambiguate filesystem-specific
                    // case/short-name aliases. Exclude that uncertain view.
                    (!whole).then(|| mount.target.clone())
                })
            })
            .collect::<Vec<_>>();
        paths.extend(
            self.roots
                .get(&rule.drive)
                .into_iter()
                .flatten()
                .map(|root| root.join(&rule.relative)),
        );
        paths.sort();
        paths.dedup();
        if paths.is_empty() {
            vec![(owner, None)]
        } else {
            paths
                .into_iter()
                .map(|path| (owner.clone(), Some(path)))
                .collect()
        }
    }
}
