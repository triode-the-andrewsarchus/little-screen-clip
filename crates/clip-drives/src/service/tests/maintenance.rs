//! Real retirement work must not own the coordinator's event loop.
use super::*;
use serde_json::Value;
use std::os::unix::ffi::OsStrExt;

struct Fixture {
    drives: TestDrives,
    original: Drive,
    _media: Option<tempfile::TempDir>,
    db: Store,
    old: DriveBackup,
    current: DriveBackup,
    legacy: PathBuf,
}
impl Fixture {
    fn new(files: usize) -> Self {
        let drives = TestDrives::new(0);
        let media = drives.guest_source();
        let drive = drives.drives.lock().unwrap()[1].clone();
        let source = Root::open(drive.mount.as_ref().unwrap()).unwrap();
        for index in 0..files {
            let directory = source.path.join(format!("group-{:03}", index / 100));
            fs::create_dir_all(&directory).unwrap();
            File::create(directory.join(format!("entry-{index:05}"))).unwrap();
        }
        let state = Root::create(&drives.temp.path().join("state")).unwrap();
        let db = Store::open(&state.path.join("drives.sqlite")).unwrap();
        let legacy = Root::create(
            &drives
                .temp
                .path()
                .join(std::ffi::OsStr::from_bytes(b"legacy-backups-\xff\\\n")),
        )
        .unwrap();
        let old = backup::files(
            backup::BackupJob::untracked(&db, &AtomicBool::new(false)),
            &drive,
            &source,
            &legacy,
            |_, _| {},
        )
        .unwrap();
        for index in 0..files.div_ceil(100) {
            fs::remove_dir_all(source.path.join(format!("group-{index:03}"))).unwrap();
        }
        fs::write(source.path.join("current"), b"keep this current version").unwrap();
        let target = Root::create(&drives.temp.path().join("current-backups")).unwrap();
        let current = backup::files(
            backup::BackupJob::untracked(&db, &AtomicBool::new(false)),
            &drive,
            &source,
            &target,
            |_, _| {},
        )
        .unwrap();
        // Model releases that predate persistent destination enrollment.
        db.0.execute("DELETE FROM entities WHERE kind='backup-root'", [])
            .unwrap();
        // Retention and recovery must also work with the source disconnected.
        drives.drives.lock().unwrap().retain(|d| d.id != drive.id);
        Self {
            original: drive,
            drives,
            _media: media,
            db,
            old,
            current,
            legacy: legacy.path,
        }
    }

    fn start(&self) -> Service {
        self.drives.start_configured(
            DriveConfig {
                backup_keep_versions: Some(1),
                sync_interval_seconds: 3600,
                ..Default::default()
            },
            None,
            self.drives.image_authority(),
        )
    }

    fn retire(&self, paused: bool) {
        let parent = Root::open(self.old.path.parent().unwrap()).unwrap();
        let transaction = self.db.0.unchecked_transaction().unwrap();
        self.db
            .put(
                "backup-prune",
                &self.old.id,
                &serde_json::json!({
                    "version": 1, "backup": &self.old, "parent": parent.storage_identity().unwrap(),
                    "quarantined": false, "paused": paused,
                }),
            )
            .unwrap();
        self.db.remove("backup", &self.old.id).unwrap();
        transaction.commit().unwrap();
    }

    fn wait_quarantine(&self) {
        let started = Instant::now();
        loop {
            let intent = self.db.get::<Value>("backup-prune", &self.old.id).unwrap();
            if intent.as_ref().is_some_and(|v| v["quarantined"] == true) {
                return;
            }
            assert!(
                started.elapsed() < Duration::from_secs(15),
                "No live retirement reached quarantine: {intent:?}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn assert_live(&self) {
        assert!(
            self.db
                .get::<Value>("backup-prune", &self.old.id)
                .unwrap()
                .is_some(),
            "The fixture must still be doing real cleanup while controls complete"
        );
        assert!(!self.old.path.exists());
        assert!(
            self.db
                .get::<Value>("recovery", &self.old.id)
                .unwrap()
                .is_none(),
            "A failed retained intent is not live work"
        );
        // The manifest is checked and retired after the payload tree. Either
        // remaining artifact proves more than a tiny final journal-update window.
        assert!(
            self.old
                .path
                .parent()
                .unwrap()
                .join(format!(".pruning-{}", self.old.id))
                .exists()
                || self.old.manifest.as_ref().unwrap().exists()
        );
    }

    fn independent_controls(&self, service: &Service, pair: &str, local: &Path) {
        let mut config = status(service).config;
        config.catalog_workers = 2;
        finish(service, DriveRequest::Configure { config });
        self.assert_live();
        fs::write(
            self.drives.temp.path().join("small/edit"),
            b"sync during retirement",
        )
        .unwrap();
        finish(service, DriveRequest::Sync { pair: pair.into() });
        assert_eq!(
            fs::read(local.join("edit")).unwrap(),
            b"sync during retirement"
        );
        self.assert_live();
    }

    fn pair(&self, service: &Service) -> (String, PathBuf) {
        let local = self.drives.pair(service, "small", "");
        let pair = status(service)
            .pairs
            .into_iter()
            .find(|p| p.drive == "part:small")
            .unwrap();
        (pair.id, local)
    }

    fn assert_legacy_policy(&self, service: &Service) {
        assert!(published_policy(service).excluded.contains(&self.legacy));
        failed(
            service,
            DriveRequest::Pair {
                drive: "part:small".into(),
                relative: PathBuf::new(),
                local: self.legacy.clone(),
            },
            "managed",
        );
    }
}

#[test]
fn paused_legacy_retirement_keeps_its_root_excluded_and_rejects_sync_enrollment() {
    let fixture = Fixture::new(1);
    fixture.retire(true);
    let service = fixture.start();
    fixture.assert_legacy_policy(&service);
    assert!(
        fixture
            .db
            .get::<Value>("backup-prune", &fixture.old.id)
            .unwrap()
            .unwrap()["paused"]
            == true
    );
    assert!(fixture.old.path.exists());
    service.shutdown().unwrap();
}

#[test]
fn legacy_retirement_preserves_its_raw_destination_policy_atomically_after_restart() {
    let fixture = Fixture::new(1);
    fixture.retire(false);
    fixture.db.0.execute_batch("CREATE TRIGGER fail_root BEFORE INSERT ON entities WHEN NEW.kind='backup-root' BEGIN SELECT RAISE(FAIL,'root enrollment fault'); END").unwrap();
    assert!(
        backup::recover_record(
            &fixture.db,
            "backup-prune",
            &fixture.old.id,
            &AtomicBool::new(false),
        )
        .is_err()
    );
    assert!(!fixture.old.path.exists());
    assert!(!fixture.old.manifest.as_ref().unwrap().exists());
    assert!(
        fixture
            .db
            .get::<Value>("backup-prune", &fixture.old.id)
            .unwrap()
            .is_some()
    );
    assert!(
        preflight::managed_backup_paths(&fixture.db)
            .unwrap()
            .contains(&fixture.legacy)
    );
    fixture
        .db
        .0
        .execute_batch("DROP TRIGGER fail_root")
        .unwrap();
    assert!(
        backup::recover_record(
            &fixture.db,
            "backup-prune",
            &fixture.old.id,
            &AtomicBool::new(false),
        )
        .unwrap()
    );
    assert!(
        fixture
            .db
            .get::<Value>("backup-prune", &fixture.old.id)
            .unwrap()
            .is_none()
    );
    assert!(
        fixture
            .db
            .get::<Value>("backup", &fixture.old.id)
            .unwrap()
            .is_none()
    );
    // The old bucket still contains its reference, although its last version is gone.
    assert!(
        fixture
            .old
            .path
            .parent()
            .unwrap()
            .join("current-files.json")
            .exists()
    );
    for _ in 0..2 {
        let service = fixture.start();
        assert!(status(&service).backup_directory.is_none());
        fixture.assert_legacy_policy(&service);
        service.shutdown().unwrap();
    }
}

#[test]
#[ignore = "creates 10000 owned files to verify live retirement responsiveness"]
fn real_prune_keeps_controls_and_an_independent_pair_live_until_cleanup_completes() {
    let fixture = Fixture::new(10_000);
    let service = fixture.start();
    let (pair, local) = fixture.pair(&service);
    let id = accept(
        &service,
        DriveRequest::PruneBackups {
            drive: fixture.old.drive.clone(),
        },
    );
    fixture.wait_quarantine();
    fixture.independent_controls(&service, &pair, &local);
    service
        .request(DriveRequest::Cancel {
            operation: id.clone(),
        })
        .unwrap();
    let operation = wait_operation(&service, &id, |operation| operation.finished.is_some());
    assert_eq!(operation.state, "cancelled", "{}", operation.message);
    assert_eq!(
        fixture
            .db
            .get::<Value>("backup-prune", &fixture.old.id)
            .unwrap()
            .unwrap()["paused"],
        true
    );
    let retry = completed(
        &service,
        DriveRequest::PruneBackups {
            drive: fixture.old.drive.clone(),
        },
    );
    assert_eq!(retry.state, "complete", "{}", retry.message);
    assert!(retry.message.contains("Pruned 1"));
    assert_eq!(
        fs::read(fixture.current.path.join("current")).unwrap(),
        b"keep this current version"
    );
    service.shutdown().unwrap();
}

#[test]
#[ignore = "creates 10000 owned files to verify live startup recovery responsiveness"]
fn real_startup_retirement_recovery_runs_while_controls_and_an_independent_pair_progress() {
    let fixture = Fixture::new(10_000);
    // Startup recovery normally resumes alongside an already enrolled pair.
    // Put enrollment outside the measured interval: on fast cleanup filesystems
    // it can otherwise outlast the entire retirement before controls are tested.
    let setup = fixture.start();
    let (pair, local) = fixture.pair(&setup);
    setup.shutdown().unwrap();
    fixture.retire(false);
    let service = fixture.start();
    fixture.wait_quarantine();
    fixture.assert_live();
    fixture.independent_controls(&service, &pair, &local);
    service.shutdown().unwrap();
    assert_eq!(
        fixture
            .db
            .get::<Value>("backup-prune", &fixture.old.id)
            .unwrap()
            .unwrap()["paused"],
        false
    );
    let restarted = fixture.start();
    let started = Instant::now();
    while fixture
        .db
        .get::<Value>("backup-prune", &fixture.old.id)
        .unwrap()
        .is_some()
    {
        assert!(started.elapsed() < Duration::from_secs(15));
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        fs::read(fixture.current.path.join("current")).unwrap(),
        b"keep this current version"
    );
    restarted.shutdown().unwrap();
}

#[test]
fn pruning_binds_the_accepted_partition_before_a_device_node_is_reused() {
    let fixture = Fixture::new(0);
    let mut original = fixture.original.clone();
    original.device = "/dev/owned-prune-selector".into();
    let mut replacement = fixture.drives.drives.lock().unwrap()[0].clone();
    replacement.device = original.device.clone();
    let source = Root::open(replacement.mount.as_ref().unwrap()).unwrap();
    let destination =
        Root::create(&fixture.drives.temp.path().join("replacement-backups")).unwrap();
    let mut versions = Vec::new();
    for bytes in [b"old replacement".as_slice(), b"new replacement".as_slice()] {
        fs::write(source.path.join("version"), bytes).unwrap();
        versions.push(
            backup::files(
                backup::BackupJob::untracked(&fixture.db, &AtomicBool::new(false)),
                &replacement,
                &source,
                &destination,
                |_, _| {},
            )
            .unwrap(),
        );
    }
    *fixture.drives.drives.lock().unwrap() = vec![original.clone()];
    let service = fixture.start();
    let (intercepted, receiver) = intercept_admission(&service);
    let request = DriveRequest::PruneBackups {
        drive: original.device.to_str().unwrap().into(),
    };
    let key = uuid::Uuid::new_v4();
    let DriveReply::Accepted(id) = intercepted.submit(key, request.clone()).unwrap() else {
        panic!("Missing accepted retirement");
    };
    let envelope = receiver.recv_timeout(Duration::from_secs(2)).unwrap();
    let DriveRequest::PruneBackups { drive } = &envelope.request else {
        panic!("Wrong queued retirement request");
    };
    assert_eq!(drive, &original.id);
    *fixture.drives.drives.lock().unwrap() = vec![replacement];
    assert!(
        matches!(service.submit(key, request.clone()).unwrap(), DriveReply::Accepted(replayed) if replayed == id)
    );
    service.sender.send(envelope).unwrap();
    let result = wait_operation(&service, &id, |job| job.finished.is_some());
    assert_eq!(result.state, "complete", "{}", result.message);
    assert!(result.message.contains("Pruned 1"), "{}", result.message);
    assert!(!fixture.old.path.exists());
    assert!(fixture.current.path.exists());
    assert!(versions[0].path.exists(), "Replacement history was pruned");
    assert_eq!(
        fs::read(versions[1].path.join("version")).unwrap(),
        b"new replacement"
    );
    assert!(
        matches!(service.submit(key, request.clone()).unwrap(), DriveReply::Accepted(replayed) if replayed == id)
    );
    service.shutdown().unwrap();
    let service = fixture.start();
    assert!(
        matches!(service.submit(key, request.clone()).unwrap(), DriveReply::Accepted(replayed) if replayed == id)
    );
    assert!(versions[0].path.exists());
    let next = completed(&service, request);
    assert_eq!(next.state, "complete", "{}", next.message);
    assert!(!versions[0].path.exists());
    assert!(versions[1].path.exists());
    service.shutdown().unwrap();
}

#[test]
fn stable_pruning_works_without_inventory_and_ambiguous_device_aliases_refuse_admission() {
    let fixture = Fixture::new(0);
    let service = fixture.start();
    let mut offline = service.clone();
    offline.inventory = Arc::new(|| Err("Owned inventory unavailable".into()));
    let result = completed(
        &offline,
        DriveRequest::PruneBackups {
            drive: fixture.old.drive.clone(),
        },
    );
    assert_eq!(result.state, "complete", "{}", result.message);
    assert!(!fixture.old.path.exists());
    assert!(fixture.current.path.exists());
    let mut original = fixture.original.clone();
    original.device = "/dev/owned-prune-selector".into();
    let clone = Drive {
        device: "/dev/owned-prune-clone".into(),
        ..original.clone()
    };
    *fixture.drives.drives.lock().unwrap() = vec![original, clone];
    let before = status(&service).operations.len();
    let error = service
        .request(DriveRequest::PruneBackups {
            drive: "/dev/owned-prune-selector".into(),
        })
        .unwrap_err();
    assert!(error.to_string().contains("same identity"), "{error}");
    assert_eq!(status(&service).operations.len(), before);
    assert!(fixture.current.path.exists());
    service.shutdown().unwrap();
}

#[test]
#[ignore = "requires tmpfs, /dev/fuse and the packaged RAM helper; stops only its owned server"]
fn stopped_maintenance_root_admission_retains_its_worker_without_blocking_the_caller() {
    let fixture = TestDrives::new(0);
    let (backing, id, mut native, view) = fixture.native_source("partition");
    let state = view.join("maintenance-state");
    fs::create_dir(&state).unwrap();
    let registry = fixture.temp.path().join("maintenance-registry");
    let db = Store::open(&registry).unwrap();
    db.put("catalog-redaction", "owned-root-probe", &true)
        .unwrap();
    let pool = Arc::new(little_clip_core::jobs::BackgroundJobs::new_named(
        2,
        2,
        "maint-root-test",
    ));
    let closing = Arc::new(AtomicBool::new(false));
    let (ready, returned) = mpsc::channel();
    let worker_pool = pool.clone();
    let worker_closing = closing.clone();
    let mut joining = None;
    let mut cleanup = None;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        native.with_suspended(|| {
            joining = Some(std::thread::spawn(move || {
                let db = Store::existing(&registry, false).unwrap();
                let mut cleanup = crate::service::maintenance::Cleanup::default();
                cleanup.poll(&worker_pool, &db, &state, &worker_closing, true);
                let _ = ready.send(cleanup);
            }));
            cleanup = Some(
                returned
                    .recv_timeout(Duration::from_secs(2))
                    .expect("Maintenance root admission blocked its caller"),
            );
            let (_, wait) = wait_fuse_request(|| worker_threads("maint-root-test"));
            eprintln!("MAINTENANCE_ROOT_FUSE_BLOCKED={wait}");
            let cleanup = cleanup.as_mut().unwrap();
            assert!(cleanup.busy());
            closing.store(true, Ordering::Release);
            // Cancellation cannot retire an actual filesystem request or admit
            // a second maintenance item into the same retained owner.
            cleanup.poll(&pool, &db, &view, &closing, false);
            assert!(cleanup.busy());
            let independent = write_task(&pool, || Ok("independent worker completed"));
            let started = Instant::now();
            loop {
                if let Some(result) = independent.poll() {
                    assert_eq!(
                        write_result(result).unwrap(),
                        "independent worker completed"
                    );
                    break;
                }
                assert!(started.elapsed() < Duration::from_secs(2));
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(cleanup.busy());
        });
    }));
    if let Some(joining) = joining {
        joining.join().unwrap();
    }
    if let Some(mut cleanup) = cleanup {
        let started = Instant::now();
        while cleanup.busy() {
            cleanup.poll(&pool, &db, &view, &closing, false);
            assert!(started.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    assert_eq!(
        db.get::<bool>("catalog-redaction", "owned-root-probe")
            .unwrap(),
        Some(true)
    );
    drop(pool);
    finish_native_fixture(backing, id, native, result);
}
