//! Memory pressure and abrupt daemon death run only in the disposable guest.
use super::*;
use std::{io::Write, os::unix::fs::MetadataExt};

const MIB: u64 = 1024 * 1024;
mod configuration;
mod helper_loss;

fn config() -> DriveConfig {
    crate::require_disposable_guest();
    let path = PathBuf::from(std::env::var_os("LITTLE_CLIP_DRIVE_RAM_TEST_BASE").unwrap());
    assert_eq!(path, Path::new("/work/ram-store"));
    let root = Root::open(&path).unwrap();
    let directory = root.directory(Path::new(""), false).unwrap();
    assert_eq!(
        rustix::fs::fstatfs(&directory).unwrap().f_type as u32,
        0x01021994
    );
    let stats = rustix::fs::fstatvfs(&directory).unwrap();
    assert!(stats.f_blocks * stats.f_frsize <= 512 * MIB);
    DriveConfig {
        ram_directory: path,
        ram_min_available: 0,
        sync_interval_seconds: 3600,
        ..Default::default()
    }
}

fn paused_copy(service: &Service) -> RamSession {
    finish(
        service,
        DriveRequest::CopyToRam {
            drive: "part:large".into(),
        },
    );
    let ram = status(service).ram.remove(0);
    finish(
        service,
        DriveRequest::Pause {
            pair: ram.id.clone(),
            paused: true,
        },
    );
    fs::write(ram.path.join("acknowledged"), b"retained RAM edit").unwrap();
    File::open(ram.path.join("acknowledged"))
        .unwrap()
        .sync_all()
        .unwrap();
    File::open(&ram.path).unwrap().sync_all().unwrap();
    wait_ram(service, &ram.id, |session| {
        session.pending.as_ref().unwrap().paths != 0
    });
    ram
}

fn write_chunks(file: &mut File, bytes: u64) -> std::io::Result<()> {
    let chunk = vec![0xa5; MIB as usize];
    for _ in 0..bytes / MIB {
        file.write_all(&chunk)?;
    }
    Ok(())
}

#[test]
#[ignore = "requires the disposable vm_ram.sh guest with bounded tmpfs mounts"]
fn available_memory_pressure_refuses_new_sessions_without_evicting_dirty_ram() {
    let mut config = config();
    let fixture = TestDrives::new(0);
    let service = fixture.start_configured(config.clone(), None, fixture.image_authority());
    let ram = paused_copy(&service);
    let initial_memory = available_memory().unwrap();
    config.ram_min_available = initial_memory.saturating_sub(128 * MIB);
    finish(
        &service,
        DriveRequest::Configure {
            config: config.clone(),
        },
    );
    let mut pressure = tempfile::tempfile_in("/work/pressure").unwrap();
    write_chunks(&mut pressure, 256 * MIB).unwrap();
    assert!(available_memory().unwrap() < config.ram_min_available);
    eprintln!(
        "memory before={initial_memory} threshold={} pressure={}",
        config.ram_min_available,
        available_memory().unwrap()
    );
    failed(
        &service,
        DriveRequest::CopyToRam {
            drive: "part:small".into(),
        },
        "Insufficient available RAM",
    );
    assert_eq!(status(&service).ram.len(), 1);
    assert_eq!(
        fs::read(ram.path.join("acknowledged")).unwrap(),
        b"retained RAM edit"
    );
    fs::write(
        ram.path.join("under-pressure"),
        b"existing session remains writable",
    )
    .unwrap();
    File::open(ram.path.join("under-pressure"))
        .unwrap()
        .sync_all()
        .unwrap();
    assert_eq!(status(&service).ram[0].path, ram.path);
    drop(pressure);
    eprintln!("memory after release={}", available_memory().unwrap());
    // MemAvailable is an estimate with a changing baseline. Restore this
    // fixture's normal minimum explicitly rather than bypassing its admission check.
    config.ram_min_available = 0;
    finish(&service, DriveRequest::Configure { config });
    finish(
        &service,
        DriveRequest::CopyToRam {
            drive: "part:small".into(),
        },
    );
    let second = status(&service)
        .ram
        .into_iter()
        .find(|session| session.id != ram.id)
        .unwrap();
    discard_ram(&service, &second);
    assert_eq!(
        fs::read(ram.path.join("under-pressure")).unwrap(),
        b"existing session remains writable"
    );
    discard_ram(&service, &ram);
    service.shutdown().unwrap();
}

#[test]
#[ignore = "requires the disposable vm_ram.sh guest with bounded tmpfs mounts"]
fn backing_tmpfs_exhaustion_retains_acknowledged_edits_through_restart() {
    let config = config();
    let fixture = TestDrives::new(0);
    let service = fixture.start_configured(config.clone(), None, fixture.image_authority());
    let ram = paused_copy(&service);
    let backing = ram.backing.clone().unwrap();
    let before = fs::metadata(backing.directory.join("volume.ext4")).unwrap();
    eprintln!(
        "image allocation {} / {}",
        before.blocks() * 512,
        before.len()
    );
    let mut fill = tempfile::tempfile_in(&config.ram_directory).unwrap();
    assert_eq!(
        write_chunks(&mut fill, 512 * MIB)
            .unwrap_err()
            .raw_os_error(),
        Some(libc::ENOSPC)
    );
    let logical = rustix::fs::fstatvfs(File::open(&ram.path).unwrap()).unwrap();
    let underlying = rustix::fs::fstatvfs(File::open(&config.ram_directory).unwrap()).unwrap();
    eprintln!(
        "underlying free={} logical free={} filled={}",
        underlying.f_bavail * underlying.f_frsize,
        logical.f_bavail * logical.f_frsize,
        fill.metadata().unwrap().len()
    );
    assert!(logical.f_bavail * logical.f_frsize > 64 * MIB);
    let failure = match File::create(ram.path.join("unacknowledged-growth")) {
        Ok(mut growth) => write_chunks(&mut growth, 64 * MIB).unwrap_err(),
        Err(error) => error,
    };
    eprintln!("RAM growth failed with {failure}");
    assert!(
        matches!(failure.raw_os_error(), Some(libc::ENOSPC | libc::EIO)),
        "{failure}"
    );
    assert!(backing.directory.join("volume.ext4").exists());
    assert_eq!(status(&service).ram[0].path, ram.path);
    drop(fill);
    service.shutdown().unwrap();
    drop(service);
    let service = fixture.start_configured(config, None, fixture.image_authority());
    let recovered = wait_ram(&service, &ram.id, RamSession::browsable);
    assert_eq!(recovered.path, ram.path);
    assert_eq!(
        recovered.backing.as_ref().unwrap().directory,
        backing.directory
    );
    let after = fs::metadata(backing.directory.join("volume.ext4")).unwrap();
    assert_eq!((after.dev(), after.ino()), (before.dev(), before.ino()));
    assert_eq!(
        fs::read(ram.path.join("acknowledged")).unwrap(),
        b"retained RAM edit"
    );
    assert!(recovered.pending.as_ref().unwrap().full_check_required);
    fs::write(
        ram.path.join("after-recovery"),
        b"writable after backing space returned",
    )
    .unwrap();
    finish(
        &service,
        DriveRequest::FlushRam {
            session: ram.id.clone(),
        },
    );
    assert_eq!(
        fs::read(fixture.temp.path().join("large/acknowledged")).unwrap(),
        b"retained RAM edit"
    );
    assert_eq!(
        fs::read(fixture.temp.path().join("large/after-recovery")).unwrap(),
        b"writable after backing space returned"
    );
    discard_ram(&service, &ram);
    service.shutdown().unwrap();
}

#[test]
#[ignore = "internal child of abrupt_daemon_death_recovers_an_external_unflushed_write"]
fn crash_owner_probe() {
    let config = config();
    let root = PathBuf::from(std::env::var_os("LITTLE_CLIP_RAM_CRASH_FIXTURE").unwrap());
    assert!(root.starts_with("/work/tmp"));
    let drives: Vec<Drive> =
        serde_json::from_slice(&fs::read(root.join("drives.json")).unwrap()).unwrap();
    let service = Service::start_with_inventory(
        config,
        root.join("state"),
        Arc::new(move || Ok(drives.clone())),
    )
    .unwrap();
    let ram = paused_copy(&service);
    fs::create_dir(ram.path.join("existing-directory")).unwrap();
    rustix::fs::setxattr(
        ram.path.join("acknowledged"),
        "user.little_clip.old",
        b"old",
        rustix::fs::XattrFlags::empty(),
    )
    .unwrap();
    File::open(&ram.path).unwrap().sync_all().unwrap();
    fs::write(root.join("ready.json"), serde_json::to_vec(&ram).unwrap()).unwrap();
    // This child owns the service, but never owns the external writer's file.
    // Bound its lifetime even if its test parent fails before terminating it.
    std::thread::sleep(Duration::from_secs(30));
    panic!("crash fixture owner was not terminated by its parent");
}

#[test]
#[ignore = "requires the disposable vm_ram.sh guest with bounded tmpfs mounts"]
fn abrupt_daemon_death_recovers_an_external_unflushed_write() {
    for (relative, expected) in [
        (
            "external-unflushed",
            b"external write acknowledged without close or fsync".to_vec(),
        ),
        (
            "acknowledged",
            b"replacement of an existing RAM file".to_vec(),
        ),
        (
            "lost+found",
            b"ordinary file with a reserved ext4 name".to_vec(),
        ),
        ("large-sparse", vec![0x5c; 8 * MIB as usize]),
    ] {
        crash_write(relative, &expected);
    }
}

fn crash_write(relative: &str, expected: &[u8]) {
    crash_case(
        |path| {
            let mut held = File::create(path.join(relative)).unwrap();
            let writing = Instant::now();
            for chunk in expected.chunks(4096) {
                held.write_all(chunk).unwrap();
            }
            eprintln!(
                "crash write {relative}: {} bytes in {:?}, external fd still open",
                expected.len(),
                writing.elapsed()
            );
            Some(held)
        },
        |path| {
            assert!(
                fs::read(path.join(relative)).unwrap() == expected,
                "recovered contents differ for {relative}"
            );
        },
        true,
    );
}

#[test]
#[ignore = "requires the disposable vm_ram.sh guest with bounded tmpfs mounts"]
fn abrupt_daemon_death_recovers_namespace_only_edits() {
    for operation in [
        "empty-file",
        "mkdir",
        "unlink",
        "rmdir",
        "truncate",
        "chmod",
        "mtime",
        "link",
        "symlink",
        "rename",
        "chown",
        "setxattr",
        "removexattr",
    ] {
        eprintln!("namespace-only crash: {operation}");
        crash_case(
            |path| namespace_edit(path, operation),
            |path| verify_namespace_edit(path, operation),
            false,
        );
    }
}

fn namespace_edit(path: &Path, operation: &str) -> Option<File> {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let original = path.join("acknowledged");
    match operation {
        "empty-file" => return Some(File::create(path.join("empty-file")).unwrap()),
        "mkdir" => fs::create_dir(path.join("new-directory")).unwrap(),
        "unlink" => fs::remove_file(original).unwrap(),
        "rmdir" => fs::remove_dir(path.join("existing-directory")).unwrap(),
        "truncate" => {
            let file = File::options().write(true).open(original).unwrap();
            file.set_len(3).unwrap();
            return Some(file);
        }
        "chmod" => fs::set_permissions(original, fs::Permissions::from_mode(0o400)).unwrap(),
        "mtime" => {
            let file = File::open(original).unwrap();
            file.set_times(
                std::fs::FileTimes::new()
                    .set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1_672_531_200)),
            )
            .unwrap();
            return Some(file);
        }
        "link" => fs::hard_link(original, path.join("hard-link")).unwrap(),
        "symlink" => symlink("acknowledged", path.join("symbolic-link")).unwrap(),
        "rename" => fs::rename(original, path.join("renamed")).unwrap(),
        "chown" => std::os::unix::fs::chown(original, Some(1000), Some(1001)).unwrap(),
        "setxattr" => rustix::fs::setxattr(
            original,
            "user.little_clip.new",
            b"new metadata",
            rustix::fs::XattrFlags::empty(),
        )
        .unwrap(),
        "removexattr" => rustix::fs::removexattr(original, "user.little_clip.old").unwrap(),
        _ => panic!("unknown operation {operation}"),
    }
    None
}

fn verify_namespace_edit(path: &Path, operation: &str) {
    let original = path.join("acknowledged");
    match operation {
        "empty-file" => assert_eq!(fs::metadata(path.join("empty-file")).unwrap().len(), 0),
        "mkdir" => assert!(path.join("new-directory").is_dir()),
        "unlink" => assert!(!original.exists()),
        "rmdir" => assert!(!path.join("existing-directory").exists()),
        "truncate" => assert_eq!(fs::read(original).unwrap(), b"ret"),
        "chmod" => assert_eq!(fs::metadata(original).unwrap().mode() & 0o777, 0o400),
        "mtime" => assert_eq!(fs::metadata(original).unwrap().mtime(), 1_672_531_200),
        "link" => {
            let original = fs::metadata(original).unwrap();
            assert_eq!(original.nlink(), 2);
            assert_eq!(
                fs::metadata(path.join("hard-link")).unwrap().ino(),
                original.ino()
            );
        }
        "symlink" => assert_eq!(
            fs::read_link(path.join("symbolic-link")).unwrap(),
            Path::new("acknowledged")
        ),
        "rename" => {
            assert!(!original.exists());
            assert_eq!(
                fs::read(path.join("renamed")).unwrap(),
                b"retained RAM edit"
            );
        }
        "chown" => {
            let metadata = fs::metadata(original).unwrap();
            assert_eq!((metadata.uid(), metadata.gid()), (1000, 1001));
        }
        "setxattr" => {
            let mut bytes = [0; 16];
            let count =
                rustix::fs::getxattr(original, "user.little_clip.new", &mut bytes[..]).unwrap();
            assert_eq!(&bytes[..count], b"new metadata");
        }
        "removexattr" => assert_eq!(
            rustix::fs::getxattr(original, "user.little_clip.old", &mut [0; 16][..]),
            Err(rustix::io::Errno::NODATA)
        ),
        _ => panic!("unknown operation {operation}"),
    }
}

#[test]
#[ignore = "requires the disposable vm_ram.sh guest with bounded tmpfs mounts"]
fn abrupt_daemon_death_recovers_inode_flags_and_refuses_truncation() {
    const IMMUTABLE: libc::c_long = 0x10;
    crash_case(
        |path| {
            let file = File::options()
                .read(true)
                .write(true)
                .open(path.join("acknowledged"))
                .unwrap();
            let flags = inode_flags(&file, None);
            inode_flags(&file, Some(flags | IMMUTABLE));
            assert_eq!(
                file.set_len(1).unwrap_err().raw_os_error(),
                Some(libc::EPERM)
            );
            Some(file)
        },
        |path| {
            let file = File::open(path.join("acknowledged")).unwrap();
            assert_ne!(inode_flags(&file, None) & IMMUTABLE, 0);
            assert_eq!(
                fs::read(path.join("acknowledged")).unwrap(),
                b"retained RAM edit"
            );
        },
        false,
    );
}

fn inode_flags(file: &File, replacement: Option<libc::c_long>) -> libc::c_long {
    use std::os::fd::AsRawFd;
    let mut flags = replacement.unwrap_or(0);
    let request = if replacement.is_some() {
        libc::FS_IOC_SETFLAGS
    } else {
        libc::FS_IOC_GETFLAGS
    };
    // SAFETY: file is an owned guest fixture descriptor and flags supplies the
    // live, long-sized buffer encoded by these Linux inode-flag ioctl requests.
    let result = unsafe { libc::ioctl(file.as_raw_fd(), request, &mut flags) };
    assert_eq!(
        result,
        0,
        "inode flags: {}",
        std::io::Error::last_os_error()
    );
    flags
}

fn crash_case(edit: impl FnOnce(&Path) -> Option<File>, verify: impl Fn(&Path), writeback: bool) {
    use std::os::fd::AsRawFd;

    let config = config();
    let fixture = TestDrives::new(0);
    let root = fixture.temp.path();
    fs::write(
        root.join("drives.json"),
        serde_json::to_vec(&*fixture.drives.lock().unwrap()).unwrap(),
    )
    .unwrap();
    let mut command = CommandRequest::new(std::env::current_exe().unwrap())
        .args([
            "service::tests::guest_ram::crash_owner_probe",
            "--exact",
            "--ignored",
            "--nocapture",
        ])
        .own_process_group()
        .die_with_parent()
        .build_command();
    command.env("LITTLE_CLIP_RAM_CRASH_FIXTURE", root);
    let mut owner = crate::test_child::Owned(command.spawn().unwrap());
    let started = Instant::now();
    let ram: RamSession = loop {
        if let Ok(bytes) = fs::read(root.join("ready.json"))
            && let Ok(ram) = serde_json::from_slice(&bytes)
        {
            break ram;
        }
        assert!(owner.0.try_wait().unwrap().is_none(), "owner exited early");
        assert!(started.elapsed() < Duration::from_secs(15));
        std::thread::sleep(Duration::from_millis(10));
    };
    let backing = ram.backing.as_ref().unwrap();
    let (_, image) = crate::ram::open(backing).unwrap();
    let identity = image.metadata().unwrap();
    let held = edit(&ram.path);
    // No close, fsync, or service request between the final edit and kill.
    owner.0.kill().unwrap();
    assert!(!owner.0.wait().unwrap().success());
    let started = Instant::now();
    loop {
        // SAFETY: the validated image descriptor is live; flock takes no pointers.
        if unsafe { libc::flock(image.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
            break;
        }
        let error = std::io::Error::last_os_error();
        assert_eq!(error.raw_os_error(), Some(libc::EWOULDBLOCK));
        assert!(started.elapsed() < Duration::from_secs(10), "{error}");
        std::thread::sleep(Duration::from_millis(10));
    }
    drop(image);
    drop(held);
    let service = fixture.start_configured(config, None, fixture.image_authority());
    let recovered = wait_ram(&service, &ram.id, |session| {
        // Linux can reuse both FUSE minor numbers and mount IDs immediately.
        // The explicit recovery result distinguishes this from the old ready record.
        session.browsable() && session.status.starts_with("RAM view recovered;")
    });
    assert_eq!(recovered.path, ram.path);
    let (_, image) = crate::ram::open(recovered.backing.as_ref().unwrap()).unwrap();
    let after = image.metadata().unwrap();
    assert_eq!((after.dev(), after.ino()), (identity.dev(), identity.ino()));
    drop(image);
    verify(&ram.path);
    assert!(recovered.pending.as_ref().unwrap().full_check_required);
    if writeback {
        finish(
            &service,
            DriveRequest::FlushRam {
                session: ram.id.clone(),
            },
        );
        verify(&root.join("large"));
    }
    discard_ram(&service, &ram);
    service.shutdown().unwrap();
}

#[test]
#[ignore = "requires the disposable vm_ram.sh guest and packaged RAM helper"]
fn concurrent_ram_admission_reserves_each_tmpfs_and_its_bind_aliases() {
    use crate::sync_edge_tests::native_fs::GuestMount;
    let mut config = config();
    let fixture = TestDrives::new(0);
    let third = fixture.temp.path().join("third");
    fs::create_dir(&third).unwrap();
    fs::write(third.join("edit"), b"third portable source").unwrap();
    fixture
        .drives
        .lock()
        .unwrap()
        .push(fixture_drive(&third, "third"));
    let service = fixture.start_configured(config.clone(), None, fixture.image_authority());
    let original = paused_copy(&service);

    let holder = tempfile::tempdir_in("/work").unwrap();
    let separate = holder.path().join("separate");
    let alias = holder.path().join("alias");
    fs::create_dir(&separate).unwrap();
    fs::create_dir(&alias).unwrap();
    let mount = GuestMount::start(
        CommandRequest::new("/usr/bin/mount").args([
            "--internal-only",
            "-t",
            "tmpfs",
            "-o",
            "size=256m,nr_inodes=4096",
            "owned-ram-admission",
        ]),
        &separate,
    );
    let bind = GuestMount::attach(&separate, &alias);
    assert_ne!(
        fs::metadata(&config.ram_directory).unwrap().dev(),
        fs::metadata(&separate).unwrap().dev()
    );
    assert_eq!(
        fs::metadata(&separate).unwrap().dev(),
        fs::metadata(&alias).unwrap().dev()
    );
    config.ram_directory = separate.clone();
    finish(
        &service,
        DriveRequest::Configure {
            config: config.clone(),
        },
    );

    let requests = ["part:small", "part:third"].map(|drive| DriveRequest::CopyToRam {
        drive: drive.into(),
    });
    let ids = requests
        .each_ref()
        .map(|request| accept(&service, request.clone()));
    let results =
        ids.map(|id| wait_operation(&service, &id, |operation| operation.finished.is_some()));
    let accepted = results
        .iter()
        .position(|operation| operation.state == "complete");
    let alias_result = accepted.map(|index| {
        config.ram_directory = alias;
        finish(&service, DriveRequest::Configure { config });
        completed(&service, requests[1 - index].clone())
    });

    let observed = status(&service);
    let backed_here = observed.ram.iter().any(|ram| {
        ram.backing
            .as_ref()
            .unwrap()
            .directory
            .starts_with(&separate)
            && ram.browsable()
    });
    let retained = fs::read(original.path.join("acknowledged")).unwrap();
    for ram in &observed.ram {
        discard_ram(&service, ram);
    }
    service.shutdown().unwrap();
    drop(bind);
    drop(mount);

    assert_eq!(retained, b"retained RAM edit");
    assert_eq!(
        results
            .iter()
            .filter(|operation| operation.state == "complete")
            .count(),
        1,
        "{:?}",
        results
    );
    assert_eq!(observed.ram.len(), 2);
    assert!(backed_here);
    let rejected = &results[1 - accepted.unwrap()];
    assert_eq!(rejected.state, "failed");
    assert!(
        rejected.message.contains("Insufficient tmpfs space"),
        "{}",
        rejected.message
    );
    let alias_result = alias_result.unwrap();
    assert_eq!(alias_result.state, "failed");
    assert!(
        alias_result.message.contains("Insufficient tmpfs space"),
        "{}",
        alias_result.message
    );
}

#[test]
#[ignore = "requires the disposable vm_ram.sh guest with bounded tmpfs mounts"]
fn status_explains_ram_capacity_session_and_inode_limits_before_copying() {
    let mut config = config();
    let fixture = TestDrives::new(0);
    {
        let mut drives = fixture.drives.lock().unwrap();
        let large = drives
            .iter_mut()
            .find(|drive| drive.id == "part:large")
            .unwrap();
        large.capacity = 420 * MIB;
        large.drive_capacity = large.capacity;
    }
    let service = fixture.start_configured(config.clone(), None, fixture.image_authority());
    let limited = |status: &DriveStatus, reason: &str| {
        status.ram_unavailable.is_none()
            && status
                .ram_unavailable_by_drive
                .get("part:large")
                .is_some_and(|error| error.contains(reason))
            && !status.ram_unavailable_by_drive.contains_key("part:small")
    };
    wait_status(&service, |status| {
        limited(status, "Insufficient tmpfs space")
    });

    config.ram_session_max_bytes = 128 * MIB;
    config.ram_max_sessions = 1;
    finish(
        &service,
        DriveRequest::Configure {
            config: config.clone(),
        },
    );
    wait_status(&service, |status| {
        limited(status, "RAM session byte or inode limit")
    });
    let request = DriveRequest::CopyToRam {
        drive: "part:small".into(),
    };
    finish(&service, request.clone());
    let occupied = wait_status(&service, |status| {
        status
            .ram_unavailable
            .as_deref()
            .is_some_and(|reason| reason.contains("RAM session limit reached"))
    });
    assert!(occupied.ram_unavailable_by_drive.is_empty());
    assert!(occupied.ram[0].browsable());
    discard_ram(&service, &occupied.ram[0]);
    wait_status(&service, |status| {
        limited(status, "RAM session byte or inode limit")
    });

    let files = tempfile::tempdir_in(&config.ram_directory).unwrap();
    let fill_error =
        (0..8192).find_map(|index| File::create_new(files.path().join(index.to_string())).err());
    assert_eq!(fill_error.unwrap().raw_os_error(), Some(libc::ENOSPC));
    let inode_limit = "Too few free inodes on the RAM filesystem";
    wait_status(&service, |status| {
        status
            .ram_unavailable
            .as_deref()
            .is_some_and(|reason| reason.contains(inode_limit))
    });
    failed(&service, request.clone(), inode_limit);
    drop(files);
    wait_status(&service, |status| {
        limited(status, "RAM session byte or inode limit")
    });
    finish(&service, request);
    discard_ram(&service, &status(&service).ram[0]);
    service.shutdown().unwrap();
}
