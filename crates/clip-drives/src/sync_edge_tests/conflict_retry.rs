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
    let incomplete = recorded_conflicts(&db).pop().unwrap();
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
    reopen_registry(&state);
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
    let conflicts = recorded_conflicts(&reopened);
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
    let conflicts = recorded_conflicts(&fixture.db);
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
    assert_eq!(recorded_conflicts(&fixture.db).len(), 1);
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
    reopen_registry(&fixture._temp.path().join("state"));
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

#[test]
fn conflict_lifecycle_rejects_an_unindexed_conflict_before_writing_variants() {
    reject_path_registration(Fixture::new());
}

fn reject_path_registration(fixture: Fixture) {
    fs::write(fixture.a.join("report.txt"), b"portable edit").unwrap();
    fs::write(fixture.b.join("report.txt"), b"local edit").unwrap();
    fixture
        .db
        .0
        .execute_batch(
            "CREATE TRIGGER reject_path BEFORE INSERT ON conflict_paths
         BEGIN SELECT RAISE(FAIL,'conflict path registration interrupted'); END;",
        )
        .unwrap();
    let message = fixture.run().err().unwrap().to_string();
    assert!(
        message.contains("conflict path registration interrupted"),
        "{message}"
    );
    assert!(recorded_conflicts(&fixture.db).is_empty());
    for (root, original) in [
        (&fixture.a, b"portable edit".as_slice()),
        (&fixture.b, b"local edit"),
    ] {
        assert_eq!(fs::read(root.join("report.txt")).unwrap(), original);
        assert!(!root.join("report.portable.txt").exists());
        assert!(!root.join("report.local.txt").exists());
    }

    fixture
        .db
        .0
        .execute_batch("DROP TRIGGER reject_path")
        .unwrap();
    assert_eq!(fixture.run().unwrap().conflicts, 1);
    let conflict = recorded_conflicts(&fixture.db).pop().unwrap();
    assert!(conflict.complete);
}

#[test]
fn conflict_lifecycle_reopens_identical_edits_only_after_the_originals_agree() {
    recurring_conflict(Fixture::new());
}

fn recurring_conflict(fixture: Fixture) {
    reopen_registry(&fixture._temp.path().join("state"));
    let path = "report.txt";
    let common = b"common before both edits";
    let portable = b"portable edit";
    let local = b"local edit";
    fs::write(fixture.a.join(path), common).unwrap();
    fixture.run().unwrap();
    let edit_both = || {
        fs::write(fixture.a.join(path), portable).unwrap();
        fs::write(fixture.b.join(path), local).unwrap();
    };
    edit_both();
    assert_eq!(fixture.run().unwrap().conflicts, 1);
    let mut first = recorded_conflicts(&fixture.db).pop().unwrap();
    first.resolved = true;
    fixture.db.put("conflict", &first.id, &first).unwrap();
    assert_eq!(fixture.run().unwrap().conflicts, 0);
    assert_eq!(recorded_conflicts(&fixture.db).len(), 1);

    for root in [&fixture.a, &fixture.b] {
        fs::write(root.join(path), common).unwrap();
    }
    fixture.run().unwrap();
    reopen_registry(&fixture._temp.path().join("state"));
    edit_both();
    assert_eq!(fixture.run().unwrap().conflicts, 1);
    assert_eq!(fixture.run().unwrap().conflicts, 1);
    let both = recorded_conflicts(&fixture.db);
    assert_eq!(both.len(), 2);
    let new = both
        .iter()
        .find(|conflict| conflict.id != first.id)
        .unwrap();
    assert!(new.complete && !new.resolved);
    assert_ne!(first.portable, new.portable);
    assert_ne!(first.local, new.local);
    for root in [&fixture.a, &fixture.b] {
        for record in [&first, new] {
            assert_eq!(fs::read(root.join(&record.portable)).unwrap(), portable);
            assert_eq!(fs::read(root.join(&record.local)).unwrap(), local);
        }
    }
}

#[test]
fn conflict_lifecycle_repairs_a_legacy_path_link_with_raw_bytes_on_restart() {
    use std::os::unix::ffi::OsStringExt;
    let fixture = Fixture::new();
    let raw = std::ffi::OsString::from_vec(b"report-\xff.txt".to_vec());
    fs::write(fixture.a.join(&raw), b"portable").unwrap();
    fs::write(fixture.b.join(&raw), b"local").unwrap();
    fixture.run().unwrap();
    let conflict = recorded_conflicts(&fixture.db).pop().unwrap();
    assert!(conflict.complete && !conflict.resolved);
    fixture
        .db
        .0
        .execute("DELETE FROM conflict_paths WHERE id=?1", [&conflict.id])
        .unwrap();

    let mut historical = conflict.clone();
    historical.id = conflict.id.split(':').next().unwrap().to_owned();
    fixture.db.remove("conflict", &conflict.id).unwrap();
    fixture
        .db
        .put("conflict", &historical.id, &historical)
        .unwrap();
    fixture
        .db
        .0
        .execute(
            "UPDATE conflict_copy_receipts SET conflict=?1 WHERE conflict=?2",
            [&historical.id, &conflict.id],
        )
        .unwrap();
    reopen_registry(&fixture._temp.path().join("state"));
    assert_eq!(fixture.run().unwrap().conflicts, 1);
    assert_eq!(recorded_conflicts(&fixture.db).len(), 1);
    for root in [&fixture.a, &fixture.b] {
        fs::write(root.join(&raw), b"same choice").unwrap();
    }
    fixture.run().unwrap();
    let recovered: DriveConflict = fixture.db.get("conflict", &historical.id).unwrap().unwrap();
    assert_eq!(recovered.path.as_os_str(), raw);
    assert!(recovered.resolved);
}

#[test]
#[ignore = "requires isolated FAT32, exFAT and NTFS guest source mounts"]
fn native_conflict_lifecycle_recovers_its_index_and_repeated_edits() {
    for exercise in [reject_path_registration, recurring_conflict] {
        let (_media, fixture, _) = native_fs::fixture();
        exercise(fixture);
    }
}

fn reopen_registry(state: &std::path::Path) {
    let service = Service::start_with_inventory(
        DriveConfig {
            ram_min_available: u64::MAX,
            ..Default::default()
        },
        state.to_owned(),
        std::sync::Arc::new(|| Ok(Vec::new())),
    )
    .unwrap();
    service.shutdown().unwrap();
}

fn recorded_conflicts(db: &Store) -> Vec<DriveConflict> {
    db.list("conflict", 0, 5).unwrap()
}

#[test]
fn confirmed_variant_receipts_survive_failed_completion_and_offline_startup() {
    recover_variant_receipt(Fixture::new(), true);
}

#[test]
fn confirmed_variant_receipts_keep_the_original_terminal_job_on_retry() {
    recover_variant_receipt(Fixture::new(), false);
}

#[test]
#[ignore = "requires isolated FAT32, exFAT and NTFS guest source mounts"]
fn native_confirmed_variant_receipts_survive_a_failed_completion() {
    let (_media, fixture, _) = native_fs::fixture();
    recover_variant_receipt(fixture, true);
}

fn recover_variant_receipt(fixture: Fixture, restart: bool) {
    let path = "report.txt";
    fs::write(fixture.a.join(path), b"portable edit").unwrap();
    fs::write(fixture.b.join(path), b"local edit").unwrap();
    fixture
        .db
        .0
        .execute_batch(
            "CREATE TRIGGER reject_conflict_copy BEFORE INSERT ON conflict_copy_receipts
             BEGIN
                 SELECT RAISE(FAIL,'variant stage retired before its receipt')
                 WHERE NOT EXISTS(SELECT 1 FROM entities WHERE kind='sync-stage');
                 SELECT RAISE(FAIL,'confirmed variant receipt interrupted');
             END;",
        )
        .unwrap();
    let run = |operation: &str| {
        sync::synchronize_with(
            &fixture.db,
            &fixture.pair,
            (&Root::open(&fixture.a)?, &Root::open(&fixture.b)?),
            &fixture.cancel,
            |_, _| {},
            sync::Options {
                operation: Some(operation),
                ..Default::default()
            },
        )
    };
    baseline_tests::record_operation(&fixture.db, "first");
    let error = run("first").err().unwrap().to_string();
    assert!(
        error.contains("confirmed variant receipt interrupted"),
        "{error}"
    );
    let conflict = recorded_conflicts(&fixture.db).pop().unwrap();
    assert!(!conflict.complete);
    assert_eq!(unpublished_copy_count(&fixture.db), 1);
    let retained = fixture.a.join(&conflict.portable);
    let installed = fs::File::open(&retained).unwrap();
    let identity = little_clip_core::file_source::FileSource::capture_file(&installed).unwrap();
    assert_eq!(fs::read(&retained).unwrap(), b"portable edit");
    assert!(!fixture.b.join(&conflict.portable).exists());
    fixture
        .db
        .0
        .execute_batch("DROP TRIGGER reject_conflict_copy")
        .unwrap();

    let expected_state = if restart {
        reopen_registry(&fixture._temp.path().join("state"));
        assert_completion(&fixture.db, "first", "interrupted", 1, 13);
        "interrupted"
    } else {
        fixture
            .db
            .update_operation("first", |operation| {
                operation.state = "failed".into();
                operation.finished = Some(1);
                Ok(())
            })
            .unwrap()
            .unwrap();
        "failed"
    };
    baseline_tests::record_operation(&fixture.db, "retry");
    assert_eq!(run("retry").unwrap().conflicts, 1);
    assert_completion(&fixture.db, "first", expected_state, 1, 13);
    assert_completion(&fixture.db, "retry", "running", 3, 33);
    assert_receipts(&fixture.db, &conflict);
    assert_eq!(unpublished_copy_count(&fixture.db), 0);
    identity.check_file(&installed).unwrap();

    reopen_registry(&fixture._temp.path().join("state"));
    assert_completion(&fixture.db, "first", expected_state, 1, 13);
    assert_receipts(&fixture.db, &conflict);
}

fn unpublished_copy_count(db: &Store) -> u64 {
    db.0.query_row(
        "SELECT count(*) FROM entities WHERE kind='installed-conflict-copy'",
        [],
        |row| row.get(0),
    )
    .unwrap()
}
