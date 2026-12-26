//! A policy edit may consolidate existing addresses for one verified live folder.
use super::*;
use rusqlite::{Transaction, TransactionBehavior};
use std::{collections::HashSet, os::unix::fs::MetadataExt};

pub(in crate::service) struct Aliases {
    canonical: PathBuf,
    candidates: Vec<DriveRule>,
    matching_ids: HashSet<String>,
}

impl Aliases {
    pub fn observe(db: &Store, drives: &[Drive], drive: &str, path: &Path) -> Result<Option<Self>> {
        let Some(mount) = drives
            .iter()
            .find(|item| item.id == drive)
            .and_then(|item| item.mount.as_deref())
            .filter(|_| !path.as_os_str().is_empty())
        else {
            return Ok(None);
        };
        let root = match Root::open(mount) {
            Ok(root) => root,
            Err(Error::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        let Some(named) = directory_identity(&root, path)? else {
            return Ok(None);
        };
        let held = root.directory(path, false)?;
        let metadata = held.metadata()?;
        if (metadata.dev(), metadata.ino()) != named {
            return Err("Policy folder changed during name resolution; try again".into());
        }
        let canonical = fs::read_link(crate::root::anchor(&held))?;
        let canonical = canonical
            .strip_prefix(&root.path)
            .map_err(|_| "Rule folder left its observed partition root")?;
        let candidates = candidates(db, drive, path)?;
        let matching_ids = matching(&root, &candidates, named)?;
        // No source descriptor crosses acceptance. Check that the observation
        // still refers to the originally requested folder before returning it.
        if directory_identity(&root, path)? != Some(named)
            || directory_identity(&root, canonical)? != Some(named)
        {
            return Err("Policy folder changed during name resolution; try again".into());
        }
        Ok(Some(Self {
            canonical: canonical.to_owned(),
            candidates,
            matching_ids,
        }))
    }

    pub fn effective(self, drive: String, relative: PathBuf) -> Option<DriveRule> {
        let mut matched = self
            .candidates
            .iter()
            .filter(|rule| self.matching_ids.contains(&rule.id));
        let first = matched.next()?;
        let mut result = DriveRule {
            id: rule_id(&drive, &relative),
            drive,
            relative,
            catalog: first.catalog,
            index: first.index,
        };
        for rule in matched {
            result.catalog &= rule.catalog;
            result.index &= rule.index;
        }
        Some(result)
    }

    pub fn write(self, db: &Store, mut rule: DriveRule) -> Result<()> {
        let transaction = Transaction::new_unchecked(&db.0, TransactionBehavior::Immediate)?;
        if candidates(db, &rule.drive, &rule.relative)? != self.candidates {
            return Err(
                "Drive rules changed while resolving the folder; review its policy again".into(),
            );
        }
        rule.relative = self.canonical;
        rule.id = rule_id(&rule.drive, &rule.relative);
        for alias in self.matching_ids {
            if alias != rule.id {
                db.remove("rule", &alias)?;
            }
        }
        catalog::redaction::set_rule(db, &rule)?;
        transaction.commit()?;
        Ok(())
    }
}

fn directory_identity(root: &Root, path: &Path) -> Result<Option<(u64, u64)>> {
    Ok(root
        .metadata(path)?
        .filter(|item| item.is_dir())
        .map(|item| (item.dev(), item.ino())))
}

fn matching(
    root: &Root,
    candidates: &[DriveRule],
    identity: (u64, u64),
) -> Result<HashSet<String>> {
    let mut ids = HashSet::new();
    for rule in candidates {
        if directory_identity(root, &rule.relative)? == Some(identity) {
            ids.insert(rule.id.clone());
        }
    }
    Ok(ids)
}

fn candidates(db: &Store, drive: &str, path: &Path) -> Result<Vec<DriveRule>> {
    let depth = path.components().count();
    let mut statement = db.0.prepare(
        "SELECT id,json FROM entities WHERE kind='rule' AND json_extract(json,'$.drive')=?1 ORDER BY id",
    )?;
    let rows = statement.query_map([drive], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut rules = Vec::new();
    for row in rows {
        let (key, json) = row?;
        let rule: DriveRule = serde_json::from_str(&json)?;
        if rule.relative.components().count() == depth {
            if key != rule.id || rule.id != rule_id(drive, &relative(&rule.relative)?) {
                return Err("Saved rule address does not match its key".into());
            }
            rules.push(rule);
        }
    }
    Ok(rules)
}
