use super::*;

mod capacity;

const NATIVE_BTRFS: &str = "LITTLE_CLIP_DRIVE_TEST_BACKUP_DIR";

#[test]
#[ignore = "internal child with owned Btrfs tool and permission fixtures"]
fn btrfs_failed_admission_probe() {
    let target = PathBuf::from(std::env::var_os("LITTLE_CLIP_BTRFS_TOOL_PROBE_TARGET").unwrap());
    let permission = std::env::var_os("LITTLE_CLIP_BTRFS_PERMISSION_PROBE").is_some();
    let expected = if permission {
        assert_eq!(rustix::process::geteuid().as_raw(), 65534);
        "Btrfs backup bucket is not writable/searchable"
    } else {
        "require a working btrfs utility"
    };
    let fixture = TestDrives::new(4096);
    let service = fixture.start_configured(
        DriveConfig {
            backup_directory: Some(target.clone()),
            ..DriveConfig::default()
        },
        None,
        fixture.image_authority(),
    );
    let error = service
        .request(DriveRequest::PreviewBackup {
            drive: "part:large".into(),
            kind: BackupKind::Files,
            destination: Some(target.clone()),
        })
        .unwrap_err();
    assert!(error.to_string().contains(expected), "{error}");
    assert!(status(&service).operations.is_empty());
    failed(
        &service,
        DriveRequest::Backup {
            drive: "part:large".into(),
            kind: BackupKind::Files,
            restore_mounted: false,
        },
        expected,
    );
    if permission {
        assert!(fs::read_dir(target.join("large")).unwrap().next().is_none());
    } else {
        assert!(preview(&service, BackupKind::Image, &target).space.btrfs);
        assert!(fs::read_dir(target).unwrap().next().is_none());
    }
    service.shutdown().unwrap();
}

#[test]
#[ignore = "requires an owned Btrfs destination in the disposable guest"]
fn btrfs_review_discloses_missing_tools_without_creating_a_version() {
    require_disposable_guest();
    let target = tempfile::tempdir_in(std::env::var_os(NATIVE_BTRFS).unwrap()).unwrap();
    let fixture = TestDrives::new(4096);
    let service = fixture.start_authority(None, fixture.image_authority());
    assert!(
        preview(&service, BackupKind::Files, target.path())
            .space
            .btrfs
    );
    assert!(fs::read_dir(target.path()).unwrap().next().is_none());
    service.shutdown().unwrap();
    let executables = tempfile::tempdir().unwrap();
    run_admission_probe(
        CommandRequest::new(std::env::current_exe().unwrap()).env("PATH", executables.path()),
        target.path(),
    );
}

fn run_admission_probe(request: CommandRequest, target: &Path) {
    let mut command = request
        .env("LITTLE_CLIP_BTRFS_TOOL_PROBE_TARGET", target)
        .args([
            "service::tests::backup_review::btrfs_capability::btrfs_failed_admission_probe",
            "--exact",
            "--ignored",
            "--nocapture",
        ])
        .own_process_group()
        .die_with_parent()
        .build_command();
    let mut child = crate::test_child::Owned(command.spawn().unwrap());
    assert!(child.wait(Duration::from_secs(20)).success());
}

#[test]
#[ignore = "requires an owned Btrfs destination and setpriv in the disposable guest"]
fn btrfs_review_checks_effective_write_access_to_the_partition_bucket() {
    require_disposable_guest();
    let parent = tempfile::tempdir_in(std::env::var_os(NATIVE_BTRFS).unwrap()).unwrap();
    fs::set_permissions(parent.path(), fs::Permissions::from_mode(0o755)).unwrap();
    let target = parent.path().join("target");
    fs::create_dir_all(target.join("large")).unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o777)).unwrap();
    fs::set_permissions(target.join("large"), fs::Permissions::from_mode(0o555)).unwrap();
    let scratch = parent.path().join("scratch");
    fs::create_dir(&scratch).unwrap();
    fs::set_permissions(&scratch, fs::Permissions::from_mode(0o777)).unwrap();
    run_admission_probe(
        CommandRequest::new("setpriv")
            .args(["--reuid=65534", "--regid=65534", "--clear-groups"])
            .arg(std::env::current_exe().unwrap())
            .env("LITTLE_CLIP_BTRFS_PERMISSION_PROBE", "1")
            .env("TMPDIR", scratch),
        &target,
    );
}
