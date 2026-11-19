//! Actual emulated USB removal during a confirmed partial native staging write.
use super::*;
use crate::root::copy_gate::Gate;
use crate::sync_edge_tests::native_fs::GuestMount;
use little_clip_core::kernel_interface::MountIdentity;

fn device(present: bool) -> PathBuf {
    let started = Instant::now();
    loop {
        let mut devices = fs::read_dir("/sys/class/block")
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .filter(|name| name.to_str().is_some_and(|name| name.starts_with("sd")))
            .collect::<Vec<_>>();
        if present && devices.len() == 1 {
            let name = devices.pop().unwrap();
            assert_eq!(
                fs::read_to_string(Path::new("/sys/class/block").join(&name).join("removable"))
                    .unwrap()
                    .trim(),
                "1"
            );
            return Path::new("/dev").join(name);
        }
        if !present && devices.is_empty() {
            return PathBuf::new();
        }
        assert!(
            started.elapsed() < Duration::from_secs(15),
            "USB presence never became {present}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Interruption {
    Remove,
    CancelWrite,
    CancelEject,
    RemoveDuringRecovery,
}

const PRE_FLUSH_FILE: &str = "a-before-interruption";
const PRE_FLUSH_BYTES: &[u8] = b"committed by the eject preflush";

#[test]
#[ignore = "requires vm_usb_writeback.sh, owned virtual USB, tmpfs and packaged RAM helper"]
fn virtual_usb_removal_retains_ram_and_reconciles_after_return() {
    writeback(Interruption::Remove);
}
#[test]
#[ignore = "requires vm_usb_writeback.sh, owned virtual USB, tmpfs and packaged RAM helper"]
fn virtual_usb_cancelled_writeback_retains_ram_and_queued_results() {
    writeback(Interruption::CancelWrite);
}
#[test]
#[ignore = "requires vm_usb_writeback.sh, owned virtual USB, tmpfs and packaged RAM helper"]
fn virtual_usb_cancelled_eject_preflush_retains_ram_and_queued_results() {
    writeback(Interruption::CancelEject);
}

#[test]
#[ignore = "requires vm_usb_writeback.sh, owned virtual USB, tmpfs and packaged RAM helper"]
fn virtual_usb_second_removal_during_staging_cleanup_retains_ram_and_recovers() {
    writeback(Interruption::RemoveDuringRecovery);
}

struct Preparation {
    armed: Arc<AtomicBool>,
    entered: mpsc::Receiver<()>,
    release: mpsc::Sender<()>,
    observe: Arc<dyn Fn() + Send + Sync>,
}
impl Preparation {
    fn new() -> Self {
        let armed = Arc::new(AtomicBool::new(false));
        let (entered, release, observe) = worker_observer("drive-partition-", armed.clone());
        Self {
            armed,
            entered,
            release,
            observe,
        }
    }
    fn refused_reload(
        &self,
        service: &Service,
        ram: &RamSession,
        operation: &str,
        portable: &Path,
    ) -> DriveOperation {
        self.entered.recv_timeout(Duration::from_secs(5)).unwrap();
        let before = status(service)
            .ram
            .into_iter()
            .find(|candidate| candidate.id == ram.id)
            .unwrap()
            .pending
            .unwrap()
            .paths;
        fs::write(
            ram.path.join("zz-during-preparation"),
            b"write after admitted source capture",
        )
        .unwrap();
        wait_ram(service, &ram.id, |session| {
            session.pending.as_ref().unwrap().paths > before
        });
        eprintln!("USB_PENDING_CHANGED_DURING_PREPARATION=true");
        finish(
            service,
            DriveRequest::Configure {
                config: status(service).config,
            },
        );
        eprintln!("USB_SETTINGS_RELOADED_DURING_PREPARATION=true");
        self.release.send(()).unwrap();
        let result = wait_operation(service, operation, |op| op.finished.is_some());
        assert_eq!(result.state, "failed", "{}", result.message);
        assert!(
            result
                .message
                .contains("Partition preparation inputs changed"),
            "{}",
            result.message
        );
        assert!(result.partition.is_none() && result.sync_completion.is_none());
        assert_eq!((result.files, result.bytes), (0, 0));
        assert_eq!(
            fs::read(portable.join("edit")).unwrap(),
            b"original portable content"
        );
        assert_eq!(
            fs::read_dir(portable).unwrap().count(),
            1,
            "Admission refusal must precede staging creation"
        );
        eprintln!("USB_PREFLIGHT_REFUSAL=no mutation before explicit retry");
        result
    }
}
impl Drop for Preparation {
    fn drop(&mut self) {
        let _ = self.release.send(());
    }
}

struct Interrupted {
    staged: std::ffi::OsString,
    edits: Vec<u8>,
    operations: Vec<DriveOperation>,
}

fn writeback(case: Interruption) {
    eprintln!("USB_INTERRUPTION_CASE={case:?}");
    crate::require_disposable_guest();
    assert_eq!(
        std::env::var("LITTLE_CLIP_DRIVE_TEST_SOURCE_DIR").unwrap(),
        "/work/media"
    );
    let filesystem = std::env::var("LITTLE_CLIP_DRIVE_TEST_FILESYSTEM").unwrap();
    assert!(["vfat", "exfat", "ntfs3"].contains(&filesystem.as_str()));
    let fixture = TestDrives::new(0);
    let source = source::Portable::new(&fixture);
    Root::open(&source.path).unwrap().flush().unwrap();
    let old_mount = MountIdentity::directory(Path::new("/work/media")).unwrap();
    let native = crate::mounts::inventory()
        .unwrap()
        .into_iter()
        .find(|mount| mount.id == old_mount.mount)
        .unwrap();
    assert_eq!(
        native.filesystem, filesystem,
        "The USB fixture must use the selected kernel driver"
    );
    let drive = fixture.drives.lock().unwrap()[1].clone();
    let service = fixture.start(
        None,
        Arc::new(|_| panic!("unmount must not follow a failed USB write")),
    );
    finish(
        &service,
        DriveRequest::CopyToRam {
            drive: drive.id.clone(),
        },
    );
    let ram = status(&service).ram.pop().unwrap();
    finish(
        &service,
        DriveRequest::Pause {
            pair: ram.id.clone(),
            paused: true,
        },
    );
    // Pause does not cancel already accepted automatic work. Retire the owner
    // before introducing the controlled edit, then recover the paused copy.
    service.shutdown().unwrap();
    let preparation = Preparation::new();
    let service = fixture.start(
        Some(preparation.observe.clone()),
        Arc::new(|_| panic!("unexpected unmount")),
    );
    wait_ram(&service, &ram.id, RamSession::browsable);
    source::seed_confirmation(&service, &ram);
    let interrupted = interrupt(
        &fixture,
        &service,
        &ram,
        &drive,
        &source.path,
        case,
        preparation,
    );
    let Interrupted {
        staged,
        edits,
        mut operations,
    } = interrupted;
    let retained = wait_ram(&service, &ram.id, |ram| !ram.connected);
    assert!(retained.browsable() && retained.pending.as_ref().unwrap().paths > 0);
    assert_eq!(retained.last_flushed, Some(1));
    assert_eq!(fs::read(ram.path.join("edit")).unwrap(), edits);
    // Recovery must use the old prefix receipt even after the source changes.
    let edits = vec![0x7c; edits.len()];
    source::write_edit(&ram, &edits);
    fs::write(ram.path.join("offline-new"), b"after native removal").unwrap();
    let export = fixture.temp.path().join("export");
    let saved = finish(
        &service,
        DriveRequest::SaveRam {
            session: ram.id.clone(),
            destination: export.clone(),
        },
    );
    let exported = status(&service).ram[0].last_saved.clone().unwrap();
    let write_receipts = saved.ram_export.expect("RAM export progress");
    assert_eq!(write_receipts.destination, exported.path);
    assert_eq!(write_receipts.completed, Some(exported.completed));
    assert!(write_receipts.inventory_complete && write_receipts.installed >= 2);
    assert!(exported.populated && exported.path.starts_with(&export));
    assert_eq!(fs::read(exported.path.join("edit")).unwrap(), edits);
    assert_eq!(
        fs::read(exported.path.join("offline-new")).unwrap(),
        b"after native removal"
    );
    assert_eq!(status(&service).ram[0].last_flushed, Some(1));
    service.shutdown().unwrap();
    detach(old_mount);
    let mut mounted = mount_returned(&filesystem);
    assert_eq!(
        fs::read(source.path.join("edit")).unwrap(),
        b"original portable content"
    );
    if case == Interruption::CancelEject {
        assert_eq!(
            fs::read(source.path.join(PRE_FLUSH_FILE)).unwrap(),
            PRE_FLUSH_BYTES
        );
    }
    eprintln!(
        "USB_STAGING_AFTER_RETURN={}",
        source.path.join(&staged).exists()
    );
    mounted.remount("remount,rw");
    fixture.drives.lock().unwrap().push(drive.clone());
    let mut restarted = fixture.start(None, Arc::new(|_| panic!("unexpected unmount")));
    wait_ram(&restarted, &ram.id, RamSession::browsable);
    assert_eq!(fs::read(ram.path.join("edit")).unwrap(), edits);
    assert_eq!(
        fs::read(ram.path.join("offline-new")).unwrap(),
        b"after native removal"
    );
    assert_eq!(status(&restarted).ram[0].last_flushed, Some(1));
    let mut stage_names = vec![staged.clone()];
    if case == Interruption::RemoveDuringRecovery {
        let identity = MountIdentity::directory(Path::new("/work/media")).unwrap();
        let (result, quarantine) =
            remove_during_cleanup(&fixture, &restarted, &ram, &drive, &source.path, &staged);
        operations.push(result);
        stage_names.push(quarantine.clone());
        restarted.shutdown().unwrap();
        // Mount IDs and device numbers can be reused. Retire the detached
        // guard before another mount can occupy that namespace position.
        detach(identity);
        drop(mounted);
        mounted = mount_returned(&filesystem);
        assert!(!source.path.join(&staged).exists());
        assert!(
            source.path.join(&quarantine).exists(),
            "The confirmed quarantine name must survive the second removal"
        );
        eprintln!("USB_QUARANTINE_AFTER_SECOND_RETURN=true");
        assert_eq!(
            fs::read(source.path.join("edit")).unwrap(),
            b"original portable content"
        );
        mounted.remount("remount,rw");
        fixture.drives.lock().unwrap().push(drive.clone());
        restarted = fixture.start(None, Arc::new(|_| panic!("unexpected unmount")));
        wait_ram(&restarted, &ram.id, RamSession::browsable);
        assert_eq!(status(&restarted).ram[0].last_flushed, Some(1));
    }
    finish(
        &restarted,
        DriveRequest::FlushRam {
            session: ram.id.clone(),
        },
    );
    assert_eq!(fs::read(source.path.join("edit")).unwrap(), edits);
    assert_eq!(
        fs::read(source.path.join("offline-new")).unwrap(),
        b"after native removal"
    );
    for prior in operations {
        let current = wait_operation(&restarted, &prior.id, |operation| {
            operation.finished.is_some()
        });
        assert_eq!(
            serde_json::to_value(current).unwrap(),
            serde_json::to_value(prior).unwrap(),
            "Later sync must not rewrite an interrupted operation's terminal effects"
        );
    }
    let leaked_to_ram = stage_names.iter().any(|name| ram.path.join(name).exists());
    let left_on_media = stage_names
        .iter()
        .any(|name| source.path.join(name).exists());
    discard_ram(&restarted, &ram);
    restarted.shutdown().unwrap();
    assert!(
        !leaked_to_ram,
        "Unpublished staging must not become a user file in RAM"
    );
    assert!(
        !left_on_media,
        "Unpublished staging must be reconciled after reconnect"
    );
    source.finish();
    drop(mounted);
}

fn interrupt(
    fixture: &TestDrives,
    service: &Service,
    ram: &RamSession,
    drive: &Drive,
    portable: &Path,
    case: Interruption,
    preparation: Preparation,
) -> Interrupted {
    let edits = vec![0x6b; 8 * 1024 * 1024];
    source::write_edit(ram, &edits);
    if case == Interruption::CancelEject {
        fs::write(ram.path.join(PRE_FLUSH_FILE), PRE_FLUSH_BYTES).unwrap();
    }
    wait_ram(service, &ram.id, |ram| {
        ram.pending.as_ref().unwrap().paths > 0
    });
    let mut gate = Gate::arm(
        &Root::open(portable).unwrap(),
        Path::new("edit"),
        1024 * 1024,
    );
    let request = match case {
        Interruption::CancelEject => DriveRequest::Eject {
            drive: drive.id.clone(),
        },
        _ => DriveRequest::FlushRam {
            session: ram.id.clone(),
        },
    };
    if case == Interruption::CancelEject {
        preparation.armed.store(true, Ordering::Release);
    }
    let mut operations = Vec::new();
    let mut flush = accept(service, request.clone());
    if case == Interruption::CancelEject {
        operations.push(preparation.refused_reload(service, ram, &flush, portable));
        // Retry only the proven no-effect admission, never a native mutation.
        flush = accept(service, request);
    }
    let checkpoint = checkpoint(&gate, service, &flush);
    assert_eq!(
        checkpoint.written,
        checkpoint.file.metadata().unwrap().len()
    );
    assert!(checkpoint.written > 0 && checkpoint.written < edits.len() as u64);
    let staged = checkpoint.path.file_name().unwrap().to_owned();
    eprintln!("USB_PARTIAL_STAGING={}/{}", checkpoint.written, edits.len());
    drop(checkpoint);
    assert_unfinished(service, &flush);
    let eject = accept(
        service,
        DriveRequest::Eject {
            drive: drive.id.clone(),
        },
    );
    let discard = accept(
        service,
        DriveRequest::DiscardRam {
            session: ram.id.clone(),
            confirmed: case == Interruption::CancelWrite,
        },
    );
    assert_unfinished(service, &eject);
    assert_unfinished(service, &discard);
    let cancelling = matches!(case, Interruption::CancelWrite | Interruption::CancelEject);
    if cancelling {
        service
            .request(DriveRequest::Cancel {
                operation: flush.clone(),
            })
            .unwrap();
        assert_unfinished(service, &flush);
    }
    if case == Interruption::CancelWrite {
        for operation in [&eject, &discard] {
            service
                .request(DriveRequest::Cancel {
                    operation: operation.clone(),
                })
                .unwrap();
        }
    }
    finish(
        service,
        DriveRequest::Rule {
            drive: "part:small".into(),
            relative: PathBuf::new(),
            catalog: false,
            index: false,
        },
    );
    eprintln!("LITTLE_CLIP_USB_UNPLUG=1");
    device(false);
    fixture
        .drives
        .lock()
        .unwrap()
        .retain(|candidate| candidate.id != drive.id);
    assert_unfinished(service, &flush);
    gate.release();
    let failed = wait_operation(service, &flush, |op| op.finished.is_some());
    assert_eq!(
        failed.state,
        if cancelling { "cancelled" } else { "failed" },
        "{}",
        failed.message
    );
    if case == Interruption::CancelEject {
        assert_preflush_receipt(service, ram, &failed);
    } else {
        assert_eq!(failed.sync_completion, Some(SyncCompletion::default()));
    }
    let queued_eject = wait_operation(service, &eject, |op| op.finished.is_some());
    let queued_discard = wait_operation(service, &discard, |op| op.finished.is_some());
    let queued_state = if case == Interruption::CancelWrite {
        "cancelled"
    } else {
        "failed"
    };
    assert_eq!(queued_eject.state, queued_state, "{}", queued_eject.message);
    assert_eq!(
        queued_discard.state, queued_state,
        "{}",
        queued_discard.message
    );
    if case != Interruption::CancelWrite {
        assert!(queued_discard.message.contains("Confirm discarding"));
    }
    eprintln!(
        "USB_TERMINAL_RESULTS={}/{}/{}",
        failed.state, queued_eject.state, queued_discard.state
    );
    eprintln!("USB_INTERRUPTED_RESULT={}", failed.message);
    operations.extend([failed, queued_eject, queued_discard]);
    Interrupted {
        staged,
        edits,
        operations,
    }
}

fn assert_preflush_receipt(service: &Service, ram: &RamSession, operation: &DriveOperation) {
    let bytes = PRE_FLUSH_BYTES.len() as u64;
    assert_eq!(
        operation.sync_completion,
        Some(SyncCompletion {
            installed: 1,
            removed: 0,
            bytes,
            conflict: None,
        })
    );
    let db = Store::existing(&service.state.join("drives.sqlite"), true).unwrap();
    let mut statement =
        db.0.prepare("SELECT pair,path,target,bytes FROM sync_receipts WHERE operation=?1")
            .unwrap();
    let receipts = statement
        .query_map([&operation.id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Vec<u8>>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, u64>(3)?,
            ))
        })
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert_eq!(
        receipts,
        [(
            ram.id.clone(),
            PRE_FLUSH_FILE.as_bytes().to_vec(),
            "portable".into(),
            bytes
        )]
    );
}

fn checkpoint(
    gate: &Gate,
    service: &Service,
    operation: &str,
) -> crate::root::copy_gate::Checkpoint {
    gate.wait().unwrap_or_else(|error| {
        let current = wait_operation(service, operation, |_| true);
        panic!("Native mutation never reached its owned checkpoint: {error}; {current:?}")
    })
}

fn detach(old_mount: MountIdentity) {
    crate::require_disposable_guest();
    assert_eq!(
        MountIdentity::directory(Path::new("/work/media")).unwrap(),
        old_mount
    );
    let unmounted = CommandRequest::new("/usr/bin/umount")
        .args(["--lazy", "--no-canonicalize", "/work/media"])
        .timeout(Duration::from_secs(5))
        .run()
        .unwrap();
    assert!(unmounted.status.success(), "{}", unmounted.stderr_lossy());
}
fn mount_returned(filesystem: &str) -> GuestMount {
    eprintln!("LITTLE_CLIP_USB_REPLUG=1");
    let returned = device(true);
    GuestMount::start(
        CommandRequest::new("/usr/bin/mount")
            .arg("--internal-only")
            .args(["-t", filesystem, "-o", "ro"])
            .arg(&returned),
        Path::new("/work/media"),
    )
}

fn remove_during_cleanup(
    fixture: &TestDrives,
    service: &Service,
    ram: &RamSession,
    drive: &Drive,
    portable: &Path,
    staged: &std::ffi::OsStr,
) -> (DriveOperation, std::ffi::OsString) {
    let expected = fs::read(ram.path.join("edit")).unwrap();
    let mut gate = Gate::quarantine(&Root::open(portable).unwrap(), Path::new(staged));
    let operation = accept(
        service,
        DriveRequest::FlushRam {
            session: ram.id.clone(),
        },
    );
    let held = checkpoint(&gate, service, &operation);
    let quarantine = held.path.file_name().unwrap().to_owned();
    assert!(
        quarantine
            .to_str()
            .unwrap()
            .starts_with(".little-clip-delete-")
    );
    assert_eq!(held.written, 1024 * 1024);
    assert_eq!(held.file.metadata().unwrap().len(), held.written);
    assert!(!portable.join(staged).exists());
    assert!(portable.join(&quarantine).exists());
    drop(held);
    assert_unfinished(service, &operation);
    finish(
        service,
        DriveRequest::Rule {
            drive: "part:small".into(),
            relative: PathBuf::new(),
            catalog: false,
            index: false,
        },
    );
    eprintln!("USB_SECOND_REMOVAL_CHECKPOINT=quarantined");
    eprintln!("LITTLE_CLIP_USB_UNPLUG=1");
    device(false);
    fixture
        .drives
        .lock()
        .unwrap()
        .retain(|candidate| candidate.id != drive.id);
    assert_unfinished(service, &operation);
    gate.release();
    let result = wait_operation(service, &operation, |op| op.finished.is_some());
    assert_eq!(result.state, "failed", "{}", result.message);
    assert!(result.sync_completion.is_none());
    eprintln!("USB_SECOND_REMOVAL_RESULT={}", result.message);
    let retained = wait_ram(service, &ram.id, |ram| !ram.connected);
    assert!(retained.browsable() && retained.pending.as_ref().unwrap().paths > 0);
    assert_eq!(retained.last_flushed, Some(1));
    assert_eq!(fs::read(ram.path.join("edit")).unwrap(), expected);
    (result, quarantine)
}
