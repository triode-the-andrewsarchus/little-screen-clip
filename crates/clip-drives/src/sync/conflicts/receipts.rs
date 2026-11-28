//! Conflict provenance is separate from ordinary common-baseline effects.
use super::*;

#[derive(Clone, Copy)]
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
        let transaction = owner.db.0.unchecked_transaction()?;
        // The insert acquires the write transaction before loading the job summary.
        owner.db.0.execute(
            "INSERT INTO conflict_copy_receipts(operation,conflict,origin,target,path,fingerprint,bytes) VALUES(?1,?2,?3,?4,?5,?6,?7)",
            params![owner.operation, self.conflict, self.origin.label(), self.target.label(), path.as_os_str().as_bytes(), signature(entry)?, bytes],
        )?;
        if let Some(id) = owner.operation {
            let mut operation = completion::operation(owner.db, id)?;
            let summary = operation
                .sync_completion
                .get_or_insert_default()
                .conflict
                .get_or_insert_default();
            summary.installed += 1;
            summary.bytes += bytes;
            owner.db.put("operation", id, &operation)?;
        }
        transaction.commit()?;
        Ok(())
    }
}
