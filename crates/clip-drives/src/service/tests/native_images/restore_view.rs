//! Private UDisks runs exercise actual remount driver choices and path options.
use super::*;
use little_clip_core::process::CommandRequest;

const MARKER: &str = "OriginalView.txt";
const PAYLOAD: &[u8] = b"the original partition view";

fn image(drive: &Drive) -> DriveOperation {
    let temp = tempfile::tempdir().unwrap();
    let path = drive.mount.as_ref().unwrap();
    fs::write(path.join(MARKER), PAYLOAD).unwrap();
    let service = start_image_service(temp.path());
    let operation = completed(
        &service,
        DriveRequest::Backup {
            drive: drive.id.clone(),
            kind: BackupKind::Image,
            restore_mounted: true,
        },
    );
    let backup = status(&service).backups.pop().unwrap();
    assert_eq!(operation.backup_publication.as_ref().unwrap().id, backup.id);
    assert_eq!(
        digest(File::open(&backup.path).unwrap()),
        backup.sha256.as_ref().unwrap().as_str()
    );
    service.shutdown().unwrap();
    operation
}

#[test]
#[ignore = "requires private UDisks and a native partition fixture"]
fn native_restore_keeps_driver_and_ntfs3_case_lookup() {
    let native = native_fs::guest_partition();
    let source = selected(&native);
    let options = if native.filesystem == "ntfs3" {
        partition::unmount(&source).unwrap();
        Some(native_fs::GuestMount::start(
            CommandRequest::new("/usr/bin/mount")
                .args(["--internal-only", "-t", "ntfs3", "-o", "nocase"])
                .arg(&source.device),
            source.mount.as_ref().unwrap(),
        ))
    } else {
        None
    };
    let original = selected(&native);
    let before = mounted_record(&original);
    assert_eq!(before.filesystem, native.filesystem);
    let operation = image(&original);
    let restored = selected(&original);
    let after = mounted_record(&restored);
    assert_eq!(after.root, before.root);
    let preparation = operation.partition.as_ref().unwrap();
    if before.filesystem == "exfat" && after.filesystem == "fuseblk" {
        assert_substitution(&operation, "exfat");
    } else {
        assert_eq!(after.filesystem, before.filesystem);
        assert_eq!(
            preparation.phase,
            PartitionPhase::MountRestored,
            "{}",
            operation.message
        );
        assert_eq!(operation.state, "complete");
        assert!(preparation.restore_error.is_none());
    }
    let view = restored.mount.unwrap();
    assert_eq!(fs::read(view.join(MARKER)).unwrap(), PAYLOAD);
    if options.is_some() {
        assert_eq!(
            fs::read(view.join(MARKER.to_ascii_lowercase())).unwrap(),
            PAYLOAD
        );
        assert!(
            after
                .super_options
                .split(|byte| *byte == b',')
                .any(|opt| opt == b"nocase")
        );
    }
}

#[test]
#[ignore = "requires private UDisks, kernel ntfs and the installed ntfs-3g mount helper"]
fn native_mount_helper_substitution_is_reported_with_completed_image() {
    let original = selected(&native_fs::guest_partition());
    assert_eq!(mounted_record(&original).filesystem, "ntfs");
    assert!(Path::new("/usr/bin/mount.ntfs").is_symlink());
    let operation = image(&original);
    assert_substitution(&operation, "ntfs");
    let restored = selected(&original);
    assert_eq!(mounted_record(&restored).filesystem, "fuseblk");
    assert_eq!(
        fs::read(restored.mount.unwrap().join(MARKER)).unwrap(),
        PAYLOAD
    );
}

fn assert_substitution(operation: &DriveOperation, expected: &str) {
    assert_eq!(
        operation.state, "complete_with_warning",
        "{}",
        operation.message
    );
    let preparation = operation.partition.as_ref().unwrap();
    assert_eq!(preparation.phase, PartitionPhase::MountRestoreFailed);
    let publication = operation.backup_publication.as_ref().unwrap();
    assert_eq!(preparation.completed_backup.as_ref(), Some(&publication.id));
    let diagnostic = preparation.restore_error.as_ref().unwrap();
    assert!(
        diagnostic.contains(&format!("Expected {expected} ")),
        "{diagnostic}"
    );
    assert!(diagnostic.contains("Found fuseblk "), "{diagnostic}");
}

#[test]
#[ignore = "requires private UDisks and the Btrfs source fixture"]
fn native_btrfs_backup_restores_the_selected_subvolume() {
    let original = selected(&native_fs::guest_partition());
    let before = mounted_record(&original);
    assert_eq!(before.filesystem, "btrfs");
    assert_eq!(before.root, Path::new("/selected,portable"));
    assert_eq!(
        fs::read(original.mount.as_ref().unwrap().join("view.txt")).unwrap(),
        b"selected tree"
    );
    let operation = image(&original);
    assert_eq!(operation.state, "complete", "{}", operation.message);
    let preparation = operation.partition.as_ref().unwrap();
    assert_eq!(preparation.phase, PartitionPhase::MountRestored);
    assert!(preparation.restore_error.is_none());
    assert_btrfs_view(&original, &before);

    let temp = tempfile::tempdir().unwrap();
    let service = start_image_service(temp.path());
    let operation = finish(&service, read_only::request(&original.id));
    let partition = operation.partition.unwrap();
    assert_eq!(partition.phase, PartitionPhase::MountRestored);
    assert!(partition.collection_mount.is_some());
    let version = operation.backup_publication.unwrap();
    assert_eq!(
        fs::read(version.path.join("view.txt")).unwrap(),
        b"selected tree"
    );
    assert_eq!(fs::read(version.path.join(MARKER)).unwrap(), PAYLOAD);
    assert_btrfs_view(&original, &before);
    service.shutdown().unwrap();
}

fn assert_btrfs_view(original: &Drive, expected: &crate::mounts::Mount) {
    let drive = selected(original);
    assert!(!drive.read_only);
    let current = mounted_record(&drive);
    assert_eq!(current.filesystem, expected.filesystem);
    assert_eq!(current.root, expected.root);
    let selected = drive.mount.unwrap();
    assert_eq!(
        fs::read(selected.join("view.txt")).unwrap(),
        b"selected tree"
    );
    assert_eq!(fs::read(selected.join(MARKER)).unwrap(), PAYLOAD);
}
