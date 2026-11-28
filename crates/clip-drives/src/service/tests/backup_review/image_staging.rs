use super::*;

const FIXTURE: &str = "LITTLE_CLIP_TEST_IMAGE_STAGING_FIXTURE";
const DESTINATION: &str = "LITTLE_CLIP_TEST_IMAGE_STAGING_DESTINATION";
const OPERATION: &str = "interrupted-partition-image";
const PRIOR_BYTE: u8 = 31;
const IMAGE_BYTE: u8 = 89;

fn pending_image(db: &Store, parent: &Path) -> (String, PathBuf) {
    let ids = db.ids(backup::IMAGE_STAGING_KIND, "", 2).unwrap();
    let [id] = ids.as_slice() else {
        panic!("expected one staged image");
    };
    let prefix = format!(".incomplete-image-{id}-");
    let path = fs::read_dir(parent)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| {
            path.file_name()
                .unwrap()
                .as_encoded_bytes()
                .starts_with(prefix.as_bytes())
        })
        .unwrap();
    (id.clone(), path)
}

#[test]
#[ignore = "owned subprocess exits during image collection or quarantine"]
fn image_worker_exit_probe() {
    let fixture = PathBuf::from(std::env::var_os(FIXTURE).unwrap());
    let destination = Root::open(&PathBuf::from(std::env::var_os(DESTINATION).unwrap())).unwrap();
    let mode = fs::read_to_string(fixture.join("owned-image-staging-test")).unwrap();
    let db = Store::existing(&fixture.join("state/drives.sqlite"), false).unwrap();
    let mut drive = fixture_drive(&fixture.join("large"), "large");
    drive.mount = None;
    let source = File::open(fixture.join("partition-input")).unwrap();
    let job = backup::BackupJob {
        db: &db,
        cancel: &AtomicBool::new(false),
        operation: Some(OPERATION),
    };
    let _ = backup::image_from(
        job,
        &drive,
        &destination,
        &source,
        |phase, bytes| {
            if phase != PartitionPhase::CopyingImage || bytes == 0 {
                return Ok(());
            }
            if mode == "quarantine" {
                let parent = destination.path.join("large");
                let (_, path) = pending_image(&db, &parent);
                let root = Root::open(&parent).unwrap();
                let gate = crate::root::copy_gate::Gate::quarantine(
                    &root,
                    Path::new(path.file_name().unwrap()),
                );
                std::thread::spawn(move || {
                    gate.wait().unwrap();
                    std::process::exit(81);
                });
                return Err("stop at the cleanup boundary".into());
            }
            std::process::exit(81);
        },
        || Ok(()),
    );
    panic!("image worker missed its exit checkpoint");
}

#[test]
fn image_staging_recovery_retires_owned_scratch_and_preserves_the_previous_image() {
    let native = std::env::var_os("LITTLE_CLIP_DRIVE_TEST_SOURCE_DIR").map(|path| {
        require_disposable_guest();
        tempfile::tempdir_in(path).unwrap()
    });
    for mode in ["offline", "quarantine", "replaced"] {
        let fixture = TestDrives::new(4096);
        let base = fixture.temp.path();
        let state = Root::create(&base.join("state")).unwrap();
        let db = Store::open(&state.path.join("drives.sqlite")).unwrap();
        let destination =
            Root::create(&native.as_ref().map_or(base, |dir| dir.path()).join(mode)).unwrap();
        let drive = fixture.drives.lock().unwrap()[1].clone();
        let input_path = base.join("partition-input");
        fs::write(&input_path, vec![PRIOR_BYTE; drive.capacity as usize]).unwrap();
        let previous = backup::image_from(
            backup::BackupJob::untracked(&db, &AtomicBool::new(false)),
            &drive,
            &destination,
            &File::open(&input_path).unwrap(),
            |_, _| Ok(()),
            || Ok(()),
        )
        .unwrap();
        fs::write(&input_path, vec![IMAGE_BYTE; drive.capacity as usize]).unwrap();
        fs::write(base.join("owned-image-staging-test"), mode).unwrap();
        let mut operation =
            crate::service::admission::new_operation(OPERATION, &image_request(true));
        operation.partition = Some(PartitionPreparation {
            drive: drive.clone(),
            destination: Some(destination.path.clone()),
            phase: PartitionPhase::CopyingImage,
            unmounted_by_job: true,
            restore_mounted: true,
            completed_backup: None,
            restore_error: None,
            file_mode: FileBackupMode::Live,
            collection_mount: None,
        });
        db.put("operation", OPERATION, &operation).unwrap();
        let mut command = CommandRequest::new(std::env::current_exe().unwrap())
            .args([
                "service::tests::backup_review::image_staging::image_worker_exit_probe",
                "--exact",
                "--ignored",
                "--nocapture",
            ])
            .own_process_group()
            .die_with_parent()
            .build_command();
        let mut child = crate::test_child::Owned(
            command
                .env(FIXTURE, base)
                .env(DESTINATION, &destination.path)
                .spawn()
                .unwrap(),
        );
        assert_eq!(child.wait(Duration::from_secs(15)).code(), Some(81));

        let parent = previous.path.parent().unwrap();
        let (id, retained) = if mode == "quarantine" {
            let id = db
                .ids(backup::IMAGE_STAGING_KIND, "", 2)
                .unwrap()
                .pop()
                .unwrap();
            let path = parent.join(format!(".retiring-incomplete-image-{id}"));
            (id, path)
        } else {
            pending_image(&db, parent)
        };
        assert_eq!(fs::read(&retained).unwrap()[0], IMAGE_BYTE);
        let offline = destination.path.with_extension("offline");
        let preserved = parent.join("saved-original-stage");
        if mode == "offline" {
            fs::rename(&destination.path, &offline).unwrap();
        } else if mode == "replaced" {
            fs::rename(&retained, &preserved).unwrap();
            fs::write(&retained, b"unrelated file").unwrap();
        }
        let mut authority = fixture.image_authority();
        authority.unmount = Arc::new(|_| panic!("replayed unmount at startup"));
        authority.mount = Arc::new(|_, _| panic!("replayed mount at startup"));
        let service = fixture.start_authority(None, authority);
        let interrupted = wait_operation(&service, OPERATION, |op| op.finished.is_some());
        assert_eq!(interrupted.state, "interrupted");
        assert!(interrupted.backup_publication.is_none());
        let partition = interrupted.partition.unwrap();
        assert!(partition.unmounted_by_job && partition.restore_mounted);
        assert_eq!(partition.phase, PartitionPhase::CopyingImage);
        if mode == "offline" {
            wait_recovery(&service, &id, |cause| {
                matches!(cause, RecoveryCause::Unavailable)
            });
            fs::rename(&offline, &destination.path).unwrap();
        }
        if mode == "replaced" {
            wait_recovery(&service, &id, |cause| {
                matches!(cause, RecoveryCause::ChangedIdentityOrContent)
            });
            assert_eq!(fs::read(&retained).unwrap(), b"unrelated file");
            assert_eq!(fs::read(&preserved).unwrap()[0], IMAGE_BYTE);
        } else {
            assert_retirement(
                &service,
                &db,
                &id,
                &retained,
                mode == "quarantine" && native.is_some(),
            );
        }
        assert_eq!(
            backup::current_version(&db, &drive.id, BackupKind::Image)
                .unwrap()
                .unwrap()
                .id,
            previous.id
        );
        assert_eq!(
            fs::read(&previous.path).unwrap(),
            vec![PRIOR_BYTE; drive.capacity as usize]
        );
        assert_eq!(db.ids("backup", "", 3).unwrap().len(), 1);
        assert!(db.ids("backup-publication", "", 2).unwrap().is_empty());
        service.shutdown().unwrap();
    }
}

fn assert_retirement(
    service: &Service,
    db: &Store,
    id: &str,
    retained: &Path,
    allow_native_identity_change: bool,
) {
    let deadline = Instant::now() + Duration::from_secs(8);
    while db
        .ids(backup::IMAGE_STAGING_KIND, "", 2)
        .unwrap()
        .iter()
        .any(|pending| pending == id)
    {
        let recovery = status(service).recovery;
        if allow_native_identity_change
            && let Some(failure) = recovery.iter().find(|row| row.id == id)
        {
            assert!(matches!(
                failure.cause,
                RecoveryCause::ChangedIdentityOrContent
            ));
            assert_eq!(failure.artifact, retained);
            assert_eq!(fs::read(retained).unwrap()[0], IMAGE_BYTE);
            eprintln!(
                "Native filesystem retained the quarantine after an identity change: {}",
                failure.message
            );
            return;
        }
        assert!(
            Instant::now() < deadline,
            "staging retirement pending: {recovery:?}"
        );
        std::thread::sleep(Duration::from_millis(40));
    }
    assert!(!retained.exists());
}

#[test]
fn failed_image_handoff_retires_scratch_and_never_records_a_prepared_image() {
    let fixture = TestDrives::new(4096);
    let path = destination(&fixture);
    let target = Root::open(&path).unwrap();
    let drive = fixture.drives.lock().unwrap()[1].clone();
    let db = Store::open(&fixture.temp.path().join("phases.sqlite")).unwrap();
    db.0.execute_batch(
        "CREATE TRIGGER reject_image_handoff BEFORE INSERT ON entities
         WHEN NEW.kind='backup-publication'
         BEGIN SELECT RAISE(ABORT, 'image handoff fault'); END;",
    )
    .unwrap();
    let source = fixture.temp.path().join("partition-image");
    fs::write(&source, vec![IMAGE_BYTE; drive.capacity as usize]).unwrap();
    let error = backup::image_from(
        backup::BackupJob::untracked(&db, &AtomicBool::new(false)),
        &drive,
        &target,
        &File::open(source).unwrap(),
        |_, _| Ok(()),
        || Ok(()),
    )
    .unwrap_err();
    assert!(error.to_string().contains("image handoff fault"), "{error}");
    assert!(fs::read_dir(path.join("large")).unwrap().next().is_none());
    for kind in [
        backup::IMAGE_STAGING_KIND,
        "backup",
        "backup-publication",
        "recovery",
    ] {
        assert!(db.ids(kind, "", 2).unwrap().is_empty());
    }
}

fn wait_recovery(service: &Service, id: &str, accepts: impl Fn(RecoveryCause) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let failures = status(service).recovery;
        if failures
            .iter()
            .any(|record| record.id == id && accepts(record.cause))
        {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "expected cleanup report: {failures:?}"
        );
        std::thread::sleep(Duration::from_millis(40));
    }
}
