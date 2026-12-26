//! Owned helper gates exercise actual mount command and shutdown lifetimes.
use super::*;

fn save_large_catalog(service: &Service) -> Catalog {
    finish(
        service,
        DriveRequest::Catalog {
            drive: "part:large".into(),
        },
    );
    status(service).catalogs.pop().unwrap()
}

fn mounted_catalog_fixture() -> (TestDrives, Service, String, PathBuf) {
    let fixture = TestDrives::new(0);
    let service = fixture.start_observed_reads(Arc::new(|| {}));
    let catalog = save_large_catalog(&service).id;
    finish(
        &service,
        DriveRequest::MountCatalog {
            catalog: catalog.clone(),
        },
    );
    let view = service.state.join("mounts").join(&catalog);
    (fixture, service, catalog, view)
}

#[test]
fn startup_catalog_cleanup_visits_saved_headers_beyond_status_pagination() {
    let fixture = TestDrives::new(0);
    let service = fixture.start_observed_reads(Arc::new(|| {}));
    let catalog = save_large_catalog(&service);
    service.shutdown().unwrap();
    let db = Store::existing(&service.state.join("drives.sqlite"), false).unwrap();
    let transaction = db.0.unchecked_transaction().unwrap();
    for number in 0..1101 {
        let mut row = catalog.clone();
        row.id = format!("older-{number:04}");
        db.put("catalog", &row.id, &row).unwrap();
    }
    let mut retained = catalog.clone();
    retained.id = "retained-after-page".into();
    retained.mount = Some(service.state.join("mounts").join(&retained.id));
    db.put("catalog", &retained.id, &retained).unwrap();
    db.put("catalog-mount", &retained.id, &1_u64).unwrap();
    // Newer rows put the retained boundary beyond the status window too.
    for number in 0..1101 {
        let mut row = catalog.clone();
        row.id = format!("newer-{number:04}");
        db.put("catalog", &row.id, &row).unwrap();
    }
    transaction.commit().unwrap();
    assert!(
        db.list::<Catalog>("catalog", 0, 1000)
            .unwrap()
            .iter()
            .all(|row| row.id != retained.id)
    );
    let service = fixture.start_observed_reads(Arc::new(|| {}));
    assert_configuration_responsive(&service);
    let started = Instant::now();
    while db
        .get::<Catalog>("catalog", &retained.id)
        .unwrap()
        .unwrap()
        .mount
        .is_some()
    {
        assert!(started.elapsed() < Duration::from_secs(25));
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        db.get::<u64>("catalog-mount", &retained.id)
            .unwrap()
            .is_none()
    );
    service.shutdown().unwrap();
}

#[test]
#[ignore = "requires a disposable guest and the current FUSE catalog helper"]
fn native_catalog_relocation_retains_registration_until_restored() {
    use crate::sync_edge_tests::native_fs::GuestMount;
    crate::require_disposable_guest();
    let (fixture, service, catalog, view) = mounted_catalog_fixture();
    let parent = view.parent().unwrap();
    let moved_parent = fixture.temp.path().join("relocated-catalogs");
    let moved = moved_parent.join(&catalog);
    let original = crate::mounts::catalog_mount(&view, &catalog)
        .unwrap()
        .unwrap();
    let db = Store::existing(&service.state.join("drives.sqlite"), false).unwrap();
    let unmount = DriveRequest::UnmountCatalog {
        catalog: catalog.clone(),
    };

    // Moving the containing directory leaves the same kernel mount attached.
    fs::rename(parent, &moved_parent).unwrap();
    fs::create_dir_all(&view).unwrap();
    let tested = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        failed(&service, unmount.clone(), "Catalog mount moved");
        assert!(fs::metadata(moved.join("large-sparse")).unwrap().is_file());

        let ordinary = fixture.temp.path().join("small");
        let _replacement = GuestMount::attach(&ordinary, &view);
        let replacement = kernel_interface::MountIdentity::directory(&view).unwrap();
        failed(&service, unmount.clone(), "Catalog mount moved");
        assert_eq!(
            kernel_interface::MountIdentity::directory(&view).unwrap(),
            replacement
        );
        assert_eq!(fs::read(view.join("edit")).unwrap(), b"initial");
        assert_eq!(
            crate::mounts::catalog_mount(&moved, &catalog)
                .unwrap()
                .unwrap()
                .id,
            original.id
        );
        assert!(policy::mounted_views(&db).unwrap().contains(&view));
        let relocated_root = Root::open(&moved).unwrap();
        assert!(policy::validate_view_target(&db, &relocated_root).is_err());
    }));
    fs::remove_dir_all(parent).unwrap();
    fs::rename(&moved_parent, parent).unwrap();
    finish(&service, unmount);
    assert_catalog_retired(&db, &view, &catalog);
    service.shutdown().unwrap();
    tested.unwrap();
}

#[test]
#[ignore = "requires owned FUSE RAM helper; suspends only its own mountpoint parent"]
fn stopped_catalog_mountpoint_keeps_controls_sync_and_actual_shutdown_owned() {
    let fixture = TestDrives::new(0);
    let service = fixture.start_observed_reads(Arc::new(|| {}));
    let local = fixture.pair(&service, "small", "");
    let catalog = save_large_catalog(&service);
    let (backing, id, mut native, view) = fixture.native_source("catalog-target");
    std::os::unix::fs::symlink(&view, service.state.join("mounts")).unwrap();
    let mut operation = None;
    let mut closing = None;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        native.with_suspended(|| {
            let accepted = accept(
                &service,
                DriveRequest::MountCatalog {
                    catalog: catalog.id.clone(),
                },
            );
            operation = Some(accepted.clone());
            let (tid, wait) = wait_fuse_request(|| worker_threads("drive-catalog"));
            eprintln!("CATALOG_TARGET_FUSE_BLOCKED tid={tid} wchan={wait}");
            assert_configuration_responsive(&service);
            fs::write(
                local.join("independent"),
                b"sync during catalog target preparation",
            )
            .unwrap();
            wait_contents(
                &fixture.temp.path().join("small/independent"),
                b"sync during catalog target preparation",
            );
            service
                .request(DriveRequest::Cancel {
                    operation: accepted.clone(),
                })
                .unwrap();
            assert_unfinished(&service, &accepted);
            closing = Some(shutdown_while_held(&service));
        });
    }));
    if let Some(closing) = closing {
        finish_held_shutdown(closing);
    }
    service.shutdown().unwrap();
    if result.is_ok() {
        let operation = wait_operation(&service, operation.as_ref().unwrap(), |op| {
            op.finished.is_some()
        });
        assert_eq!(operation.state, "cancelled", "{}", operation.message);
        let db = Store::existing(&service.state.join("drives.sqlite"), false).unwrap();
        assert!(
            db.get::<u64>("catalog-mount", &catalog.id)
                .unwrap()
                .is_none()
        );
        assert!(
            db.get::<Catalog>("catalog", &catalog.id)
                .unwrap()
                .unwrap()
                .mount
                .is_none()
        );
    }
    finish_native_fixture(backing, id, native, result);
}

#[test]
#[ignore = "internal owned process of retained_catalog_mount_commands_keep_controls_and_sync_live"]
fn catalog_control_owner_probe() {
    let control = PathBuf::from(std::env::var_os("LITTLE_CLIP_CATALOG_CONTROL_FIXTURE").unwrap());
    if std::env::var("LITTLE_CLIP_CATALOG_CONTROL_CASE").as_deref() == Ok("legacy") {
        verify_unproven_reservations(&control);
        return;
    }
    if std::env::var("LITTLE_CLIP_CATALOG_CONTROL_CASE").as_deref() == Ok("replacement") {
        verify_in_flight_target_replacement(&control);
        return;
    }
    for case in [
        "mount",
        "mount-shutdown",
        "mount-changed",
        "mount-publication",
        "unmount",
        "unmount-shutdown",
        "startup",
        "startup-shutdown",
        "startup-orphan",
    ] {
        run_case(&control, case);
    }
    verify_unmount_effects(&control);
    verify_interrupted_unmount(&control);
    verify_in_flight_parent_rename(&control);
}

#[test]
#[ignore = "requires /dev/fuse and the packaged catalog helper; owns all subprocesses and mounts"]
fn retained_catalog_mount_commands_keep_controls_and_sync_live() {
    run_catalog_control_probe("full");
}

#[test]
#[ignore = "requires owned FUSE mounts and the current catalog helper"]
fn catalog_unmount_reserves_its_target_through_actual_helper_exit() {
    run_catalog_control_probe("replacement");
}

#[test]
#[ignore = "requires owned FUSE mounts and the current catalog helper"]
fn catalog_unmount_refuses_unproven_reservations_until_external_cleanup() {
    run_catalog_control_probe("legacy");
}

fn run_catalog_control_probe(case: &str) {
    let temp = tempfile::tempdir().unwrap();
    let real_unmount = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|path| path.join("fusermount3"))
        .find(|path| path.is_file())
        .unwrap();
    let real_helper = std::env::var_os("LITTLE_CLIP_DRIVE_MOUNT_HELPER")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::current_exe()
                .unwrap()
                .parent()
                .unwrap()
                .parent()
                .unwrap()
                .join("clip-drive-mount")
        });
    let gate = "if [ \"$(cat \"$LITTLE_CLIP_CATALOG_CONTROL_FIXTURE/armed\" 2>/dev/null)\" = TAG ]; then\n printf ready > \"$LITTLE_CLIP_CATALOG_CONTROL_FIXTURE/entered\"\n while [ ! -f \"$LITTLE_CLIP_CATALOG_CONTROL_FIXTURE/release\" ]; do sleep 0.02; done\nfi\n";
    let unmount_effect = r#"if [ "$1" = -u ]; then
 outcome=$(cat "$LITTLE_CLIP_CATALOG_CONTROL_FIXTURE/unmount-outcome" 2>/dev/null)
 case "$outcome" in
  no-effect) exit 0 ;;
  lost-status) "$LITTLE_CLIP_CATALOG_REAL_UNMOUNT" "$@" || exit "$?"; exit 37 ;;
  hold-child-before|hold-child-after)
   if [ "$outcome" = hold-child-after ]; then "$LITTLE_CLIP_CATALOG_REAL_UNMOUNT" "$@" || exit "$?"; fi
   (
    printf ready > "$LITTLE_CLIP_CATALOG_CONTROL_FIXTURE/entered"
    count=0
    while [ ! -f "$LITTLE_CLIP_CATALOG_CONTROL_FIXTURE/release" ] && [ "$count" -lt 300 ]; do
     sleep 0.02
     count=$((count + 1))
    done
    if [ "$outcome" = hold-child-before ]; then "$LITTLE_CLIP_CATALOG_REAL_UNMOUNT" "$@" || exit "$?"; fi
   ) &
   wait "$!"
   exit 0 ;;
  hold-before|hold-after)
   if [ "$outcome" = hold-after ]; then "$LITTLE_CLIP_CATALOG_REAL_UNMOUNT" "$@" || exit "$?"; fi
   printf ready > "$LITTLE_CLIP_CATALOG_CONTROL_FIXTURE/entered"
   while [ ! -f "$LITTLE_CLIP_CATALOG_CONTROL_FIXTURE/release" ]; do sleep 0.02; done
   if [ "$outcome" = hold-after ]; then exit 0; fi ;;
 esac
fi
"#;
    for (file, tag, program) in [
        ("catalog-helper", "mount", "LITTLE_CLIP_CATALOG_REAL_HELPER"),
        ("fusermount3", "unmount", "LITTLE_CLIP_CATALOG_REAL_UNMOUNT"),
    ] {
        let path = temp.path().join(file);
        let effect = if tag == "unmount" { unmount_effect } else { "" };
        let admission = gate.replace("TAG", tag);
        let admission = if tag == "unmount" {
            format!("if [ \"$1\" = -u ]; then\n{admission}fi\n")
        } else {
            admission
        };
        fs::write(
            &path,
            format!("#!/bin/sh\n{admission}{effect}exec \"${program}\" \"$@\"\n"),
        )
        .unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let mut paths = vec![temp.path().to_path_buf()];
    paths.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
    let mut command = CommandRequest::new(std::env::current_exe().unwrap())
        .args([
            "service::tests::catalog_controls::catalog_control_owner_probe",
            "--exact",
            "--ignored",
            "--nocapture",
        ])
        .die_with_parent()
        .build_command();
    command
        .env("LITTLE_CLIP_CATALOG_CONTROL_CASE", case)
        .env("LITTLE_CLIP_CATALOG_CONTROL_FIXTURE", temp.path())
        .env("LITTLE_CLIP_CATALOG_REAL_HELPER", real_helper)
        .env("LITTLE_CLIP_CATALOG_REAL_UNMOUNT", real_unmount)
        .env(
            "LITTLE_CLIP_DRIVE_MOUNT_HELPER",
            temp.path().join("catalog-helper"),
        )
        .env("PATH", std::env::join_paths(paths).unwrap());
    let mut child = crate::test_child::Owned(command.spawn().unwrap());
    assert!(child.wait(Duration::from_secs(120)).success());
}

fn verify_unmount_effects(control: &Path) {
    let fixture = TestDrives::new(0);
    let _media = fixture.guest_source();
    let mut service = fixture.start_observed_reads(Arc::new(|| {}));
    let catalog = save_large_catalog(&service).id;
    let view = service.state.join("mounts").join(&catalog);
    let db = Store::existing(&service.state.join("drives.sqlite"), false).unwrap();
    let mount = DriveRequest::MountCatalog {
        catalog: catalog.clone(),
    };
    let unmount = DriveRequest::UnmountCatalog {
        catalog: catalog.clone(),
    };
    let outcome = control.join("unmount-outcome");
    finish(&service, mount.clone());
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        fs::write(&outcome, "no-effect").unwrap();
        failed(&service, unmount.clone(), "mount is still present");
        assert!(view.is_dir());
        assert!(
            crate::mounts::catalog_mount(&view, &catalog)
                .unwrap()
                .is_some()
        );
        assert!(policy::mounted_views(&db).unwrap().contains(&view));

        fs::write(&outcome, "lost-status").unwrap();
        finish(&service, unmount.clone());
        assert_catalog_retired(&db, &view, &catalog);
        fs::remove_file(&outcome).unwrap();

        finish(&service, mount);
        db.0.execute_batch("CREATE TRIGGER catalog_retirement_fault BEFORE DELETE ON entities WHEN OLD.kind='catalog-mount' BEGIN SELECT RAISE(ABORT,'owned catalog retirement fault'); END;").unwrap();
        failed(&service, unmount, "owned catalog retirement fault");
        assert!(
            crate::mounts::catalog_mount(&view, &catalog)
                .unwrap()
                .is_none()
        );
        assert!(policy::mounted_views(&db).unwrap().contains(&view));
        service.shutdown().unwrap();
        db.0.execute_batch("DROP TRIGGER catalog_retirement_fault")
            .unwrap();

        // Startup must retire the saved view without another native unmount.
        fs::remove_file(control.join("entered")).unwrap();
        fs::remove_file(control.join("release")).unwrap();
        fs::write(control.join("armed"), "unmount").unwrap();
        service = fixture.start_observed_reads(Arc::new(|| {}));
        wait_for_retirement(&db, &view);
        assert!(!control.join("entered").exists());
    }));
    let _ = fs::remove_file(&outcome);
    let _ = fs::remove_file(control.join("armed"));
    fs::write(control.join("release"), b"release").unwrap();
    service.shutdown().unwrap();
    if crate::mounts::catalog_mount(&view, &catalog)
        .unwrap()
        .is_some()
    {
        let cleanup =
            CommandRequest::new(std::env::var_os("LITTLE_CLIP_CATALOG_REAL_UNMOUNT").unwrap())
                .arg("-u")
                .arg(&view)
                .run()
                .unwrap();
        assert!(cleanup.status.success(), "{}", cleanup.stderr_lossy());
    }
    result.unwrap();
}

#[test]
#[ignore = "internal owned process stopped at the native catalog unmount boundary"]
fn catalog_unmount_crash_probe() {
    let state = PathBuf::from(std::env::var_os("LITTLE_CLIP_CATALOG_CRASH_STATE").unwrap());
    let catalog = std::env::var("LITTLE_CLIP_CATALOG_CRASH_ID").unwrap();
    let request = std::env::var("LITTLE_CLIP_CATALOG_CRASH_REQUEST").unwrap();
    let service =
        Service::start_with_inventory(DriveConfig::default(), state, Arc::new(|| Ok(Vec::new())))
            .unwrap();
    finish(
        &service,
        DriveRequest::MountCatalog {
            catalog: catalog.clone(),
        },
    );
    assert!(matches!(
        service.submit(uuid::Uuid::parse_str(&request).unwrap(), DriveRequest::UnmountCatalog { catalog }).unwrap(),
        DriveReply::Accepted(id) if id == request
    ));
    let operation = wait_operation(&service, &request, |op| op.finished.is_some());
    panic!(
        "Catalog crash probe reached completion before it was killed: {}",
        operation.message
    );
}

fn verify_interrupted_unmount(control: &Path) {
    use little_clip_core::drives::CatalogUnmount;

    let fixture = TestDrives::new(0);
    let _media = fixture.guest_source();
    let service = fixture.start_observed_reads(Arc::new(|| {}));
    let catalog = save_large_catalog(&service).id;
    let state = service.state.clone();
    service.shutdown().unwrap();

    let view = state.join("mounts").join(&catalog);
    let db = Store::existing(&state.join("drives.sqlite"), false).unwrap();
    let outcome = control.join("unmount-outcome");
    for (gate, removed) in [
        ("hold-before", false),
        ("hold-after", true),
        ("hold-child-before", false),
        ("hold-child-after", true),
    ] {
        let _ = fs::remove_file(control.join("release"));
        let _ = fs::remove_file(control.join("entered"));
        fs::write(&outcome, gate).unwrap();
        let request = uuid::Uuid::new_v4();
        let id = request.to_string();
        let child = CommandRequest::new(std::env::current_exe().unwrap())
            .args([
                "service::tests::catalog_controls::catalog_unmount_crash_probe",
                "--exact",
                "--ignored",
                "--nocapture",
            ])
            .die_with_parent()
            .build_command()
            .env("LITTLE_CLIP_CATALOG_CRASH_STATE", &state)
            .env("LITTLE_CLIP_CATALOG_CRASH_ID", &catalog)
            .env("LITTLE_CLIP_CATALOG_CRASH_REQUEST", &id)
            .spawn()
            .unwrap();
        let mut owner = crate::test_child::Owned(child);
        wait_contents(&control.join("entered"), b"ready");
        assert_eq!(
            crate::mounts::catalog_mount(&view, &catalog)
                .unwrap()
                .is_none(),
            removed
        );
        assert!(policy::mounted_views(&db).unwrap().contains(&view));
        let operation: DriveOperation = db.get("operation", &id).unwrap().unwrap();
        assert!(
            operation.finished.is_none()
                && matches!(
                    operation.catalog_unmount,
                    Some(CatalogUnmount::Pending { .. })
                )
        );
        owner.0.kill().unwrap();
        assert!(!owner.wait(Duration::from_secs(5)).success());
        if gate == "hold-before" {
            // Expire the catalog root's one-second FUSE metadata cache.
            std::thread::sleep(Duration::from_secs(2));
        }
        assert_eq!(
            crate::mounts::catalog_mount(&view, &catalog)
                .unwrap()
                .is_none(),
            removed
        );

        fs::remove_file(&outcome).unwrap();
        if removed {
            fs::remove_file(control.join("entered")).unwrap();
            fs::write(control.join("armed"), "unmount").unwrap();
        }
        let service = fixture.start_observed_reads(Arc::new(|| {}));
        let request = service
            .submit(
                request,
                DriveRequest::UnmountCatalog {
                    catalog: catalog.clone(),
                },
            )
            .unwrap();
        assert!(matches!(request, DriveReply::Accepted(replay) if replay == id));
        let result = wait_operation(&service, &id, |op| op.finished.is_some());
        assert_eq!(
            result.state,
            if removed { "complete" } else { "interrupted" },
            "{}",
            result.message
        );
        assert_eq!(
            matches!(result.catalog_unmount, Some(CatalogUnmount::Confirmed)),
            removed
        );
        if gate.starts_with("hold-child-") {
            assert_configuration_responsive(&service);
            assert!(
                db.get::<serde_json::Value>("catalog-target", &catalog)
                    .unwrap()
                    .is_some()
            );
            if removed {
                assert_eq!(fs::metadata(&view).unwrap().permissions().mode() & 0o777, 0);
            }
            assert_eq!(
                fs::metadata(view.parent().unwrap())
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o222,
                0
            );
            let retry = accept(
                &service,
                DriveRequest::MountCatalog {
                    catalog: catalog.clone(),
                },
            );
            assert_unfinished(&service, &retry);
            let _ = fs::remove_file(control.join("armed"));
            fs::write(control.join("release"), b"release").unwrap();
            let reopened = wait_operation(&service, &retry, |op| op.finished.is_some());
            assert_eq!(reopened.state, "complete", "{}", reopened.message);
            assert!(view.join("large-sparse").is_file());
            finish(
                &service,
                DriveRequest::UnmountCatalog {
                    catalog: catalog.clone(),
                },
            );
            eprintln!(
                "CATALOG_ORPHAN_NATIVE_LEASE_RETIRED gate={gate} after actual descendant exit"
            );
        } else {
            wait_for_retirement(&db, &view);
            if removed {
                assert!(!control.join("entered").exists());
                fs::remove_file(control.join("armed")).unwrap();
            }
        }
        service.shutdown().unwrap();
    }
}

fn wait_for_retirement(db: &Store, view: &Path) {
    let started = Instant::now();
    while policy::mounted_views(db)
        .unwrap()
        .iter()
        .any(|path| path == view)
    {
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "Catalog view remains registered after restart"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn assert_catalog_retired(db: &Store, view: &Path, catalog: &str) {
    assert!(
        crate::mounts::catalog_mount(view, catalog)
            .unwrap()
            .is_none()
    );
    assert!(
        policy::mounted_views(db)
            .unwrap()
            .iter()
            .all(|path| path != view)
    );
}

fn verify_in_flight_parent_rename(control: &Path) {
    let (fixture, service, catalog, view) = mounted_catalog_fixture();
    let parent = view.parent().unwrap();
    let moved = fixture.temp.path().join("in-flight-catalogs");
    let db = Store::existing(&service.state.join("drives.sqlite"), false).unwrap();
    let _ = fs::remove_file(control.join("entered"));
    let _ = fs::remove_file(control.join("release"));
    fs::write(control.join("armed"), "unmount").unwrap();
    let operation = accept(
        &service,
        DriveRequest::UnmountCatalog {
            catalog: catalog.clone(),
        },
    );
    let tested = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        wait_contents(&control.join("entered"), b"ready");
        assert_unfinished(&service, &operation);
        // Ordinary owners cannot rename the reserved parent. Administrative
        // renames still exercise the helper's retained working directory.
        let relocated = match fs::rename(parent, &moved) {
            Ok(()) => true,
            Err(error) => {
                assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
                assert_eq!(
                    fs::metadata(parent).unwrap().permissions().mode() & 0o222,
                    0
                );
                false
            }
        };
        if relocated {
            fs::create_dir_all(&view).unwrap();
            fs::write(view.join("replacement-directory"), b"retained").unwrap();
        }
        fs::write(control.join("release"), b"release").unwrap();
        let result = wait_operation(&service, &operation, |job| job.finished.is_some());
        assert_eq!(result.state, "complete", "{}", result.message);
        if !relocated {
            fs::rename(parent, &moved).unwrap();
            fs::create_dir_all(&view).unwrap();
            fs::write(view.join("replacement-directory"), b"retained").unwrap();
        }
        assert!(
            crate::mounts::catalog_mount(&moved.join(&catalog), &catalog)
                .unwrap()
                .is_none()
        );
        assert!(policy::mounted_views(&db).unwrap().is_empty());
        assert_eq!(
            fs::read(view.join("replacement-directory")).unwrap(),
            b"retained"
        );
    }));
    fs::remove_file(control.join("armed")).unwrap();
    fs::write(control.join("release"), b"release").unwrap();
    if moved.exists() {
        fs::remove_dir_all(parent).unwrap();
        fs::rename(&moved, parent).unwrap();
    }
    service.shutdown().unwrap();
    tested.unwrap();
}

fn verify_unproven_reservations(control: &Path) {
    for legacy in [true, false] {
        let fixture = TestDrives::new(0);
        let service = fixture.start_observed_reads(Arc::new(|| {}));
        let mut catalog = save_large_catalog(&service);
        let view = service.state.join("mounts").join(&catalog.id);
        fs::create_dir_all(&view).unwrap();
        let base = File::open(&view).unwrap();
        let mode = base.metadata().unwrap().permissions();
        let db = Store::existing(&service.state.join("drives.sqlite"), false).unwrap();
        let mut external = prepare_startup(&service, &mut catalog, &db, &view, false);
        if legacy {
            base.set_permissions(mode.clone()).unwrap();
            db.remove("catalog-target", &catalog.id).unwrap();
        } else {
            let mut record = db
                .get::<serde_json::Value>("catalog-target", &catalog.id)
                .unwrap()
                .unwrap();
            record["mounted"] = serde_json::Value::Null;
            db.put("catalog-target", &catalog.id, &record).unwrap();
        }
        let _ = fs::remove_file(control.join("entered"));
        let _ = fs::remove_file(control.join("release"));
        fs::write(control.join("armed"), "unmount").unwrap();
        let service = fixture.start_observed_reads(Arc::new(|| {}));
        let tested = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            assert_configuration_responsive(&service);
            failed(
                &service,
                DriveRequest::UnmountCatalog {
                    catalog: catalog.id.clone(),
                },
                if legacy {
                    "Legacy catalog"
                } else {
                    "reservation was interrupted"
                },
            );
            assert!(!control.join("entered").exists());
            assert!(view.join("large-sparse").is_file());
            assert!(policy::mounted_views(&db).unwrap().contains(&view));
            let output =
                CommandRequest::new(std::env::var_os("LITTLE_CLIP_CATALOG_REAL_UNMOUNT").unwrap())
                    .arg("-u")
                    .arg(&view)
                    .run()
                    .unwrap();
            assert!(output.status.success(), "{}", output.stderr_lossy());
            finish(
                &service,
                DriveRequest::UnmountCatalog {
                    catalog: catalog.id.clone(),
                },
            );
            assert_eq!(base.metadata().unwrap().permissions().mode(), mode.mode());
            assert_catalog_retired(&db, &view, &catalog.id);
            assert!(!control.join("entered").exists());
            eprintln!("UNPROVEN_CATALOG_RESERVATION_REFUSED legacy={legacy}");
        }));
        fs::remove_file(control.join("armed")).unwrap();
        fs::write(control.join("release"), b"release").unwrap();
        service.shutdown().unwrap();
        if crate::mounts::catalog_mount(&view, &catalog.id)
            .unwrap()
            .is_some()
        {
            CommandRequest::new(std::env::var_os("LITTLE_CLIP_CATALOG_REAL_UNMOUNT").unwrap())
                .arg("-u")
                .arg(&view)
                .run()
                .unwrap();
        }
        assert!(external.wait(Duration::from_secs(5)).success());
        tested.unwrap();
    }
}

fn verify_in_flight_target_replacement(control: &Path) {
    let (_fixture, service, catalog, view) = mounted_catalog_fixture();
    let second = {
        save_large_catalog(&service);
        status(&service)
            .catalogs
            .into_iter()
            .find(|saved| saved.id != catalog)
            .unwrap()
    };
    let unmount = PathBuf::from(std::env::var_os("LITTLE_CLIP_CATALOG_REAL_UNMOUNT").unwrap());
    fs::write(control.join("armed"), "unmount").unwrap();
    let operation = accept(&service, DriveRequest::UnmountCatalog { catalog });
    let mut replacement = None;
    let tested = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        wait_contents(&control.join("entered"), b"ready");
        assert_unfinished(&service, &operation);
        let removed = CommandRequest::new(&unmount)
            .args(["-u", "--"])
            .arg(&view)
            .run()
            .unwrap();
        assert!(removed.status.success(), "{}", removed.stderr_lossy());
        let renamed = fs::rename(&view, view.with_extension("displaced"));
        assert_eq!(
            renamed.unwrap_err().kind(),
            std::io::ErrorKind::PermissionDenied
        );
        replacement = Some(spawn_catalog_view(&service, &second.id, &view));
        let refused = replacement.as_mut().unwrap().wait(Duration::from_secs(10));
        assert!(
            !refused.success(),
            "Reserved catalog target accepted a replacement"
        );
        assert!(
            crate::mounts::catalog_mount(&view, &second.id)
                .unwrap()
                .is_none()
        );
        assert_unfinished(&service, &operation);
        fs::write(control.join("release"), b"release").unwrap();
        let result = wait_operation(&service, &operation, |job| job.finished.is_some());
        assert_eq!(result.state, "complete", "{}", result.message);
        replacement = Some(spawn_catalog_view(&service, &second.id, &view));
        let started = Instant::now();
        while crate::mounts::catalog_mount(&view, &second.id)
            .unwrap()
            .is_none()
        {
            assert!(started.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(view.join("large-sparse").is_file());
        eprintln!("CATALOG_TARGET_RESERVED_UNTIL_EXIT operation={result:?}");
    }));
    fs::remove_file(control.join("armed")).unwrap();
    fs::write(control.join("release"), b"release").unwrap();
    if crate::mounts::catalog_mount(&view, &second.id)
        .unwrap()
        .is_some()
    {
        let result = CommandRequest::new(unmount)
            .args(["-u", "--"])
            .arg(&view)
            .run()
            .unwrap();
        assert!(result.status.success(), "{}", result.stderr_lossy());
    }
    drop(replacement);
    service.shutdown().unwrap();
    tested.unwrap();
}

fn run_case(control: &Path, case: &str) {
    let fixture = TestDrives::new(0);
    let _media = fixture.guest_source();
    let source = fixture.drives.lock().unwrap()[1].mount.clone().unwrap();
    fs::write(source.join("catalog-source"), b"catalog source").unwrap();
    let mut service = fixture.start_observed_reads(Arc::new(|| {}));
    let local = fixture.pair(&service, "small", "");
    let mut catalog = save_large_catalog(&service);
    let view = service.state.join("mounts").join(&catalog.id);
    let db = Store::existing(&service.state.join("drives.sqlite"), false).unwrap();
    let mut external = None;
    if case.starts_with("startup") {
        external = Some(prepare_startup(
            &service,
            &mut catalog,
            &db,
            &view,
            case == "startup-orphan",
        ));
    } else if case.starts_with("unmount") {
        finish(
            &service,
            DriveRequest::MountCatalog {
                catalog: catalog.id.clone(),
            },
        );
    }
    let _ = fs::remove_file(control.join("release"));
    let _ = fs::remove_file(control.join("entered"));
    fs::write(
        control.join("armed"),
        if case.starts_with("mount") {
            "mount"
        } else {
            "unmount"
        },
    )
    .unwrap();
    let mut operation = None;
    let mut closing = None;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if case.starts_with("startup") {
            let started = Instant::now();
            service = fixture.start_observed_reads(Arc::new(|| {}));
            assert!(
                started.elapsed() < Duration::from_secs(2),
                "Startup waited for catalog cleanup"
            );
        } else {
            operation = Some(accept(
                &service,
                if case.starts_with("mount") {
                    DriveRequest::MountCatalog {
                        catalog: catalog.id.clone(),
                    }
                } else {
                    DriveRequest::UnmountCatalog {
                        catalog: catalog.id.clone(),
                    }
                },
            ));
        }
        wait_contents(&control.join("entered"), b"ready");
        eprintln!("CATALOG_CONTROL_HELD case={case}");
        if let Some(id) = &operation {
            assert_unfinished(&service, id);
        }
        assert_configuration_responsive(&service);
        fs::write(local.join("independent"), case.as_bytes()).unwrap();
        wait_contents(
            &fixture.temp.path().join("small/independent"),
            case.as_bytes(),
        );
        if case == "mount-changed" {
            catalog.label = "Changed while helper starts".into();
            db.put("catalog", &catalog.id, &catalog).unwrap();
        } else if case == "mount-publication" {
            db.0.execute_batch("CREATE TRIGGER mount_publication_fault BEFORE INSERT ON entities WHEN NEW.kind='catalog-mount' BEGIN SELECT RAISE(ABORT,'owned catalog publication fault'); END;").unwrap();
        }
        if case.contains("shutdown") {
            closing = Some(shutdown_while_held(&service));
        } else if case == "unmount" {
            service
                .request(DriveRequest::Cancel {
                    operation: operation.clone().unwrap(),
                })
                .unwrap();
            assert_unfinished(&service, operation.as_ref().unwrap());
        }
    }));
    fs::write(control.join("release"), b"release").unwrap();
    if let Some(closing) = closing {
        finish_held_shutdown(closing);
    }
    if result.is_ok() {
        verify_result(&service, &db, &catalog.id, case, operation.as_deref());
    }
    service.shutdown().unwrap();
    assert!(
        crate::mounts::catalog_mount(&view, &catalog.id)
            .unwrap()
            .is_none()
    );
    drop(external);
    fs::remove_file(control.join("armed")).unwrap();
    result.unwrap();
}

fn spawn_catalog_view(service: &Service, id: &str, view: &Path) -> crate::test_child::Owned {
    crate::test_child::Owned(
        CommandRequest::new(std::env::var_os("LITTLE_CLIP_CATALOG_REAL_HELPER").unwrap())
            .arg(&service.state)
            .arg(id)
            .arg(view)
            .die_with_parent()
            .build_command()
            .spawn()
            .unwrap(),
    )
}

fn prepare_startup(
    service: &Service,
    catalog: &mut Catalog,
    db: &Store,
    view: &Path,
    orphan: bool,
) -> crate::test_child::Owned {
    service.shutdown().unwrap();
    fs::create_dir_all(view).unwrap();
    let mut reservation =
        catalog_mounts::target::Reservation::prepare(&service.state, &catalog.id, view, db)
            .unwrap();
    let external = spawn_catalog_view(service, &catalog.id, view);
    let started = Instant::now();
    let observed = loop {
        if let Some(mount) = crate::mounts::catalog_mount(view, &catalog.id).unwrap() {
            break mount;
        }
        assert!(started.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(10));
    };
    reservation.arm(db, &observed).unwrap();
    drop(reservation);
    if !orphan {
        catalog.mount = Some(view.to_path_buf());
        db.put("catalog", &catalog.id, catalog).unwrap();
        db.put("catalog-mount", &catalog.id, &observed.id).unwrap();
    }
    external
}

fn verify_result(
    service: &Service,
    db: &Store,
    catalog: &str,
    case: &str,
    operation: Option<&str>,
) {
    let view = service.state.join("mounts").join(catalog);
    if let Some(id) = operation {
        let completed = wait_operation(service, id, |op| op.finished.is_some());
        if case == "mount-changed" || case == "mount-publication" {
            assert_eq!(completed.state, "failed", "{}", completed.message);
            assert!(
                completed.message.contains(if case == "mount-changed" {
                    "Catalog changed"
                } else {
                    "owned catalog publication fault"
                }),
                "{}",
                completed.message
            );
            assert!(
                crate::mounts::catalog_mount(&view, catalog)
                    .unwrap()
                    .is_some(),
                "Ready server was lost after publication failure"
            );
            if case == "mount-publication" {
                db.0.execute_batch("DROP TRIGGER mount_publication_fault")
                    .unwrap();
            }
        } else {
            assert_eq!(completed.state, "complete", "{}", completed.message);
        }
    }
    if case.starts_with("mount") && !case.contains("shutdown") {
        finish(
            service,
            DriveRequest::UnmountCatalog {
                catalog: catalog.to_owned(),
            },
        );
        // Explicit cleanup must retire transferred ownership even when the
        // failed mount transaction left no saved mount path.
        finish(
            service,
            DriveRequest::MountCatalog {
                catalog: catalog.to_owned(),
            },
        );
    }
}
