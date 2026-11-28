//! Check one device's distinct Btrfs views through real daemon restart and remount.
use super::*;

const PENDING: &[u8] = b"local change queued while source is absent";

fn mount(device: &Path, root: &Path, subvolume: Option<u64>) -> GuestMount {
    let mut request =
        CommandRequest::new("/usr/bin/mount").args(["--internal-only", "-t", "btrfs"]);
    if let Some(id) = subvolume {
        request = request.arg("-o").arg(format!("subvolid={id}"));
    }
    GuestMount::start(request.arg(device), root)
}

fn current_subvolume(root: &Path) -> u64 {
    let reported = CommandRequest::new("/usr/bin/btrfs")
        .args(["inspect-internal", "rootid"])
        .arg(root)
        .run()
        .unwrap();
    assert!(reported.status.success(), "{}", reported.stderr_lossy());
    std::str::from_utf8(&reported.stdout)
        .unwrap()
        .trim()
        .parse()
        .unwrap()
}

fn start(registry: &Path, config: DriveConfig) -> Service {
    Service::start_with_inventory(
        DriveConfig {
            sync_interval_seconds: 3600,
            ..config
        },
        registry.to_owned(),
        Arc::new(discovery::discover),
    )
    .unwrap()
}

#[test]
#[ignore = "requires the disposable Btrfs source and private authority"]
fn btrfs_pair_rejects_an_alternate_tree_and_resumes_on_the_original() {
    exercise(false);
}

#[test]
#[ignore = "requires the Btrfs source guest and packaged RAM helper"]
fn btrfs_ram_edits_wait_for_the_original_subvolume() {
    exercise(true);
}

fn exercise(ram: bool) {
    let original = native_images::selected(&native_fs::guest_partition());
    let root = original.mount.as_ref().unwrap();
    let source = current_subvolume(root);
    assert_eq!(fs::read(root.join("view.txt")).unwrap(), b"selected tree");
    let temp = tempfile::tempdir().unwrap();
    let registry = temp.path().join("state");
    let ram_directory = temp.path().join("ram-base");
    fs::create_dir(&ram_directory).unwrap();
    let start = || {
        start(
            &registry,
            DriveConfig {
                ram_min_available: 0,
                ram_directory: ram_directory.clone(),
                ..Default::default()
            },
        )
    };
    let service = start();
    let pair = if ram {
        finish(
            &service,
            DriveRequest::CopyToRam {
                drive: original.id.clone(),
            },
        );
        status(&service).pairs.pop().unwrap()
    } else {
        enroll_pair(
            &service,
            &original.id,
            Path::new(""),
            &temp.path().join("mirror"),
        )
    };
    assert_eq!(pair.ram, ram);
    let local = &pair.local;
    assert_eq!(fs::read(local.join("view.txt")).unwrap(), b"selected tree");
    let expected = pair.portable_identity.clone().expect("new Btrfs binding");
    service.shutdown().unwrap();
    if std::env::var_os("LITTLE_CLIP_TEST_LEGACY_BTRFS_PAIR").is_some() {
        let db = Store::existing(&registry.join("drives.sqlite"), false).unwrap();
        let source = sync::fingerprints::Provenance::load(&db, &format!("{}:portable", pair.id))
            .unwrap()
            .expect("legacy identity proof");
        assert_eq!(source.enrolled_root(&pair), Some(&expected));
        let mut old = pair.clone();
        old.portable_identity = None;
        db.put("pair", &old.id, &old).unwrap();
    }

    partition::unmount(&original).unwrap();
    let alternate = mount(&original.device, root, None);
    assert_ne!(current_subvolume(root), source);
    assert_eq!(fs::read(root.join("view.txt")).unwrap(), b"default tree");
    let service = start();
    wait_contents(&local.join("view.txt"), b"selected tree");
    fs::write(local.join("queued.txt"), PENDING).unwrap();
    let result = completed(
        &service,
        DriveRequest::Sync {
            pair: pair.id.clone(),
        },
    );
    let blocked = status(&service);
    let local_tree = fs::read(local.join("view.txt"));
    let local_edit = fs::read(local.join("queued.txt"));
    service.shutdown().unwrap();
    assert_eq!(result.state, "failed", "{}", result.message);
    assert!(
        result
            .message
            .contains("Paired portable directory identity changed"),
        "{}",
        result.message
    );
    assert_eq!(blocked.pairs[0].last_success, pair.last_success);
    assert!(!root.join("queued.txt").exists());
    assert_eq!(fs::read(root.join("view.txt")).unwrap(), b"default tree");
    assert_eq!(local_tree.unwrap(), b"selected tree");
    assert_eq!(local_edit.unwrap(), PENDING);
    assert!(blocked.conflicts.is_empty());
    drop(alternate);

    let returned = temp.path().join("returned");
    fs::create_dir(&returned).unwrap();
    let returned_mount = mount(&original.device, &returned, Some(source));
    let service = start();
    wait_contents(&returned.join("queued.txt"), PENDING);
    assert_eq!(
        fs::read(returned.join("view.txt")).unwrap(),
        b"selected tree"
    );
    assert_eq!(fs::read(local.join("view.txt")).unwrap(), b"selected tree");
    let report = status(&service);
    assert_eq!(report.pairs[0].portable_identity.as_ref(), Some(&expected));
    assert!(report.conflicts.is_empty());
    service.shutdown().unwrap();
    drop(returned_mount);
}

#[test]
#[ignore = "requires two native Btrfs views of the disposable guest partition"]
fn staging_receipt_survives_sync_of_another_subvolume() {
    let drive = native_images::selected(&native_fs::guest_partition());
    let mountpoint = drive.mount.as_ref().unwrap();
    let source = current_subvolume(mountpoint);
    let temp = tempfile::tempdir().unwrap();
    let registry = temp.path().join("state");
    let start = || start(&registry, DriveConfig::default());
    let service = start();
    let pair = enroll_pair(
        &service,
        &drive.id,
        Path::new(""),
        &temp.path().join("first"),
    );
    service.shutdown().unwrap();

    let db = Store::existing(&registry.join("drives.sqlite"), false).unwrap();
    let (receipt, stage) = sync::interrupt_portable_copy(
        &db,
        &pair,
        &Root::open(mountpoint).unwrap(),
        &Root::open(&pair.local).unwrap(),
        Path::new("view.txt"),
        4,
    );
    let mut row: serde_json::Value = db.get("sync-stage", &receipt).unwrap().unwrap();
    let expected_filesystem = pair
        .portable_identity
        .as_ref()
        .unwrap()
        .filesystem
        .to_string();
    assert_eq!(row["portable_filesystem"], expected_filesystem);
    let version: u32 =
        db.0.query_row("SELECT value FROM version", [], |row| row.get(0))
            .unwrap();
    assert!(
        version >= 5,
        "Scoped staging requires registry version 5 or newer"
    );
    if std::env::var_os("LITTLE_CLIP_TEST_LEGACY_BTRFS_STAGE").is_some() {
        row.as_object_mut().unwrap().remove("portable_filesystem");
        row.as_object_mut().unwrap().remove("common_mutation");
        db.put("sync-stage", &receipt, &row).unwrap();
        db.0.execute("UPDATE version SET value=4 WHERE id=1", [])
            .unwrap();
    }
    let relative = stage.strip_prefix(mountpoint).unwrap();
    assert_eq!(fs::read(&stage).unwrap(), b"sele");
    partition::unmount(&drive).unwrap();

    let alternate = mount(&drive.device, mountpoint, None);
    let service = start();
    let other = enroll_pair(
        &service,
        &drive.id,
        Path::new(""),
        &temp.path().join("second"),
    );
    let other_tree = fs::read(other.local.join("view.txt"));
    let other_stage = other.local.join(relative).exists();
    service.shutdown().unwrap();
    let retained: Option<serde_json::Value> = db.get("sync-stage", &receipt).unwrap();
    drop(alternate);
    assert_eq!(other_tree.unwrap(), b"default tree");
    assert!(!other_stage);
    assert!(retained.is_some(), "other subvolume retired the receipt");

    let returned = temp.path().join("returned");
    fs::create_dir(&returned).unwrap();
    let returned_mount = mount(&drive.device, &returned, Some(source));
    let service = start();
    let operation = completed(
        &service,
        DriveRequest::Sync {
            pair: pair.id.clone(),
        },
    );
    let original_stage = returned.join(relative).exists();
    let local_stage = pair.local.join(relative).exists();
    service.shutdown().unwrap();
    drop(returned_mount);
    assert_eq!(operation.state, "complete", "{}", operation.message);
    assert!(!original_stage);
    assert!(!local_stage);
    assert!(
        db.get::<serde_json::Value>("sync-stage", &receipt)
            .unwrap()
            .is_none()
    );
}

#[test]
#[ignore = "requires two native Btrfs views of the disposable guest partition"]
fn secondary_btrfs_view_resumes_automatic_sync_without_primary_mount_change() {
    let drive = native_images::selected(&native_fs::guest_partition());
    let primary = drive.mount.as_ref().unwrap();
    let selected = current_subvolume(primary);
    let temp = tempfile::tempdir().unwrap();
    let registry = temp.path().join("state");
    let subtree = Path::new("paired-folder");
    fs::create_dir(primary.join(subtree)).unwrap();
    let service = start(&registry, DriveConfig::default());
    let pair = enroll_pair(&service, &drive.id, subtree, &temp.path().join("mirror"));
    service.shutdown().unwrap();

    partition::unmount(&drive).unwrap();
    let alternate = mount(&drive.device, primary, None);
    fs::create_dir(primary.join(subtree)).unwrap();
    let primary_read_only = std::env::var_os("LITTLE_CLIP_TEST_READ_ONLY_BTRFS_PRIMARY").is_some();
    if primary_read_only {
        let remount = CommandRequest::new("/usr/bin/mount")
            .args(["--internal-only", "-o", "remount,bind,ro"])
            .arg(primary)
            .run()
            .unwrap();
        assert!(remount.status.success(), "{}", remount.stderr_lossy());
        assert!(
            crate::mounts::inventory()
                .unwrap()
                .iter()
                .any(|view| { view.target == *primary && view.read_only && !view.super_read_only })
        );
    }
    let device = drive.device.clone();
    let advertised = primary.clone();
    let inventory = Arc::new(move || {
        let mut drives = discovery::discover()?;
        // lsblk is free to choose either view as its primary. Keep that view
        // stable here so the daemon must notice secondary mount changes itself.
        for candidate in &mut drives {
            if candidate.device == device {
                candidate.mount = Some(advertised.clone());
                candidate.read_only = primary_read_only;
            }
        }
        Ok(drives)
    });
    let service = Service::start_with_inventory(
        DriveConfig {
            sync_interval_seconds: 3600,
            ..Default::default()
        },
        registry,
        inventory,
    )
    .unwrap();
    let edit = pair.local.join("queued.txt");
    fs::write(edit, PENDING).unwrap();
    let request = DriveRequest::Sync {
        pair: pair.id.clone(),
    };
    let before = completed(&service, request);
    assert_eq!(before.state, "failed", "{}", before.message);
    let returned_path = temp.path().join("returned");
    fs::create_dir(&returned_path).unwrap();
    // Allow the failed startup checks to settle before the secondary attach.
    std::thread::sleep(Duration::from_secs(1));
    let returned = mount(&drive.device, &returned_path, Some(selected));
    let started = Instant::now();
    let copied = loop {
        if fs::read(returned_path.join(subtree).join("queued.txt"))
            .is_ok_and(|data| data == PENDING)
        {
            break true;
        }
        if started.elapsed() >= Duration::from_secs(12) {
            break false;
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    let report = status(&service);
    let observed = report.drives.iter().find(|d| d.id == drive.id).unwrap();
    let untouched = !primary.join(subtree).join("queued.txt").exists()
        && fs::read(primary.join("view.txt")).unwrap() == b"default tree";
    service.shutdown().unwrap();
    drop(returned);
    drop(alternate);
    assert_eq!(observed.mount.as_ref(), Some(primary));
    assert_eq!(observed.read_only, primary_read_only);
    assert_eq!(observed.block_read_only, Some(false));
    assert!(untouched);
    assert!(
        copied,
        "enrolled secondary view did not resume automatic sync: {}",
        report.pairs[0].status
    );
}
