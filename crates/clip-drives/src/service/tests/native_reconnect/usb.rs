//! Ordinary folder sync interrupted by removal of a disposable USB device.
use super::*;
use crate::root::copy_gate::Gate;
use crate::service::tests::native_usb::{checkpoint, detach, mount_returned, unplug};
use little_clip_core::kernel_interface::MountIdentity;
use std::ffi::OsString;

const INSTALLED: &[u8] = b"completed before removal";
const KEEP: &[u8] = b"missing media is not a deletion";

#[test]
#[ignore = "requires vm_usb_writeback.sh and the owned virtual USB transport"]
fn ordinary_sync_retains_partial_completion_and_reconciles_after_usb_return() {
    crate::require_disposable_guest();
    let device = std::env::var("LITTLE_CLIP_DRIVE_TEST_DEVICE").unwrap();
    let filesystem = std::env::var("LITTLE_CLIP_DRIVE_TEST_FILESYSTEM").unwrap();
    let drive = discovery::select(discovery::discover().unwrap(), &device).unwrap();
    let media = drive.mount.as_ref().unwrap();
    assert_eq!(media, Path::new("/work/media"));
    assert!(drive.removable);
    let temp = tempfile::tempdir().unwrap();
    let local = temp.path().join("local");
    let start = || {
        Service::start_with_inventory(
            DriveConfig {
                sync_interval_seconds: 3600,
                ..Default::default()
            },
            temp.path().join("state"),
            Arc::new(discovery::discover),
        )
        .unwrap()
    };
    fs::write(media.join("b-edit"), b"original").unwrap();
    fs::write(media.join("keep"), KEEP).unwrap();
    fs::write(media.join("z-report.txt"), b"baseline000").unwrap();
    let old_mount = MountIdentity::directory(media).unwrap();
    let service = start();
    let pair = enroll_pair(&service, &drive.id, Path::new(""), &local);
    finish(
        &service,
        DriveRequest::Pause {
            pair: pair.id.clone(),
            paused: true,
        },
    );
    finish(
        &service,
        DriveRequest::Deletions {
            pair: pair.id.clone(),
            enabled: true,
        },
    );
    let edit = vec![0x6b; 8 * 1024 * 1024];
    fs::write(local.join("a-installed"), INSTALLED).unwrap();
    fs::write(local.join("b-edit"), &edit).unwrap();
    let (failed, remainder) = interrupt(&service, &pair, media, edit.len() as u64);
    wait_status(&service, |report| {
        report.discovery_error.is_none() && report.drives.iter().all(|item| item.id != drive.id)
    });
    assert_eq!(fs::read(local.join("keep")).unwrap(), KEEP);
    assert_eq!(fs::read(local.join("b-edit")).unwrap(), edit);
    assert_eq!(status(&service).pairs[0].last_success, pair.last_success);
    replace_at_same_mtime(&local.join("z-report.txt"), b"local-side0");
    fs::write(local.join("offline-new"), b"created while disconnected").unwrap();
    finish(
        &service,
        DriveRequest::Pause {
            pair: pair.id.clone(),
            paused: false,
        },
    );
    service.shutdown().unwrap();
    detach(old_mount);

    let restarted = start();
    wait_status(&restarted, |report| report.discovery_error.is_none());
    let returned = mount_returned(&filesystem);
    let observed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        assert_eq!(fs::read(media.join("a-installed")).unwrap(), INSTALLED);
        assert_eq!(fs::read(media.join("b-edit")).unwrap(), b"original");
        assert_eq!(fs::read(media.join("keep")).unwrap(), KEEP);
        eprintln!(
            "USB_SYNC_STAGING_AFTER_RETURN={}",
            media.join(&remainder).exists()
        );
        returned.remount("remount,rw");
        verify_return(&restarted, &drive, &local, &edit, &remainder, &failed);
    }));
    restarted.shutdown().unwrap();
    drop(returned);
    observed.unwrap();
}

fn interrupt(
    service: &Service,
    pair: &SyncPair,
    media: &Path,
    edit_size: u64,
) -> (DriveOperation, OsString) {
    let root = Root::open(media).unwrap();
    let mut gate = Gate::arm(&root, Path::new("b-edit"), 1024 * 1024);
    let operation = accept(
        service,
        DriveRequest::Sync {
            pair: pair.id.clone(),
        },
    );
    let partial = checkpoint(&gate, service, &operation);
    assert!(partial.written > 0 && partial.written < edit_size);
    assert_eq!(partial.file.metadata().unwrap().len(), partial.written);
    eprintln!("USB_SYNC_PARTIAL_STAGING={}/{edit_size}", partial.written);
    let remainder = partial.path.file_name().unwrap().to_owned();
    drop(partial);
    assert_eq!(fs::read(media.join("a-installed")).unwrap(), INSTALLED);
    // This late change comes after the worker's scan and before removal.
    replace_at_same_mtime(&media.join("z-report.txt"), b"drive-side0");
    root.flush().unwrap();
    assert_unfinished(service, &operation);
    unplug();
    assert_unfinished(service, &operation);
    gate.release();
    let failed = wait_operation(service, &operation, |result| result.finished.is_some());
    assert_eq!(failed.state, "failed", "{}", failed.message);
    assert_eq!(
        failed.sync_completion,
        Some(SyncCompletion {
            installed: 1,
            removed: 0,
            bytes: INSTALLED.len() as u64,
            conflict: None,
        })
    );
    eprintln!("USB_SYNC_INTERRUPTED_RESULT={}", failed.message);
    (failed, remainder)
}

fn verify_return(
    service: &Service,
    drive: &Drive,
    local: &Path,
    edit: &[u8],
    remainder: &std::ffi::OsStr,
    failed: &DriveOperation,
) {
    let media = drive.mount.as_ref().unwrap();
    let merged = wait_status(service, |report| {
        report.conflicts.len() == 1
            && report.conflicts[0].complete
            && fs::read(media.join("offline-new"))
                .is_ok_and(|bytes| bytes == b"created while disconnected")
            && fs::read(media.join("b-edit")).is_ok_and(|bytes| bytes == edit)
    });
    let returned = merged
        .drives
        .iter()
        .find(|item| item.id == drive.id)
        .unwrap();
    assert_eq!(returned.evidence, drive.evidence);
    assert_ne!(
        returned.disk_sequence.unwrap(),
        drive.disk_sequence.unwrap()
    );
    assert!(merged.pairs[0].deletions && !merged.pairs[0].paused);
    let conflict = &merged.conflicts[0];
    assert_eq!(conflict.path, Path::new("z-report.txt"));
    assert_eq!(conflict.portable, Path::new("z-report.portable.txt"));
    assert_eq!(conflict.local, Path::new("z-report.local.txt"));
    for root in [local, media] {
        assert_eq!(fs::read(root.join("keep")).unwrap(), KEEP);
        assert_eq!(fs::read(root.join("a-installed")).unwrap(), INSTALLED);
        assert_eq!(
            fs::read(root.join(&conflict.portable)).unwrap(),
            b"drive-side0"
        );
        assert_eq!(
            fs::read(root.join(&conflict.local)).unwrap(),
            b"local-side0"
        );
        assert!(!root.join(remainder).exists());
    }
    let retained = wait_operation(service, &failed.id, |op| op.finished.is_some());
    assert_eq!(
        serde_json::to_value(retained).unwrap(),
        serde_json::to_value(failed).unwrap()
    );
    eprintln!("USB_SYNC_AUTOMATIC_RECONNECT=union and conflict preserved");
}

fn replace_at_same_mtime(path: &Path, bytes: &[u8]) {
    let before = fs::metadata(path).unwrap();
    assert_eq!(before.len(), bytes.len() as u64);
    let modified = before.modified().unwrap();
    fs::write(path, bytes).unwrap();
    File::open(path)
        .unwrap()
        .set_times(FileTimes::new().set_modified(modified))
        .unwrap();
    assert_eq!(fs::metadata(path).unwrap().modified().unwrap(), modified);
}
