//! Durable output facts for one accepted RAM export.
use super::*;
use little_clip_core::path_address::display_path;
use rusqlite::{Transaction, TransactionBehavior, params};
use std::os::unix::ffi::OsStrExt;

pub(super) struct Journal<'a> {
    db: &'a Store,
    id: &'a str,
}

impl<'a> Journal<'a> {
    pub fn begin(db: &'a Store, id: &'a str, save: &Save) -> Result<Self> {
        let journal = Self { db, id };
        let mut operation = journal.active()?;
        if operation.ram_export.is_some() {
            return Err("RAM export already started; inspect its retained result".into());
        }
        operation.message = format!("Saving RAM copy to {}", display_path(&save.target.path));
        operation.ram_export = Some(RamExportProgress {
            session: save.session.id.clone(),
            destination: save.target.path.clone(),
            inventory_entries: None,
            inventory_complete: false,
            installed: 0,
            bytes: 0,
            completed: None,
            populated: save.session.ready,
        });
        db.put("operation", id, &operation)?;
        Ok(journal)
    }

    fn active(&self) -> Result<DriveOperation> {
        self.db
            .get::<DriveOperation>("operation", self.id)?
            .filter(|op| op.finished.is_none())
            .ok_or_else(|| "RAM export operation is no longer active".into())
    }

    pub fn inventory(&self, coverage: &scan::Coverage) -> Result<()> {
        let mut operation = self.active()?;
        let export = export(&mut operation)?;
        export.inventory_entries = Some(coverage.count);
        export.inventory_complete = coverage.complete;
        self.db.put("operation", self.id, &operation)
    }

    pub fn confirm(&self, entry: &scan::Entry, bytes: u64) -> Result<()> {
        if entry.kind == "directory" {
            // Directory metadata is flushed at the end of collection.
            return Ok(());
        }
        let transaction = Transaction::new_unchecked(&self.db.0, TransactionBehavior::Immediate)?;
        let mut operation = self.active()?;
        let export = export(&mut operation)?;
        self.db.0.execute(
            "INSERT INTO ram_export_receipts VALUES (?1,?2,?3,?4)",
            params![
                self.id,
                entry.path.as_os_str().as_bytes(),
                sync::signature(entry)?,
                bytes
            ],
        )?;
        export.installed += 1;
        export.bytes += bytes;
        self.db.put("operation", self.id, &operation)?;
        transaction.commit()?;
        Ok(())
    }

    pub fn complete(&self) -> Result<String> {
        let transaction = Transaction::new_unchecked(&self.db.0, TransactionBehavior::Immediate)?;
        let mut operation = self.active()?;
        let export = export(&mut operation)?;
        let mut session: RamSession = self
            .db
            .get("ram", &export.session)?
            .ok_or("RAM session disappeared before publishing its export")?;
        let completed = now();
        let message = saved_message(export);
        export.completed = Some(completed);
        session.last_saved = Some(RamSave {
            path: export.destination.clone(),
            completed,
            populated: export.populated,
        });
        session.save_status = Some(message.clone());
        self.db.put("ram", &session.id, &session)?;
        self.db.put("operation", self.id, &operation)?;
        transaction.commit()?;
        Ok(message)
    }
}

fn export(operation: &mut DriveOperation) -> Result<&mut RamExportProgress> {
    operation
        .ram_export
        .as_mut()
        .filter(|entry| entry.completed.is_none())
        .ok_or_else(|| "Missing active RAM export record".into())
}

fn saved_message(export: &RamExportProgress) -> String {
    format!(
        "{}RAM copy saved to {}",
        if export.populated { "" } else { "Partial " },
        display_path(&export.destination)
    )
}

pub(in crate::service) fn recover(operation: &mut DriveOperation) -> bool {
    let Some(export) = &operation.ram_export else {
        return false;
    };
    if let Some(completed) = export.completed {
        operation.state = "complete".into();
        operation.finished = Some(completed);
        operation.message = saved_message(export);
    } else {
        operation.state = "interrupted".into();
        operation.finished = Some(now());
        operation.message = format!(
            "Daemon restarted during RAM export to {}. Confirmed files and links are retained. A new export creates a separate copy.",
            display_path(&export.destination)
        );
    }
    true
}
