//! Remove an authorized source during an actual partition image read.
use super::*;
use crate::root::copy_gate::Gate;
use crate::service::tests::native_usb;
use std::os::unix::fs::FileExt;

fn returned_partition(original: &Drive, returned_disk: &Path) -> Drive {
    let started = Instant::now();
    loop {
        if let Ok(drive) = discovery::select(discovery::discover().unwrap(), &original.id) {
            assert_eq!(drive.evidence, original.evidence);
            assert_eq!(drive.part_uuid, original.part_uuid);
            assert_eq!(drive.filesystem_uuid, original.filesystem_uuid);
            let sysfs = Path::new("/sys/class/block").join(drive.device.file_name().unwrap());
            let partition = fs::canonicalize(sysfs).unwrap();
            assert_eq!(
                partition.parent().unwrap().file_name(),
                returned_disk.file_name()
            );
            assert!(drive.mount.is_none());
            assert!(drive.disk_sequence.is_some_and(|sequence| sequence != 0));
            assert_ne!(drive.disk_sequence, original.disk_sequence);
            return drive;
        }
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "Reinserted USB partition was not discovered with its original UUID"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
#[ignore = "requires the isolated partition/authority guest and USB transport"]
fn native_image_usb_replug_preserves_prior_backup() {
    let original = selected(&native_fs::guest_drive());
    fs::write(
        original.mount.as_ref().unwrap().join("image-original.txt"),
        b"original USB content",
    )
    .unwrap();
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join("state");
    let service = Service::start_with_inventory(
        DriveConfig {
            backup_directory: Some(temp.path().join("backups")),
            ..Default::default()
        },
        state.clone(),
        Arc::new(discovery::discover),
    )
    .unwrap();
    let request = || DriveRequest::Backup {
        drive: original.id.clone(),
        kind: BackupKind::Image,
        restore_mounted: true,
    };
    let publication = finish(&service, request()).backup_publication.unwrap();
    let first = status(&service).backups.pop().unwrap();
    assert_eq!(first.id, publication.id);
    let bucket = first.path.parent().unwrap();
    let pointer = bucket.join("current-image.json");
    let before = fs::read(&pointer).unwrap();
    assert_eq!(
        serde_json::from_slice::<DriveBackup>(&before).unwrap().id,
        first.id
    );

    let mounted = selected(&original).mount.unwrap();
    fs::write(
        mounted.join("changed-after-baseline.txt"),
        b"new USB content that belongs in the next authorized image",
    )
    .unwrap();
    let mut gate = Gate::arm(&Root::open(bucket).unwrap(), Path::new(""), 1024 * 1024);
    let operation = accept(&service, request());
    let held = native_usb::checkpoint(&gate, &service, &operation);
    let mut boot_sector = [0_u8; 512];
    held.file.read_exact_at(&mut boot_sector, 0).unwrap();
    assert!(boot_sector.iter().any(|byte| *byte != 0));
    assert!(held.path.starts_with(bucket));
    assert!(held.written >= 1024 * 1024 && held.written < original.capacity);
    let running = wait_operation(&service, &operation, |_| true);
    assert_eq!(
        running.partition.unwrap().phase,
        PartitionPhase::CopyingImage
    );
    assert!(running.backup_publication.is_none());
    assert!(selected(&original).mount.is_none());
    eprintln!(
        "USB partition image held after {} input bytes",
        held.written
    );

    native_usb::unplug();
    let returned = returned_partition(&original, &native_usb::replug());
    assert_unfinished(&service, &operation);
    gate.release();
    let failed = wait_operation(&service, &operation, |op| op.finished.is_some());
    assert_eq!(failed.state, "failed", "{}", failed.message);
    assert!(failed.backup_publication.is_none());
    let partition = failed.partition.as_ref().unwrap();
    assert_eq!(partition.phase, PartitionPhase::MountRestoreFailed);
    assert!(partition.unmounted_by_job);
    assert!(partition.restore_error.is_some());
    assert!(partition.completed_backup.is_none());
    assert!(selected(&returned).mount.is_none());
    eprintln!(
        "USB partition image refused after replug: {}",
        failed.message
    );

    let db = Store::existing(&state.join("drives.sqlite"), true).unwrap();
    assert!(
        db.ids(backup::IMAGE_STAGING_KIND, "", 2)
            .unwrap()
            .is_empty()
    );
    assert!(!held.path.exists());
    assert_eq!(fs::read(&pointer).unwrap(), before);
    let backups = status(&service).backups;
    assert_eq!(backups.len(), 1);
    assert_eq!(backups[0].id, first.id);
    assert_eq!(
        digest(File::open(&first.path).unwrap()),
        first.sha256.as_ref().unwrap().as_str()
    );
    assert_eq!(
        digest(File::open(first.manifest.as_ref().unwrap()).unwrap()),
        first.manifest_sha256.as_ref().unwrap().as_str()
    );

    (partition::Authority::default().mount)(&returned).unwrap();
    let retry = finish(&service, request());
    assert_eq!(
        retry.partition.as_ref().unwrap().phase,
        PartitionPhase::MountRestored
    );
    let current: DriveBackup = serde_json::from_slice(&fs::read(pointer).unwrap()).unwrap();
    assert_eq!(current.id, retry.backup_publication.unwrap().id);
    assert_ne!(current.id, first.id);
    assert_ne!(current.sha256, first.sha256);
    assert!(first.path.exists());
    let retained = wait_operation(&service, &operation, |op| op.finished.is_some());
    assert_eq!(
        serde_json::to_value(retained).unwrap(),
        serde_json::to_value(failed).unwrap()
    );
    service.shutdown().unwrap();
}
