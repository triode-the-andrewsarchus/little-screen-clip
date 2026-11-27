use super::*;

#[test]
fn file_review_rounds_observed_lengths_and_keeps_the_inventory_ephemeral() {
    let fixture = TestDrives::new(1);
    let source = fixture.temp.path().join("large");
    let path = destination(&fixture);
    let sparse = 10 * 1024 * 1024 * 1024 + 1;
    File::create(source.join("sparse"))
        .unwrap()
        .set_len(sparse)
        .unwrap();
    fs::hard_link(source.join("large-sparse"), source.join("alias")).unwrap();
    fs::create_dir(source.join("empty")).unwrap();
    std::os::unix::fs::symlink(&path, source.join("elsewhere")).unwrap();
    File::create(source.join("empty-file")).unwrap();
    let service = fixture.start_configured(DriveConfig::default(), None, fixture.image_authority());
    let info = preview(&service, BackupKind::Files, &path);
    let estimate = info.space.file_estimate.unwrap();
    let (_, capacity) = Root::open(&path).unwrap().writable_directory().unwrap();
    let unit = capacity.f_frsize;
    assert!(estimate.complete);
    assert_eq!(estimate.observed_entries, 6);
    assert_eq!(estimate.observed_files, 4);
    assert_eq!(estimate.largest_file_bytes, sparse);
    assert_eq!(estimate.logical_bytes, sparse + 2);
    assert_eq!(
        estimate.full_copy_payload_bytes,
        (sparse.div_ceil(unit) + 2) * unit
    );
    assert!(estimate.max_destination_file_bytes.is_none());
    assert!(status(&service).operations.is_empty());
    assert!(status(&service).backup_directory.is_none());
    assert!(fs::read_dir(&path).unwrap().next().is_none());
    let db = Store::existing(&service.state.join("drives.sqlite"), true).unwrap();
    let stored: u64 =
        db.0.query_row("SELECT count(*) FROM entries", [], |row| row.get(0))
            .unwrap();
    assert_eq!(stored, 0);
    service.shutdown().unwrap();
}

#[test]
fn a_busy_estimate_slot_keeps_backup_review_available() {
    let fixture = TestDrives::new(1);
    let service = fixture.start_authority(None, fixture.image_authority());
    let path = destination(&fixture);
    let permit = service.runtime.file_estimate.lock().unwrap();
    let client = service.clone();
    let (send, receive) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        send.send(preview(&client, BackupKind::Files, &path))
            .unwrap()
    });
    let reviewed = receive.recv_timeout(Duration::from_secs(3));
    drop(permit);
    worker.join().unwrap();
    let reviewed = reviewed.unwrap();
    assert!(reviewed.space.file_estimate.is_none());
    assert!(reviewed.space.available_bytes > 0);
    service.shutdown().unwrap();
}

#[test]
#[ignore = "requires an owned native FAT32 destination"]
fn fat32_size_rejection_precedes_the_first_file_install() {
    require_disposable_guest();
    if std::env::var("LITTLE_CLIP_DRIVE_TEST_FILESYSTEM")
        .ok()
        .as_deref()
        != Some("vfat")
    {
        return;
    }
    let base = PathBuf::from(std::env::var_os("LITTLE_CLIP_DRIVE_TEST_SOURCE_DIR").unwrap());
    let destination = tempfile::tempdir_in(base).unwrap();
    let fixture = TestDrives::new(1);
    let source = fixture.temp.path().join("large");
    let oversized = u64::from(u32::MAX) + 1;
    File::create(source.join("z-too-large"))
        .unwrap()
        .set_len(oversized)
        .unwrap();
    let service = fixture.start_authority(None, fixture.image_authority());
    let reviewed = preview(&service, BackupKind::Files, destination.path());
    let estimate = reviewed.space.file_estimate.as_ref().unwrap();
    assert_eq!(estimate.largest_file_bytes, oversized);
    assert_eq!(
        estimate.max_destination_file_bytes,
        Some(u64::from(u32::MAX))
    );
    let job = failed(&service, start(&reviewed, false), "FAT32 cannot store");
    let stage = job.backup_staging.unwrap();
    assert!(stage.inventory_complete);
    assert_eq!(stage.confirmed_files_and_links, 0);
    assert!(fs::read_dir(stage.path).unwrap().next().is_none());
    assert!(status(&service).backups.is_empty());
    service.shutdown().unwrap();
}
