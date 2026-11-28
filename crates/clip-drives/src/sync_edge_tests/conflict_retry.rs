//! Interrupted variants must resume under their original conflict record.
use super::*;

#[test]
fn interrupted_conflict_variants_do_not_enter_ordinary_union() {
    for original in ["report", "report.txt"] {
        retry(Fixture::new(), original);
    }
}

#[test]
#[ignore = "requires isolated FAT32, exFAT and NTFS guest source mounts"]
fn native_interrupted_conflict_variants_do_not_enter_ordinary_union() {
    for original in ["report", "report.txt"] {
        let (_media, fixture, _) = native_fs::fixture();
        retry(fixture, original);
    }
}

fn retry(fixture: Fixture, original: &str) {
    let Fixture {
        _temp,
        db,
        a,
        b,
        pair,
        cancel,
    } = fixture;
    let portable = Root::open(&a).unwrap();
    let local = Root::open(&b).unwrap();
    let run = |db: &Store, operation: Option<&str>| {
        sync::synchronize_with(
            db,
            &pair,
            (&portable, &local),
            &cancel,
            |_, _| {},
            sync::Options {
                operation,
                ..Default::default()
            },
        )
    };
    fs::write(a.join(original), b"portable edit").unwrap();
    fs::write(b.join(original), b"local edit").unwrap();
    db.0.execute_batch(
        "CREATE TABLE fault_attempts (attempts INTEGER NOT NULL);
        INSERT INTO fault_attempts VALUES(0);
        CREATE TRIGGER fail_second_variant BEFORE INSERT ON entities
        WHEN NEW.kind='sync-stage' AND json_extract(NEW.json,'$.created')=0
        BEGIN
          UPDATE fault_attempts SET attempts=attempts+1;
          SELECT CASE WHEN (SELECT attempts FROM fault_attempts)=2
                 THEN RAISE(FAIL,'interrupted conflict preservation') END;
        END;",
    )
    .unwrap();
    baseline_tests::record_operation(&db, "first");
    assert!(
        run(&db, Some("first"))
            .err()
            .unwrap()
            .to_string()
            .contains("interrupted conflict preservation")
    );
    let incomplete = db
        .list::<DriveConflict>("conflict", 0, 5)
        .unwrap()
        .pop()
        .unwrap();
    assert!(!incomplete.complete);
    let first = a.join(&incomplete.portable);
    let held = fs::File::open(&first).unwrap();
    let revision = little_clip_core::file_source::FileSource::capture_file(&held).unwrap();
    assert_eq!(fs::read(&first).unwrap(), b"portable edit");
    assert!(!b.join(&incomplete.portable).exists());
    assert!(!a.join(&incomplete.local).exists());
    db.0.execute_batch("DROP TRIGGER fail_second_variant")
        .unwrap();
    drop(db);

    let state = _temp.path().join("state");
    let service = Service::start_with_inventory(
        DriveConfig {
            ram_min_available: u64::MAX,
            ..Default::default()
        },
        state.clone(),
        std::sync::Arc::new(|| Ok(Vec::new())),
    )
    .unwrap();
    service.shutdown().unwrap();
    let reopened = Store::existing(&state.join("drives.sqlite"), false).unwrap();
    assert_completion(
        &reopened,
        "first",
        "interrupted",
        1,
        b"portable edit".len() as u64,
    );

    let changed = sync::changed(
        &reopened,
        &pair,
        &portable,
        &local,
        &std::collections::HashSet::from([first.clone()]),
        &cancel,
        Default::default(),
    )
    .unwrap();
    assert_eq!(
        changed.files, 0,
        "A variant-only event cannot mirror pending output"
    );
    assert!(!b.join(&incomplete.portable).exists());
    baseline_tests::record_operation(&reopened, "retry");
    let result = run(&reopened, Some("retry")).unwrap();
    assert_completion(
        &reopened,
        "retry",
        "running",
        3,
        (b"portable edit".len() + b"local edit".len() * 2) as u64,
    );
    assert_receipts(&reopened, &incomplete);
    assert_eq!(result.conflicts, 1);
    assert_eq!(
        result.files, 0,
        "Conflict writes must not enter ordinary union"
    );
    revision.check_file(&held).unwrap();
    let conflicts = reopened.list::<DriveConflict>("conflict", 0, 5).unwrap();
    assert_eq!(conflicts.len(), 1);
    assert!(conflicts[0].complete);
    assert_eq!(conflicts[0].id, incomplete.id);
    for root in [&a, &b] {
        assert_eq!(
            fs::read(root.join(&incomplete.portable)).unwrap(),
            b"portable edit"
        );
        assert_eq!(
            fs::read(root.join(&incomplete.local)).unwrap(),
            b"local edit"
        );
    }
    assert_eq!(fs::read(a.join(original)).unwrap(), b"portable edit");
    assert_eq!(fs::read(b.join(original)).unwrap(), b"local edit");

    // A fresh scan can reconcile ordinary edits to the now-completed variants.
    run(&reopened, None).unwrap();
    fs::write(&first, b"later user edit").unwrap();
    run(&reopened, None).unwrap();
    assert_eq!(
        fs::read(b.join(&incomplete.portable)).unwrap(),
        b"later user edit"
    );
}

fn assert_completion(db: &Store, id: &str, state: &str, installed: u64, bytes: u64) {
    let op: DriveOperation = db.get("operation", id).unwrap().unwrap();
    assert_eq!(op.state, state);
    assert_eq!(
        op.sync_completion,
        Some(SyncCompletion {
            conflict: Some(ConflictWrites { installed, bytes }),
            ..Default::default()
        })
    );
}

fn assert_receipts(db: &Store, conflict: &DriveConflict) {
    use sha2::{Digest, Sha256};
    use std::os::unix::ffi::OsStrExt;
    let mut statement = db.0.prepare("SELECT operation,origin,target,path,fingerprint,bytes FROM conflict_copy_receipts WHERE conflict=?1 ORDER BY id").unwrap();
    type Receipt = (String, String, String, Vec<u8>, String, u64);
    let actual = statement
        .query_map([&conflict.id], |r| -> rusqlite::Result<Receipt> {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        })
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    let expected = [
        (
            "first",
            "portable",
            "portable",
            &conflict.portable,
            b"portable edit".as_slice(),
        ),
        (
            "retry",
            "local",
            "portable",
            &conflict.local,
            b"local edit".as_slice(),
        ),
        (
            "retry",
            "portable",
            "local",
            &conflict.portable,
            b"portable edit".as_slice(),
        ),
        (
            "retry",
            "local",
            "local",
            &conflict.local,
            b"local edit".as_slice(),
        ),
    ]
    .map(|(op, origin, target, path, bytes)| {
        (
            op.to_owned(),
            origin.to_owned(),
            target.to_owned(),
            path.as_os_str().as_bytes().to_vec(),
            format!("{:x}", Sha256::digest(bytes)),
            bytes.len() as u64,
        )
    });
    assert_eq!(actual, expected);
}

#[test]
fn conflict_fallback_names_leave_equal_existing_files_independent() {
    occupied_names(Fixture::new());
}

#[test]
#[ignore = "requires isolated FAT32, exFAT and NTFS guest source mounts"]
fn native_conflict_fallback_names_leave_equal_existing_files_independent() {
    let (_media, fixture, _) = native_fs::fixture();
    occupied_names(fixture);
}

fn occupied_names(fixture: Fixture) {
    use sha2::{Digest, Sha256};
    let original = "report.txt";
    let portable = b"portable edit";
    let local = b"local edit";
    fs::write(fixture.a.join(original), portable).unwrap();
    fs::write(fixture.b.join(original), local).unwrap();

    let hash = format!("{:x}", Sha256::digest(portable));
    let key = format!("{:x}", Sha256::digest(hash));
    let suffix = &key[..12];
    let preferred = "report.portable.txt";
    let first = format!("report.portable-{suffix}.txt");
    let second = format!("report.portable-1-{suffix}.txt");
    fs::write(fixture.a.join(preferred), b"ordinary file").unwrap();
    fs::write(fixture.a.join(&first), portable).unwrap();
    fs::write(fixture.b.join(&second), portable).unwrap();

    fixture.run().unwrap();
    let conflicts = fixture.db.list::<DriveConflict>("conflict", 0, 5).unwrap();
    assert_eq!(conflicts.len(), 1);
    let conflict = &conflicts[0];
    assert!(conflict.complete);
    assert_eq!(
        conflict.portable,
        std::path::Path::new(&format!("report.portable-2-{suffix}.txt"))
    );
    for (root, original_content) in [(&fixture.a, portable.as_slice()), (&fixture.b, local)] {
        assert_eq!(fs::read(root.join(original)).unwrap(), original_content);
        assert_eq!(fs::read(root.join(preferred)).unwrap(), b"ordinary file");
        for name in [&first, &second] {
            assert_eq!(fs::read(root.join(name)).unwrap(), portable);
        }
        assert_eq!(fs::read(root.join(&conflict.portable)).unwrap(), portable);
        assert_eq!(fs::read(root.join(&conflict.local)).unwrap(), local);
    }
    assert_eq!(fixture.run().unwrap().conflicts, 1);
    assert_eq!(
        fixture
            .db
            .list::<DriveConflict>("conflict", 0, 5)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn scratch_inventory_is_released_after_failed_conflict_preservation() {
    failed_tree_conflict(Fixture::new());
}

#[test]
#[ignore = "requires isolated FAT32, exFAT and NTFS guest source mounts"]
fn native_failed_tree_conflict_releases_its_scratch_inventory() {
    let (_media, fixture, _) = native_fs::fixture();
    failed_tree_conflict(fixture);
}

fn failed_tree_conflict(fixture: Fixture) {
    fs::create_dir(fixture.a.join("report")).unwrap();
    fs::write(fixture.a.join("report/child"), b"portable child").unwrap();
    fs::write(fixture.b.join("report"), b"local file").unwrap();
    fixture
        .db
        .0
        .execute_batch(
            "CREATE TRIGGER reject_conflict BEFORE INSERT ON entities
             WHEN NEW.kind='conflict'
             BEGIN SELECT RAISE(FAIL,'interrupted before preserving tree'); END;",
        )
        .unwrap();
    for _ in 0..3 {
        let error = fixture.run().err().unwrap().to_string();
        assert!(
            error.contains("interrupted before preserving tree"),
            "{error}"
        );
        assert_eq!(scratch_entries(&fixture.db), 0);
    }

    fixture
        .db
        .0
        .execute_batch("DROP TRIGGER reject_conflict")
        .unwrap();
    assert_eq!(fixture.run().unwrap().conflicts, 1);
    assert_eq!(scratch_entries(&fixture.db), 0);
    assert_eq!(
        fs::read(fixture.a.join("report/child")).unwrap(),
        b"portable child"
    );
    assert_eq!(fs::read(fixture.b.join("report")).unwrap(), b"local file");
}

#[test]
fn scratch_inventory_from_a_stopped_worker_is_released_at_service_startup() {
    let fixture = Fixture::new();
    fs::write(fixture.a.join("keep"), b"confirmed user file").unwrap();
    fixture.run().unwrap();
    fixture
        .db
        .0
        .execute(
            "INSERT INTO entries SELECT 'conflict-tree:abandoned',path,parent,name,json
         FROM entries WHERE scan='edge:portable'",
            [],
        )
        .unwrap();
    assert_eq!(scratch_entries(&fixture.db), 1);
    let service = Service::start_with_inventory(
        DriveConfig {
            ram_min_available: u64::MAX,
            ..Default::default()
        },
        fixture._temp.path().join("state"),
        std::sync::Arc::new(|| Ok(Vec::new())),
    )
    .unwrap();
    service.shutdown().unwrap();
    assert_eq!(scratch_entries(&fixture.db), 0);
    let ordinary: u64 = fixture
        .db
        .0
        .query_row(
            "SELECT count(*) FROM entries WHERE scan='edge:portable'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(ordinary, 1);
    assert_eq!(
        fs::read(fixture.b.join("keep")).unwrap(),
        b"confirmed user file"
    );
}

fn scratch_entries(db: &Store) -> u64 {
    db.0.query_row(
        "SELECT count(*) FROM entries WHERE scan GLOB 'conflict-tree:*'",
        [],
        |row| row.get(0),
    )
    .unwrap()
}
