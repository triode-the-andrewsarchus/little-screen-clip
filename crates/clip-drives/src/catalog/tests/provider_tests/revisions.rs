//! Catalogs without a saved digest must still validate completed backup bytes.
use super::*;
use crate::discovery;

#[test]
fn metadata_only_original_requires_the_captured_root_and_full_file_revision() {
    for fault in ["contents", "inode", "root", "legacy", "changed-unknown"] {
        let fixture = fixture();
        let (mut view, mut entry) = fixture.captured_file(Path::new("file.txt"));
        assert!(
            ProviderIdentity::Original
                .open(
                    Root::open(&fixture.source.path).unwrap(),
                    &view.provider_resolver(),
                    &entry,
                    || None
                )
                .unwrap()
                .is_some()
        );
        let path = fixture.source.path.join(&entry.path);
        let modified = fs::metadata(&path).unwrap().modified().unwrap();
        match fault {
            "contents" => write_revision(&path, b"changed payload", modified),
            "inode" => {
                fs::rename(&path, path.with_extension("retained")).unwrap();
                write_revision(&path, b"changed payload", modified);
                let current = Entry::from_metadata(&entry.path, &fs::metadata(&path).unwrap());
                assert_ne!(current.inode, entry.inode);
                entry.changed = current.changed;
            }
            "root" => view.catalog.details.as_mut().unwrap().source_mount.inode += 1,
            "legacy" => view.catalog.details = None,
            "changed-unknown" => entry.changed = None,
            _ => unreachable!(),
        }
        let error = ProviderIdentity::Original
            .open(
                Root::open(&fixture.source.path).unwrap(),
                &view.provider_resolver(),
                &entry,
                || None,
            )
            .err()
            .expect(fault);
        assert!(error.to_string().contains("stale"), "{fault}: {error}");
    }
}

#[test]
fn metadata_only_catalog_rejects_same_size_mtime_backup_tampering() {
    check_backup_tampering(&fixture(), Path::new("file.txt"));
}

#[test]
fn metadata_only_backup_validation_preserves_raw_file_names() {
    use std::os::unix::ffi::OsStringExt;
    let fixture = fixture();
    let name = OsString::from_vec(b"raw-\xff.bin".to_vec());
    fs::rename(
        fixture.source.path.join("file.txt"),
        fixture.source.path.join(&name),
    )
    .unwrap();
    check_backup_tampering(&fixture, Path::new(&name));
}

fn check_backup_tampering(fixture: &Fixture, name: &Path) {
    let (view, entry) = fixture.captured_file(name);
    assert!(entry.hash.is_none());
    let version = fixture.backup().unwrap();
    assert_eq!(view.resolve(&entry).unwrap().root.path, version.path);
    let path = version.path.join(&entry.path);
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    write_revision(&path, b"changed payload", modified);
    assert_eq!(fs::metadata(&path).unwrap().len(), entry.size);
    let error = view
        .resolve(&entry)
        .err()
        .expect("Altered backup must be stale");
    assert!(error.to_string().contains("stale"), "{error}");
    write_revision(&path, b"catalog payload", modified);
    let newer = fixture.backup().unwrap();
    write_revision(&newer.path.join(&entry.path), b"changed payload", modified);
    let open = view.resolve(&entry).unwrap();
    assert_eq!(
        open.root.path, version.path,
        "an altered newest backup must fall back"
    );
    let mut bytes = [0; 15];
    open.file.read_exact_at(&mut bytes, 0).unwrap();
    assert_eq!(&bytes, b"catalog payload");
    drop(open);
    fs::remove_dir_all(&version.path).unwrap();
    assert!(view.resolve(&entry).is_err());
    assert_eq!(
        fs::read(fixture.source.path.join(&entry.path)).unwrap(),
        b"catalog payload"
    );
}

fn long_provider_history(fixture: &Fixture, version: &Backup) {
    for index in 0..160 {
        let mut unavailable = version.clone();
        unavailable.id = format!("unavailable-{index:03}");
        unavailable.path = fixture.temp.path().join(&unavailable.id);
        fixture
            .db
            .put("backup", &unavailable.id, &unavailable)
            .unwrap();
    }
}

#[test]
fn older_matching_provider_remains_available_beyond_the_first_history_page() {
    let fixture = fixture();
    let (view, entry) = fixture.captured_file(Path::new("file.txt"));
    let good = fixture.backup().unwrap();
    long_provider_history(&fixture, &good);
    let open = view.resolve(&entry).unwrap();
    assert_eq!(open.root.path, good.path);
    fixture.db.put("backup", "malformed-record", &()).unwrap();
    let open = view.resolve(&entry).unwrap();
    assert_eq!(open.root.path, good.path);
}

#[test]
#[ignore = "requires /dev/fuse and a built catalog helper"]
fn older_matching_provider_opens_through_fuse_after_newer_versions_are_unavailable() {
    let fixture = fixture();
    let catalog = fixture.capture(&DriveConfig::default()).unwrap();
    let good = fixture.backup().unwrap();
    long_provider_history(&fixture, &good);
    let process = CatalogProcess::start(&fixture, &catalog);
    assert_eq!(
        fs::read(process.mount.join("file.txt")).unwrap(),
        b"catalog payload"
    );
}

#[test]
fn missing_file_on_an_available_backup_is_stale_but_missing_backup_is_unavailable() {
    let fixture = fixture();
    let (view, entry) = fixture.captured_file(Path::new("file.txt"));
    let version = fixture.backup().unwrap();
    fs::remove_file(version.path.join(&entry.path)).unwrap();
    assert!(matches!(
        view.resolve(&entry),
        Err(crate::Error::CatalogEntryStale)
    ));

    fs::rename(&version.path, version.path.with_extension("detached")).unwrap();
    let error = view.resolve(&entry).err().unwrap();
    assert!(
        error.to_string().contains("contents unavailable"),
        "{error}"
    );
}

#[test]
#[ignore = "requires /dev/fuse and fusermount3"]
fn real_fuse_distinguishes_removed_or_replaced_files_from_an_offline_provider() {
    use std::os::unix::fs::symlink;
    let fixture = fixture();
    let catalog = fixture.capture(&DriveConfig::default()).unwrap();
    let version = fixture.backup().unwrap();
    let mount = fixture.temp.path().join("missing-file-catalog");
    fs::create_dir(&mount).unwrap();
    let fs = filesystem(&fixture.state.path, catalog.clone());
    let _session =
        server::spawn_with_original(fs, &mount, &catalog.id, fixture.source.path.clone()).unwrap();
    let original = fixture.source.path.join("file.txt");
    let path = mount.join("file.txt");
    assert_eq!(fs::read(&path).unwrap(), b"catalog payload");

    fs::remove_file(&original).unwrap();
    assert_backup_fallback_until_removed(&fixture, &version.id, &path);

    fs::create_dir(&original).unwrap();
    assert_errno(&path, libc::ESTALE);
    fs::remove_dir(&original).unwrap();
    symlink("missing-target", &original).unwrap();
    assert_errno(&path, libc::ESTALE);

    fs::rename(
        &fixture.source.path,
        fixture.source.path.with_extension("detached"),
    )
    .unwrap();
    assert_errno(&path, libc::ENOMEDIUM);
    assert_eq!(fs::metadata(&path).unwrap().len(), 15);
}

fn assert_backup_fallback_until_removed(fixture: &Fixture, backup_id: &str, path: &Path) {
    assert_eq!(fs::read(path).unwrap(), b"catalog payload");
    fixture.db.remove("backup", backup_id).unwrap();
    assert_errno(path, libc::ESTALE);
}

fn assert_errno(path: &Path, expected: i32) {
    let error = fs::read(path).unwrap_err();
    assert_eq!(error.raw_os_error(), Some(expected), "{error}");
}

#[test]
fn later_backup_cannot_substitute_a_different_source_revision_with_matching_mtime() {
    let fixture = fixture();
    let (view, entry) = fixture.captured_file(Path::new("file.txt"));
    assert!(entry.hash.is_none());
    let path = fixture.source.path.join(&entry.path);
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    write_revision(&path, b"changed payload", modified);
    let changed = Entry::from_metadata(&entry.path, &fs::metadata(&path).unwrap());
    assert!(
        !entry.same_revision(&changed),
        "control must change the source revision"
    );
    fixture.backup().unwrap();
    let error = view
        .resolve(&entry)
        .err()
        .expect("Changed source revision must be stale");
    assert!(error.to_string().contains("stale"), "{error}");
}

#[test]
fn metadata_only_providers_require_a_verified_manifest_and_source_observation() {
    for fault in [
        "checksum",
        "missing",
        "location",
        "header",
        "root",
        "root-missing",
        "entry-missing",
        "entry-path",
        "entry-changed",
        "entry-inode",
        "entry-kind",
        "entry-large",
        "digest-missing",
        "digest-invalid",
        "catalog-legacy",
    ] {
        let fixture = fixture();
        let catalog = fixture.capture(&DriveConfig::default()).unwrap();
        let mut view = filesystem(&fixture.state.path, catalog);
        let entry = view.lookup_path(Path::new("file.txt")).unwrap().unwrap().1;
        let mut version = fixture.backup().unwrap();
        let id = version.id.clone();
        match fault {
            "checksum" => version.manifest_sha256 = Some("0".repeat(64)),
            "missing" => version.manifest = None,
            "location" => {
                let renamed = version.path.with_extension("wrong.sqlite");
                fs::rename(version.manifest.as_ref().unwrap(), &renamed).unwrap();
                version.manifest = Some(renamed);
            }
            "catalog-legacy" => view.catalog.details = None,
            _ => fixture.rewrite_manifest(&mut version, |manifest| {
                if fault == "header" {
                    manifest.remove("backup", &id).unwrap();
                } else if fault == "root-missing" {
                    manifest.remove("source", "root").unwrap();
                } else if fault == "root" {
                    let mut root: Entry = manifest.get("source", "root").unwrap().unwrap();
                    root.inode += 1;
                    manifest.put("source", "root", &root).unwrap();
                } else {
                    let scan = format!("backup:{id}");
                    let mut saved = scan::entry(manifest, &scan, &entry.path).unwrap().unwrap();
                    match fault {
                        "entry-missing" => {
                            manifest
                                .0
                                .execute(
                                    "DELETE FROM entries WHERE scan=?1 AND path=?2",
                                    params![scan, entry.path.as_os_str().as_bytes()],
                                )
                                .unwrap();
                            return;
                        }
                        "entry-path" => saved.path = "another-name".into(),
                        "entry-changed" => saved.changed = None,
                        "entry-inode" => saved.inode += 1,
                        "entry-kind" => saved.kind = "directory".into(),
                        "entry-large" => saved.warning = Some("x".repeat(70_000)),
                        "digest-missing" => saved.hash = None,
                        "digest-invalid" => saved.hash = Some("not-a-sha256".into()),
                        _ => unreachable!(),
                    }
                    // Keep the lookup key independent of a deliberately invalid row path.
                    manifest
                        .0
                        .execute(
                            "UPDATE entries SET json=?1 WHERE scan=?2 AND path=?3",
                            params![
                                serde_json::to_string(&saved).unwrap(),
                                scan,
                                entry.path.as_os_str().as_bytes()
                            ],
                        )
                        .unwrap();
                }
            }),
        }
        fixture.db.put("backup", &version.id, &version).unwrap();
        let error = view.resolve(&entry).err().expect(fault);
        assert!(error.to_string().contains("stale"), "{fault}: {error}");
        assert_eq!(view.lookup_path(&entry.path).unwrap().unwrap().1.size, 15);
        assert_eq!(
            fs::read(version.path.join(&entry.path)).unwrap(),
            b"catalog payload"
        );
    }
}

#[test]
fn a_saved_catalog_digest_can_authorize_a_provider_without_optional_manifest_enrichment() {
    let fixture = fixture();
    let catalog = fixture.capture(&DriveConfig::default()).unwrap();
    let mut view = filesystem(&fixture.state.path, catalog);
    let mut entry = fingerprinted_entry(&fixture);
    assert!(entry.hash.is_some());
    let mut version = fixture.backup().unwrap();
    version.manifest = None;
    fixture.db.put("backup", &version.id, &version).unwrap();
    view.catalog.details = None;
    let original = ProviderIdentity::Original
        .open(
            Root::open(&fixture.source.path).unwrap(),
            &view.provider_resolver(),
            &entry,
            || None,
        )
        .unwrap()
        .unwrap();
    assert_eq!(original.root.path, fixture.source.path);
    drop(original);
    let open = view.resolve(&entry).unwrap();
    assert_eq!(open.root.path, version.path);
    drop(open);
    let path = version.path.join(&entry.path);
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    write_revision(&path, b"changed payload", modified);
    assert!(view.resolve(&entry).is_err());
    entry.hash = None;
    assert!(view.resolve(&entry).is_err());
}

#[test]
#[ignore = "requires /dev/fuse, fusermount3 and LITTLE_CLIP_DRIVE_MOUNT_HELPER"]
fn real_fuse_metadata_only_catalog_rejects_altered_backup_and_manifest() {
    check_fuse_revision(&fixture());
}

fn check_fuse_revision(fixture: &Fixture) {
    let catalog = fixture.capture(&DriveConfig::default()).unwrap();
    let view = filesystem(&fixture.state.path, catalog.clone());
    assert!(
        view.lookup_path(Path::new("file.txt"))
            .unwrap()
            .unwrap()
            .1
            .hash
            .is_none()
    );
    drop(view);
    let version = fixture.backup().unwrap();
    let server = CatalogProcess::start(fixture, &catalog);
    let path = server.mount.join("file.txt");
    assert_eq!(fs::read(&path).unwrap(), b"catalog payload");
    let held = File::open(&path).unwrap();
    let output = version.path.join("file.txt");
    let modified = fs::metadata(&output).unwrap().modified().unwrap();
    write_revision(&output, b"changed payload", modified);
    assert_eq!(
        fs::read(&path).unwrap_err().raw_os_error(),
        Some(libc::ESTALE)
    );
    let mut bytes = [0; 15];
    assert_eq!(
        held.read_at(&mut bytes, 0).unwrap_err().raw_os_error(),
        Some(libc::ESTALE)
    );
    drop(held);
    write_revision(&output, b"catalog payload", modified);
    assert_eq!(fs::read(&path).unwrap(), b"catalog payload");
    Store::existing(version.manifest.as_ref().unwrap(), false)
        .unwrap()
        .put("unverified", "change", &true)
        .unwrap();
    assert_eq!(
        fs::read(&path).unwrap_err().raw_os_error(),
        Some(libc::ESTALE)
    );
    assert_eq!(fs::metadata(&path).unwrap().len(), 15);
    assert_eq!(fs::read(output).unwrap(), b"catalog payload");
    drop(server);
}

#[test]
#[ignore = "requires the disposable FAT32/exFAT/NTFS guest and current FUSE helper"]
fn native_metadata_only_catalog_validates_file_backup_bytes() {
    let (_native, fixture) = native_fixture();
    check_backup_tampering(&fixture, Path::new("file.txt"));
    check_fuse_revision(&fixture);
}

#[test]
#[ignore = "requires the disposable native partition guest and current FUSE helper"]
fn native_original_revision_changes_fall_back_to_backup_and_refresh_through_fuse() {
    let native = crate::sync_edge_tests::native_fs::guest_drive();
    let mut fixture = fixture();
    fixture.drive = discovery::select(discovery::discover().unwrap(), &native.id).unwrap();
    fixture.source = Root::open(fixture.drive.mount.as_ref().unwrap()).unwrap();
    let relative = Path::new("catalog-original.txt");
    let source = fixture.source.path.join(relative);
    fs::write(&source, b"catalog payload").unwrap();
    let catalog = fixture.capture(&DriveConfig::default()).unwrap();
    let view = filesystem(&fixture.state.path, catalog.clone());
    let entry = view.lookup_path(relative).unwrap().unwrap().1;
    assert!(entry.hash.is_none());
    let original = view.resolve(&entry).unwrap();
    assert_eq!(original.root.path, fixture.source.path);
    drop(original);
    let version = fixture.backup().unwrap();
    let server = CatalogProcess::start(&fixture, &catalog);
    let path = server.mount.join(relative);
    assert_eq!(fs::read(&path).unwrap(), b"catalog payload");
    let held = File::open(&path).unwrap();
    let modified = fs::metadata(&source).unwrap().modified().unwrap();
    // Ensure even the coarsest native ctime clock advances; mtime is restored.
    std::thread::sleep(Duration::from_millis(2100));
    write_revision(&source, b"changed payload", modified);
    let changed = Entry::from_metadata(relative, &fs::metadata(&source).unwrap());
    assert_eq!(
        (changed.size, changed.modified, changed.nanos),
        (entry.size, entry.modified, entry.nanos)
    );
    if entry.same_revision(&changed) {
        assert_eq!(fixture.drive.filesystem, "vfat");
        eprintln!(
            "FAT32 rewrite left the entire metadata revision unchanged; verify against the backup fingerprint"
        );
    }
    let fallback = view.resolve(&entry).unwrap();
    assert_eq!(fallback.root.path, version.path);
    drop(fallback);
    assert_eq!(fs::read(&path).unwrap(), b"catalog payload");
    fs::rename(&source, source.with_extension("retained")).unwrap();
    assert_backup_fallback_until_removed(&fixture, &version.id, &path);
    // A replacement also requires refresh even when size and mtime match.
    write_revision(&source, b"changed payload", modified);
    let replacement = Entry::from_metadata(relative, &fs::metadata(&source).unwrap());
    assert_ne!(replacement.inode, entry.inode);
    assert_eq!(
        held.read_at(&mut [0; 1], 0).unwrap_err().raw_os_error(),
        Some(libc::ESTALE)
    );
    drop(held);
    assert_eq!(
        fs::read(&path).unwrap_err().raw_os_error(),
        Some(libc::ESTALE)
    );
    let refreshed = fixture.capture(&DriveConfig::default()).unwrap();
    let newer = CatalogProcess::start(&fixture, &refreshed);
    assert_eq!(
        fs::read(newer.mount.join(relative)).unwrap(),
        b"changed payload"
    );
    drop(newer);
    drop(server);
    fs::remove_file(source).unwrap();
    fs::remove_file(fixture.source.path.join("catalog-original.retained")).unwrap();
}
