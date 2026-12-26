//! Reconciliation guards for unresolved variants and conflicting directory children.
use super::*;

pub(super) fn prepare(db: &Store, pair: &str) -> Result<()> {
    let transaction = db.0.unchecked_transaction()?;
    db.0.execute("DELETE FROM sync_blocked WHERE pair=?1", [pair])?;
    let mut statement = db.0.prepare(
        "SELECT json FROM entities WHERE kind='conflict' AND json_extract(json,'$.pair')=?1
         AND coalesce(json_extract(json,'$.complete'),0)=0",
    )?;
    let pending = statement.query_map([pair], |row| row.get::<_, String>(0))?;
    for record in pending {
        let conflict: DriveConflict = serde_json::from_str(&record?)?;
        // Rows from older versions carry the same lossless variant paths.
        reserve_outputs(db, &conflict)?;
    }
    transaction.commit()?;
    Ok(())
}

pub(super) fn reserve_outputs(db: &Store, conflict: &DriveConflict) -> Result<()> {
    for path in [&conflict.portable, &conflict.local] {
        if path == &conflict.path || path.as_os_str().is_empty() || !crate::valid_relative(path) {
            return Err("Invalid preserved conflict variant path".into());
        }
        exact(db, &conflict.pair, path)?;
        descendants(db, &conflict.pair, path)?;
    }
    Ok(())
}

fn exact(db: &Store, pair: &str, path: &Path) -> Result<()> {
    db.0.execute(
        "INSERT OR IGNORE INTO sync_blocked VALUES(?1,?2)",
        params![pair, path.as_os_str().as_bytes()],
    )?;
    Ok(())
}

pub(super) fn retain_stage(db: &Store, pair: &str, path: &Path) -> Result<()> {
    // A directory-level conflict can copy a whole subtree. Hold its ancestors
    // while permitting independent children elsewhere in those directories.
    for ancestor in path.ancestors().take_while(|p| !p.as_os_str().is_empty()) {
        exact(db, pair, ancestor)?;
    }
    descendants(db, pair, path)
}

pub(super) fn descendants(db: &Store, pair: &str, path: &Path) -> Result<()> {
    let mut prefix = path.as_os_str().as_bytes().to_vec();
    prefix.push(b'/');
    db.0.execute(
        "INSERT OR IGNORE INTO sync_blocked VALUES(?1,?2)",
        params![pair, prefix],
    )?;
    Ok(())
}

pub(super) fn contains(db: &Store, pair: &str, path: &Path) -> Result<bool> {
    Ok(db.0.query_row(
        "SELECT EXISTS(SELECT 1 FROM sync_blocked WHERE pair=?1 AND
            (prefix=?2 OR (substr(prefix,-1)=x'2f' AND substr(?2,1,length(prefix))=prefix)))",
        params![pair, path.as_os_str().as_bytes()],
        |row| row.get(0),
    )?)
}
