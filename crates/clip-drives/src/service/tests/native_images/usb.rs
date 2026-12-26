//! Remove an owned USB partition while preparing or collecting a native image.
use super::*;
use crate::root::copy_gate::Gate;
use crate::service::tests::native_usb;
use crate::sync_edge_tests::native_fs::GuestMount;
use little_clip_core::kernel_interface::{self, MountIdentity};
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

fn assert_no_staged_image(state: &Path) {
    let db = Store::existing(&state.join("drives.sqlite"), true).unwrap();
    assert!(
        db.ids(backup::IMAGE_STAGING_KIND, "", 2)
            .unwrap()
            .is_empty()
    );
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Boundary {
    UnmountRequest,
    UnmountDispatch,
    UnmountReply,
    ImageRead,
}

#[test]
#[ignore = "requires the isolated partition/authority guest and USB transport"]
fn native_image_usb_replug_before_unmount_keeps_returned_mount() {
    interrupt_image_preparation(Boundary::UnmountRequest);
}

#[test]
#[ignore = "requires the isolated partition/authority guest and USB transport"]
fn native_image_usb_replug_before_udisks_lookup_keeps_returned_mount() {
    interrupt_image_preparation(Boundary::UnmountDispatch);
}

#[test]
#[ignore = "requires the isolated partition/authority guest and USB transport"]
fn native_image_usb_replug_after_unmount_keeps_returned_mount() {
    interrupt_image_preparation(Boundary::UnmountReply);
}

#[test]
#[ignore = "requires the isolated partition/authority guest and USB transport"]
fn native_image_usb_replug_before_image_read_keeps_returned_mount() {
    interrupt_image_preparation(Boundary::ImageRead);
}

fn interrupt_image_preparation(boundary: Boundary) {
    let original = selected(&native_fs::guest_drive());
    let target = original.mount.as_deref().unwrap();
    let mount_id = || kernel_interface::unique_mount_id(&kernel_interface::pin(target, true)?);
    let old_id = mount_id().unwrap();
    let old_mount = MountIdentity::directory(target).unwrap();
    let filesystem = mounted_record(&original).filesystem;
    let temp = tempfile::tempdir().unwrap();
    let destination = temp.path().join("backups");
    let state = temp.path().join("state");
    let (entered, release, gate) = worker_gate();
    let mut authority = partition::Authority::default();
    if boundary == Boundary::ImageRead {
        let open = authority.open_image.clone();
        authority.open_image = Arc::new(move |drive, source| {
            gate();
            open(drive, source)
        });
    } else {
        let unmount = authority.unmount.clone();
        authority.unmount = Arc::new(move |drive| match boundary {
            Boundary::UnmountRequest => {
                gate();
                unmount(drive)
            }
            Boundary::UnmountDispatch => {
                let command = partition::filesystem_request(drive, "unmount", None)?;
                let child = command.build_command();
                assert!(
                    child
                        .get_args()
                        .any(|arg| Path::new(arg).starts_with("/dev/disk/by-diskseq")),
                    "Fixture must advertise a disk-sequence link"
                );
                assert!(child.get_args().any(|arg| arg == "--no-user-interaction"));
                gate();
                partition::run_filesystem_request(command, "unmount")
            }
            Boundary::UnmountReply => {
                unmount(drive)?;
                gate();
                Ok(())
            }
            Boundary::ImageRead => unreachable!(),
        });
        authority.open_image =
            Arc::new(|_, _| panic!("Unmount interruption admitted an image read"));
    }
    let service = Service::start_with_authority(
        DriveConfig {
            backup_directory: Some(destination.clone()),
            ..Default::default()
        },
        state.clone(),
        Arc::new(discovery::discover),
        None,
        Arc::new(authority),
        publication::Publication::default(),
    )
    .unwrap();
    let request = |restore_mounted| DriveRequest::Backup {
        drive: original.id.clone(),
        kind: BackupKind::Image,
        restore_mounted,
    };
    let operation = accept(&service, request(true));
    entered.recv_timeout(Duration::from_secs(12)).unwrap();
    let held = wait_operation(&service, &operation, |_| true);
    let phase = if boundary == Boundary::ImageRead {
        PartitionPhase::OpeningImage
    } else {
        PartitionPhase::Unmounting
    };
    assert_eq!(held.partition.unwrap().phase, phase);
    assert_eq!(held.bytes, 0);
    assert_eq!(
        selected(&original).mount.is_some(),
        matches!(
            boundary,
            Boundary::UnmountRequest | Boundary::UnmountDispatch
        )
    );

    eprintln!("Native USB image preparation paused at {boundary:?}");
    native_usb::unplug();
    if mount_id().ok() == Some(old_id) {
        native_usb::detach(old_mount);
    }
    let returned = returned_partition(&original, &native_usb::replug());
    let returned_mount = GuestMount::start(
        CommandRequest::new("/usr/bin/mount")
            .args(["--internal-only", "-t", &filesystem])
            .arg(&returned.device),
        target,
    );
    let replacement = mount_id().unwrap();
    assert_ne!(replacement, old_id);
    assert_eq!(selected(&returned).mount.as_deref(), Some(target));
    eprintln!(
        "USB image preparation held at {boundary:?}; returned on {} (original {})",
        returned.device.display(),
        original.device.display()
    );
    assert_unfinished(&service, &operation);
    release.send(()).unwrap();

    let failed = wait_operation(&service, &operation, |op| op.finished.is_some());
    eprintln!(
        "USB image preparation settled at {boundary:?}: {}",
        failed.message
    );
    assert_eq!(failed.state, "failed", "{failed:?}");
    assert!(failed.backup_publication.is_none());
    assert_eq!(failed.bytes, 0);
    assert!(status(&service).backups.is_empty());
    assert_no_staged_image(&state);
    assert_eq!(mount_id().unwrap(), replacement);
    assert_eq!(selected(&returned).mount.as_deref(), Some(target));

    service.shutdown().unwrap();
    drop(returned_mount);
    let service = start_image_service(temp.path());
    let replayed = wait_operation(&service, &operation, |op| op.finished.is_some());
    assert_eq!(replayed.message, failed.message);
    let retry = finish(&service, request(false));
    let published = retry.backup_publication.unwrap();
    assert_eq!(
        fs::metadata(&published.path).unwrap().len(),
        returned.capacity
    );
    assert_eq!(
        digest(File::open(&published.path).unwrap()),
        digest(File::open(&returned.device).unwrap())
    );
    service.shutdown().unwrap();
}

#[test]
#[ignore = "requires the isolated partition/authority guest and USB transport"]
fn native_image_usb_replug_preserves_prior_backup() {
    interrupt_image_collection(PartitionPhase::CopyingImage);
}

#[test]
#[ignore = "requires the isolated partition/authority guest and USB transport"]
fn native_image_usb_replug_during_verification_preserves_prior_backup() {
    interrupt_image_collection(PartitionPhase::VerifyingImage);
}

fn interrupt_image_collection(phase: PartitionPhase) {
    let original = selected(&native_fs::guest_drive());
    fs::write(
        original.mount.as_ref().unwrap().join("image-original.txt"),
        b"original USB content",
    )
    .unwrap();
    let temp = match std::env::var_os("LITTLE_CLIP_DRIVE_TEST_BACKUP_DIR") {
        Some(directory) => tempfile::tempdir_in(directory).unwrap(),
        None => tempfile::tempdir().unwrap(),
    };
    let state = temp.path().join("state");
    let service = start_image_service(temp.path());
    let request = |restore_mounted| DriveRequest::Backup {
        drive: original.id.clone(),
        kind: BackupKind::Image,
        restore_mounted,
    };
    let publication = finish(&service, request(false)).backup_publication.unwrap();
    (partition::Authority::default().mount)(&original, None).unwrap();
    let first = status(&service).backups.pop().unwrap();
    assert_eq!(first.id, publication.id);
    assert!(!first.incremental);
    let bucket = first.path.parent().unwrap();
    let pointer = bucket.join("current-image.json");
    let before = fs::read(&pointer).unwrap();
    assert_eq!(
        serde_json::from_slice::<DriveBackup>(&before).unwrap().id,
        first.id
    );

    let mounted_drive = selected(&original);
    wait_status(&service, |status| status.drives.contains(&mounted_drive));
    let mounted = mounted_drive.mount.unwrap();
    fs::write(
        mounted.join("changed-after-baseline.txt"),
        b"new USB content that belongs in the next authorized image",
    )
    .unwrap();
    let gate_key = if phase == PartitionPhase::VerifyingImage {
        "image-verification"
    } else {
        ""
    };
    let mut gate = Gate::arm(
        &Root::open(bucket).unwrap(),
        Path::new(gate_key),
        1024 * 1024,
    );
    let operation = accept(&service, request(true));
    let held = native_usb::checkpoint(&gate, &service, &operation);
    let mut boot_sector = [0_u8; 512];
    held.file.read_exact_at(&mut boot_sector, 0).unwrap();
    assert!(boot_sector.iter().any(|byte| *byte != 0));
    assert!(held.path.starts_with(bucket));
    assert!(held.written >= 1024 * 1024 && held.written < original.capacity);
    let running = wait_operation(&service, &operation, |_| true);
    assert_eq!(running.partition.as_ref().unwrap().phase, phase);
    assert!(running.backup_publication.is_none());
    assert!(running.bytes <= held.written, "{running:?}");
    if phase == PartitionPhase::CopyingImage {
        assert!(running.bytes > 0, "{running:?}");
    } else {
        assert_eq!(
            digest(held.file.try_clone().unwrap()),
            digest(File::open(&original.device).unwrap())
        );
    }
    assert!(selected(&original).mount.is_none());
    eprintln!(
        "USB partition image held at {phase:?} after {} input bytes",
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

    assert_no_staged_image(&state);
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

    service.shutdown().unwrap();
    let service = start_image_service(temp.path());
    let recovered = wait_operation(&service, &operation, |op| op.finished.is_some());
    assert_eq!(
        serde_json::to_value(recovered).unwrap(),
        serde_json::to_value(&failed).unwrap()
    );

    (partition::Authority::default().mount)(&returned, None).unwrap();
    let mounted_drive = selected(&returned);
    wait_status(&service, |status| status.drives.contains(&mounted_drive));
    let retry = finish(&service, request(true));
    assert_eq!(
        retry.partition.as_ref().unwrap().phase,
        PartitionPhase::MountRestored
    );
    let current: DriveBackup = serde_json::from_slice(&fs::read(pointer).unwrap()).unwrap();
    assert_eq!(current.id, retry.backup_publication.unwrap().id);
    assert_ne!(current.id, first.id);
    assert_eq!(
        current.incremental,
        Root::open(bucket).unwrap().is_btrfs().unwrap()
    );
    assert_ne!(current.sha256, first.sha256);
    assert_eq!(
        digest(File::open(&first.path).unwrap()),
        first.sha256.as_ref().unwrap().as_str()
    );
    if current.incremental {
        assert!(current.bytes_written < original.capacity / 8);
    }
    assert!(first.path.exists());
    let retained = wait_operation(&service, &operation, |op| op.finished.is_some());
    assert_eq!(
        serde_json::to_value(retained).unwrap(),
        serde_json::to_value(failed).unwrap()
    );
    service.shutdown().unwrap();
}
