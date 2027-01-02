//! Write a self-contained copy with the Audacity 3.7 or 4.0 project schema.
//! The caller owns the empty staged file and installs it only after success.

mod blocks;
mod document;
mod validation;

use crate::Session;
use rusqlite::{Connection, Transaction, TransactionBehavior, params};
use std::sync::atomic::{AtomicBool, Ordering};

use super::Result;

// Schema and header fields follow Audacity's ProjectFileIO.cpp. AUP4
// stores a record of recent saved documents in the same SQLite database.
const SCHEMA: &str = "
    PRAGMA main.application_id = 1096107097;
    CREATE TABLE main.project (id INTEGER PRIMARY KEY, dict BLOB, doc BLOB);
    CREATE TABLE main.autosave (id INTEGER PRIMARY KEY, dict BLOB, doc BLOB);
    CREATE TABLE main.sampleblocks (
        blockid INTEGER PRIMARY KEY AUTOINCREMENT,
        sampleformat INTEGER,
        summin REAL,
        summax REAL,
        sumrms REAL,
        summary256 BLOB,
        summary64k BLOB,
        samples BLOB
    );";

const HISTORY_SCHEMA: &str = "
    CREATE TABLE main.project_history (
        generation INTEGER PRIMARY KEY AUTOINCREMENT,
        saved_at INTEGER,
        dict BLOB,
        doc BLOB
    );";

/// Checks whether an Audacity copy can preserve the editable timeline.
///
/// # Errors
///
/// Returns an error for an invalid timeline or for features that the
/// requested format cannot store. The caller can render those cases.
pub fn check_copy(session: &Session, format: u8) -> std::result::Result<(), String> {
    validation::prepare(session, format, &AtomicBool::new(false)).map(drop)
}

/// Writes a new Audacity project to an empty staged database.
///
/// Use format `3` for a 3.7-compatible project and format `4` for a
/// 4.0-compatible project. The caller owns staging and installation.
///
/// # Errors
///
/// Returns an error on an occupied destination, unsupported timeline
/// features, cancellation, or a database or media read failure.
/// Errors roll back the staged database transaction.
pub fn write_copy(
    db: &mut Connection,
    session: &Session,
    format: u8,
    cancel: &AtomicBool,
) -> std::result::Result<(), String> {
    let tracks = validation::prepare(session, format, cancel)?;
    let transaction = empty_destination(db)?;
    install_schema(&transaction, format)?;

    let (dictionary, doc) = {
        let mut blocks = blocks::SampleBlocks::new(&transaction, cancel)?;
        document::encode(session, &tracks, format, &mut blocks, cancel)?
    };
    transaction
        .execute(
            "INSERT INTO main.project (id, dict, doc) VALUES (1, ?1, ?2)",
            params![dictionary, doc],
        )
        .map_err(sql_error)?;
    if format == 4 {
        transaction
            .execute(
                "INSERT INTO main.project_history (saved_at, dict, doc)
                 SELECT unixepoch(), dict, doc FROM main.project WHERE id = 1",
                [],
            )
            .map_err(sql_error)?;
    }
    check_cancel(cancel)?;
    transaction.commit().map_err(sql_error)
}

fn empty_destination(db: &mut Connection) -> Result<Transaction<'_>> {
    let pages: i64 = db
        .query_row("PRAGMA main.page_count", [], |row| row.get(0))
        .map_err(sql_error)?;
    if pages != 0 {
        return Err("Audacity copies require an empty destination database".into());
    }
    let transaction = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(sql_error)?;
    let occupied: bool = transaction
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM main.sqlite_schema)
                OR (SELECT application_id FROM pragma_application_id) <> 0
                OR (SELECT user_version FROM pragma_user_version) <> 0",
            [],
            |row| row.get(0),
        )
        .map_err(sql_error)?;
    if occupied {
        return Err("Audacity copies require an empty destination database".into());
    }

    Ok(transaction)
}

fn install_schema(transaction: &Transaction<'_>, format: u8) -> Result<()> {
    transaction.execute_batch(SCHEMA).map_err(sql_error)?;
    let version = match format {
        3 => 0x0307_0000,
        4 => {
            transaction
                .execute_batch(HISTORY_SCHEMA)
                .map_err(sql_error)?;
            0x0400_0001
        }
        _ => return Err("Unsupported Audacity copy format".into()),
    };
    transaction
        .pragma_update(Some("main"), "user_version", version)
        .map_err(sql_error)?;
    Ok(())
}

fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Audacity copy cancelled".into());
    }
    Ok(())
}

fn sql_error(error: rusqlite::Error) -> String {
    format!("Cannot write Audacity project copy: {error}")
}

#[cfg(test)]
mod tests;
