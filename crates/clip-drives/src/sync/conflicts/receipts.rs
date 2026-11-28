//! Conflict provenance is separate from ordinary common-baseline effects.
use super::*;
use serde::{Deserialize, Serialize};

const CONFIRMED_KIND: &str = "installed-conflict-copy";

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Side {
    Portable,
    Local,
}

impl Side {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Portable => "portable",
            Self::Local => "local",
        }
    }

    pub fn root<'a>(self, owner: &Reconcile<'a>) -> &'a Root {
        match self {
            Self::Portable => owner.portable,
            Self::Local => owner.local,
        }
    }
}

pub(super) struct Copy<'a> {
    pub conflict: &'a str,
    pub name: &'a Path,
    pub origin: Side,
    pub target: Side,
}

impl Copy<'_> {
    pub fn directory_owner(&self) -> String {
        format!(
            "{}:{}:{}",
            self.conflict,
            self.origin.label(),
            self.target.label()
        )
    }

    pub fn confirm(
        &self,
        owner: &Reconcile<'_>,
        entry: &Entry,
        path: &Path,
        bytes: u64,
    ) -> Result<()> {
        if entry.kind == "directory" {
            return Ok(());
        }
        let receipt = InstalledCopy {
            pair: owner.pair.id.clone(),
            operation: owner.operation.map(str::to_owned),
            conflict: self.conflict.to_owned(),
            origin: self.origin,
            target: self.target,
            path: path.to_owned(),
            fingerprint: signature(entry)?,
            bytes,
        };
        let id = uuid::Uuid::new_v4().to_string();
        owner.db.put(CONFIRMED_KIND, &id, &receipt)?;
        receipt.publish(owner.db, &id)
    }
}

// The writer saves this only after the destination and its parent are flushed.
#[derive(Serialize, Deserialize)]
struct InstalledCopy {
    pair: String,
    operation: Option<String>,
    conflict: String,
    origin: Side,
    target: Side,
    #[serde(with = "little_clip_core::path_serde")]
    path: PathBuf,
    fingerprint: String,
    bytes: u64,
}

impl InstalledCopy {
    fn publish(&self, db: &Store, id: &str) -> Result<()> {
        let transaction = db.0.unchecked_transaction()?;
        // Claim the pending record under the write lock. The receipt and job
        // summary commit with that claim, so another replay can do no work.
        if db.0.execute(
            "DELETE FROM entities WHERE kind=?1 AND id=?2",
            params![CONFIRMED_KIND, id],
        )? == 1
        {
            self.record(db)?;
        }
        transaction.commit()?;
        Ok(())
    }

    fn record(&self, db: &Store) -> Result<()> {
        db.0.execute(
            "INSERT INTO conflict_copy_receipts(operation,conflict,origin,target,path,fingerprint,bytes) VALUES(?1,?2,?3,?4,?5,?6,?7)",
            params![self.operation, self.conflict, self.origin.label(), self.target.label(), self.path.as_os_str().as_bytes(), self.fingerprint, self.bytes],
        )?;
        if let Some(id) = &self.operation {
            db.update_operation(id, |operation| {
                let summary = operation
                    .sync_completion
                    .get_or_insert_default()
                    .conflict
                    .get_or_insert_default();
                summary.installed = summary.installed.saturating_add(1);
                summary.bytes = summary.bytes.saturating_add(self.bytes);
                Ok(())
            })?
            .ok_or("Original conflict copy operation is missing")?;
        }
        Ok(())
    }
}

pub(in crate::sync) fn recover(db: &Store, pair: Option<&str>) -> Result<()> {
    let mut after = String::new();
    loop {
        let ids = db.ids(CONFIRMED_KIND, &after, 128)?;
        let Some(last) = ids.last() else {
            return Ok(());
        };
        for id in &ids {
            if let Some(copy) = db.get_bounded::<InstalledCopy>(CONFIRMED_KIND, id, 64 * 1024)?
                && pair.is_none_or(|pair| pair == copy.pair)
            {
                copy.publish(db, id)?;
            }
        }
        after.clone_from(last);
    }
}
