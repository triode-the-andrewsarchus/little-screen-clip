//! Own unpublished image staging across both worker errors and daemon restarts.
use super::*;
use crate::{DriveRecovery, StorageIdentity};
use serde::{Deserialize, Serialize};
use std::{ffi::OsStr, os::unix::fs::MetadataExt};

pub(crate) const KIND: &str = "backup-image-staging";

#[derive(Deserialize, Serialize)]
struct Intent {
    drive: String,
    #[serde(with = "little_clip_core::path_serde")]
    path: PathBuf,
    parent: StorageIdentity,
    file: StorageIdentity,
    capacity: u64,
}

pub(super) struct Image<'a> {
    pub id: String,
    pub file: tempfile::NamedTempFile,
    // Keep the descriptor-relative temporary filename usable through publication.
    _pin: File,
    pub parent: &'a Root,
}

impl<'a> Image<'a> {
    pub fn allocate(job: BackupJob<'_>, parent: &'a Root, drive: &Drive) -> Result<Self> {
        cancelled(job.cancel)?;
        let id = uuid::Uuid::new_v4().to_string();
        let pin = parent.directory(Path::new(""), false)?;
        let mut file = tempfile::Builder::new()
            .prefix(&format!(".incomplete-image-{id}-"))
            .tempfile_in(anchor(&pin))?;
        file.as_file().sync_all()?;
        File::open(anchor(&pin))?.sync_all()?;
        let intent = Intent {
            drive: drive.id.clone(),
            path: parent.path.join(
                file.path()
                    .file_name()
                    .ok_or("Missing image staging name")?,
            ),
            parent: parent.storage_identity()?,
            file: StorageIdentity::pinned(file.as_file())?,
            capacity: drive.capacity,
        };
        let transaction = job.db.0.unchecked_transaction()?;
        remember_destination(
            job.db,
            parent.path.parent().ok_or("Missing backup destination")?,
        )?;
        job.db.put(KIND, &id, &intent)?;
        transaction.commit()?;
        file.disable_cleanup(true);
        Ok(Self {
            id,
            file,
            _pin: pin,
            parent,
        })
    }

    // Once publication owns the image the staging intent is absent and cleanup
    // leaves the prepared artifact alone. Ordinary errors still retire scratch.
    pub fn finish(self, db: &Store, result: Result<Backup>) -> Result<Backup> {
        let Err(error) = result else {
            return result;
        };
        let cleanup = run(
            db,
            &self.id,
            &AtomicBool::new(false),
            Some((self.parent, self.file.as_file())),
        );
        match cleanup {
            Ok(_) => Err(error),
            Err(cleanup) => {
                Err(format!("{error}. Partial image cleanup remains pending: {cleanup}").into())
            }
        }
    }
}

pub(super) fn handoff(db: &Store, backup: &Backup, staged: &Path) -> Result<()> {
    if let Some(intent) = db.get_bounded::<Intent>(KIND, &backup.id, 64 * 1024)? {
        if intent.path != staged || intent.drive != backup.drive {
            return Err("Image publication does not match its staging intent".into());
        }
        db.remove(KIND, &backup.id)?;
    }
    Ok(())
}

pub(super) fn recover(db: &Store, id: &str, cancel: &AtomicBool) -> Result<bool> {
    run(db, id, cancel, None)
}

fn run(db: &Store, id: &str, cancel: &AtomicBool, live: Option<(&Root, &File)>) -> Result<bool> {
    cancelled(cancel)?;
    let Some(intent) = db.get_bounded::<Intent>(KIND, id, 64 * 1024)? else {
        return Ok(false);
    };
    let mut artifact = intent.path.clone();
    let result = retire(db, id, &intent, cancel, live, &mut artifact);
    if let Err(error) = result {
        if !cancel.load(std::sync::atomic::Ordering::Acquire) {
            db.put(
                "recovery",
                id,
                &DriveRecovery {
                    id: id.into(),
                    drive: intent.drive,
                    cause: error.recovery_cause(),
                    artifact,
                    message: format!("Partial image retained. {error}"),
                },
            )?;
        }
        return Err(error);
    }
    Ok(true)
}

fn retire(
    db: &Store,
    id: &str,
    intent: &Intent,
    cancel: &AtomicBool,
    live: Option<(&Root, &File)>,
    artifact: &mut PathBuf,
) -> Result<()> {
    let protected: bool = db.0.query_row(
        "SELECT EXISTS(SELECT 1 FROM entities WHERE id=?1 AND kind IN ('backup','backup-publication'))",
        [id],
        |row| row.get(0),
    )?;
    if protected {
        return Err("A published or prepared image protects this staging artifact".into());
    }
    retire_file(intent, id, cancel, live, artifact)?;
    let transaction = db.0.unchecked_transaction()?;
    db.remove(KIND, id)?;
    db.remove("recovery", id)?;
    transaction.commit()?;
    Ok(())
}

fn retire_file(
    intent: &Intent,
    id: &str,
    cancel: &AtomicBool,
    live: Option<(&Root, &File)>,
    artifact: &mut PathBuf,
) -> Result<()> {
    let name = staging_name(&intent.path, id)?;
    let path = intent.path.parent().ok_or("Missing image staging parent")?;
    let reopened;
    let (parent, held) = if let Some((parent, held)) = live {
        (parent, Some(held))
    } else {
        reopened = Root::open(path)?;
        (&reopened, None)
    };
    parent.validate()?;
    if parent.path != path {
        return Err("Image staging parent changed".into());
    }
    let quarantine = format!(".retiring-incomplete-image-{id}");
    let quarantined = parent.metadata(Path::new(&quarantine))?.is_some();
    if quarantined {
        *artifact = parent.path.join(&quarantine);
    }
    if held.is_none() && parent.storage_identity()? != intent.parent {
        return Err("Image staging parent changed".into());
    }
    let next = (!quarantined).then_some(quarantine.as_ref());
    let name = artifact.file_name().unwrap_or(name);
    remove_owned(parent, intent, name, next, cancel, held)?;
    // Flush the parent even when both names were already absent after a crash.
    let pin = parent.directory(Path::new(""), false)?;
    File::open(anchor(&pin))?.sync_all()?;
    Ok(())
}

fn staging_name<'a>(path: &'a Path, id: &str) -> Result<&'a OsStr> {
    uuid::Uuid::parse_str(id).map_err(|_| "Invalid image staging identifier")?;
    path.file_name()
        .filter(|name| {
            name.as_encoded_bytes()
                .starts_with(format!(".incomplete-image-{id}-").as_bytes())
        })
        .ok_or_else(|| "Invalid private image staging path".into())
}

fn remove_owned(
    parent: &Root,
    intent: &Intent,
    name: &OsStr,
    quarantine: Option<&OsStr>,
    cancel: &AtomicBool,
    held: Option<&File>,
) -> Result<()> {
    let name = Path::new(name);
    if parent.metadata(name)?.is_none() {
        return Ok(());
    }
    let file = parent.input(name)?;
    let expected = file.metadata()?;
    attest_owner(intent, &file, &expected, held)?;
    let check = |path: &Path| recheck_owner(path, &expected, intent.capacity);
    match quarantine {
        Some(quarantine) => parent.remove_verified(name, cancel, Some(quarantine), check),
        None => {
            let (_pin, path) = parent.parent(name, false)?;
            cancelled(cancel)?;
            check(&path)?;
            fs::remove_file(path)?;
            Ok(())
        }
    }
}

fn attest_owner(
    intent: &Intent,
    file: &File,
    expected: &fs::Metadata,
    held: Option<&File>,
) -> Result<()> {
    if let Some(held) = held {
        let metadata = held.metadata()?;
        if (metadata.dev(), metadata.ino()) != (expected.dev(), expected.ino()) {
            return Err("Live image staging file changed".into());
        }
    } else if intent.file.birth.is_none() || StorageIdentity::pinned(file)? != intent.file {
        return Err("Image staging file identity could not be confirmed".into());
    }
    Ok(())
}

fn recheck_owner(path: &Path, expected: &fs::Metadata, capacity: u64) -> Result<()> {
    let metadata = kernel_interface::open_content(path, false)?.metadata()?;
    if (metadata.dev(), metadata.ino()) != (expected.dev(), expected.ino())
        || metadata.nlink() != 1
        || metadata.len() > capacity
    {
        return Err("Image staging file changed or acquired other links".into());
    }
    Ok(())
}
