//! Guest-only application checks on owned native partition mounts.
use super::*;
use crate::{backup, catalog, scan};
use little_clip_core::{kernel_interface, process::CommandRequest};
use std::{
    fs::{File, FileTimes},
    os::unix::{
        ffi::OsStringExt,
        fs::{MetadataExt, PermissionsExt},
    },
    path::Path,
    time::{Duration, UNIX_EPOCH},
};

pub(crate) fn guest_partition() -> Drive {
    crate::require_disposable_guest();
    let source = PathBuf::from(std::env::var_os("LITTLE_CLIP_DRIVE_TEST_SOURCE_DIR").unwrap());
    let device = PathBuf::from(std::env::var_os("LITTLE_CLIP_DRIVE_TEST_DEVICE").unwrap());
    assert_eq!(source, Path::new("/work/media"));
    let filesystem = std::env::var("LITTLE_CLIP_DRIVE_TEST_FILESYSTEM").unwrap();
    let uuid = std::env::var("LITTLE_CLIP_DRIVE_TEST_UUID").unwrap();
    let capacity = std::env::var("LITTLE_CLIP_DRIVE_TEST_CAPACITY")
        .unwrap()
        .parse()
        .unwrap();
    let part_uuid = std::env::var("LITTLE_CLIP_DRIVE_TEST_PARTUUID")
        .ok()
        .filter(|value| !value.is_empty());
    Drive {
        id: part_uuid
            .as_ref()
            .map(|uuid| format!("part:{uuid}"))
            .unwrap_or_else(|| format!("fs:{uuid}")),
        label: "Owned native filesystem".into(),
        device,
        mount: Some(source),
        part_uuid,
        filesystem_uuid: Some(uuid.clone()),
        filesystem,
        capacity,
        drive_capacity: capacity,
        disk_sequence: Some(
            std::env::var("LITTLE_CLIP_DRIVE_TEST_DISK_SEQUENCE")
                .unwrap()
                .parse()
                .unwrap(),
        ),
        partition_layout: None,
        removable: true,
        read_only: false,
        block_read_only: None,
        evidence: format!("owned-guest:{uuid}"),
        ambiguous: false,
    }
}

/// Observes the owned whole-volume source before a cold mount transition.
pub(crate) fn flat_source_mount() -> crate::mounts::Mount {
    let drive = guest_partition();
    let mounts = crate::mounts::inventory().unwrap();
    let observed = crate::mounts::at_target(&mounts, Path::new("/work/media"))
        .unwrap()
        .unwrap()
        .clone();
    assert_eq!(observed.root, Path::new("/"));
    assert_eq!(observed.source, drive.device);
    assert_eq!(observed.filesystem, drive.filesystem);
    observed
}

pub(crate) fn guest_drive() -> Drive {
    let drive = guest_partition();
    let source = drive.mount.as_ref().unwrap();
    let filesystem = &drive.filesystem;
    let device = &drive.device;
    let root = Root::open(source).unwrap();
    assert_eq!(
        root.reliable_revision_cache().unwrap(),
        filesystem == "btrfs",
        "Revision reuse must match the fixture filesystem's timestamp guarantees"
    );
    let identity = little_clip_core::kernel_interface::MountIdentity::pinned(
        &root.directory(Path::new(""), false).unwrap(),
    )
    .unwrap();
    let mount = crate::mounts::inventory()
        .unwrap()
        .into_iter()
        .find(|mount| mount.id == identity.mount)
        .unwrap();
    assert_eq!(&mount.filesystem, filesystem);
    assert_eq!(&mount.source, device);
    drive
}

pub(crate) fn fixture() -> (tempfile::TempDir, Fixture, Drive) {
    let mut drive = guest_drive();
    let native = tempfile::tempdir_in(drive.mount.as_ref().unwrap()).unwrap();
    let mut fixture = Fixture::new();
    fixture.a = native.path().into();
    drive.mount = Some(fixture.a.clone());
    fixture.pair.drive = drive.id.clone();
    fixture.pair.evidence = drive.evidence.clone();
    fixture.pair.local = fixture.b.clone();
    fixture.pair.relative = fixture
        .a
        .strip_prefix(drive.mount.as_ref().unwrap())
        .unwrap()
        .into();
    (native, fixture, drive)
}

impl Fixture {
    fn capture_catalog(
        &self,
        drive: &Drive,
        config: &DriveConfig,
    ) -> crate::Result<(Root, crate::Catalog)> {
        let source = Root::open(&self.a)?;
        let state = Root::create(&self._temp.path().join("catalog-state"))?;
        let catalog = catalog::capture(
            &self.db,
            &state,
            drive,
            &source,
            config,
            &self.cancel,
            |_, _| {},
        )?;
        Ok((state, catalog))
    }
    fn file_backup(
        &self,
        drive: &Drive,
        progress: impl FnMut(u64, u64),
    ) -> crate::Result<crate::DriveBackup> {
        let source = Root::open(&self.a)?;
        let destination = Root::create(&self._temp.path().join("backups"))?;
        backup::files(
            backup::BackupJob::untracked(&self.db, &self.cancel),
            drive,
            &source,
            &destination,
            progress,
        )
    }
}

fn verified_file_manifest(version: &crate::DriveBackup, retried: u64) -> Store {
    let held = kernel_interface::open_content(version.manifest.as_ref().unwrap(), false).unwrap();
    let checksum = little_clip_core::file_source::FileSource::capture_file(&held)
        .unwrap()
        .sha256(&held, &AtomicBool::new(false), Duration::MAX)
        .unwrap();
    assert_eq!(version.manifest_sha256.as_ref(), Some(&checksum));
    let manifest = Store::existing(&crate::root::anchor(&held), true).unwrap();
    let header: crate::DriveBackup = manifest.get("backup", &version.id).unwrap().unwrap();
    assert_eq!(header.fidelity, version.fidelity);
    let records: u64 = manifest
        .0
        .query_row("SELECT count(*) FROM backup_metadata", [], |row| row.get(0))
        .unwrap();
    assert_eq!(records, version.fidelity.as_ref().unwrap().entries);
    assert_eq!(
        manifest
            .get::<u64>("collection", "retried_entries")
            .unwrap(),
        Some(retried)
    );
    manifest
}

pub(crate) struct GuestMount {
    path: PathBuf,
    identity: kernel_interface::MountIdentity,
    cleanup: Option<MountCleanup>,
}
enum MountCleanup {
    Unmount,
    Writable(&'static str),
}

fn assert_backup_refused(fixture: &Fixture, drive: &Drive, reason: impl std::fmt::Display) {
    let error = fixture.file_backup(drive, |_, _| {}).unwrap_err();
    assert!(error.to_string().contains(&reason.to_string()), "{error}");
    assert!(
        fixture
            .db
            .list::<crate::DriveBackup>("backup", 0, 10)
            .unwrap()
            .is_empty()
    );
}
impl GuestMount {
    pub(crate) fn mount_request(observed: &crate::mounts::Mount) -> CommandRequest {
        crate::require_disposable_guest();
        CommandRequest::new("/usr/bin/mount")
            .arg("--internal-only")
            .arg("-t")
            .arg(&observed.filesystem)
            .arg("-o")
            .arg(std::ffi::OsString::from_vec(observed.super_options.clone()))
            .arg(&observed.source)
    }
    pub(crate) fn read_only_filesystem() -> Self {
        Self::read_only("remount,ro", "remount,rw")
    }
    pub(crate) fn read_only_view() -> Self {
        Self::read_only("remount,bind,ro", "remount,bind,rw")
    }
    fn read_only(options: &str, restore: &'static str) -> Self {
        crate::require_disposable_guest();
        let mut mount = Self::capture(Path::new("/work/media"), None);
        mount.remount(options);
        mount.cleanup = Some(MountCleanup::Writable(restore));
        mount
    }
    pub(crate) fn remount(&self, options: &str) {
        crate::require_disposable_guest();
        assert_eq!(
            kernel_interface::MountIdentity::directory(&self.path).unwrap(),
            self.identity
        );
        let result = CommandRequest::new("/usr/bin/mount")
            .arg("--internal-only")
            .args(["-o", options])
            .arg(&self.path)
            .run()
            .unwrap();
        assert!(result.status.success(), "{}", result.stderr_lossy());
    }
    pub(crate) fn writable(&mut self) {
        let Some(MountCleanup::Writable(options)) = self.cleanup.as_ref() else {
            panic!("Expected an owned read-only transition");
        };
        self.remount(options);
        self.cleanup = None;
    }
    pub(crate) fn attach(source: &Path, destination: &Path) -> Self {
        Self::start(
            CommandRequest::new("mount").arg("--bind").arg(source),
            destination,
        )
    }
    fn attach_link(source: &File, destination: &Path) -> Self {
        let (request, descriptor) = CommandRequest::new("/usr/bin/mount")
            .args(["--bind", "--no-canonicalize"])
            .inherit_handle(source)
            .unwrap();
        Self::start(
            request.arg(format!("/proc/self/fd/{descriptor}")),
            destination,
        )
    }
    pub(crate) fn start(request: CommandRequest, destination: &Path) -> Self {
        crate::require_disposable_guest();
        let result = request.arg(destination).run().unwrap();
        assert!(result.status.success(), "{}", result.stderr_lossy());
        Self::capture(destination, Some(MountCleanup::Unmount))
    }
    fn capture(destination: &Path, cleanup: Option<MountCleanup>) -> Self {
        let file = kernel_interface::pin(destination, false).unwrap();
        Self {
            path: destination.into(),
            identity: kernel_interface::MountIdentity::pinned(&file).unwrap(),
            cleanup,
        }
    }
}

impl Drop for GuestMount {
    fn drop(&mut self) {
        let Some(cleanup) = self.cleanup.take() else {
            return;
        };
        let current = kernel_interface::pin(&self.path, false)
            .and_then(|file| kernel_interface::MountIdentity::pinned(&file));
        if current.ok() == Some(self.identity) {
            if let MountCleanup::Writable(options) = cleanup {
                self.remount(options);
                return;
            }
            let path = std::ffi::CString::new(self.path.as_os_str().as_encoded_bytes()).unwrap();
            // The owned mount may itself be a symlink inode. Never follow its
            // referent when releasing this identity-checked guest fixture.
            let result = unsafe { libc::umount2(path.as_ptr(), libc::UMOUNT_NOFOLLOW) };
            assert_eq!(result, 0, "{}", std::io::Error::last_os_error());
        }
    }
}

#[test]
#[ignore = "requires the isolated removable-filesystem guest"]
fn native_read_only_collection_requires_a_read_only_filesystem_and_refuses_policy_loss() {
    let (_native, fixture, mut drive) = fixture();
    fs::write(fixture.a.join("payload"), b"stable source bytes").unwrap();
    let view = fixture._temp.path().join("read-only-view");
    fs::create_dir(&view).unwrap();
    let bind = GuestMount::attach(&fixture.a, &view);
    bind.remount("remount,bind,ro");
    let view_root = Root::open(&view).unwrap();
    let directory = view_root.directory(Path::new(""), false).unwrap();
    assert!(
        rustix::fs::fstatvfs(&directory)
            .unwrap()
            .f_flag
            .contains(rustix::fs::StatVfsMountFlags::RDONLY)
    );
    let error = Root::open_with_read_only(&view, true)
        .err()
        .expect("writable backing filesystem refused");
    assert!(
        error.to_string().contains("backing filesystem is writable"),
        "{error}"
    );
    // Ordinary collection is available through this view. The explicit stronger
    // policy alone requires a read-only backing filesystem.
    let ordinary_db = Store::open(&fixture._temp.path().join("ordinary.sqlite")).unwrap();
    let ordinary_destination =
        Root::create(&fixture._temp.path().join("ordinary-backups")).unwrap();
    let ordinary = backup::files(
        backup::BackupJob::untracked(&ordinary_db, &fixture.cancel),
        &drive,
        &view_root,
        &ordinary_destination,
        |_, _| {},
    )
    .unwrap();
    assert_eq!(
        fs::read(ordinary.path.join("payload")).unwrap(),
        b"stable source bytes"
    );
    let ordinary_manifest = verified_file_manifest(&ordinary, 0);
    assert!(
        ordinary_manifest
            .get::<String>("collection", "consistency")
            .unwrap()
            .unwrap()
            .starts_with("Per-file revision checks")
    );
    drop(directory);
    drop(view_root);
    drop(bind);

    let mut mode = GuestMount::read_only_filesystem();
    drive.read_only = true;
    let source = Root::open_with_read_only(&fixture.a, true).unwrap();
    let destination = Root::create(&fixture._temp.path().join("backups")).unwrap();
    let first = backup::files(
        backup::BackupJob::untracked(&fixture.db, &fixture.cancel),
        &drive,
        &source,
        &destination,
        |_, _| {},
    )
    .unwrap();
    assert_eq!(
        fs::read(first.path.join("payload")).unwrap(),
        b"stable source bytes"
    );
    let manifest = verified_file_manifest(&first, 0);
    assert_eq!(
        manifest
            .get::<String>("collection", "consistency")
            .unwrap()
            .as_deref(),
        Some(
            "Read-only filesystem collection; source mount and superblock checked through publication"
        )
    );
    assert_eq!(
        manifest
            .get::<bool>("collection", "source_mount_read_only_at_start")
            .unwrap(),
        Some(true)
    );
    let mut changed = false;
    let error = backup::files(
        backup::BackupJob::untracked(&fixture.db, &fixture.cancel),
        &drive,
        &source,
        &destination,
        |count, _| {
            if count == 0 && !changed {
                mode.writable();
                changed = true;
            }
        },
    )
    .unwrap_err();
    assert!(changed);
    assert!(
        error.to_string().contains("Read-only collection requires"),
        "{error}"
    );
    assert!(source.validate().is_err());
    let current: crate::DriveBackup = serde_json::from_slice(
        &fs::read(first.path.parent().unwrap().join("current-files.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(current.id, first.id);
    assert_eq!(
        fixture
            .db
            .list::<crate::DriveBackup>("backup", 0, 10)
            .unwrap()
            .len(),
        1
    );
    verified_file_manifest(&first, 0);
    assert_eq!(
        fs::read(fixture.a.join("payload")).unwrap(),
        b"stable source bytes"
    );
}

#[test]
#[ignore = "requires the isolated removable-filesystem guest"]
fn native_leaf_file_and_symlink_binds_cannot_supply_metadata_or_payloads() {
    for (same_filesystem, symlink) in [(false, false), (true, false), (false, true)] {
        let (_native, fixture, drive) = fixture();
        let outside = tempfile::tempdir_in(if same_filesystem {
            Path::new("/work/media")
        } else {
            fixture._temp.path()
        })
        .unwrap();
        let foreign = outside.path().join("foreign");
        if symlink {
            std::os::unix::fs::symlink("outside referent", &foreign).unwrap();
        } else {
            fs::write(&foreign, b"outside the admitted root").unwrap();
        }
        let target = fixture.a.join("bound-file");
        fs::write(&target, b"original portable file").unwrap();
        let source = Root::open(&fixture.a).unwrap();
        let bind = if symlink {
            GuestMount::attach_link(&kernel_interface::pin(&foreign, false).unwrap(), &target)
        } else {
            GuestMount::attach(&foreign, &target)
        };
        assert_eq!(
            fs::symlink_metadata(&foreign).unwrap().dev()
                == fs::metadata(&fixture.a).unwrap().dev(),
            same_filesystem
        );
        assert_eq!(fs::symlink_metadata(&target).unwrap().is_symlink(), symlink);
        assert_eq!(
            crate::raw_errno(source.metadata(Path::new("bound-file")).unwrap_err()),
            Some(libc::EXDEV)
        );
        let error = source
            .digest(Path::new("bound-file"), u64::MAX, &fixture.cancel)
            .unwrap_err();
        assert_eq!(crate::raw_errno(error), Some(libc::EXDEV));
        assert_backup_refused(
            &fixture,
            &drive,
            std::io::Error::from_raw_os_error(libc::EXDEV),
        );
        drop(bind);
        assert_eq!(fs::read(&target).unwrap(), b"original portable file");
        if symlink {
            assert_eq!(
                fs::read_link(&foreign).unwrap(),
                Path::new("outside referent")
            );
        } else {
            assert_eq!(fs::read(&foreign).unwrap(), b"outside the admitted root");
        }
    }
}

#[test]
#[ignore = "requires the isolated removable-filesystem guest"]
fn native_union_and_concurrent_edits_keep_both_variants() {
    use sha2::{Digest, Sha256};

    let (_native, fixture, _) = fixture();
    fs::write(fixture.a.join("portable.txt"), b"portable").unwrap();
    fs::write(fixture.b.join("local.txt"), b"local").unwrap();
    fixture.run().unwrap();
    assert_eq!(
        fs::read(fixture.b.join("portable.txt")).unwrap(),
        b"portable"
    );
    assert_eq!(fs::read(fixture.a.join("local.txt")).unwrap(), b"local");
    fs::write(fixture.a.join("same.txt"), b"base").unwrap();
    fixture.run().unwrap();
    let observed = fs::metadata(fixture.a.join("same.txt"))
        .unwrap()
        .modified()
        .unwrap();
    for (root, bytes) in [(&fixture.a, b"port"), (&fixture.b, b"locl")] {
        fs::write(root.join("same.txt"), bytes).unwrap();
        File::open(root.join("same.txt"))
            .unwrap()
            .set_times(FileTimes::new().set_modified(observed))
            .unwrap();
    }
    // Both names belong to ordinary files, including the one with equal bytes.
    let hash = format!("{:x}", Sha256::digest(b"port"));
    let key = format!("{:x}", Sha256::digest(hash.as_bytes()));
    let preferred = Path::new("same.portable.txt");
    let occupied = PathBuf::from(format!("same.portable-{}.txt", &key[..12]));
    let fallback = PathBuf::from(format!("same.portable-1-{}.txt", &key[..12]));
    let user_bytes = b"independent user file occupying the conflict name";
    fs::write(fixture.b.join(preferred), b"port").unwrap();
    fs::write(fixture.a.join(&occupied), user_bytes).unwrap();
    fixture.run().unwrap();
    let conflicts = fixture
        .db
        .list::<DriveConflict>("conflict", 0, 100)
        .unwrap();
    assert_eq!(conflicts.len(), 1);
    assert!(conflicts[0].complete);
    assert_eq!(conflicts[0].portable, fallback);
    assert_eq!(conflicts[0].local, Path::new("same.local.txt"));
    for root in [&fixture.a, &fixture.b] {
        assert_eq!(fs::read(root.join(preferred)).unwrap(), b"port");
        assert_eq!(fs::read(root.join(&occupied)).unwrap(), user_bytes);
        assert_eq!(
            fs::read(root.join(&conflicts[0].portable)).unwrap(),
            b"port"
        );
        assert_eq!(fs::read(root.join(&conflicts[0].local)).unwrap(), b"locl");
    }
    fixture.run().unwrap();
    assert_eq!(
        fixture
            .db
            .list::<DriveConflict>("conflict", 0, 100)
            .unwrap()
            .len(),
        1
    );
}

#[test]
#[ignore = "requires the isolated removable-filesystem guest"]
fn native_deletion_policy_preserves_edits_and_requires_opt_in() {
    let (_native, mut fixture, _) = fixture();
    fs::write(fixture.a.join("keep.txt"), b"baseline").unwrap();
    fixture.run().unwrap();
    fs::remove_file(fixture.a.join("keep.txt")).unwrap();
    fixture.run().unwrap();
    assert_eq!(fs::read(fixture.a.join("keep.txt")).unwrap(), b"baseline");
    fixture.pair.deletions = true;
    fs::remove_file(fixture.a.join("keep.txt")).unwrap();
    fs::write(fixture.b.join("keep.txt"), b"edited while absent").unwrap();
    fixture.run().unwrap();
    assert_eq!(
        fs::read(fixture.a.join("keep.txt")).unwrap(),
        b"edited while absent"
    );
    fs::write(fixture.a.join("remove.txt"), b"unchanged").unwrap();
    fixture.run().unwrap();
    fs::remove_file(fixture.a.join("remove.txt")).unwrap();
    fixture.run().unwrap();
    assert!(!fixture.a.join("remove.txt").exists());
    assert!(!fixture.b.join("remove.txt").exists());
}

#[test]
#[ignore = "requires the isolated removable-filesystem guest"]
fn native_delete_on_drive_requires_atomic_quarantine() {
    let (_native, mut fixture, drive) = fixture();
    fs::write(fixture.a.join("delete.txt"), b"original content").unwrap();
    fixture.run().unwrap();
    fixture.pair.deletions = true;
    fs::remove_file(fixture.b.join("delete.txt")).unwrap();
    let source = fixture.a.join("delete.txt");

    if let Err(error) = fixture.run() {
        assert_eq!(drive.filesystem, "fuseblk", "{error}");
        assert!(
            error.to_string().contains("atomic no-overwrite rename"),
            "{error}"
        );
        assert_eq!(fs::read(&source).unwrap(), b"original content");
        assert_eq!(fs::read_dir(&fixture.a).unwrap().count(), 1);
    } else {
        assert!(!source.exists());
    }
    assert!(!fixture.b.join("delete.txt").exists());
}

#[test]
#[ignore = "requires the isolated removable-filesystem guest"]
fn native_file_backups_keep_versions_and_observed_timestamps() {
    let (_native, fixture, drive) = fixture();
    let relative = Path::new("nested/Unicode Ω name.txt");
    fs::create_dir(fixture.a.join("nested")).unwrap();
    fs::write(fixture.a.join(relative), b"first version").unwrap();
    File::open(fixture.a.join(relative))
        .unwrap()
        .set_times(
            FileTimes::new().set_modified(UNIX_EPOCH + Duration::new(1_600_000_000, 125_000_000)),
        )
        .unwrap();
    let observed = fs::metadata(fixture.a.join(relative)).unwrap();
    let first = fixture.file_backup(&drive, |_, _| {}).unwrap();
    assert!(!first.incremental);
    assert_eq!(
        fs::read(first.path.join(relative)).unwrap(),
        b"first version"
    );
    assert_eq!(
        fs::metadata(first.path.join(relative))
            .unwrap()
            .modified()
            .unwrap(),
        observed.modified().unwrap()
    );
    assert_eq!(
        first.path.parent().unwrap().file_name().unwrap(),
        drive
            .part_uuid
            .clone()
            .unwrap_or_else(|| format!("fs-{}", drive.filesystem_uuid.as_ref().unwrap()))
            .as_str()
    );
    let database = verified_file_manifest(&first, 0);
    let entry = scan::entry(&database, &format!("backup:{}", first.id), relative)
        .unwrap()
        .unwrap();
    assert_eq!(
        (entry.modified, entry.nanos),
        (observed.mtime(), observed.mtime_nsec())
    );
    assert!(entry.hash.is_some());
    fs::write(fixture.a.join(relative), b"second version").unwrap();
    let second = fixture.file_backup(&drive, |_, _| {}).unwrap();
    assert!(!second.incremental);
    assert_eq!(
        fs::read(first.path.join(relative)).unwrap(),
        b"first version"
    );
    assert_eq!(
        fs::read(second.path.join(relative)).unwrap(),
        b"second version"
    );
}

#[test]
#[ignore = "requires the isolated removable-filesystem guest"]
fn native_live_backup_retries_preserved_timestamp_edits_and_bounds_unstable_sources() {
    let (_native, fixture, drive) = fixture();
    let path = fixture.a.join("changing.txt");
    fs::write(&path, b"false-0").unwrap();
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    let source = Root::open(&fixture.a).unwrap();
    let destination = Root::create(&fixture._temp.path().join("backups")).unwrap();
    let mut current = backup::files(
        backup::BackupJob::untracked(&fixture.db, &fixture.cancel),
        &drive,
        &source,
        &destination,
        |_, _| {},
    )
    .unwrap();
    for continuous in [false, true] {
        let mut changes = 0;
        let result = backup::files(
            backup::BackupJob::untracked(&fixture.db, &fixture.cancel),
            &drive,
            &source,
            &destination,
            |count, _| {
                if count == 0 && (continuous || changes == 0) {
                    changes += 1;
                    fs::write(&path, format!("{continuous}-{changes}")).unwrap();
                    File::open(&path)
                        .unwrap()
                        .set_times(FileTimes::new().set_modified(modified))
                        .unwrap();
                }
            },
        );
        if continuous {
            let error = result.unwrap_err();
            assert_eq!(changes, 3);
            assert!(error.to_string().contains("after 3 attempt(s)"), "{error}");
            assert_eq!(
                fixture
                    .db
                    .list::<crate::DriveBackup>("backup", 0, 10)
                    .unwrap()
                    .len(),
                2
            );
            let reference: crate::DriveBackup = serde_json::from_slice(
                &fs::read(current.path.parent().unwrap().join("current-files.json")).unwrap(),
            )
            .unwrap();
            assert_eq!(reference.id, current.id);
        } else {
            let version = result.unwrap();
            assert_eq!(changes, 1);
            assert_eq!(
                fs::read(current.path.join("changing.txt")).unwrap(),
                b"false-0"
            );
            assert_eq!(
                fs::read(version.path.join("changing.txt")).unwrap(),
                b"false-1"
            );
            let manifest = verified_file_manifest(&version, 1);
            let actual = source
                .digest(Path::new("changing.txt"), u64::MAX, &fixture.cancel)
                .unwrap();
            assert_eq!(
                scan::entry(
                    &manifest,
                    &format!("backup:{}", version.id),
                    Path::new("changing.txt")
                )
                .unwrap()
                .unwrap()
                .hash,
                Some(actual)
            );
            current = version;
        }
    }
    assert_eq!(
        fs::read(current.path.join("changing.txt")).unwrap(),
        b"false-1"
    );
}

#[test]
#[ignore = "requires the isolated removable-filesystem guest"]
fn native_attribute_only_source_changes_are_recollected_when_exposed() {
    let (_native, fixture, drive) = fixture();
    let path = fixture.a.join("stable.txt");
    fs::write(&path, b"stable").unwrap();
    match rustix::fs::setxattr(
        &path,
        "user.live",
        b"before",
        rustix::fs::XattrFlags::empty(),
    ) {
        Ok(()) => (),
        Err(error) => {
            assert!(
                matches!(
                    error,
                    rustix::io::Errno::OPNOTSUPP | rustix::io::Errno::PERM
                ),
                "{error}"
            );
            eprintln!(
                "{} does not expose writable user attributes: {error}",
                drive.filesystem
            );
            return;
        }
    }
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    let source = Root::open(&fixture.a).unwrap();
    let destination = Root::create(&fixture._temp.path().join("backups")).unwrap();
    let mut attempts = 0;
    let version = backup::files(
        backup::BackupJob::untracked(&fixture.db, &fixture.cancel),
        &drive,
        &source,
        &destination,
        |count, _| {
            if count == 0 {
                attempts += 1;
                if attempts == 1 {
                    rustix::fs::setxattr(
                        &path,
                        "user.live",
                        b"after",
                        rustix::fs::XattrFlags::empty(),
                    )
                    .unwrap();
                    File::open(&path)
                        .unwrap()
                        .set_times(FileTimes::new().set_modified(modified))
                        .unwrap();
                }
            }
        },
    )
    .unwrap();
    assert_eq!(attempts, 2);
    assert_eq!(version.bytes_written, 6);
    let mut value = [0; 64];
    let count =
        rustix::fs::getxattr(version.path.join("stable.txt"), "user.live", &mut value[..]).unwrap();
    assert_eq!(&value[..count], b"after");
    assert_eq!(
        fs::read(version.path.join("stable.txt")).unwrap(),
        b"stable"
    );
    verified_file_manifest(&version, 1);
}

#[test]
#[ignore = "requires the isolated removable-filesystem guest"]
fn native_backup_destinations_disclose_coerced_modes_owner_times_and_missing_attributes() {
    let (_native, fixture, mut drive) = fixture();
    let destination = Root::open(&fixture.a).unwrap();
    let source = Root::open(&fixture.b).unwrap();
    let path = fixture.b.join("file");
    fs::write(&path, b"complete file contents").unwrap();
    fs::hard_link(&path, fixture.b.join("alias")).unwrap();
    std::os::unix::fs::chown(&path, Some(1001), Some(1002)).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    File::open(&path)
        .unwrap()
        .set_times(
            FileTimes::new().set_modified(UNIX_EPOCH + Duration::new(1_600_000_000, 123_456_789)),
        )
        .unwrap();
    rustix::fs::setxattr(
        &path,
        "user.source",
        b"source attribute",
        rustix::fs::XattrFlags::empty(),
    )
    .unwrap();
    let format = drive.filesystem.clone();
    drive.mount = Some(fixture.b.clone());
    drive.filesystem = "tmpfs".into();
    drive.evidence = "owned guest tmpfs source for native destination checks".into();
    let version = backup::files(
        backup::BackupJob::untracked(&fixture.db, &fixture.cancel),
        &drive,
        &source,
        &destination,
        |_, _| {},
    )
    .unwrap();
    let target = version.path.join("file");
    let actual = fs::metadata(&target).unwrap();
    let expected = fs::metadata(&path).unwrap();
    let manifest = verified_file_manifest(&version, 0);
    let json: String = manifest
        .0
        .query_row(
            "SELECT json FROM backup_metadata WHERE path=?1",
            [b"file".as_slice()],
            |row| row.get(0),
        )
        .unwrap();
    let facts: serde_json::Value = serde_json::from_str(&json).unwrap();
    let omitted = |field: &str| {
        facts["omissions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["field"] == field)
    };
    if (actual.uid(), actual.gid()) != (1001, 1002) {
        assert!(omitted("ownership"));
    }
    if actual.mode() & 0o7777 != 0o640 {
        assert!(omitted("mode"));
    }
    if (actual.mtime(), actual.mtime_nsec()) != (expected.mtime(), expected.mtime_nsec()) {
        assert!(omitted("modification_time"));
    }
    let mut bytes = [0; 64];
    match rustix::fs::getxattr(&target, "user.source", &mut bytes[..]) {
        Ok(count) if &bytes[..count] == b"source attribute" => (),
        _ => assert!(omitted("extended_attribute")),
    }
    if format == "vfat" || format == "exfat" {
        assert_ne!(actual.mode() & 0o7777, 0o640);
        assert!(omitted("mode"));
        assert!(omitted("extended_attribute"));
        assert!(version.fidelity.as_ref().unwrap().omitted_fields > 0);
        assert!(omitted("hard_links"));
        assert_eq!(
            version.bytes_written,
            2 * b"complete file contents".len() as u64
        );
        assert_ne!(
            actual.ino(),
            fs::metadata(version.path.join("alias")).unwrap().ino()
        );
    } else {
        assert!(!omitted("hard_links"));
        assert_eq!(
            version.bytes_written,
            b"complete file contents".len() as u64
        );
        assert_eq!(
            actual.ino(),
            fs::metadata(version.path.join("alias")).unwrap().ino()
        );
        assert_eq!(actual.nlink(), 2);
    }
    assert_eq!(fs::read(target).unwrap(), b"complete file contents");
    assert_eq!(
        fs::read(version.path.join("alias")).unwrap(),
        b"complete file contents"
    );
    let alias_json: String = manifest
        .0
        .query_row(
            "SELECT json FROM backup_metadata WHERE path=?1",
            [b"alias".as_slice()],
            |row| row.get(0),
        )
        .unwrap();
    let alias_facts: serde_json::Value = serde_json::from_str(&alias_json).unwrap();
    if format == "vfat" || format == "exfat" {
        assert!(
            alias_facts["omissions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["field"] == "hard_links")
        );
        assert!(
            facts["omissions"]
                .as_array()
                .unwrap()
                .iter()
                .chain(alias_facts["omissions"].as_array().unwrap())
                .any(|item| item["field"] == "hard_links" && item["errno"].is_number())
        );
    }
    assert_eq!(
        facts["attributes"][0]["value"],
        serde_json::json!(b"source attribute".as_slice())
    );
    eprintln!(
        "{format} destination: {:?}; per-path report {}",
        version.fidelity, facts["omissions"]
    );
}

#[test]
#[ignore = "requires the isolated removable-filesystem guest"]
fn native_hard_link_sources_retain_aliases_and_refuse_divergent_captured_attributes() {
    let (_native, fixture, drive) = fixture();
    let file = fixture.a.join("file");
    fs::write(&file, b"shared bytes").unwrap();
    if let Err(error) = fs::hard_link(&file, fixture.a.join("alias")) {
        assert!(
            matches!(error.raw_os_error(), Some(libc::EPERM | libc::EOPNOTSUPP)),
            "{error}"
        );
        assert!(matches!(drive.filesystem.as_str(), "vfat" | "exfat"));
        eprintln!(
            "{} does not support source hard links: {error}",
            drive.filesystem
        );
        return;
    }
    rustix::fs::setxattr(
        &file,
        "user.live",
        b"before",
        rustix::fs::XattrFlags::empty(),
    )
    .unwrap();
    let first = fixture.file_backup(&drive, |_, _| {}).unwrap();
    assert_eq!(first.bytes_written, b"shared bytes".len() as u64);
    let actual = fs::metadata(first.path.join("file")).unwrap();
    assert_eq!(actual.nlink(), 2);
    assert_eq!(
        actual.ino(),
        fs::metadata(first.path.join("alias")).unwrap().ino()
    );
    verified_file_manifest(&first, 0);
    let modified = fs::metadata(&file).unwrap().modified().unwrap();
    let mut edited = false;
    let error = fixture
        .file_backup(&drive, |count, _| {
            if count == 1 && !edited {
                rustix::fs::setxattr(
                    &file,
                    "user.live",
                    b"after",
                    rustix::fs::XattrFlags::empty(),
                )
                .unwrap();
                File::open(&file)
                    .unwrap()
                    .set_times(FileTimes::new().set_modified(modified))
                    .unwrap();
                edited = true;
            }
        })
        .unwrap_err();
    assert!(edited);
    assert!(
        error
            .to_string()
            .contains("Hard-linked source revisions differ"),
        "{error}"
    );
    let versions = fixture
        .db
        .list::<crate::DriveBackup>("backup", 0, 10)
        .unwrap();
    assert_eq!(versions.len(), 1);
    assert_eq!(versions[0].id, first.id);
    let reference: crate::DriveBackup = serde_json::from_slice(
        &fs::read(first.path.parent().unwrap().join("current-files.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(reference.id, first.id);
    for name in ["file", "alias"] {
        assert_eq!(fs::read(first.path.join(name)).unwrap(), b"shared bytes");
        let mut value = [0; 64];
        let count =
            rustix::fs::getxattr(first.path.join(name), "user.live", &mut value[..]).unwrap();
        assert_eq!(&value[..count], b"before");
    }
    verified_file_manifest(&first, 0);
}

#[test]
#[ignore = "requires the isolated removable-filesystem guest"]
fn native_catalog_case_exclusions_use_kernel_equivalence_before_descent() {
    for (rule, spelling) in [
        ("Future", "future"),
        ("Résumé", "résumé"),
        ("Ångström", "ångström"),
        ("Future/Inner", "future/inner"),
    ] {
        let (_native, fixture, drive) = fixture();
        fixture
            .db
            .put(
                "rule",
                "future-private",
                &DriveRule {
                    id: "future-private".into(),
                    drive: drive.id.clone(),
                    relative: rule.into(),
                    catalog: false,
                    index: true,
                },
            )
            .unwrap();
        let actual = fixture.a.join(spelling);
        fs::create_dir_all(&actual).unwrap();
        for number in 0..32 {
            fs::write(actual.join(format!("secret-{number}")), b"not catalogued").unwrap();
        }
        fs::write(fixture.a.join("public"), b"ordinary metadata").unwrap();
        let equivalent = fixture.a.join(rule).exists();
        let (state, catalog) = fixture
            .capture_catalog(
                &drive,
                &DriveConfig {
                    catalog_max_entries: 16,
                    ..Default::default()
                },
            )
            .unwrap();
        let database = Store::existing(
            &state
                .path
                .join("catalogs")
                .join(format!("{}.sqlite", catalog.id)),
            true,
        )
        .unwrap();
        let boundary = scan::entry(&database, "catalog", Path::new(spelling))
            .unwrap()
            .unwrap();
        eprintln!("Native catalog {rule:?} / {spelling:?}: {equivalent}");
        assert_eq!(boundary.kind == "excluded", equivalent, "{rule}");
        assert_eq!(catalog.complete, equivalent, "{rule}");
        if equivalent {
            let rows = scan::Cursor::new(&database, "catalog")
                .map(|entry| entry.unwrap())
                .collect::<Vec<_>>();
            assert!(rows.iter().all(|entry| entry.hash.is_none()));
            assert!(
                !rows
                    .iter()
                    .any(|entry| entry.path != Path::new(spelling)
                        && entry.path.starts_with(spelling))
            );
            assert!(rows.iter().any(|entry| entry.path == Path::new("public")));
            assert!(
                catalog.entries <= 3,
                "Excluded subtree used the entry budget"
            );
        }
    }
}

#[test]
#[ignore = "requires the isolated removable-filesystem guest"]
fn native_catalog_exclusion_keeps_backup_and_sync_inclusion() {
    let (_native, fixture, drive) = fixture();
    fs::write(fixture.a.join("metadata.bin"), b"\x00\xffpayload").unwrap();
    fs::create_dir(fixture.a.join("excluded")).unwrap();
    fs::write(
        fixture.a.join("excluded/child.txt"),
        b"included in a full backup",
    )
    .unwrap();
    fixture
        .db
        .put(
            "rule",
            "native-excluded",
            &DriveRule {
                id: "native-excluded".into(),
                drive: drive.id.clone(),
                relative: "excluded".into(),
                catalog: false,
                index: false,
            },
        )
        .unwrap();
    let (state, catalog) = fixture
        .capture_catalog(&drive, &DriveConfig::default())
        .unwrap();
    assert!(catalog.complete);
    let facts = catalog.details.as_ref().unwrap();
    assert_eq!(facts.filesystem.as_deref(), Some(drive.filesystem.as_str()));
    assert_eq!(
        facts.mtime_resolution_ns,
        match drive.filesystem.as_str() {
            "vfat" => Some(2_000_000_000),
            "exfat" => Some(10_000_000),
            "ntfs" | "ntfs3" => Some(100),
            "fuseblk" => None,
            other => panic!("unexpected native source {other}"),
        }
    );
    assert!(facts.directory.listing_complete);
    assert!(!facts.directory.subtree_complete);
    let database = Store::existing(
        &state
            .path
            .join("catalogs")
            .join(format!("{}.sqlite", catalog.id)),
        true,
    )
    .unwrap();
    let entry = scan::entry(&database, "catalog", Path::new("metadata.bin"))
        .unwrap()
        .unwrap();
    assert_eq!(entry.size, 9);
    let observed = fs::metadata(fixture.a.join("metadata.bin")).unwrap();
    assert_eq!(
        (entry.modified, entry.nanos),
        (observed.mtime(), observed.mtime_nsec())
    );
    assert!(entry.hash.is_none());
    assert_eq!(
        scan::entry(&database, "catalog", Path::new("excluded"))
            .unwrap()
            .unwrap()
            .kind,
        "excluded"
    );
    assert!(
        scan::entry(&database, "catalog", Path::new("excluded/child.txt"))
            .unwrap()
            .is_none()
    );
    let destination = Root::create(&fixture._temp.path().join("backups")).unwrap();
    let source = Root::open(&fixture.a).unwrap();
    let version = backup::files(
        backup::BackupJob::untracked(&fixture.db, &fixture.cancel),
        &drive,
        &source,
        &destination,
        |_, _| {},
    )
    .unwrap();
    assert_eq!(
        fs::read(version.path.join("excluded/child.txt")).unwrap(),
        b"included in a full backup"
    );
    // A saved digest exists, but these source drivers cannot certify unchanged
    // revisions for metadata-only hash reuse. Do not import it by mtime/size.
    let manifest = Store::existing(version.manifest.as_ref().unwrap(), true).unwrap();
    assert!(
        scan::entry(
            &manifest,
            &format!("backup:{}", version.id),
            Path::new("metadata.bin")
        )
        .unwrap()
        .unwrap()
        .hash
        .is_some()
    );
    let later = catalog::capture(
        &fixture.db,
        &state,
        &drive,
        &source,
        &DriveConfig::default(),
        &fixture.cancel,
        |_, _| {},
    )
    .unwrap();
    let later_db = Store::existing(
        &state
            .path
            .join("catalogs")
            .join(format!("{}.sqlite", later.id)),
        true,
    )
    .unwrap();
    assert!(
        scan::entry(&later_db, "catalog", Path::new("metadata.bin"))
            .unwrap()
            .unwrap()
            .hash
            .is_none()
    );
    fixture.run().unwrap();
    assert_eq!(
        fs::read(fixture.b.join("excluded/child.txt")).unwrap(),
        b"included in a full backup"
    );
}

fn portable_permissions(fixture: &Fixture) -> fs::Permissions {
    let path = fixture.a.join("permissions-probe.txt");
    fs::write(&path, []).unwrap();
    let permissions = fs::metadata(&path).unwrap().permissions();
    fs::remove_file(path).unwrap();
    permissions
}

#[test]
#[ignore = "requires the isolated removable-filesystem guest"]
fn native_case_collisions_preserve_both_local_originals() {
    let (_native, fixture, _) = fixture();
    let probe = fixture.a.join("CaseProbe");
    fs::write(&probe, b"probe").unwrap();
    let folds_case = fixture.a.join("caseprobe").exists();
    fs::remove_file(probe).unwrap();
    for (name, bytes) in [("Case.txt", b"upper"), ("case.txt", b"lower")] {
        fs::write(fixture.b.join(name), bytes).unwrap();
        fs::set_permissions(fixture.b.join(name), portable_permissions(&fixture)).unwrap();
    }
    fs::write(fixture.a.join("y-portable"), b"native addition").unwrap();
    fs::write(fixture.b.join("z-local"), b"local addition").unwrap();
    let outcome = fixture.run();
    assert_eq!(
        fs::read(fixture.b.join("y-portable")).unwrap(),
        b"native addition"
    );
    assert_eq!(
        fs::read(fixture.a.join("z-local")).unwrap(),
        b"local addition"
    );
    assert_eq!(fs::read(fixture.b.join("Case.txt")).unwrap(), b"upper");
    assert_eq!(fs::read(fixture.b.join("case.txt")).unwrap(), b"lower");
    if folds_case {
        assert!(
            outcome.is_err(),
            "A case-fold collision needs explicit resolution"
        );
        let retained = fs::read(fixture.a.join("Case.txt")).unwrap();
        assert!(retained == b"upper" || retained == b"lower");
    } else {
        outcome.unwrap();
        assert_eq!(fs::read(fixture.a.join("Case.txt")).unwrap(), b"upper");
        assert_eq!(fs::read(fixture.a.join("case.txt")).unwrap(), b"lower");
    }
    eprintln!("Native filesystem folds ASCII case: {folds_case}");
}

#[test]
#[ignore = "requires a disposable native filesystem"]
fn native_case_alias_directories_are_never_merged() {
    let (_native, fixture, _) = fixture();
    fs::create_dir(fixture.a.join("Case")).unwrap();
    if !fixture.a.join("case").is_dir() {
        return;
    }
    fs::write(fixture.a.join("Case/portable.txt"), b"native original").unwrap();
    fs::create_dir(fixture.b.join("case")).unwrap();
    fs::write(fixture.b.join("case/local.txt"), b"local original").unwrap();
    fs::write(fixture.b.join("z-independent"), b"later file").unwrap();
    let error = fixture.run().err().expect("directory names collide");
    assert!(error.to_string().contains("equivalent name"), "{error}");
    assert!(!fixture.a.join("Case/local.txt").exists());
    assert!(!fixture.b.join("case/portable.txt").exists());
    assert_eq!(
        fs::read(fixture.b.join("Case/portable.txt")).unwrap(),
        b"native original"
    );
    assert_eq!(
        fs::read(fixture.b.join("case/local.txt")).unwrap(),
        b"local original"
    );
    assert_eq!(
        fs::read(fixture.a.join("z-independent")).unwrap(),
        b"later file"
    );
}

#[test]
#[ignore = "requires a disposable native filesystem"]
fn native_case_alias_named_events_never_fabricate_a_conflict() {
    let (_native, fixture, _) = fixture();
    fs::write(fixture.a.join("Case.txt"), b"established").unwrap();
    if !fixture.a.join("case.txt").is_file() {
        return;
    }
    fixture.run().unwrap();
    let alias = fixture.b.join("case.txt");
    let independent = fixture.b.join("z-independent");
    fs::write(&alias, b"different name").unwrap();
    fs::write(&independent, b"later file").unwrap();
    let error = sync::changed(
        &fixture.db,
        &fixture.pair,
        &Root::open(&fixture.a).unwrap(),
        &Root::open(&fixture.b).unwrap(),
        &[alias.clone(), independent].into_iter().collect(),
        &fixture.cancel,
        sync::Options::default(),
    )
    .err()
    .expect("a named event cannot compare two different stored names");
    assert!(error.to_string().contains("equivalent name"), "{error}");
    assert_eq!(fs::read(&alias).unwrap(), b"different name");
    assert_eq!(
        fs::read(fixture.a.join("Case.txt")).unwrap(),
        b"established"
    );
    assert_eq!(
        fs::read(fixture.a.join("z-independent")).unwrap(),
        b"later file"
    );
    assert_eq!(fs::read_dir(&fixture.a).unwrap().count(), 2);
    assert!(
        fixture
            .db
            .list::<DriveConflict>("conflict", 0, 10)
            .unwrap()
            .is_empty()
    );
}

#[test]
#[ignore = "requires a disposable folding native filesystem"]
fn native_case_alias_cannot_complete_a_merged_conflict_variant() {
    let (_native, fixture, _) = fixture();
    let on_drive = fixture.a.join("a-collision");
    fs::write(&on_drive, b"portable original").unwrap();
    if !fixture.a.join("A-COLLISION").is_file() {
        return;
    }
    for (folder, file) in [("Case", "upper"), ("case", "lower")] {
        let parent = fixture.b.join("a-collision").join(folder);
        fs::create_dir_all(&parent).unwrap();
        fs::write(parent.join(file), file.as_bytes()).unwrap();
    }
    for name in ["y-independent", "z-independent"] {
        fs::write(fixture.b.join(name), name.as_bytes()).unwrap();
        let error = fixture
            .run()
            .err()
            .expect("case variants cannot share a directory");
        assert!(error.to_string().contains("equivalent name"), "{error}");
        assert_eq!(fs::read(fixture.a.join(name)).unwrap(), name.as_bytes());
        assert_eq!(fs::read(&on_drive).unwrap(), b"portable original");
        assert_eq!(
            fs::read(fixture.b.join("a-collision/Case/upper")).unwrap(),
            b"upper"
        );
        assert_eq!(
            fs::read(fixture.b.join("a-collision/case/lower")).unwrap(),
            b"lower"
        );
        let saved = fixture.db.list::<DriveConflict>("conflict", 0, 10).unwrap();
        assert_eq!(saved.len(), 1);
        assert!(!saved[0].complete);
        assert!(!fixture.a.join(&saved[0].local).join("Case/lower").exists());
    }
}

fn tricky_names() -> [String; 12] {
    [
        "unsupported:name?.txt".to_string(),
        "trailing-dot.".into(),
        "trailing-space ".into(),
        "CON".into(),
        "NUL.txt".into(),
        "question?.txt".into(),
        "wild*card.txt".into(),
        "back\\slash.txt".into(),
        "control_\u{1}.bin".into(),
        "unicode_é.txt".into(),
        "unicode_e\u{301}.txt".into(),
        "n".repeat(255),
    ]
}

#[test]
#[ignore = "requires the isolated removable-filesystem guest"]
fn native_unsupported_names_preserve_literal_names_or_report_failure() {
    for directory in [false, true] {
        for name in tricky_names() {
            let (_native, fixture, _) = fixture();
            let relative = if directory {
                fs::create_dir(fixture.b.join(&name)).unwrap();
                PathBuf::from(&name).join("child.txt")
            } else {
                PathBuf::from(&name)
            };
            fs::write(fixture.b.join(&relative), b"local original").unwrap();
            fs::set_permissions(fixture.b.join(&relative), portable_permissions(&fixture)).unwrap();
            let outcome = fixture.run();
            assert_eq!(
                fs::read(fixture.b.join(&relative)).unwrap(),
                b"local original"
            );
            let listed = fs::read_dir(&fixture.a)
                .unwrap()
                .map(|entry| entry.unwrap().file_name())
                .collect::<Vec<_>>();
            match outcome {
                Ok(_) => {
                    assert_eq!(
                        listed,
                        vec![std::ffi::OsString::from(&name)],
                        "A completed copy must retain the literal requested name: {name:?} (directory: {directory})"
                    );
                    assert_eq!(
                        fs::read(fixture.a.join(&relative)).unwrap(),
                        b"local original"
                    );
                }
                Err(error) => {
                    assert!(
                        listed.is_empty(),
                        "A refused name must not leave a renamed entry: {name:?} (directory: {directory}): {error}"
                    );
                    eprintln!("Refused native name {name:?} (directory: {directory}): {error}");
                }
            }
        }
    }
}

#[test]
#[ignore = "requires a disposable VFAT character-encoding profile"]
fn native_vfat_name_encoding_preserves_literal_valid_spellings() {
    use std::os::unix::ffi::OsStrExt;
    let Ok(profile) = std::env::var("LITTLE_CLIP_DRIVE_TEST_VFAT_NAME_PROFILE") else {
        return;
    };
    let (_native, fixture, drive) = fixture();
    assert_eq!(drive.filesystem, "vfat");
    let name = match profile.as_str() {
        "cp932" => std::ffi::OsStr::from_bytes(b"name-\x83\\.txt"),
        "uni_xlate" => std::ffi::OsStr::new("name-:3001.txt"),
        _ => panic!("unknown VFAT profile"),
    };
    let local = fixture.b.join(name);
    fs::write(&local, b"literal filename").unwrap();
    fs::set_permissions(&local, portable_permissions(&fixture)).unwrap();
    fixture.run().unwrap();
    let listed: Vec<_> = fs::read_dir(&fixture.a)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(listed, [name]);
    assert_eq!(fs::read(fixture.a.join(name)).unwrap(), b"literal filename");
}

fn sync_with_independent_additions(
    fixture: &Fixture,
    named: bool,
    changed: impl IntoIterator<Item = PathBuf>,
) -> Result<sync::SyncReport> {
    let additions = [
        (
            &fixture.a,
            &fixture.b,
            "y-portable",
            b"portable bytes".as_slice(),
        ),
        (&fixture.b, &fixture.a, "z-local", b"local bytes".as_slice()),
    ];
    for (from, _, name, bytes) in additions {
        fs::write(from.join(name), bytes).unwrap();
    }
    let outcome = if named {
        let paths = changed
            .into_iter()
            .chain(additions.iter().map(|(from, _, name, _)| from.join(name)))
            .collect();
        sync::changed(
            &fixture.db,
            &fixture.pair,
            &Root::open(&fixture.a).unwrap(),
            &Root::open(&fixture.b).unwrap(),
            &paths,
            &fixture.cancel,
            sync::Options::default(),
        )
    } else {
        fixture.run()
    };
    for (_, to, name, bytes) in additions {
        assert_eq!(
            fs::read(to.join(name)).ok().as_deref(),
            Some(bytes),
            "named={named}: {:?}",
            outcome.as_ref().err()
        );
    }
    outcome
}

#[test]
#[ignore = "requires a disposable native FAT32 or exFAT source"]
fn native_unrepresentable_names_leave_both_directions_live() {
    for named in [false, true] {
        let (_native, fixture, drive) = fixture();
        if !matches!(drive.filesystem.as_str(), "vfat" | "exfat") {
            return;
        }
        let refused = ["a-question?", "b-control\u{1}", "c-trailing.", "d-folder*"];
        for name in &refused[..3] {
            fs::write(fixture.b.join(name), b"local original").unwrap();
        }
        fs::create_dir(fixture.b.join(refused[3])).unwrap();
        let child = fixture.b.join(refused[3]).join("child");
        fs::write(&child, b"local child").unwrap();
        let paths = refused[..3]
            .iter()
            .map(|name| fixture.b.join(name))
            .chain([child.clone()]);
        let error = sync_with_independent_additions(&fixture, named, paths)
            .err()
            .expect("the refused names must be reported");
        assert!(
            error.to_string().contains("4 paths with unsupported names"),
            "{error}"
        );
        assert!(error.to_string().contains("a-question?"), "{error}");
        assert!(error.to_string().contains("FAT"), "{error}");
        assert_eq!(fs::read_dir(&fixture.a).unwrap().count(), 2);
        assert_eq!(fs::read(child).unwrap(), b"local child");
        for name in &refused[..3] {
            assert_eq!(fs::read(fixture.b.join(name)).unwrap(), b"local original");
        }
        for (index, name) in refused.into_iter().enumerate() {
            fs::rename(
                fixture.b.join(name),
                fixture.b.join(format!("fixed-{index}")),
            )
            .unwrap();
        }
        fixture.run().unwrap();
        assert_eq!(
            fs::read(fixture.a.join("fixed-3/child")).unwrap(),
            b"local child"
        );
    }
}

#[test]
#[ignore = "requires an owned native FAT32 or exFAT source"]
fn native_unrepresentable_symlinks_allow_independent_sync_writes() {
    use std::os::unix::{ffi::OsStringExt, fs::symlink};
    for named in [false, true] {
        let (_native, fixture, drive) = fixture();
        if !matches!(drive.filesystem.as_str(), "vfat" | "exfat") {
            return;
        }
        if named {
            fixture.run().unwrap();
        }
        let target = PathBuf::from(std::ffi::OsString::from_vec(b"../missing-\xff".to_vec()));
        for link in ["a-reference", "b-reference"] {
            symlink(&target, fixture.b.join(link)).unwrap();
        }
        let paths = ["a-reference", "b-reference"].map(|name| fixture.b.join(name));
        let error = sync_with_independent_additions(&fixture, named, paths)
            .err()
            .expect("the unrepresentable links must be reported");
        assert!(
            error
                .to_string()
                .contains("2 paths with unsupported symbolic links"),
            "{error}"
        );
        assert!(error.to_string().contains("a-reference"), "{error}");
        assert_eq!(fs::read_dir(&fixture.a).unwrap().count(), 2);
        let mut retried_copies = 0;
        assert!(fixture.run_with(|files, _| retried_copies = files).is_err());
        assert_eq!(retried_copies, 0);
        for link in ["a-reference", "b-reference"] {
            assert_eq!(fs::read_link(fixture.b.join(link)).unwrap(), target);
            fs::remove_file(fixture.b.join(link)).unwrap();
        }
        fixture.run().unwrap();
    }
}

#[test]
#[ignore = "requires an owned native FAT32 or exFAT source"]
fn native_unrepresentable_symlinks_in_conflicts_leave_both_originals() {
    for nested in [false, true] {
        let (_native, fixture, drive) = fixture();
        if !matches!(drive.filesystem.as_str(), "vfat" | "exfat") {
            return;
        }
        let original = fixture.a.join("a-collision");
        let local = fixture.b.join("a-collision");
        fs::write(&original, b"portable original").unwrap();
        let link = if nested {
            fs::create_dir(&local).unwrap();
            local.join("child-link")
        } else {
            local
        };
        std::os::unix::fs::symlink("missing", &link).unwrap();
        fs::write(fixture.b.join("z-independent"), b"later file").unwrap();
        let error = fixture
            .run()
            .err()
            .expect("an unrepresentable conflict must be reported");
        assert!(
            error
                .to_string()
                .contains("1 path with unsupported symbolic links"),
            "{error}"
        );
        assert!(error.to_string().contains("a-collision"), "{error}");
        assert_eq!(fs::read(original).unwrap(), b"portable original");
        assert_eq!(fs::read_link(link).unwrap(), Path::new("missing"));
        assert_eq!(
            fs::read(fixture.a.join("z-independent")).unwrap(),
            b"later file"
        );
        for path in [&fixture.a, &fixture.b] {
            assert_eq!(
                fs::read_dir(path).unwrap().count(),
                2,
                "partial variants must not be installed"
            );
        }
    }
}

#[test]
#[ignore = "requires the isolated removable-filesystem guest"]
fn native_ntfs_sync_preserves_exact_new_symlink_targets() {
    use std::os::unix::{
        ffi::{OsStrExt, OsStringExt},
        fs::symlink,
    };
    for bytes in [
        b"missing".as_slice(),
        b"nested\\name".as_slice(),
        b"a//./b",
        b"/missing/absolute",
        b"../missing-\xff",
    ] {
        let (_native, fixture, drive) = fixture();
        if !matches!(drive.filesystem.as_str(), "ntfs" | "ntfs3" | "fuseblk") {
            return;
        }
        let link = std::ffi::OsString::from_vec(bytes.to_vec());
        let name = Path::new("reference");
        symlink(&link, fixture.b.join(name)).unwrap();
        fs::write(fixture.b.join("z-independent"), b"later file").unwrap();
        match fixture.run() {
            Ok(_) => assert_eq!(
                fs::read_link(fixture.a.join(name)).unwrap().as_os_str(),
                link.as_os_str(),
                "{}",
                drive.filesystem
            ),
            Err(error) => {
                assert_ne!(
                    bytes, b"missing",
                    "simple symbolic links must still copy: {error}"
                );
                assert!(
                    fs::symlink_metadata(fixture.a.join(name)).is_err(),
                    "a refused target must stay out of the final path"
                );
                let baselines: u64 = fixture
                    .db
                    .0
                    .query_row(
                        "SELECT count(*) FROM baseline WHERE path=?1",
                        [name.as_os_str().as_bytes()],
                        |row| row.get(0),
                    )
                    .unwrap();
                assert_eq!(baselines, 0);
                if error.to_string().contains("symbolic link") {
                    assert_eq!(
                        fs::read(fixture.a.join("z-independent")).unwrap(),
                        b"later file"
                    );
                    verify_sync_after_refused_link(&fixture, name);
                }
            }
        }
        assert_eq!(
            fs::read_link(fixture.b.join(name)).unwrap().as_os_str(),
            link.as_os_str()
        );
    }
}

fn verify_sync_after_refused_link(fixture: &Fixture, name: &Path) {
    fs::write(fixture.a.join("from-portable"), b"portable edit").unwrap();
    fs::write(fixture.b.join("from-local"), b"local edit").unwrap();
    let retry = fixture
        .run()
        .err()
        .expect("the unsupported link must still be reported");
    let message = retry.to_string();
    assert!(
        message.contains("symlink staging candidate") || message.contains("symbolic link"),
        "{retry}"
    );
    assert_eq!(
        fs::read(fixture.a.join("from-local")).unwrap(),
        b"local edit"
    );
    assert_eq!(
        fs::read(fixture.b.join("from-portable")).unwrap(),
        b"portable edit"
    );
    assert!(fs::symlink_metadata(fixture.a.join(name)).is_err());
    assert_eq!(fs::read_dir(&fixture.b).unwrap().count(), 4);
}

#[test]
#[ignore = "requires an owned NTFS fixture with a supported Linux driver"]
fn native_ntfs_new_symlink_refuses_late_destination_file() {
    let (_native, fixture, drive) = fixture();
    if matches!(drive.filesystem.as_str(), "ntfs" | "ntfs3" | "fuseblk") {
        verify_late_link_destination(&fixture);
    }
}

#[test]
#[ignore = "requires the isolated removable-filesystem guest"]
fn native_ntfs_stream_addresses_cannot_modify_a_base_file() {
    let (_native, fixture, drive) = fixture();
    if matches!(drive.filesystem.as_str(), "ntfs" | "fuseblk")
        && std::env::var("LITTLE_CLIP_DRIVE_TEST_NTFS_PROFILE").as_deref() == Ok("default")
    {
        let literal = Path::new("ordinary:colon.txt");
        fs::write(fixture.b.join(literal), b"literal file bytes").unwrap();
        fixture.run().unwrap();
        assert_eq!(
            fs::read(fixture.a.join(literal)).unwrap(),
            b"literal file bytes"
        );
        assert_eq!(
            fs::read_dir(&fixture.a)
                .unwrap()
                .next()
                .unwrap()
                .unwrap()
                .file_name(),
            literal.as_os_str()
        );
        return;
    }
    if !matches!(drive.filesystem.as_str(), "ntfs" | "ntfs3" | "fuseblk") {
        return;
    }
    fs::write(fixture.a.join("base.txt"), b"base original").unwrap();
    let native_stream = fixture.a.join("base.txt:stream");
    if drive.filesystem == "ntfs" {
        fs::write(&native_stream, b"existing stream").unwrap();
    }
    let root = Root::open(&fixture.a).unwrap();
    let error = root.metadata(Path::new("base.txt:stream")).unwrap_err();
    assert!(error.to_string().contains("NTFS alternate-stream"));
    assert!(root.input(Path::new("base.txt:stream")).is_err());
    assert!(
        root.ensure_directory(Path::new("folder:stream/child"))
            .is_err()
    );
    assert!(!fixture.a.join("folder").exists());
    let local = fixture.b.join("base.txt:stream");
    fs::write(&local, b"local file with colon").unwrap();
    fs::write(fixture.b.join("z-ordinary"), b"ordinary addition").unwrap();
    let error = fixture
        .run()
        .err()
        .expect("NTFS stream address was admitted");
    assert!(error.to_string().contains("NTFS alternate-stream"));
    assert_eq!(fs::read(local).unwrap(), b"local file with colon");
    assert_eq!(fs::read_dir(&fixture.a).unwrap().count(), 2);
    assert_eq!(
        fs::read(fixture.a.join("z-ordinary")).unwrap(),
        b"ordinary addition"
    );
    assert_eq!(
        fs::read(fixture.a.join("base.txt")).unwrap(),
        b"base original"
    );
    if drive.filesystem == "ntfs" {
        assert_eq!(fs::read(native_stream).unwrap(), b"existing stream");
    }
}

#[test]
#[ignore = "requires the isolated removable-filesystem guest"]
fn native_fat32_size_limit_is_refused_before_reading_sparse_payload() {
    let (_native, fixture, mut drive) = fixture();
    if drive.filesystem != "vfat" {
        return;
    }
    File::create(fixture.b.join("large.bin"))
        .unwrap()
        .set_len(u32::MAX as u64 + 1)
        .unwrap();
    let error = Root::open(&fixture.a)
        .unwrap()
        .copy(
            &Root::open(&fixture.b).unwrap(),
            crate::root::CopySpec {
                source: Path::new("large.bin"),
                destination: Path::new("large.bin"),
                destination_hash: None,
                mode: crate::root::CopyMode::Transfer {
                    source_hash: None,
                    staging: None,
                },
            },
            &fixture.cancel,
        )
        .unwrap_err();
    assert!(error.to_string().contains("FAT32"), "{error}");
    assert!(!fixture.a.join("large.bin").exists());
    drive.capacity = u32::MAX as u64 + 1;
    let error = backup::image_from(
        backup::BackupJob::untracked(&fixture.db, &fixture.cancel),
        &drive,
        &Root::open(&fixture.a).unwrap(),
        &File::open(fixture.b.join("large.bin")).unwrap(),
        |_, _| panic!("oversized FAT32 images must fail before copying"),
        || panic!("oversized FAT32 images must fail before reading input"),
    )
    .unwrap_err();
    assert!(error.to_string().contains("FAT32"), "{error}");
    assert!(fs::read_dir(&fixture.a).unwrap().next().is_none());
}

#[test]
#[ignore = "requires a disposable FAT32 guest mount"]
fn native_fat32_oversized_files_leave_unrelated_sync_live_without_payload_reads() {
    use rustix::fs::inotify::{CreateFlags, WatchFlags, add_watch, init};
    for (named, directory_conflict, ram) in [
        (false, false, false),
        (true, false, false),
        (false, true, false),
        (false, false, true),
        (true, false, true),
    ] {
        let (_native, mut fixture, drive) = fixture();
        if drive.filesystem != "vfat" {
            return;
        }
        fixture.pair.ram = ram;
        if ram {
            let stats = rustix::fs::statvfs(&fixture.b).unwrap();
            assert!(stats.f_blocks.saturating_mul(stats.f_frsize) <= u32::MAX as u64);
        }
        let name = Path::new("a-limited");
        let on_drive = fixture.a.join(name);
        let local = fixture.b.join(name);
        fs::write(&on_drive, b"portable original").unwrap();
        let oversized = if directory_conflict {
            fs::create_dir(&local).unwrap();
            local.join("child")
        } else {
            fixture.run().unwrap();
            local
        };
        File::create(&oversized)
            .unwrap()
            .set_len(u32::MAX as u64 + 1)
            .unwrap();
        let watch = init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC).unwrap();
        add_watch(&watch, &oversized, WatchFlags::OPEN).unwrap();
        fs::write(fixture.a.join("y-portable"), b"portable addition").unwrap();
        fs::write(fixture.b.join("z-local"), b"local addition").unwrap();

        let outcome = if named {
            sync::changed(
                &fixture.db,
                &fixture.pair,
                &Root::open(&fixture.a).unwrap(),
                &Root::open(&fixture.b).unwrap(),
                &[
                    oversized.clone(),
                    fixture.a.join("y-portable"),
                    fixture.b.join("z-local"),
                ]
                .into_iter()
                .collect(),
                &fixture.cancel,
                sync::Options::default(),
            )
        } else {
            fixture.run()
        };
        let error = outcome.err().expect("FAT32 cannot store the file");
        let mut events = [0_u8; 4096];
        assert_eq!(
            rustix::io::read(&watch, &mut events),
            Err(rustix::io::Errno::WOULDBLOCK),
            "an oversized file was opened despite the destination limit: {error}"
        );
        assert!(error.to_string().contains("FAT32"), "{error}");
        assert!(error.to_string().contains("a-limited"), "{error}");
        assert_eq!(fs::read(&on_drive).unwrap(), b"portable original");
        assert_eq!(fs::metadata(&oversized).unwrap().len(), u32::MAX as u64 + 1);
        assert_eq!(
            fs::read(fixture.b.join("y-portable")).unwrap(),
            b"portable addition"
        );
        assert_eq!(
            fs::read(fixture.a.join("z-local")).unwrap(),
            b"local addition"
        );
        assert_eq!(fs::read_dir(&fixture.a).unwrap().count(), 3);
        assert_eq!(fs::read_dir(&fixture.b).unwrap().count(), 3);
        if !directory_conflict {
            fs::write(&oversized, b"now fits").unwrap();
            fixture.run().unwrap();
            assert_eq!(fs::read(&on_drive).unwrap(), b"now fits");
        }
    }
}
