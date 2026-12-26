//! Drive records alone cannot distinguish two lifetimes of the same mount path.
use super::*;
use crate::service::tests::event_loss::Limit;
use little_clip_core::kernel_interface::MountLifetime;

const INVENTORY_ERROR: &str = "Controlled block and mount inventory read failure";

#[test]
#[ignore = "requires the native GPT guest and a private inotify limit"]
fn native_same_path_remount_triggers_sync_with_identical_drive_records() {
    let mut media = Media::new();
    let _file_events = Limit::set("max_user_instances", b"0");
    let folder = media.root.clone();
    let local = media.temp.path().join("local");
    fs::write(folder.join("preserved.txt"), b"common baseline").unwrap();

    let window = Arc::new(Mutex::new(false));
    let inventory_window = window.clone();
    let service = Service::start_with_inventory(
        DriveConfig {
            sync_interval_seconds: 3600,
            ..Default::default()
        },
        media.temp.path().join("state"),
        Arc::new(move || {
            let failed = inventory_window.lock().unwrap();
            if *failed {
                Err(INVENTORY_ERROR.into())
            } else {
                discovery::discover()
            }
        }),
    )
    .unwrap();

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let report = wait_status(&service, |report| report.discovery_error.is_none());
        let original = report
            .drives
            .iter()
            .find(|drive| drive.id == media.id)
            .unwrap();
        let pair = enroll_pair(&service, &media.id, Path::new(""), &local);
        finish(
            &service,
            DriveRequest::Deletions {
                pair: pair.id.clone(),
                enabled: true,
            },
        );
        assert_eq!(
            fs::read(local.join("preserved.txt")).unwrap(),
            b"common baseline"
        );
        let lifetime = |path: &Path| {
            let pin = little_clip_core::kernel_interface::pin_content_directory(path).unwrap();
            MountLifetime::capture(&pin).unwrap()
        };
        let previous = lifetime(&folder);
        {
            let _window = window.lock().unwrap();
            // The observer is unable to see the interval between the mounts.
            let unmounted = CommandRequest::new("/usr/bin/umount")
                .args(["--lazy", "--no-canonicalize"])
                .arg(&folder)
                .run()
                .unwrap();
            assert!(unmounted.status.success(), "{}", unmounted.stderr_lossy());
            drop(media.mounted.take());
            media.mount("first-mount");
            assert_eq!(media.root, folder);
            let returned = lifetime(&folder);
            assert_ne!(returned.unique_mount, previous.unique_mount);
            let current = discovery::select(discovery::discover().unwrap(), &media.id).unwrap();
            assert_eq!(&current, original);
            eprintln!(
                "REMOUNT_WITH_UNCHANGED_DRIVE={}->{}",
                previous.unique_mount, returned.unique_mount
            );
            fs::write(
                folder.join("portable-only.txt"),
                b"written on the returned drive",
            )
            .unwrap();
            fs::write(
                local.join("local-only.txt"),
                b"written while coverage was missing",
            )
            .unwrap();
        }

        let merged = wait_status(&service, |_| {
            fs::read(local.join("portable-only.txt"))
                .is_ok_and(|bytes| bytes == b"written on the returned drive")
                && fs::read(folder.join("local-only.txt"))
                    .is_ok_and(|bytes| bytes == b"written while coverage was missing")
        });
        assert_eq!(merged.pairs[0].id, pair.id);
        assert!(merged.pairs[0].deletions);
        assert_eq!(
            fs::read(folder.join("preserved.txt")).unwrap(),
            b"common baseline"
        );
        eprintln!("REMOUNT_AUTOMATIC_SYNC=complete");
        recover_inventory_failure(&service, &window, &folder, &local);
    }));
    service.shutdown().unwrap();
    result.unwrap();
}

fn recover_inventory_failure(service: &Service, fault: &Mutex<bool>, drive: &Path, local: &Path) {
    *fault.lock().unwrap() = true;
    let failed = wait_status(service, |report| {
        report.discovery_error.as_deref() == Some(INVENTORY_ERROR)
            && report.pairs[0].status == INVENTORY_ERROR
    });
    assert!(failed.drives.is_empty());
    assert_eq!(
        fs::read(local.join("preserved.txt")).unwrap(),
        b"common baseline"
    );
    assert_eq!(
        fs::read(drive.join("preserved.txt")).unwrap(),
        b"common baseline"
    );
    fs::write(local.join("while-failed-local"), b"keep local edit").unwrap();
    fs::write(drive.join("while-failed-portable"), b"keep portable edit").unwrap();
    assert!(!drive.join("while-failed-local").exists());
    assert!(!local.join("while-failed-portable").exists());

    *fault.lock().unwrap() = false;
    wait_status(service, |report| {
        report.discovery_error.is_none()
            && fs::read(drive.join("while-failed-local"))
                .is_ok_and(|bytes| bytes == b"keep local edit")
            && fs::read(local.join("while-failed-portable"))
                .is_ok_and(|bytes| bytes == b"keep portable edit")
    });
    eprintln!("MOUNT_INVENTORY_READ_RECOVERY=complete");
}
