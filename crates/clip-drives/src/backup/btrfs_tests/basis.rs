use super::*;

#[test]
#[ignore = "requires explicitly selected native source and Btrfs destination fixtures"]
fn corrupt_reflink_output_cannot_replace_the_current_backup() {
    let fixture = Fixture::new();
    let source_dir = tempfile::tempdir_in(
        std::env::var_os("LITTLE_CLIP_DRIVE_TEST_SOURCE_DIR").expect("set native source fixture"),
    )
    .unwrap();
    let source = Root::open(source_dir.path()).unwrap();
    let destination = Root::create(&fixture.0.path().join("backups")).unwrap();
    let db = Store::open(&fixture.0.path().join("db")).unwrap();
    let drive = super::super::tests::drive(Some(source.path.clone()));
    let previous = vec![0x27; 2 * 1024 * 1024];
    fs::write(source.path.join("file"), &previous).unwrap();
    let cancel = AtomicBool::new(false);
    let job = BackupJob::untracked(&db, &cancel);
    let backup = || files(job, &drive, &source, &destination, |_, _| {});
    let first = backup().unwrap();
    let mut updated = previous.clone();
    updated[1024 * 1024..1024 * 1024 + 4096].fill(0x28);
    fs::write(source.path.join("file"), &updated).unwrap();

    super::super::tests::collection::corrupt_staged_copy(
        job,
        &drive,
        &source,
        &destination,
        &first,
    );
    assert_eq!(fs::read(first.path.join("file")).unwrap(), previous);
    let retry = backup().unwrap();
    assert!(retry.incremental);
    assert_eq!(retry.bytes_written, 256 * 1024);
    let installed = retry.path.join("file");
    assert_eq!(fs::read(&installed).unwrap(), updated);
    assert_eq!(fs::read(first.path.join("file")).unwrap(), previous);

    let usage = CommandRequest::new("btrfs")
        .args(["filesystem", "du", "--raw"])
        .arg(&installed)
        .run()
        .unwrap();
    assert!(usage.status.success());
    let output = usage.stdout_lossy();
    let mut fields = output.lines().nth(1).unwrap().split_whitespace();
    let total: u64 = fields.next().unwrap().parse().unwrap();
    let exclusive: u64 = fields.next().unwrap().parse().unwrap();
    assert_eq!(total, updated.len() as u64, "{output}");
    assert_eq!(exclusive, 256 * 1024, "{output}");
}

#[test]
#[ignore = "requires an explicitly selected writable Btrfs fixture directory"]
fn btrfs_reuses_only_a_verified_previous_version_in_the_selected_destination() {
    let fixture = Fixture::new();
    let alternate = Fixture::new();
    let source = Root::create(&fixture.0.path().join("source")).unwrap();
    let primary = Root::create(&fixture.0.path().join("backups")).unwrap();
    let secondary = Root::create(&alternate.0.path().join("backups")).unwrap();
    let db = Store::open(&fixture.0.path().join("db")).unwrap();
    let drive = super::super::tests::drive(Some(source.path.clone()));
    let content = vec![9; drive.capacity as usize];
    fs::write(source.path.join("file"), &content).unwrap();
    let input = File::open(source.path.join("file")).unwrap();
    let cancel = AtomicBool::new(false);
    let job = BackupJob::untracked(&db, &cancel);
    let first_files = files(job, &drive, &source, &primary, |_, _| {}).unwrap();
    let first_image = image_from(job, &drive, &primary, &input, |_, _| Ok(()), || Ok(())).unwrap();
    check_btrfs_basis(&db, &primary, &drive, BackupKind::Files).unwrap();
    check_btrfs_basis(&db, &primary, &drive, BackupKind::Image).unwrap();

    let previous = Root::open(&first_files.path).unwrap();
    subvolume_read_only(&previous, false).unwrap();
    let error = check_btrfs_basis(&db, &primary, &drive, BackupKind::Files).unwrap_err();
    assert!(
        error.to_string().contains("must be a read-only subvolume"),
        "{error}"
    );
    assert!(files(job, &drive, &source, &primary, |_, _| {}).is_err());
    subvolume_read_only(&previous, true).unwrap();
    let retained = first_image.path.with_extension("original");
    fs::rename(&first_image.path, &retained).unwrap();
    fs::write(&first_image.path, &content).unwrap();
    let error = check_btrfs_basis(&db, &primary, &drive, BackupKind::Image).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("image identity or revision changed"),
        "{error}"
    );

    check_btrfs_basis(&db, &secondary, &drive, BackupKind::Files).unwrap();
    check_btrfs_basis(&db, &secondary, &drive, BackupKind::Image).unwrap();
    let new_files = files(job, &drive, &source, &secondary, |_, _| {}).unwrap();
    let new_image = image_from(job, &drive, &secondary, &input, |_, _| Ok(()), || Ok(())).unwrap();
    assert_eq!(new_files.bytes_written, drive.capacity);
    assert_eq!(new_image.bytes_written, drive.capacity);
    assert!(!new_image.incremental);
    assert_eq!(fs::read(new_files.path.join("file")).unwrap(), content);
    assert_eq!(fs::read(new_image.path).unwrap(), content);
    assert_eq!(fs::read(first_files.path.join("file")).unwrap(), content);
    assert_eq!(fs::read(retained).unwrap(), content);
    // A changed destination does not hide the original bucket's previous image.
    assert!(check_btrfs_basis(&db, &primary, &drive, BackupKind::Image).is_err());
}
