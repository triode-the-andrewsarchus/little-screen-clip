//! A mounted filesystem must not hide replacement of its owned loop backing.
use super::*;
use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal};
use std::os::unix::fs::FileExt;

// The guest UDisks monitor otherwise races the assertions by unmounting the
// changed loop immediately. Keep the same mount alive through both reads.
struct SuspendedMonitor(std::os::fd::OwnedFd);

impl SuspendedMonitor {
    fn pause() -> Self {
        crate::require_disposable_guest();
        let pid: i32 = std::env::var("LITTLE_CLIP_GUEST_UDISKS_PID")
            .unwrap()
            .parse()
            .unwrap();
        let monitor = Self(pidfd_open(Pid::from_raw(pid).unwrap(), PidfdFlags::empty()).unwrap());
        let proc = PathBuf::from(format!("/proc/{pid}"));
        assert_eq!(
            fs::read_link(proc.join("exe")).unwrap(),
            Path::new("/usr/lib/udisks2/udisksd")
        );
        pidfd_send_signal(&monitor.0, Signal::STOP).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !fs::read_to_string(proc.join("status"))
            .unwrap()
            .contains("State:\tT")
        {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
        monitor
    }
}

impl Drop for SuspendedMonitor {
    fn drop(&mut self) {
        let _ = pidfd_send_signal(&self.0, Signal::CONT);
    }
}

fn switch_owned_backing(device: &Path, expected: &Path, replacement: &Path, fixture: &Path) {
    crate::require_disposable_guest();
    // Linux UAPI LOOP_GET_STATUS64 and LOOP_CHANGE_FD, from linux/loop.h.
    // Only an already-owned read-only loop and regular files below this
    // exclusive fixture directory can reach the backing-change operation.
    let script = r#"
import fcntl, os, pathlib, re, stat, struct, sys
assert os.environ.get('LITTLE_CLIP_DRIVE_VM') == '1'
device, expected, replacement, fixture = sys.argv[1:]
assert re.fullmatch(r'/dev/loop[0-9]+', device)
root = pathlib.Path(fixture).resolve()
assert root.is_relative_to('/work/tmp')
for path in (expected, replacement):
    assert pathlib.Path(path).resolve().is_relative_to(root)
with open(expected, 'rb') as original, open(replacement, 'rb') as changed:
    before, after = os.fstat(original.fileno()), os.fstat(changed.fileno())
    assert stat.S_ISREG(before.st_mode) and stat.S_ISREG(after.st_mode)
    assert before.st_size == after.st_size and before.st_ino != after.st_ino
    fd = os.open(device, os.O_RDONLY | os.O_NONBLOCK | os.O_NOFOLLOW)
    try:
        node = os.fstat(fd)
        assert stat.S_ISBLK(node.st_mode) and os.major(node.st_rdev) == 7
        info = fcntl.ioctl(fd, 0x4c05, bytes(232))
        assert struct.unpack_from('=QQ', info) == (before.st_dev, before.st_ino)
        assert struct.unpack_from('=I', info, 52)[0] & 1
        fcntl.ioctl(fd, 0x4c06, changed.fileno())
        current = fcntl.ioctl(fd, 0x4c05, bytes(232))
        assert struct.unpack_from('=QQ', current) == (after.st_dev, after.st_ino)
    finally:
        os.close(fd)
"#;
    let output = CommandRequest::new("python3")
        .args(["-I", "-c", script])
        .arg(device)
        .arg(expected)
        .arg(replacement)
        .arg(fixture)
        .own_process_group()
        .die_with_parent()
        .timeout(Duration::from_secs(10))
        .max_output_bytes(4096)
        .run()
        .unwrap();
    assert!(output.status.success(), "{}", output.stderr_lossy());
}

#[test]
#[ignore = "requires the owned native partition/authority guest; changes only its fixture loop backing"]
fn native_catalog_image_handles_reject_a_changed_loop_backing() {
    let drive = selected(&native_fs::guest_drive());
    let temp = tempfile::tempdir().unwrap();
    let service = start_image_service(temp.path());
    let name = Path::new("provider-lifetime.txt");
    let bytes = b"owned image provider bytes";
    fs::write(drive.mount.as_ref().unwrap().join(name), bytes).unwrap();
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
    let files = save(BackupKind::Files);
    finish(
        &service,
        DriveRequest::Catalog {
            drive: drive.id.clone(),
        },
    );
    let catalog = status(&service).catalogs.pop().unwrap();
    // Keep the checksummed manifest while removing the file-tree provider.
    fs::rename(&files.path, temp.path().join("retained-file-tree")).unwrap();
    let image = save(BackupKind::Image);
    finish(
        &service,
        DriveRequest::MountImage {
            backup: image.id.clone(),
        },
    );
    finish(
        &service,
        DriveRequest::MountCatalog {
            catalog: catalog.id.clone(),
        },
    );
    let snapshot = status(&service);
    let version = snapshot
        .backups
        .iter()
        .find(|item| item.id == image.id)
        .unwrap();
    let mounted = version.mount.as_ref().unwrap();
    let catalog_mount = snapshot
        .catalogs
        .iter()
        .find(|item| item.id == catalog.id)
        .unwrap()
        .mount
        .as_ref()
        .unwrap();
    let path = catalog_mount.join(name);
    assert_eq!(fs::read(&path).unwrap(), bytes);
    let held = File::open(&path).unwrap();
    let device = loop_device(version.loop_object.as_ref().unwrap());
    let replacement = temp.path().join("replacement-image.img");
    fs::copy(&image.path, &replacement).unwrap();
    let monitor = SuspendedMonitor::pause();
    switch_owned_backing(&device, &image.path, &replacement, temp.path());
    let old_handle = held.read_at(&mut [0; 1], 0);
    let new_handle = fs::read(&path);
    drop(held);
    finish(
        &service,
        DriveRequest::UnmountCatalog {
            catalog: catalog.id,
        },
    );
    // The mapping was intentionally changed outside the daemon. Retire only
    // this known guest loop, without teaching the daemon to adopt that change.
    let detached = CommandRequest::new("losetup")
        .arg("--detach")
        .arg(&device)
        .run()
        .unwrap();
    assert!(detached.status.success(), "{}", detached.stderr_lossy());
    let unmounted = CommandRequest::new("umount").arg(mounted).run().unwrap();
    assert!(unmounted.status.success(), "{}", unmounted.stderr_lossy());
    drop(monitor);
    service.shutdown().unwrap();
    assert_eq!(
        old_handle.err().and_then(|error| error.raw_os_error()),
        Some(libc::ESTALE)
    );
    assert_eq!(
        new_handle.err().and_then(|error| error.raw_os_error()),
        Some(libc::ESTALE)
    );
}
