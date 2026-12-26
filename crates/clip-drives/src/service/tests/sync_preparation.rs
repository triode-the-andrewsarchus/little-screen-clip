//! Prepared roots remain read-only until current ownership and policy are checked.
use super::*;

#[test]
fn enrollment_source_checks_do_not_reenter_the_coordinator() {
    use std::sync::atomic::AtomicUsize;
    let calls = Arc::new(AtomicUsize::new(0));
    let observed = calls.clone();
    let fixture = TestDrives::new(0);
    let service = fixture.start_observed_reads(Arc::new(move || {
        if std::thread::current().name() == Some("portable-drive-owner") {
            observed.fetch_add(1, Ordering::AcqRel);
        }
    }));
    fixture.pair(&service, "large", "");
    let count = calls.load(Ordering::Acquire);
    service.shutdown().unwrap();
    assert_eq!(count, 0, "Enrollment discovery ran on the coordinator");
}

fn paused_pair(fixture: &TestDrives, service: &Service, drive: &str) -> (String, PathBuf) {
    let local = fixture.pair(service, drive, "");
    let pair = status(service)
        .pairs
        .into_iter()
        .find(|pair| pair.drive == format!("part:{drive}"))
        .unwrap()
        .id;
    finish(
        service,
        DriveRequest::Pause {
            pair: pair.clone(),
            paused: true,
        },
    );
    (pair, local)
}

struct Held {
    service: Service,
    armed: Arc<AtomicBool>,
    entered: mpsc::Receiver<()>,
    release: Option<mpsc::Sender<()>>,
}
impl Held {
    fn new(fixture: &TestDrives) -> Self {
        let armed = Arc::new(AtomicBool::new(false));
        let (entered, release, observe) = worker_observer("drive-sync-", armed.clone());
        let service = fixture.start_observed_reads(observe);
        Self {
            service,
            armed,
            entered,
            release: Some(release),
        }
    }
    fn sync(&self, pair: &str) -> String {
        self.armed.store(true, Ordering::Release);
        let id = accept(&self.service, DriveRequest::Sync { pair: pair.into() });
        self.entered.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_unfinished(&self.service, &id);
        id
    }
    fn enroll(&self, drive: &str, local: &Path) -> String {
        self.armed.store(true, Ordering::Release);
        let id = accept(
            &self.service,
            DriveRequest::Pair {
                drive: drive.into(),
                relative: PathBuf::new(),
                local: local.into(),
            },
        );
        self.entered.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_unfinished(&self.service, &id);
        id
    }
    fn release(&mut self) {
        self.release.take().unwrap().send(()).unwrap();
    }
}
impl Drop for Held {
    fn drop(&mut self) {
        if let Some(release) = self.release.take() {
            let _ = release.send(());
        }
        let _ = self.service.shutdown();
    }
}

#[test]
fn enrollment_preparation_keeps_controls_live_and_publishes_only_current_uncancelled_inputs() {
    for outcome in [
        "success",
        "cancel",
        "config",
        "destination",
        "drive",
        "read-only",
        "registry",
    ] {
        let fixture = TestDrives::new(0);
        fs::write(
            fixture.temp.path().join("large/edit"),
            b"portable enrollment content",
        )
        .unwrap();
        let mut held = Held::new(&fixture);
        let (small_pair, small) = paused_pair(&fixture, &held.service, "small");
        let local = fixture.temp.path().join("uncreated/local");
        if outcome == "read-only" {
            fixture.drives.lock().unwrap()[1].read_only = true;
        }
        let operation = held.enroll("part:large", &local);
        assert!(
            !local.exists(),
            "Source preparation created the destination before validation"
        );
        assert!(
            status(&held.service)
                .pairs
                .iter()
                .all(|p| p.drive != "part:large")
        );
        assert_configuration_responsive(&held.service);
        finish(
            &held.service,
            DriveRequest::Pause {
                pair: small_pair,
                paused: false,
            },
        );
        fs::write(
            small.join("independent"),
            b"sync during enrollment preparation",
        )
        .unwrap();
        wait_contents(
            &fixture.temp.path().join("small/independent"),
            b"sync during enrollment preparation",
        );
        let mut shutdown = None;
        match outcome {
            "cancel" => {
                held.service
                    .request(DriveRequest::Cancel {
                        operation: operation.clone(),
                    })
                    .unwrap();
                assert_unfinished(&held.service, &operation);
                shutdown = Some(shutdown_while_held(&held.service));
            }
            "config" => {
                let mut config = status(&held.service).config;
                config.backup_directory = Some(fixture.temp.path().join("new-backups"));
                finish(&held.service, DriveRequest::Configure { config });
            }
            "destination" => fs::create_dir(local.parent().unwrap()).unwrap(),
            "drive" => fixture.drives.lock().unwrap()[1].evidence = "replacement evidence".into(),
            "registry" => {
                let db = Store::existing(&held.service.state.join("drives.sqlite"), false).unwrap();
                db.0.execute_batch("CREATE TRIGGER pair_publication_fault BEFORE INSERT ON entities
                    WHEN NEW.kind='pair' BEGIN SELECT RAISE(FAIL,'pair publication fixture fault'); END;").unwrap();
            }
            _ => (),
        }
        held.release();
        if let Some(shutdown) = shutdown {
            finish_held_shutdown(shutdown);
        }
        let result = wait_operation(&held.service, &operation, |op| op.finished.is_some());
        match outcome {
            "success" => {
                assert_eq!(result.state, "complete", "{}", result.message);
                assert_eq!(
                    fs::read(local.join("edit")).unwrap(),
                    b"portable enrollment content"
                );
            }
            "cancel" => assert_eq!(result.state, "cancelled", "{}", result.message),
            _ => {
                assert_eq!(result.state, "failed", "{}", result.message);
                let reason = match outcome {
                    "config" => "Enrollment inputs changed",
                    "destination" => "destination changed since scheduling admission",
                    "drive" => "Drive changed while preparing folder enrollment",
                    "read-only" => "Drive is read-only",
                    "registry" => "pair publication fixture fault",
                    _ => unreachable!(),
                };
                assert!(result.message.contains(reason), "{}", result.message);
            }
        }
        if outcome != "success" {
            assert!(!local.join("edit").exists());
            assert!(
                status(&held.service)
                    .pairs
                    .iter()
                    .all(|p| p.drive != "part:large")
            );
        }
    }
}

#[test]
fn pending_enrollment_reserves_its_destination_and_rejects_an_overlapping_second_pair() {
    let fixture = TestDrives::new(0);
    fs::write(
        fixture.temp.path().join("large/from-large"),
        b"belongs to large",
    )
    .unwrap();
    let mut held = Held::new(&fixture);
    let local = fixture.temp.path().join("shared-target");
    let first = held.enroll("part:large", &local);
    let second = accept(
        &held.service,
        DriveRequest::Pair {
            drive: "part:small".into(),
            relative: PathBuf::new(),
            local: local.clone(),
        },
    );
    assert_configuration_responsive(&held.service);
    assert_unfinished(&held.service, &first);
    assert_unfinished(&held.service, &second);
    assert!(!local.exists());
    held.release();
    assert_eq!(
        wait_operation(&held.service, &first, |op| op.finished.is_some()).state,
        "complete"
    );
    let rejected = wait_operation(&held.service, &second, |op| op.finished.is_some());
    assert_eq!(rejected.state, "failed", "{}", rejected.message);
    assert!(
        rejected
            .message
            .contains("overlaps an existing sync enrollment"),
        "{}",
        rejected.message
    );
    assert_eq!(status(&held.service).pairs.len(), 1);
    assert_eq!(
        fs::read(local.join("from-large")).unwrap(),
        b"belongs to large"
    );
    assert!(!local.join("edit").exists());
    assert_eq!(
        fs::read(fixture.temp.path().join("small/edit")).unwrap(),
        b"initial"
    );
}

#[test]
fn unavailable_enrollment_targets_keep_their_lexical_boundaries() {
    let fixture = TestDrives::new(0);
    let service = fixture.start_observed_reads(Arc::new(|| {}));
    let parent = fixture.temp.path().join("ordinary");
    let local = parent.join("paired-small");
    let pair = enroll_pair(&service, "part:small", Path::new(""), &local);
    finish(
        &service,
        DriveRequest::Pause {
            pair: pair.id,
            paused: true,
        },
    );
    fs::rename(&local, fixture.temp.path().join("removed-local")).unwrap();
    failed(
        &service,
        DriveRequest::Pair {
            drive: "part:large".into(),
            relative: PathBuf::new(),
            local: parent.clone(),
        },
        "overlaps an existing sync enrollment",
    );
    assert_eq!(status(&service).pairs.len(), 1);
    assert_eq!(fs::read_dir(parent).unwrap().count(), 0);
    assert_eq!(
        fs::read(fixture.temp.path().join("removed-local/edit")).unwrap(),
        b"initial"
    );
    service.shutdown().unwrap();
}

#[test]
fn replaced_enrollment_root_during_final_inventory_cannot_be_registered() {
    use std::sync::atomic::AtomicUsize;
    let fixture = TestDrives::new(0);
    let calls = AtomicUsize::new(0);
    let (entered, release, gate) = worker_gate();
    let service = fixture.start_observed_reads(Arc::new(move || {
        if std::thread::current()
            .name()
            .is_some_and(|name| name.starts_with("drive-sync-"))
            && calls.fetch_add(1, Ordering::AcqRel) == 1
        {
            gate();
        }
    }));
    let local = fixture.temp.path().join("local");
    let operation = accept(
        &service,
        DriveRequest::Pair {
            drive: "part:large".into(),
            relative: PathBuf::new(),
            local: local.clone(),
        },
    );
    entered.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(local.is_dir());
    assert!(status(&service).pairs.is_empty());
    fs::rename(&local, fixture.temp.path().join("retained-local")).unwrap();
    fs::create_dir(&local).unwrap();
    fs::write(local.join("foreign"), b"preserve replacement").unwrap();
    release.send(()).unwrap();
    let failed = wait_operation(&service, &operation, |op| op.finished.is_some());
    service.shutdown().unwrap();
    assert_eq!(failed.state, "failed", "{}", failed.message);
    assert!(
        status(&service).pairs.is_empty(),
        "A replaced root was registered before the write worker refused it"
    );
    assert_eq!(
        fs::read(local.join("foreign")).unwrap(),
        b"preserve replacement"
    );
    assert!(!local.join("large-sparse").exists());
}

#[test]
fn held_sync_preparation_keeps_controls_and_another_pair_live_and_shutdown_owned() {
    let fixture = TestDrives::new(0);
    fs::write(fixture.temp.path().join("large/edit"), b"original").unwrap();
    let mut held = Held::new(&fixture);
    let (small, local) = paused_pair(&fixture, &held.service, "small");
    let (large, large_local) = paused_pair(&fixture, &held.service, "large");
    let confirmed = status(&held.service)
        .pairs
        .into_iter()
        .find(|p| p.id == large)
        .unwrap()
        .last_success;
    fs::write(large_local.join("edit"), b"edit waiting for preparation").unwrap();
    let operation = held.sync(&large);
    assert_configuration_responsive(&held.service);
    finish(
        &held.service,
        DriveRequest::Pause {
            pair: small,
            paused: false,
        },
    );
    fs::write(
        local.join("independent"),
        b"sync during held root preparation",
    )
    .unwrap();
    wait_contents(
        &fixture.temp.path().join("small/independent"),
        b"sync during held root preparation",
    );
    held.service
        .request(DriveRequest::Cancel {
            operation: operation.clone(),
        })
        .unwrap();
    assert_unfinished(&held.service, &operation);
    let (shutdown, completed) = shutdown_while_held(&held.service);
    held.release();
    finish_held_shutdown((shutdown, completed));
    assert_eq!(
        wait_operation(&held.service, &operation, |op| op.finished.is_some()).state,
        "cancelled"
    );
    assert_eq!(
        fs::read(fixture.temp.path().join("large/edit")).unwrap(),
        b"original"
    );
    assert_eq!(
        fs::read(large_local.join("edit")).unwrap(),
        b"edit waiting for preparation"
    );
    assert_eq!(
        status(&held.service)
            .pairs
            .into_iter()
            .find(|p| p.id == large)
            .unwrap()
            .last_success,
        confirmed
    );
    let restarted = fixture.start_configured(
        status(&held.service).config,
        None,
        fixture.image_authority(),
    );
    assert_eq!(
        wait_operation(&restarted, &operation, |op| op.finished.is_some()).state,
        "cancelled"
    );
    restarted.shutdown().unwrap();
}

#[test]
fn changed_managed_storage_rejects_a_prepared_sync_plan_before_installation() {
    let fixture = TestDrives::new(0);
    let portable = fixture.temp.path().join("large");
    fs::write(portable.join("edit"), b"original").unwrap();
    let mut held = Held::new(&fixture);
    let (pair, local) = paused_pair(&fixture, &held.service, "large");
    fs::write(local.join("edit"), b"local edit").unwrap();
    let operation = held.sync(&pair);
    let mut config = status(&held.service).config;
    config.backup_directory = Some(portable.clone());
    finish(&held.service, DriveRequest::Configure { config });
    held.release();
    let result = wait_operation(&held.service, &operation, |op| op.finished.is_some());
    assert_eq!(result.state, "failed", "{}", result.message);
    assert!(
        result.message.contains("managed backups"),
        "{}",
        result.message
    );
    assert_eq!(fs::read(portable.join("edit")).unwrap(), b"original");
    assert_eq!(fs::read(local.join("edit")).unwrap(), b"local edit");
    let mut config = status(&held.service).config;
    config.backup_directory = None;
    finish(&held.service, DriveRequest::Configure { config });
    finish(&held.service, DriveRequest::Sync { pair });
    assert_eq!(fs::read(portable.join("edit")).unwrap(), b"local edit");
}

#[test]
#[ignore = "requires tmpfs, /dev/fuse and the packaged RAM helper; stops only its owned child"]
fn stalled_fuse_sync_preparation_keeps_controls_another_pair_and_shutdown_live() {
    for enrollment in [false, true] {
        let fixture = TestDrives::new(0);
        let (backing, source_id, mut native, source) = fixture.native_source("partition");
        if enrollment {
            fixture.drives.lock().unwrap()[1].mount = Some(fixture.temp.path().join("large"));
            fs::write(
                fixture.temp.path().join("large/new-from-large"),
                b"retain portable source",
            )
            .unwrap();
        }
        let threads = Arc::new(Mutex::new(std::collections::HashSet::new()));
        let observed = threads.clone();
        let armed = Arc::new(AtomicBool::new(false));
        let (entered, resume, observe) = worker_observer("drive-sync-", armed.clone());
        let service = fixture.start_observed_reads(Arc::new(move || {
            if std::thread::current()
                .name()
                .is_some_and(|name| name.starts_with("drive-sync-"))
            {
                // SAFETY: gettid has no arguments or memory effects.
                observed
                    .lock()
                    .unwrap()
                    .insert(unsafe { libc::syscall(libc::SYS_gettid) });
            }
            observe();
        }));
        let (small, small_local) = paused_pair(&fixture, &service, "small");
        let large = (!enrollment).then(|| paused_pair(&fixture, &service, "large"));
        let large_local = large
            .as_ref()
            .map_or_else(|| source.join("new-enrollment"), |(_, path)| path.clone());
        let confirmed = if let Some((large, _)) = &large {
            status(&service)
                .pairs
                .into_iter()
                .find(|p| &p.id == large)
                .unwrap()
                .last_success
        } else {
            None
        };
        let accepted = if enrollment {
            armed.store(true, Ordering::Release);
            let operation = accept(
                &service,
                DriveRequest::Pair {
                    drive: "part:large".into(),
                    relative: PathBuf::new(),
                    local: large_local.clone(),
                },
            );
            entered.recv_timeout(Duration::from_secs(5)).unwrap();
            Some(operation)
        } else {
            finish(
                &service,
                DriveRequest::Pause {
                    pair: large.as_ref().unwrap().0.clone(),
                    paused: false,
                },
            );
            None
        };
        let mut shutdown = None;
        native.with_suspended(|| {
            if enrollment {
                resume.send(()).unwrap();
            } else {
                fs::write(large_local.join("edit"), b"local edit during source stall").unwrap();
            }
            let (tid, wait) =
                wait_fuse_request(|| threads.lock().unwrap().iter().copied().collect());
            eprintln!(
                "SYNC_PREPARATION_FUSE_BLOCKED enrollment={enrollment} tid={tid} wchan={wait}"
            );
            assert_configuration_responsive(&service);
            finish(
                &service,
                DriveRequest::Pause {
                    pair: small,
                    paused: false,
                },
            );
            fs::write(
                small_local.join("independent"),
                b"sync during a real preparation stall",
            )
            .unwrap();
            wait_contents(
                &fixture.temp.path().join("small/independent"),
                b"sync during a real preparation stall",
            );
            let (joining, completed) = shutdown_while_held(&service);
            shutdown = Some((joining, completed));
        });
        finish_held_shutdown(shutdown.unwrap());
        assert_eq!(
            fs::read(source.join("edit")).unwrap(),
            b"original portable content"
        );
        if let Some(operation) = accepted {
            assert_eq!(
                wait_operation(&service, &operation, |op| op.finished.is_some()).state,
                "cancelled"
            );
            assert!(
                status(&service)
                    .pairs
                    .iter()
                    .all(|pair| pair.drive != "part:large")
            );
            assert!(!large_local.join("new-from-large").exists());
            assert_eq!(
                fs::read(fixture.temp.path().join("large/new-from-large")).unwrap(),
                b"retain portable source"
            );
        } else {
            assert_eq!(
                fs::read(large_local.join("edit")).unwrap(),
                b"local edit during source stall"
            );
            assert_eq!(
                status(&service)
                    .pairs
                    .into_iter()
                    .find(|p| p.id == large.as_ref().unwrap().0)
                    .unwrap()
                    .last_success,
                confirmed
            );
        }
        drop(native);
        crate::ram::discard(&backing, &source_id).unwrap();
    }
}

#[test]
#[ignore = "requires disposable FAT32/exFAT/NTFS source mounts and real bind mounts"]
fn native_case_alias_roots_reject_recursive_enrollment_after_cold_mount() {
    use crate::sync_edge_tests::native_fs::{GuestMount, flat_source_mount};
    let fixture = TestDrives::new(0);
    let native = fixture.guest_source().unwrap();
    let drive = fixture.drives.lock().unwrap()[1].clone();
    let actual = native.path().join("Mixed");
    let sibling = native.path().join("Sibling");
    fs::create_dir_all(actual.join("Inner")).unwrap();
    fs::create_dir(&sibling).unwrap();
    fs::write(actual.join("Inner/owned"), b"keep source content").unwrap();
    let media = Path::new("/work/media");
    let observed = flat_source_mount();
    let folding_expected = matches!(observed.filesystem.as_str(), "vfat" | "exfat")
        || observed
            .super_options
            .split(|byte| *byte == b',')
            .any(|option| option == b"nocase");
    for destination_first in [false, true] {
        // No retained source pins cross this transition. Cold lookup matters:
        // querying the stored spelling first can conceal driver alias defects.
        let unmounted = CommandRequest::new("/usr/bin/umount")
            .arg(media)
            .run()
            .unwrap();
        assert!(unmounted.status.success(), "{}", unmounted.stderr_lossy());
        let mounted = GuestMount::mount_request(&observed)
            .arg(media)
            .run()
            .unwrap();
        assert!(mounted.status.success(), "{}", mounted.stderr_lossy());
        let alternate = native.path().join("mIXeD");
        let equivalent = alternate.is_dir();
        eprintln!(
            "Cold overlap: {} alias={equivalent} destination_first={destination_first}",
            observed.filesystem
        );
        assert!(
            !folding_expected || equivalent,
            "Cold lookup did not honor the filesystem's case-folding mode"
        );
        let alias = if equivalent {
            alternate
        } else {
            actual.clone()
        };
        let (source, destination) = if destination_first {
            let destination = Root::open(&alias.join("Inner")).unwrap();
            (Root::open(&actual).unwrap(), destination)
        } else {
            let source = Root::open(&alias).unwrap();
            (source, Root::open(&actual.join("Inner")).unwrap())
        };
        assert!(source.overlap(&destination));
        let scopes = (source.scope(), destination.scope());
        drop((source, destination));
        assert!(scopes.0.overlap(&scopes.1) && scopes.1.overlap(&scopes.0));
        assert!(
            scopes
                .0
                .overlap(&Root::planned_scope(&alias.join("Future")).unwrap())
        );
        assert!(!alias.join("Future").exists());
        assert!(
            !scopes.0.overlap(&Root::open(&sibling).unwrap().scope()),
            "An unrelated same-filesystem folder was serialized as overlapping"
        );

        let view = tempfile::tempdir_in("/work").unwrap();
        let _bind = GuestMount::attach(&alias, view.path());
        let bound = Root::open(&view.path().join("Inner")).unwrap();
        assert!(scopes.0.overlap(&bound.scope()) && bound.scope().overlap(&scopes.0));
        drop(bound);
        let local = if destination_first {
            alias.join("Inner")
        } else {
            view.path().join("Inner")
        };
        let service = fixture.start_authority(None, fixture.image_authority());
        let error = service
            .request(DriveRequest::PreviewBackup {
                drive: drive.id.clone(),
                kind: BackupKind::Files,
                destination: Some(local.clone()),
            })
            .unwrap_err();
        assert!(
            error.to_string().contains("Backup destination overlaps"),
            "{error}"
        );
        failed(
            &service,
            DriveRequest::Pair {
                drive: drive.id.clone(),
                relative: alias.strip_prefix(native.path()).unwrap().into(),
                local,
            },
            "Sync roots overlap",
        );
        failed(
            &service,
            DriveRequest::Pair {
                drive: drive.id.clone(),
                relative: alias.strip_prefix(native.path()).unwrap().into(),
                local: alias.join("Future"),
            },
            "Sync roots overlap",
        );
        assert!(
            !alias.join("Future").exists(),
            "Refused enrollment created a directory inside its source"
        );
        assert!(status(&service).pairs.is_empty());
        assert_eq!(
            fs::read(actual.join("Inner/owned")).unwrap(),
            b"keep source content"
        );
        assert_eq!(fs::read_dir(actual.join("Inner")).unwrap().count(), 1);
        service.shutdown().unwrap();
    }
}

#[test]
fn enrollment_refuses_nested_future_directories_before_creating_them() {
    let fixture = TestDrives::new(0);
    let selected = fixture.temp.path().join("large/Selected");
    fs::create_dir(&selected).unwrap();
    fs::write(selected.join("owned"), b"keep source content").unwrap();
    let service = fixture.start_authority(None, fixture.image_authority());
    for relative in ["Future", "Future/nested"] {
        failed(
            &service,
            DriveRequest::Pair {
                drive: "part:large".into(),
                relative: "Selected".into(),
                local: selected.join(relative),
            },
            "Sync roots overlap",
        );
        assert!(!selected.join("Future").exists());
        assert!(status(&service).pairs.is_empty());
    }
    let local = fixture.temp.path().join("sibling-local/nested");
    finish(
        &service,
        DriveRequest::Pair {
            drive: "part:large".into(),
            relative: "Selected".into(),
            local: local.clone(),
        },
    );
    assert_eq!(
        fs::read(local.join("owned")).unwrap(),
        b"keep source content"
    );
    assert_eq!(fs::read_dir(&selected).unwrap().count(), 1);
    assert_eq!(
        fs::read(selected.join("owned")).unwrap(),
        b"keep source content"
    );
    service.shutdown().unwrap();
}
