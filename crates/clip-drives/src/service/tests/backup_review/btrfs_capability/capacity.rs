use super::*;
use rustix::{fs::FallocateFlags, io::Errno};

const MIB: u64 = 1024 * 1024;

#[derive(Clone, Copy)]
enum Limit {
    Quota,
    AvailableSpace,
}

#[test]
#[ignore = "requires a disposable Btrfs filesystem and native source in the guest"]
fn btrfs_late_quota_failure_preserves_the_current_version() {
    check_late_failure(Limit::Quota);
}

#[test]
#[ignore = "requires a disposable Btrfs filesystem and native source in the guest"]
fn btrfs_late_space_failure_preserves_the_current_version() {
    check_late_failure(Limit::AvailableSpace);
}

fn check_late_failure(limit: Limit) {
    require_disposable_guest();
    let target = tempfile::tempdir_in(std::env::var_os(NATIVE_BTRFS).unwrap()).unwrap();
    let fixture = TestDrives::new(4096);
    let source = fixture.guest_source().unwrap();
    fixture.drives.lock().unwrap()[1].capacity = std::env::var("LITTLE_CLIP_DRIVE_TEST_CAPACITY")
        .unwrap()
        .parse()
        .unwrap();
    let path = source.path().join("large-file");
    let original = vec![0x35; 8 * MIB as usize];
    fs::write(&path, &original).unwrap();
    if matches!(limit, Limit::Quota) {
        btrfs(&["quota", "enable", "--simple"], target.path());
    }
    let service = fixture.start_authority(None, fixture.image_authority());
    let make_review = || preview(&service, BackupKind::Files, target.path());
    let first = finish(&service, start(&make_review(), false))
        .backup_publication
        .unwrap();
    let replacement = vec![0x6e; original.len()];
    fs::write(&path, &replacement).unwrap();

    let review = make_review();
    assert!(review.space.btrfs && review.space.available_bytes >= 64 * MIB);
    let bucket = Root::open(first.path.parent().unwrap()).unwrap();
    let mut gate = crate::root::copy_gate::Gate::backup_stage(&bucket, Path::new("large-file"), 1);
    let operation = accept(&service, start(&review, false));
    let checkpoint = gate.wait().unwrap();
    let stage_path = checkpoint.path.parent().unwrap();
    drop(checkpoint.file);
    let reservation = tempfile::NamedTempFile::new_in(target.path()).unwrap();
    let diagnostic = match limit {
        Limit::Quota => {
            btrfs(&["qgroup", "limit", "-e", "1m"], stage_path);
            "Disk quota exceeded"
        }
        Limit::AvailableSpace => {
            consume_available_extents(reservation.as_file());
            "No space left on device"
        }
    };
    gate.release();

    let operation = wait_operation(&service, &operation, |op| op.finished.is_some());
    assert_eq!(operation.state, "failed", "{}", operation.message);
    assert!(
        operation.message.contains(diagnostic),
        "{}",
        operation.message
    );
    assert!(operation.backup_publication.is_none());
    let stage = operation.backup_staging.unwrap();
    assert_eq!(stage.path, stage_path);
    assert_eq!(stage.confirmed_files_and_links, 0);
    assert_eq!(stage.bytes_written, 0);
    let db = Store::existing(&fixture.temp.path().join("state/drives.sqlite"), true).unwrap();
    assert!(db.ids("backup-publication", "", 2).unwrap().is_empty());
    assert_eq!(status(&service).backups.len(), 1);
    let current = backup::current_version(&db, &review.drive.id, BackupKind::Files)
        .unwrap()
        .unwrap();
    assert_eq!(current.id, first.id);
    let reference: DriveBackup =
        serde_json::from_slice(&fs::read(bucket.path.join("current-files.json")).unwrap()).unwrap();
    assert_eq!(reference.id, first.id);
    assert_eq!(fs::read(first.path.join("large-file")).unwrap(), original);

    drop(reservation);
    if matches!(limit, Limit::Quota) {
        btrfs(&["quota", "disable"], target.path());
    }
    btrfs(&["filesystem", "sync"], target.path());
    let retry = finish(&service, start(&make_review(), false))
        .backup_publication
        .unwrap();
    assert_eq!(
        fs::read(retry.path.join("large-file")).unwrap(),
        replacement
    );
    assert_eq!(fs::read(first.path.join("large-file")).unwrap(), original);
    service.shutdown().unwrap();
    for item in [stage.path, first.path, retry.path] {
        btrfs(&["subvolume", "delete"], &item);
    }
}

fn consume_available_extents(reservation: &File) {
    let mut offset = 0;
    for chunk in [32 * MIB, MIB, 256 * 1024] {
        loop {
            assert!(offset < 1024 * MIB, "Expected the bounded fixture to fill");
            match rustix::fs::fallocate(reservation, FallocateFlags::empty(), offset, chunk) {
                Ok(()) => offset += chunk,
                Err(Errno::NOSPC) => break,
                Err(error) => panic!("Could not reserve guest extents: {error}"),
            }
        }
    }
    assert!(
        offset >= 64 * MIB,
        "The guest must have space before the late fault"
    );
}

fn btrfs(args: &[&str], path: &Path) {
    let output = CommandRequest::new("btrfs")
        .args(args.iter().copied())
        .arg(path)
        .timeout(Duration::from_secs(10))
        .run()
        .unwrap();
    assert!(output.status.success(), "{}", output.stderr_lossy());
}
