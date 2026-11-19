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
    let run = |db: &Store| sync::synchronize(db, &pair, &portable, &local, &cancel, |_, _| {});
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
    assert!(
        run(&db)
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

    let reopened = Store::existing(&_temp.path().join("state/drives.sqlite"), false).unwrap();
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
    let result = run(&reopened).unwrap();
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
    run(&reopened).unwrap();
    fs::write(&first, b"later user edit").unwrap();
    run(&reopened).unwrap();
    assert_eq!(
        fs::read(b.join(&incomplete.portable)).unwrap(),
        b"later user edit"
    );
}
