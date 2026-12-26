use super::*;
use std::os::unix::fs::MetadataExt;

fn record_operation(db: &Store, id: &str) {
    let operation = crate::service::admission::new_operation(
        id,
        &DriveRequest::SaveRam {
            session: "export-fixture".into(),
            destination: PathBuf::new(),
        },
    );
    db.put("operation", id, &operation).unwrap();
}

fn session(source: &Path) -> RamSession {
    RamSession {
        id: "export-fixture".into(),
        drive: "offline".into(),
        identity: kernel_interface::MountIdentity::directory(source).unwrap(),
        path: source.to_owned(),
        ready: false,
        connected: false,
        status: "Media is offline".into(),
        backing: None,
        last_saved: None,
        save_status: None,
        last_flushed: None,
        pending: None,
    }
}

#[test]
fn guarded_and_cancelled_exports_retain_files_and_retry_preserves_directory_metadata() {
    let temp = tempfile::tempdir().unwrap();
    let source = Arc::new(Root::create(&temp.path().join("ram")).unwrap());
    let target = Arc::new(Root::create(&temp.path().join("saved")).unwrap());
    fs::create_dir(source.path.join("folder")).unwrap();
    fs::write(source.path.join("folder/a"), b"keep completed output").unwrap();
    fs::write(source.path.join("folder/b"), b"also keep this").unwrap();
    fs::set_permissions(
        source.path.join("folder"),
        fs::Permissions::from_mode(0o750),
    )
    .unwrap();
    let session = session(&source.path);
    let db = Store::open(&temp.path().join("state.sqlite")).unwrap();
    db.put("ram", &session.id, &session).unwrap();
    record_operation(&db, "save");
    let save = Save {
        session,
        source,
        target,
    };
    let cancel = AtomicBool::new(false);
    for kind in ["catalog", "backup"] {
        // The destination became managed after the Save pinned its roots.
        db.put(
            kind,
            "mounted-view",
            &serde_json::json!({"mount": save.target.path}),
        )
        .unwrap();
        assert!(
            save.run(&db, Some("save"), &cancel, &mut |_, _| panic!(
                "Managed target reached copying"
            ))
            .unwrap_err()
            .to_string()
            .contains("managed catalog or image view")
        );
        assert_eq!(fs::read_dir(&save.target.path).unwrap().count(), 0);
        let scanned: u64 =
            db.0.query_row("SELECT count(*) FROM entries", [], |row| row.get(0))
                .unwrap();
        assert_eq!(
            scanned, 0,
            "Managed target must be rejected before source enumeration"
        );
        db.remove(kind, "mounted-view").unwrap();
    }
    let result = save.run(&db, Some("save"), &cancel, &mut |_, _| {
        if save.target.path.join("folder/a").is_file() {
            cancel.store(true, Ordering::Release);
        }
    });
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("Completed files are retained")
    );
    assert_eq!(
        fs::read(save.target.path.join("folder/a")).unwrap(),
        b"keep completed output"
    );
    let cancelled: DriveOperation = db.get("operation", "save").unwrap().unwrap();
    let receipt = cancelled.ram_export.unwrap();
    assert_eq!(receipt.destination, save.target.path);
    assert!(receipt.inventory_complete);
    assert_eq!(receipt.installed, 1);
    assert!(receipt.completed.is_none());
    // A fresh destination follows the same retained-root path as a new user request.
    let retry = Save {
        target: Arc::new(Root::create(&temp.path().join("retry")).unwrap()),
        ..save
    };
    cancel.store(false, Ordering::Release);
    record_operation(&db, "retry");
    assert!(
        retry
            .run(&db, Some("retry"), &cancel, &mut |_, _| {})
            .unwrap()
            .starts_with("Partial RAM copy saved")
    );
    assert_eq!(
        fs::read(retry.target.path.join("folder/b")).unwrap(),
        b"also keep this"
    );
    let original = fs::metadata(retry.source.path.join("folder")).unwrap();
    let copied = fs::metadata(retry.target.path.join("folder")).unwrap();
    assert_eq!(copied.mode(), original.mode());
    assert_eq!(
        (copied.mtime(), copied.mtime_nsec()),
        (original.mtime(), original.mtime_nsec())
    );
}

const CRASH_FIXTURE: &str = "LITTLE_CLIP_RAM_EXPORT_CRASH_FIXTURE";
const CRASH_DESTINATION: &str = "LITTLE_CLIP_RAM_EXPORT_CRASH_DESTINATION";
const FIRST: &[u8] = b"first confirmed payload";
const NEXT: &[u8] = b"second payload";

#[test]
#[ignore = "internal subprocess exits without unwinding at a retained export checkpoint"]
fn ram_export_exit_probe() {
    let root = PathBuf::from(std::env::var_os(CRASH_FIXTURE).unwrap());
    let target = PathBuf::from(std::env::var_os(CRASH_DESTINATION).unwrap());
    let phase = fs::read_to_string(root.join(".owned-export-fixture")).unwrap();
    assert!(matches!(phase.as_str(), "installed" | "complete"));
    let db = Store::existing(&root.join("state/drives.sqlite"), false).unwrap();
    let save = Save {
        session: db.get("ram", "export-fixture").unwrap().unwrap(),
        source: Arc::new(Root::open(&root.join("ram")).unwrap()),
        target: Arc::new(Root::open(&target).unwrap()),
    };
    save.run(&db, Some("save"), &AtomicBool::new(false), &mut |_, _| {
        if phase == "installed" && target.join("a").is_file() {
            // The callback follows the durable per-file commit. The service
            // has not received a final result from this worker.
            std::process::exit(79);
        }
    })
    .unwrap();
    assert_eq!(phase, "complete");
    std::process::exit(79);
}

#[test]
fn startup_retains_partial_export_and_recognizes_durable_completion() {
    use little_clip_core::process::CommandRequest;
    let native = std::env::var_os("LITTLE_CLIP_DRIVE_TEST_SOURCE_DIR").map(|path| {
        crate::require_disposable_guest();
        tempfile::tempdir_in(path).unwrap()
    });
    for phase in ["installed", "complete"] {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("ram");
        let state = temp.path().join("state");
        let target = native
            .as_ref()
            .map_or_else(|| temp.path(), |dir| dir.path())
            .join(phase);
        for directory in [&source, &state, &target] {
            fs::create_dir(directory).unwrap();
        }
        fs::write(source.join("a"), FIRST).unwrap();
        fs::write(source.join("b"), NEXT).unwrap();
        fs::write(temp.path().join(".owned-export-fixture"), phase).unwrap();
        let db = Store::open(&state.join("drives.sqlite")).unwrap();
        let mut session = session(&source);
        session.ready = true;
        session.last_flushed = Some(17);
        db.put("ram", &session.id, &session).unwrap();
        record_operation(&db, "save");
        let mut command = CommandRequest::new(std::env::current_exe().unwrap())
            .args([
                "service::ram_save::tests::ram_export_exit_probe",
                "--exact",
                "--ignored",
                "--nocapture",
            ])
            .own_process_group()
            .die_with_parent()
            .build_command();
        command
            .env(CRASH_FIXTURE, temp.path())
            .env(CRASH_DESTINATION, &target);
        let mut worker = crate::test_child::Owned(command.spawn().unwrap());
        assert_eq!(worker.wait(Duration::from_secs(10)).code(), Some(79));
        let service = Service::start_with_inventory(
            DriveConfig::default(),
            state,
            Arc::new(|| Ok(Vec::new())),
        )
        .unwrap();
        assert_recovered_export(&service, &db, &target, phase == "complete");
        service.shutdown().unwrap();
    }
}

fn assert_recovered_export(service: &Service, db: &Store, target: &Path, complete: bool) {
    use sha2::{Digest, Sha256};
    let DriveReply::Status(status) = service.request(DriveRequest::Status { offset: 0 }).unwrap()
    else {
        panic!("expected status");
    };
    let operation = status.operations.iter().find(|op| op.id == "save").unwrap();
    let export = operation.ram_export.as_ref().unwrap();
    assert_eq!(
        operation.state,
        if complete { "complete" } else { "interrupted" }
    );
    assert!(operation.finished.is_some());
    assert!(operation.message.contains(&target.to_string_lossy()[..]));
    assert_eq!(export.destination, target);
    assert_eq!(export.inventory_entries, Some(2));
    assert!(export.inventory_complete && export.populated);
    assert_eq!(export.installed, if complete { 2 } else { 1 });
    assert_eq!(
        export.bytes,
        (FIRST.len() + if complete { NEXT.len() } else { 0 }) as u64
    );
    assert_eq!(export.completed.is_some(), complete);
    assert_eq!(fs::read(target.join("a")).unwrap(), FIRST);
    assert_eq!(
        fs::read(target.join("b")).ok().as_deref(),
        complete.then_some(NEXT)
    );
    let session = status
        .ram
        .iter()
        .find(|session| session.id == "export-fixture")
        .unwrap();
    assert_eq!(session.last_flushed, Some(17));
    assert_eq!(
        session
            .last_saved
            .as_ref()
            .map(|saved| saved.path.as_path()),
        complete.then_some(target)
    );
    let (path, hash, bytes): (Vec<u8>, String, u64) = db.0.query_row(
        "SELECT path,fingerprint,bytes FROM ram_export_receipts WHERE operation='save' ORDER BY path LIMIT 1", [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    ).unwrap();
    assert_eq!(path, b"a");
    assert_eq!(hash, format!("{:x}", Sha256::digest(FIRST)));
    assert_eq!(bytes, FIRST.len() as u64);
    let measurement = crate::storage::measure(
        Arc::new(Root::open(&service.state).unwrap()),
        Arc::new(AtomicBool::new(false)),
    )
    .unwrap();
    assert!(measurement.contains(&format!(
        "Confirmed RAM export receipts: {} records",
        export.installed
    )));
}
