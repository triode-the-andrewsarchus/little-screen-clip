use super::*;
use little_clip_core::process::CommandRequest;
use sha2::{Digest, Sha256};
use std::os::unix::ffi::OsStrExt;

const WORKER_ROOT: &str = "LITTLE_CLIP_TEST_FILE_BACKUP_ROOT";
const WORKER_DESTINATION: &str = "LITTLE_CLIP_TEST_FILE_BACKUP_DESTINATION";
const OPERATION: &str = "interrupted-file-collection";
const FIRST: &[u8] = b"first verified file in the new collection";
const SECOND: &[u8] = b"next file";

#[test]
#[ignore = "internal subprocess exits during a daemon-owned file backup"]
fn staged_backup_exit_probe() {
    let base = PathBuf::from(std::env::var_os(WORKER_ROOT).unwrap());
    let mode = fs::read_to_string(base.join("owned-backup-fixture")).unwrap();
    assert!(matches!(mode.as_str(), "stop" | "receipt-fault"));
    let destination = PathBuf::from(std::env::var_os(WORKER_DESTINATION).unwrap());
    let db = Store::existing(&base.join("state/drives.sqlite"), false).unwrap();
    let source = Root::open(&base.join("large")).unwrap();
    let drive = fixture_drive(&source.path, "large");
    let result = backup::files(
        backup::BackupJob {
            db: &db,
            cancel: &AtomicBool::new(false),
            operation: Some(OPERATION),
        },
        &drive,
        &source,
        &Root::open(&destination).unwrap(),
        |_, _| {
            if mode == "stop"
                && db
                    .get::<DriveOperation>("operation", OPERATION)
                    .unwrap()
                    .unwrap()
                    .backup_staging
                    .is_some_and(|stage| stage.confirmed_files_and_links == 1)
            {
                std::process::exit(79);
            }
        },
    );
    assert_eq!(mode, "receipt-fault");
    let error = result.unwrap_err();
    assert!(
        error.to_string().contains("staging receipt fault"),
        "{error}"
    );
    std::process::exit(79);
}

#[test]
fn interrupted_file_backups_retain_confirmed_writes_and_keep_the_previous_version() {
    let native = std::env::var_os("LITTLE_CLIP_DRIVE_TEST_SOURCE_DIR").map(|path| {
        require_disposable_guest();
        tempfile::tempdir_in(path).unwrap()
    });
    for mode in ["stop", "receipt-fault"] {
        let fixture = TestDrives::new(4096);
        let base = fixture.temp.path();
        let source = base.join("large");
        let path = native.as_ref().map_or(base, |dir| dir.path()).join(mode);
        fs::create_dir(&path).unwrap();
        // Real FAT/NTFS destinations use the ordinary supported name. The
        // ordinary host filesystem also verifies the lossless path encoding.
        let name = std::ffi::OsStr::from_bytes(if native.is_some() { b"a" } else { b"a-\xff" });
        fs::remove_file(source.join("large-sparse")).unwrap();
        fs::write(source.join(name), b"prior version").unwrap();
        let service = fixture.start(None, Arc::new(|_| Err("unexpected unmount".into())));
        let review = preview(&service, BackupKind::Files, &path);
        let first = finish(&service, start(&review, false))
            .backup_publication
            .unwrap();
        service.shutdown().unwrap();
        fs::write(source.join(name), FIRST).unwrap();
        fs::write(source.join("b"), SECOND).unwrap();
        fs::write(base.join("owned-backup-fixture"), mode).unwrap();

        let db_path = base.join("state/drives.sqlite");
        let db = Store::existing(&db_path, false).unwrap();
        let operation = crate::service::admission::new_operation(
            OPERATION,
            &DriveRequest::Backup {
                drive: review.drive.id.clone(),
                kind: BackupKind::Files,
                restore_mounted: false,
            },
        );
        db.put("operation", OPERATION, &operation).unwrap();
        if mode == "receipt-fault" {
            db.0.execute_batch(
                "CREATE TRIGGER reject_second_receipt BEFORE INSERT ON backup_file_receipts
                 WHEN EXISTS(SELECT 1 FROM backup_file_receipts WHERE operation=NEW.operation)
                 BEGIN SELECT RAISE(ABORT, 'staging receipt fault'); END;",
            )
            .unwrap();
        }
        let mut command = CommandRequest::new(std::env::current_exe().unwrap())
            .args([
                "service::tests::backup_review::staging::staged_backup_exit_probe",
                "--exact",
                "--ignored",
                "--nocapture",
            ])
            .own_process_group()
            .die_with_parent()
            .build_command();
        let mut child = crate::test_child::Owned(
            command
                .env(WORKER_ROOT, base)
                .env(WORKER_DESTINATION, &path)
                .spawn()
                .unwrap(),
        );
        assert_eq!(child.wait(Duration::from_secs(20)).code(), Some(79));
        db.0.execute_batch("DROP TRIGGER IF EXISTS reject_second_receipt")
            .unwrap();

        // Restart with the backup destination unavailable. Recovery uses the
        // recorded effects and never needs to examine the staged directory.
        let offline = path.with_extension("offline");
        fs::rename(&path, &offline).unwrap();
        let service = fixture.start(None, Arc::new(|_| Err("unexpected unmount".into())));
        let interrupted = wait_operation(&service, OPERATION, |op| op.finished.is_some());
        assert_eq!(interrupted.state, "interrupted");
        assert!(interrupted.backup_publication.is_none());
        let stage = interrupted.backup_staging.unwrap();
        assert!(stage.path.starts_with(&path));
        assert_eq!(stage.inventory_entries, Some(2));
        assert!(stage.inventory_complete);
        assert_eq!(stage.confirmed_files_and_links, 1);
        assert_eq!(stage.bytes_written, FIRST.len() as u64);
        let receipt: (Vec<u8>, String, u64) =
            db.0.query_row(
                "SELECT path,fingerprint,bytes FROM backup_file_receipts WHERE operation=?1",
                [OPERATION],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(
            receipt,
            (
                name.as_bytes().to_vec(),
                format!("{:x}", Sha256::digest(FIRST)),
                FIRST.len() as u64,
            )
        );
        assert_eq!(
            backup::current_version(&db, &review.drive.id, BackupKind::Files)
                .unwrap()
                .unwrap()
                .id,
            first.id
        );
        assert_eq!(db.ids("backup", "", 2).unwrap().len(), 1);
        assert!(db.ids("backup-publication", "", 2).unwrap().is_empty());
        fs::rename(&offline, &path).unwrap();
        assert_eq!(fs::read(stage.path.join(name)).unwrap(), FIRST);
        assert_eq!(
            fs::read(stage.path.join("b")).ok().as_deref(),
            (mode == "receipt-fault").then_some(SECOND),
        );

        let retried = finish(
            &service,
            start(&preview(&service, BackupKind::Files, &path), false),
        );
        assert!(retried.backup_staging.is_none());
        let output = retried.backup_publication.unwrap();
        assert_eq!(fs::read(output.path.join(name)).unwrap(), FIRST);
        assert_eq!(fs::read(output.path.join("b")).unwrap(), SECOND);
        assert_eq!(fs::read(first.path.join(name)).unwrap(), b"prior version");
        let counts: (u64, u64) =
            db.0.query_row(
                "SELECT count(*), count(*) FILTER (WHERE operation=?1) FROM backup_file_receipts",
                [OPERATION],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(counts, (1, 1));
        service.shutdown().unwrap();
    }
}
