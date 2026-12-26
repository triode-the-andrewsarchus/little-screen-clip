//! Confirm file collection effects independently of the final backup manifest.
use super::*;
use crate::{BackupStaging, DriveOperation};
use rusqlite::{Transaction, TransactionBehavior, params};
use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

pub(super) fn file_tree(
    parent: &Root,
    name: &OsStr,
    incremental: bool,
    prior: Option<&Backup>,
) -> Result<Root> {
    let pin = parent.directory(Path::new(""), false)?;
    match (incremental, prior) {
        (true, Some(prior)) => {
            let basis = snapshot_basis(parent, prior)?;
            command(
                &["subvolume", "snapshot"],
                &[(&basis, OsStr::new("")), (&pin, name)],
            )?;
        }
        (true, None) => command(&["subvolume", "create"], &[(&pin, name)])?,
        (false, _) => fs::create_dir(anchor(&pin).join(name))?,
    }
    // A Btrfs subvolume may have its own device number within the same mount.
    let staged = kernel_interface::pin(&anchor(&pin).join(name), false)?;
    if !staged.metadata()?.is_dir() {
        return Err("Backup staging directory was replaced".into());
    }
    Root::open(&anchor(&staged))
}

pub(super) fn snapshot_basis(parent: &Root, prior: &Backup) -> Result<File> {
    use std::os::unix::fs::MetadataExt;
    let name = prior
        .path
        .file_name()
        .ok_or("Missing prior file backup name")?;
    let pin = parent.pin_child(&parent.directory(Path::new(""), false)?, name)?;
    let metadata = pin.metadata()?;
    if !metadata.is_dir()
        || metadata.ino() != 256
        || prior.identity.as_ref() != Some(&crate::StorageIdentity::pinned(&pin)?)
    {
        return Err("Prior Btrfs file backup is missing or was replaced; its snapshot could not be verified".into());
    }
    let (request, fd) = CommandRequest::new("btrfs")
        .args(["property", "get", "-ts"])
        .timeout(Duration::from_secs(3))
        .max_output_bytes(8 * 1024)
        .own_process_group()
        .inherit_handle(&pin)?;
    let output = request
        .arg(format!("/proc/self/fd/{fd}"))
        .arg("ro")
        .run()
        .map_err(|error| error.to_string())?;
    if !output.status.success() || output.stdout_lossy().trim() != "ro=true" {
        return Err("Prior Btrfs file backup must be a read-only subvolume before it can be used as a snapshot source".into());
    }
    Ok(pin)
}

pub(super) struct Staging<'a> {
    job: BackupJob<'a>,
}

impl<'a> Staging<'a> {
    pub fn begin(job: BackupJob<'a>, id: &str, parent: &Root, target: &Root) -> Result<Self> {
        let staging = Self { job };
        let Some(operation) = job.operation else {
            return Ok(staging);
        };
        cancelled(job.cancel)?;
        let pin = parent.directory(Path::new(""), false)?;
        File::open(anchor(&pin))?.sync_all()?;
        target.validate()?;
        let stage = BackupStaging {
            id: id.into(),
            path: target.path.clone(),
            inventory_entries: None,
            inventory_complete: false,
            confirmed_files_and_links: 0,
            bytes_written: 0,
        };
        register(
            job.db,
            operation,
            parent.path.parent().ok_or("Missing backup destination")?,
            stage,
        )?;
        Ok(staging)
    }

    pub fn inventory(&self, coverage: &scan::Coverage) -> Result<()> {
        self.update(|_, stage| {
            stage.inventory_entries = Some(coverage.count);
            stage.inventory_complete = coverage.complete;
            Ok(())
        })
    }

    pub fn confirm(&self, entry: &scan::Entry, bytes: u64) -> Result<()> {
        // Collection has checked the output and flushed the inode and parent.
        // Use the same fingerprint encoding as synchronization and RAM export.
        self.update(|id, stage| {
            self.job.db.0.execute(
                "INSERT INTO backup_file_receipts VALUES (?1,?2,?3,?4)",
                params![
                    id,
                    entry.path.as_os_str().as_bytes(),
                    sync::signature(entry)?,
                    bytes
                ],
            )?;
            stage.confirmed_files_and_links += 1;
            stage.bytes_written += bytes;
            Ok(())
        })
    }

    fn update(&self, update: impl FnOnce(&str, &mut BackupStaging) -> Result<()>) -> Result<()> {
        let Some(id) = self.job.operation else {
            return Ok(());
        };
        self.job
            .db
            .update_operation(id, |operation| {
                let stage = operation
                    .backup_staging
                    .as_mut()
                    .filter(|_| operation.finished.is_none())
                    .ok_or("Missing active file backup staging record")?;
                update(id, stage)
            })?
            .ok_or_else(|| "Missing accepted file backup operation".into())
    }
}

fn register(db: &Store, id: &str, destination: &Path, stage: BackupStaging) -> Result<()> {
    let transaction = Transaction::new_unchecked(&db.0, TransactionBehavior::Immediate)?;
    remember_destination(db, destination)?;
    db.update_operation(id, |operation| {
        if operation.finished.is_some()
            || operation.backup_staging.is_some()
            || operation.backup_publication.is_some()
        {
            return Err("File backup operation already has a result or staging tree".into());
        }
        operation.backup_staging = Some(stage);
        Ok(())
    })?
    .ok_or("Missing accepted file backup operation")?;
    transaction.commit()?;
    Ok(())
}

pub(super) fn published(
    db: &Store,
    operation: &mut DriveOperation,
    staged: &Path,
    backup: &Backup,
) -> Result<()> {
    if let Some(stage) = &operation.backup_staging {
        if backup.kind != BackupKind::Files || stage.id != backup.id || stage.path != staged {
            return Err("Published backup differs from the recorded staging tree".into());
        }
        db.0.execute(
            "DELETE FROM backup_file_receipts WHERE operation=?1",
            [&operation.id],
        )?;
        operation.backup_staging = None;
    }
    Ok(())
}
