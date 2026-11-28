//! Bounded, current-first discovery of completed file-backup fingerprints.
use super::*;
use crate::catalog::backup_history::BackupHistory;

impl Reuse<'_> {
    fn candidate(
        &self,
        version: &Backup,
        drive: &crate::Drive,
        bytes: &mut u64,
        missing: &mut Option<u64>,
    ) -> Result<()> {
        cancelled(self.cancel)?;
        if self.remaining().is_zero() || *bytes == 0 {
            return Ok(());
        }
        if version.kind != crate::BackupKind::Files
            || version.drive != drive.id
            || version.evidence != drive.evidence
        {
            return Ok(());
        }
        let Some(path) = backup::completed_manifest(version) else {
            return Ok(());
        };
        let pending = match *missing {
            Some(count) => count,
            None => {
                let count = self.catalog.0.query_row("SELECT count(*) FROM entries WHERE scan='catalog' AND json_extract(json,'$.kind')='file' AND json_extract(json,'$.hash') IS NULL AND json_extract(json,'$.changed[1]')>0 AND json_extract(json,'$.changed[1]')<1000000000", [], |row| row.get::<_, u64>(0))?;
                *missing = Some(count);
                count
            }
        };
        if pending == 0 {
            return Ok(());
        }
        let transaction = self.catalog.0.unchecked_transaction()?;
        let mut imported = 0;
        let result =
            backup::read_manifest(version, path, self.cancel, bytes, self.remaining(), |db| {
                imported = self.merge(db, &format!("backup:{}", version.id), pending)?;
                Ok(())
            });
        let accepted = result.is_ok();
        self.finish(transaction, result)?;
        if accepted {
            *missing = Some(pending.saturating_sub(imported));
        }
        Ok(())
    }

    pub(super) fn backup(&self, state: &Store, drive: &crate::Drive, mut bytes: u64) -> Result<()> {
        if self.remaining().is_zero() {
            return Ok(());
        }
        let snapshot = state.0.unchecked_transaction()?;
        let mut missing = None;
        let current = backup::current_version(state, &drive.id, crate::BackupKind::Files)
            .ok()
            .flatten();
        if let Some(version) = &current {
            self.candidate(version, drive, &mut bytes, &mut missing)?;
        }
        self.history(
            state,
            drive,
            current.as_ref().map(|version| version.id.as_str()),
            &mut bytes,
            &mut missing,
        )?;
        snapshot.commit()?;
        Ok(())
    }
    fn history(
        &self,
        state: &Store,
        drive: &crate::Drive,
        current: Option<&str>,
        bytes: &mut u64,
        missing: &mut Option<u64>,
    ) -> Result<()> {
        let mut history = BackupHistory::new(state, &drive.id, &drive.evidence);
        while !self.remaining().is_zero() && *bytes > 0 && *missing != Some(0) {
            cancelled(self.cancel)?;
            let Some(versions) = history.next_page()? else {
                break;
            };
            for version in versions {
                if current != Some(version.id.as_str()) {
                    self.candidate(&version, drive, bytes, missing)?;
                }
            }
        }
        Ok(())
    }
}
