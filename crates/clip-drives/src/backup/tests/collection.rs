use super::*;
use std::os::unix::{
    ffi::{OsStrExt, OsStringExt},
    fs::FileExt,
};

impl FileFixture {
    /// Edits after fingerprint capture, while the private version is still unpublished.
    pub(super) fn edit_before_copy(&self, mut edit: impl FnMut(u64)) -> (Result<Backup>, u64) {
        let mut attempts = 0;
        let result = self.backup(|count, _| {
            if count == 0 {
                attempts += 1;
                edit(attempts);
            }
        });
        (result, attempts)
    }

    pub(super) fn assert_only_current(&self, expected: &Backup) {
        assert_only_current(&self.db, expected);
    }
}

fn assert_only_current(db: &Store, expected: &Backup) {
    let versions = db.list::<Backup>("backup", 0, 10).unwrap();
    assert_eq!(versions.len(), 1);
    assert_eq!(versions[0].id, expected.id);
    assert_eq!(
        publication::current(db, &expected.drive, BackupKind::Files)
            .unwrap()
            .unwrap()
            .id,
        expected.id
    );
    let reference: Backup = serde_json::from_slice(
        &fs::read(expected.path.parent().unwrap().join("current-files.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(reference.id, expected.id);
    publication::check_manifest(expected, &AtomicBool::new(false)).unwrap();
}

pub(in crate::backup) fn corrupt_staged_copy(
    job: BackupJob<'_>,
    drive: &Drive,
    source: &Root,
    destination: &Root,
    first: &Backup,
) {
    let bucket = Root::open(first.path.parent().unwrap()).unwrap();
    let mut gate = crate::root::copy_gate::Gate::backup_stage(&bucket, Path::new("file"), 1);
    std::thread::scope(|scope| {
        let writer = scope.spawn(move || {
            let checkpoint = gate.wait().unwrap();
            checkpoint.file.write_all_at(&[0xff], 8).unwrap();
            gate.release();
        });
        let error = files(job, drive, source, destination, |_, _| {}).unwrap_err();
        writer.join().unwrap();
        assert!(
            error
                .to_string()
                .contains("Installed backup file failed content or identity verification"),
            "{error}"
        );
    });
    assert_only_current(job.db, first);
}

#[test]
fn corrupt_copied_output_cannot_replace_the_current_backup() {
    let fixture = FileFixture::new(b"old contents");
    let first = fixture.backup(|_, _| {}).unwrap();
    let replacement = b"new contents";
    fs::write(fixture.source.path.join("file"), replacement).unwrap();
    let job = BackupJob::untracked(&fixture.db, &fixture.cancel);
    corrupt_staged_copy(
        job,
        &fixture.drive,
        &fixture.source,
        &fixture.destination,
        &first,
    );
    assert_eq!(fs::read(first.path.join("file")).unwrap(), b"old contents");
    let retry = fixture.backup(|_, _| {}).unwrap();
    assert_eq!(fs::read(retry.path.join("file")).unwrap(), replacement);
}

#[test]
fn changed_file_is_recollected_and_manifest_describes_the_installed_revision() {
    let fixture = FileFixture::new(b"first");
    let relative = PathBuf::from(std::ffi::OsString::from_vec(b"raw-\xff".to_vec()));
    let source = fixture.source.path.join(&relative);
    fs::rename(fixture.source.path.join("file"), &source).unwrap();
    let first = fixture.backup(|_, _| {}).unwrap();
    let modified = fs::metadata(&source).unwrap().modified().unwrap();
    let (second, attempts) = fixture.edit_before_copy(|attempt| {
        if attempt == 1 {
            fs::write(&source, b"after").unwrap();
            File::open(&source)
                .unwrap()
                .set_times(fs::FileTimes::new().set_modified(modified))
                .unwrap();
        }
    });
    let second = second.unwrap();
    assert_eq!(attempts, 2);
    assert_eq!(fs::read(first.path.join(&relative)).unwrap(), b"first");
    assert_eq!(fs::read(second.path.join(&relative)).unwrap(), b"after");
    let manifest = Store::existing(second.manifest.as_ref().unwrap(), true).unwrap();
    let recorded = scan::entry(&manifest, &format!("backup:{}", second.id), &relative)
        .unwrap()
        .unwrap();
    let actual = scan::observe(&fixture.source, &relative, true, u64::MAX, &fixture.cancel)
        .unwrap()
        .unwrap();
    assert!(recorded.same_revision(&actual));
    assert_eq!(recorded.hash, actual.hash);
    let retry: serde_json::Value = manifest.get("collection-retry", "0").unwrap().unwrap();
    assert_eq!(retry["attempts"], 2);
    assert_eq!(
        retry["path"],
        serde_json::json!(relative.as_os_str().as_bytes())
    );
    assert_eq!(
        manifest
            .get::<u64>("collection", "retried_entries")
            .unwrap(),
        Some(1)
    );
    assert_eq!(
        manifest
            .get::<u8>("collection", "per_file_attempt_limit")
            .unwrap(),
        Some(3)
    );
    let started: u64 = manifest.get("collection", "started_at").unwrap().unwrap();
    let completed: u64 = manifest.get("collection", "completed_at").unwrap().unwrap();
    assert!(started > 0 && completed > 0);
    publication::check_manifest(&second, &AtomicBool::new(false)).unwrap();
}

#[test]
fn repeated_source_changes_exhaust_the_budget_without_advancing_current() {
    let fixture = FileFixture::new(b"first");
    let first = fixture.backup(|_, _| {}).unwrap();
    let (result, attempts) = fixture.edit_before_copy(|attempt| {
        fs::write(
            fixture.source.path.join("file"),
            format!("change-{attempt}"),
        )
        .unwrap();
    });
    let error = result.unwrap_err();
    assert_eq!(attempts, 3);
    assert!(error.to_string().contains("after 3 attempt(s)"), "{error}");
    assert_eq!(fs::read(first.path.join("file")).unwrap(), b"first");
    fixture.assert_only_current(&first);
}

#[test]
fn cancellation_between_capture_and_copy_stops_without_retrying_or_publishing() {
    let fixture = FileFixture::new(b"first");
    let first = fixture.backup(|_, _| {}).unwrap();
    let (result, attempts) = fixture.edit_before_copy(|_| {
        fixture
            .cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
    });
    let error = result.unwrap_err();
    assert_eq!(attempts, 1);
    assert!(error.to_string().contains("Cancelled"), "{error}");
    fixture.assert_only_current(&first);
    assert_eq!(fs::read(first.path.join("file")).unwrap(), b"first");
}

#[test]
fn cancellation_during_the_last_chunk_stops_before_installing_the_file() {
    let fixture = FileFixture::new(b"prior version");
    let first = fixture.backup(|_, _| {}).unwrap();
    let replacement = b"single chunk replacement";
    fs::write(fixture.source.path.join("file"), replacement).unwrap();
    let bucket = Root::open(first.path.parent().unwrap()).unwrap();
    let mut gate = crate::root::copy_gate::Gate::backup_stage(&bucket, Path::new("file"), 1);
    let cancel = &fixture.cancel;
    let staging = std::thread::scope(|scope| {
        let writer = scope.spawn(move || {
            let checkpoint = gate.wait().unwrap();
            assert_eq!(checkpoint.written, replacement.len() as u64);
            cancel.store(true, std::sync::atomic::Ordering::Release);
            gate.release();
            checkpoint.path.parent().unwrap().to_owned()
        });
        let error = fixture.backup(|_, _| {}).unwrap_err();
        assert!(error.to_string().contains("Cancelled"), "{error}");
        writer.join().unwrap()
    });
    assert!(!staging.join("file").exists());
    fixture.assert_only_current(&first);
    assert_eq!(fs::read(first.path.join("file")).unwrap(), b"prior version");
}

#[test]
fn file_replacement_with_a_symlink_refuses_collection_and_preserves_the_old_backup() {
    let fixture = FileFixture::new(b"first");
    let first = fixture.backup(|_, _| {}).unwrap();
    let outside = fixture.temp.path().join("outside");
    fs::write(&outside, b"outside the admitted source").unwrap();
    let source = fixture.source.path.join("file");
    let (result, attempts) = fixture.edit_before_copy(|_| {
        fs::remove_file(&source).unwrap();
        std::os::unix::fs::symlink(&outside, &source).unwrap();
    });
    let error = result.unwrap_err();
    assert_eq!(attempts, 1);
    assert!(error.to_string().contains("changed type"), "{error}");
    fixture.assert_only_current(&first);
    assert_eq!(fs::read(first.path.join("file")).unwrap(), b"first");
}
