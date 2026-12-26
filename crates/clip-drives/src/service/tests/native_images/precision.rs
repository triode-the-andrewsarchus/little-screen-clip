use super::*;
use std::os::unix::fs::MetadataExt;

const MATCH: &str = "archive-match.txt";
const CHANGED: &str = "archive-changed.txt";
const UNKNOWN: &str = "archive-unknown.txt";

#[test]
#[ignore = "requires the isolated native partition/authority guest and catalog helper"]
fn native_image_rounding_requires_a_matching_content_fingerprint() {
    crate::require_disposable_guest();
    let drive = selected(&native_fs::guest_drive());
    let source = drive.mount.as_ref().unwrap();
    let state = tempfile::tempdir().unwrap();
    let service = start_image_service(state.path());
    let save = |kind| {
        finish(
            &service,
            DriveRequest::Backup {
                drive: drive.id.clone(),
                kind,
                restore_mounted: false,
            },
        )
        .backup_publication
        .unwrap()
    };
    write_fixture(&source.join(MATCH), b"archived bytes");
    write_fixture(&source.join(CHANGED), b"archived bytes");
    let file_backup = save(BackupKind::Files);
    write_fixture(&source.join(UNKNOWN), b"metadata alone");
    finish(
        &service,
        DriveRequest::Catalog {
            drive: drive.id.clone(),
        },
    );
    let catalog = status(&service).catalogs.pop().unwrap();
    let manifest = Store::existing(
        &state
            .path()
            .join("state/catalogs")
            .join(format!("{}.sqlite", catalog.id)),
        true,
    )
    .unwrap();
    let row = crate::scan::entry(&manifest, "catalog", Path::new(UNKNOWN))
        .unwrap()
        .unwrap();
    assert!(row.hash.is_none());
    drop(manifest);

    // The sibling file tree cannot serve bytes. Its checksummed manifest can
    // still establish the revision collected before the image was taken.
    fs::rename(&file_backup.path, state.path().join("retained-tree")).unwrap();
    write_fixture(&source.join(CHANGED), b"replaced bytes");
    let image = save(BackupKind::Image);
    let catalog_request = |mount: bool| {
        let id = catalog.id.clone();
        if mount {
            DriveRequest::MountCatalog { catalog: id }
        } else {
            DriveRequest::UnmountCatalog { catalog: id }
        }
    };
    finish(&service, catalog_request(true));
    finish(
        &service,
        DriveRequest::MountImage {
            backup: image.id.clone(),
        },
    );
    let snapshot = status(&service);
    let view = snapshot
        .catalogs
        .iter()
        .find(|item| item.id == catalog.id)
        .unwrap()
        .mount
        .as_ref()
        .unwrap();
    let provider = snapshot
        .backups
        .iter()
        .find(|item| item.id == image.id)
        .unwrap()
        .mount
        .as_ref()
        .unwrap();
    // Hide the original with an unrelated mount while a bind alias survives.
    // Its superblock remains a managed view even though the path now points elsewhere.
    {
        let alias = tempfile::tempdir().unwrap();
        let cover = tempfile::tempdir().unwrap();
        let _alias = native_fs::GuestMount::attach(provider, alias.path());
        let _hidden = native_fs::GuestMount::attach(cover.path(), provider);
        let db = Store::existing(&service.state.join("drives.sqlite"), true).unwrap();
        let root = Root::open(alias.path()).unwrap();
        assert!(policy::validate_view_target(&db, &root).is_err());
        assert!(
            policy::Storage::capture(&db, &service.state, None)
                .unwrap()
                .validate_source(&root)
                .is_err()
        );
        let boundaries = policy::boundaries(&db).unwrap();
        let mounts = little_clip_core::mount_inventory::Snapshot::capture().unwrap();
        assert!(
            boundaries
                .images
                .aliases(&mounts)
                .any(|(mount, _)| mount.target == alias.path())
        );
    }
    let metadata = fs::metadata(provider.join(UNKNOWN)).unwrap();
    let lost_precision = (metadata.mtime(), metadata.mtime_nsec()) != (row.modified, row.nanos);
    let matching = fs::read(view.join(MATCH));
    if lost_precision {
        reject_unverified_manifest(state.path(), view, &file_backup.id);
        assert_eq!(
            fs::read(view.join(CHANGED)).unwrap_err().raw_os_error(),
            Some(libc::ESTALE)
        );
        assert_eq!(
            fs::read(view.join(UNKNOWN)).unwrap_err().raw_os_error(),
            Some(libc::ESTALE)
        );
        eprintln!(
            "Image driver lost timestamp precision for {}",
            drive.filesystem
        );
    }
    finish(&service, catalog_request(false));
    finish(&service, DriveRequest::UnmountImage { backup: image.id });
    service.shutdown().unwrap();
    assert_eq!(matching.unwrap(), b"archived bytes");
}

fn reject_unverified_manifest(state: &Path, view: &Path, backup: &str) {
    let db = Store::existing(&state.join("state/drives.sqlite"), false).unwrap();
    let saved: DriveBackup = db.get("backup", backup).unwrap().unwrap();
    let mut changed = saved.clone();
    changed.manifest_sha256 = Some("0".repeat(64));
    db.put("backup", backup, &changed).unwrap();
    let error = fs::read(view.join(MATCH)).unwrap_err();
    db.put("backup", backup, &saved).unwrap();
    assert_eq!(error.raw_os_error(), Some(libc::ESTALE));
}

fn write_fixture(path: &Path, content: &[u8]) {
    fs::write(path, content).unwrap();
    File::open(path)
        .unwrap()
        .set_times(
            fs::FileTimes::new()
                .set_modified(std::time::UNIX_EPOCH + Duration::new(1_600_000_000, 120_000_000)),
        )
        .unwrap();
}
