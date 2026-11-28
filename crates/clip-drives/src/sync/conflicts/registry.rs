//! Active conflict links support retries while completed records keep their history.
use super::*;
use rusqlite::{Transaction, TransactionBehavior};

const MIGRATION: &str = "conflict-path-index";

pub(crate) fn migrate_conflict_paths(db: &Store) -> Result<()> {
    match db.get::<u32>("migration", MIGRATION)? {
        Some(1) => return Ok(()),
        Some(_) => return Err("Unsupported conflict path migration".into()),
        None => (),
    }
    let transaction = Transaction::new_unchecked(&db.0, TransactionBehavior::Immediate)?;
    db.visit::<DriveConflict>("conflict", |record| {
        // Deletion-versus-edit reports have no independent variants.
        if record.portable != record.path && record.local != record.path {
            index(db, &record)?;
        }
        Ok(())
    })?;
    db.put("migration", MIGRATION, &1_u32)?;
    transaction.commit()?;
    Ok(())
}

fn index(db: &Store, conflict: &DriveConflict) -> Result<()> {
    db.0.execute(
        "INSERT OR IGNORE INTO conflict_paths VALUES(?1,?2,?3)",
        params![
            conflict.pair,
            conflict.path.as_os_str().as_bytes(),
            conflict.id
        ],
    )?;
    Ok(())
}

pub(super) fn register(db: &Store, conflict: &DriveConflict) -> Result<()> {
    let transaction = db.0.unchecked_transaction()?;
    db.put("conflict", &conflict.id, conflict)?;
    index(db, conflict)?;
    transaction.commit()?;
    Ok(())
}

pub(super) fn active(
    db: &Store,
    pair: &str,
    path: &Path,
    fingerprint: &str,
) -> Result<Option<DriveConflict>> {
    // Older records used just the fingerprint. New records add an occurrence
    // ID so the same edits can start another conflict after convergence.
    let occurrence = format!("{fingerprint}:*");
    let id: Option<String> =
        db.0.query_row(
            "SELECT id FROM conflict_paths WHERE pair=?1 AND path=?2
         AND (id=?3 OR id GLOB ?4) ORDER BY id LIMIT 1",
            params![pair, path.as_os_str().as_bytes(), fingerprint, occurrence],
            |row| row.get(0),
        )
        .optional()?;
    let Some(id) = id else { return Ok(None) };
    let record = linked_record(db, pair, path.as_os_str().as_bytes(), &id)?
        .ok_or("Active conflict record is missing")?;
    Ok(Some(record))
}

pub(in crate::sync) fn resolve_converged(db: &Store, pair: &str, path: &Path) -> Result<()> {
    let path = path.as_os_str().as_bytes();
    let mut statement = db.0.prepare_cached(
        "SELECT id FROM conflict_paths WHERE pair=?1 AND path=?2 AND id>?3
         ORDER BY id LIMIT 128",
    )?;
    let mut after = String::new();
    loop {
        let page = statement
            .query_map(params![pair, path, after], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let Some(last) = page.last() else {
            return Ok(());
        };
        let transaction = Transaction::new_unchecked(&db.0, TransactionBehavior::Immediate)?;
        for id in &page {
            close_link(db, pair, path, id)?;
        }
        transaction.commit()?;
        after.clone_from(last);
    }
}

fn close_link(db: &Store, pair: &str, path: &[u8], id: &str) -> Result<()> {
    if let Some(mut conflict) = linked_record(db, pair, path, id)? {
        if !conflict.complete {
            return Ok(());
        }
        if !conflict.resolved {
            conflict.resolved = true;
            db.put("conflict", id, &conflict)?;
        }
    }
    db.0.execute(
        "DELETE FROM conflict_paths WHERE pair=?1 AND path=?2 AND id=?3",
        params![pair, path, id],
    )?;
    Ok(())
}

fn linked_record(db: &Store, pair: &str, path: &[u8], id: &str) -> Result<Option<DriveConflict>> {
    let record: Option<DriveConflict> = db.get("conflict", id)?;
    if record.as_ref().is_some_and(|conflict| {
        conflict.pair != pair || conflict.path.as_os_str().as_bytes() != path || conflict.id != id
    }) {
        return Err("Conflict path link does not match its record".into());
    }
    Ok(record)
}
