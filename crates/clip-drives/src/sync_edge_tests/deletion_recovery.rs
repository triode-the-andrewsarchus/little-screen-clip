//! Abrupt exit while an opted-in deletion holds the original in quarantine.
use super::*;
use crate::root::copy_gate::Gate;
use little_clip_core::process::CommandRequest;
use std::{
    path::Path,
    time::{Duration, Instant},
};

const EARLY: &str = "a-delete";
const HELD: &str = "z-delete";
const PAYLOAD: &[u8] = b"keep an interrupted original intact";
const PROBE: &str = "sync_edge_tests::deletion_recovery::quarantined_deletion_exit_probe";
const FIXTURE: &str = "LITTLE_CLIP_TEST_SYNC_DELETE_FIXTURE";
const OPERATION: &str = "interrupted-deletion";

#[test]
#[ignore = "parent-owned child killed at a durable deletion quarantine"]
fn quarantined_deletion_exit_probe() {
    let fixture = PathBuf::from(std::env::var_os(FIXTURE).unwrap());
    assert_eq!(
        fs::read(fixture.join("owned-deletion-probe")).unwrap(),
        PAYLOAD
    );
    let (a, b, portable_target): (PathBuf, PathBuf, bool) =
        serde_json::from_slice(&fs::read(fixture.join("roots.json")).unwrap()).unwrap();
    let (portable, local) = (Root::open(&a).unwrap(), Root::open(&b).unwrap());
    let db = Store::existing(&fixture.join("state/drives.sqlite"), false).unwrap();
    let pair: SyncPair = db.get("pair", "edge").unwrap().unwrap();
    let gate = Gate::quarantine(
        if portable_target { &portable } else { &local },
        Path::new(HELD),
    );
    let signal = fixture.join("quarantine.json");
    std::thread::spawn(move || {
        let held = gate.wait().unwrap();
        fs::write(signal, serde_json::to_vec(&held.path).unwrap()).unwrap();
        loop {
            std::thread::park();
        }
    });
    sync::synchronize_with(
        &db,
        &pair,
        (&portable, &local),
        &AtomicBool::new(false),
        |_, _| {},
        sync::Options {
            operation: Some(OPERATION),
            ..Default::default()
        },
    )
    .unwrap();
    panic!("parent must kill the worker while it holds the original");
}

fn kill_at_quarantine(fixture: &Fixture, portable_target: bool) -> PathBuf {
    let dir = fixture._temp.path();
    fs::write(dir.join("owned-deletion-probe"), PAYLOAD).unwrap();
    fs::write(
        dir.join("roots.json"),
        serde_json::to_vec(&(&fixture.a, &fixture.b, portable_target)).unwrap(),
    )
    .unwrap();
    fixture.db.put("pair", "edge", &fixture.pair).unwrap();
    baseline_tests::record_operation(&fixture.db, OPERATION);
    let mut command = CommandRequest::new(std::env::current_exe().unwrap())
        .args([PROBE, "--exact", "--ignored", "--nocapture"])
        .own_process_group()
        .die_with_parent()
        .build_command();
    let mut worker = crate::test_child::Owned(command.env(FIXTURE, dir).spawn().unwrap());
    let start = Instant::now();
    let quarantine: PathBuf = loop {
        if let Ok(bytes) = fs::read(dir.join("quarantine.json"))
            && let Ok(path) = serde_json::from_slice(&bytes)
        {
            break path;
        }
        assert!(
            worker.0.try_wait().unwrap().is_none(),
            "fixture worker exited early"
        );
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "worker did not reach quarantine"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(fs::read(&quarantine).unwrap(), PAYLOAD);
    let target = if portable_target {
        &fixture.a
    } else {
        &fixture.b
    };
    assert_eq!(quarantine.parent(), Some(target.as_path()));
    assert!(!target.join(HELD).exists());
    let operation: DriveOperation = fixture.db.get("operation", OPERATION).unwrap().unwrap();
    assert_eq!(operation.sync_completion.unwrap().removed, 1);
    worker.0.kill().unwrap();
    assert!(!worker.0.wait().unwrap().success());
    quarantine
}

#[test]
fn killed_sync_deletion_rolls_back_quarantine_before_new_comparison() {
    for portable_target in [false, true] {
        let native =
            std::env::var_os("LITTLE_CLIP_DRIVE_TEST_SOURCE_DIR").map(|_| native_fs::fixture());
        let (media, mut fixture) = match native {
            Some((media, fixture, _)) => (Some(media), fixture),
            None => (None, Fixture::new()),
        };
        let deletion_origin = if portable_target {
            &fixture.b
        } else {
            &fixture.a
        };
        for name in [EARLY, HELD] {
            fs::write(deletion_origin.join(name), PAYLOAD).unwrap();
        }
        fixture.run().unwrap();
        fixture.pair.deletions = true;
        for name in [EARLY, HELD] {
            fs::remove_file(deletion_origin.join(name)).unwrap();
        }
        let quarantine = kill_at_quarantine(&fixture, portable_target);
        fixture.pair.deletions = false;
        let db = fixture._temp.path().join("state/drives.sqlite");
        drop(fixture.db);
        fixture.db = Store::existing(&db, false).unwrap();
        fixture
            .db
            .put("pair", &fixture.pair.id, &fixture.pair)
            .unwrap();
        fixture.run().unwrap();
        let owned_name = quarantine.file_name().unwrap();
        for folder in [&fixture.a, &fixture.b] {
            assert_eq!(fs::read(folder.join(HELD)).unwrap(), PAYLOAD);
            assert!(!folder.join(owned_name).exists());
            assert!(!folder.join(EARLY).exists());
        }
        let operation: DriveOperation = fixture.db.get("operation", OPERATION).unwrap().unwrap();
        assert_eq!(operation.sync_completion.unwrap().removed, 1);
        drop(media);
    }
}
