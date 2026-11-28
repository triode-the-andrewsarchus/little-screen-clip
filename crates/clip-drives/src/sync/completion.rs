//! Confirmed common effects share a transaction with the comparison baseline.
use super::*;
use crate::{DriveOperation, SyncCompletion};
use serde::{Deserialize, Serialize};

const KIND: &str = "confirmed-sync-effect";
// Descriptor-relative scans allow deep paths. JSON can expand each path
// byte up to sixfold, including control characters in valid UTF-8 names.
const MAX_EFFECT_BYTES: u64 = 512 * 1024;

pub(in crate::sync) fn recover(db: &Store, pair: Option<&str>) -> Result<()> {
    receipt_journal::replay(db, KIND, MAX_EFFECT_BYTES, |effect: Effect, id| {
        if pair.is_none_or(|pair| pair == effect.pair) {
            effect.publish(db, id)?;
        }
        Ok(())
    })
}

pub(super) fn begin(db: &Store, pair: &str, id: Option<&str>) -> Result<()> {
    recover(db, Some(pair))?;
    conflicts::recover_confirmed_copies(db, Some(pair))?;
    if let Some(id) = id {
        let mut operation = operation(db, id)?;
        if operation.sync_completion.is_none() {
            operation.sync_completion = Some(SyncCompletion::default());
            db.put("operation", id, &operation)?;
        }
    }
    Ok(())
}

pub(super) fn operation(db: &Store, id: &str) -> Result<DriveOperation> {
    let operation = db
        .get::<DriveOperation>("operation", id)?
        .ok_or("Reconciliation operation disappeared before its completion receipt")?;
    if operation.finished.is_some() {
        return Err("Reconciliation operation already finished; refusing new effects".into());
    }
    Ok(operation)
}

impl Reconcile<'_> {
    pub(super) fn commit(
        &self,
        path: &Path,
        hash: Option<&str>,
        effects: impl IntoIterator<Item = (bool, Option<u64>)>,
        stage: Option<&str>,
        conflict: Option<&DriveConflict>,
    ) -> Result<()> {
        let receipt = Effect {
            pair: self.pair.id.clone(),
            operation: self.operation.map(str::to_owned),
            path: path.into(),
            hash: hash.map(str::to_owned),
            targets: effects.into_iter().collect(),
        };
        let id = uuid::Uuid::new_v4().to_string();
        receipt.save(self.db, &id, stage, conflict)?;
        receipt.publish(self.db, &id)
    }
}

#[derive(Serialize, Deserialize)]
struct Effect {
    pair: String,
    operation: Option<String>,
    #[serde(with = "little_clip_core::path_serde")]
    path: PathBuf,
    hash: Option<String>,
    targets: Vec<(bool, Option<u64>)>,
}

impl Effect {
    fn save(
        &self,
        db: &Store,
        id: &str,
        stage: Option<&str>,
        conflict: Option<&DriveConflict>,
    ) -> Result<()> {
        // The writes are already flushed. Transfer ownership of the stage to
        // this receipt atomically so retry cannot mistake it for an incomplete copy.
        let transaction = db.0.unchecked_transaction()?;
        db.0.execute("UPDATE version SET value=6 WHERE id=1 AND value<6", [])?;
        db.put(KIND, id, self)?;
        if let Some(owner) = &self.operation {
            operation(db, owner)?;
        }
        if let Some(stage) = stage {
            staging::retire_in_transaction(db, stage)?;
        }
        if let Some(conflict) = conflict {
            db.put("conflict", &conflict.id, conflict)?;
        }
        transaction.commit()?;
        Ok(())
    }

    fn publish(&self, db: &Store, id: &str) -> Result<()> {
        receipt_journal::publish(db, KIND, id, || {
            save_baseline(db, &self.pair, &self.path, self.hash.as_deref())?;
            if let Some(id) = &self.operation {
                db.update_operation(id, |operation| self.record(db, operation))?
                    .ok_or("Original reconciliation operation is missing")?;
            }
            Ok(())
        })
    }

    fn record(&self, db: &Store, operation: &mut DriveOperation) -> Result<()> {
        let summary = operation.sync_completion.get_or_insert_default();
        for &(portable_target, installed) in &self.targets {
            match installed {
                Some(bytes) => {
                    summary.installed = summary.installed.saturating_add(1);
                    summary.bytes = summary.bytes.saturating_add(bytes);
                }
                None => summary.removed = summary.removed.saturating_add(1),
            }
            db.0.execute(
                "INSERT INTO sync_receipts(operation,pair,path,target,hash,bytes) VALUES(?1,?2,?3,?4,?5,?6)",
                params![operation.id, self.pair, self.path.as_os_str().as_bytes(),
                    if portable_target { "portable" } else { "local" }, self.hash, installed],
            )?;
        }
        Ok(())
    }
}
