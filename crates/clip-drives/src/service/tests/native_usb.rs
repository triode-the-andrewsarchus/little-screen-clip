//! Shared interleaving and mount helpers for the disposable USB guest.
use super::*;
use crate::root::copy_gate::Gate;
use crate::sync_edge_tests::native_fs::GuestMount;
use little_clip_core::kernel_interface::MountIdentity;

fn device(present: bool) -> PathBuf {
    let started = Instant::now();
    loop {
        let mut devices = fs::read_dir("/sys/class/block")
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .filter(|name| name.to_str().is_some_and(|name| name.starts_with("sd")))
            .collect::<Vec<_>>();
        if present {
            devices.retain(|name| {
                !Path::new("/sys/class/block")
                    .join(name)
                    .join("partition")
                    .exists()
            });
        }
        if present && devices.len() == 1 {
            let name = devices.pop().unwrap();
            assert_eq!(
                fs::read_to_string(Path::new("/sys/class/block").join(&name).join("removable"))
                    .unwrap()
                    .trim(),
                "1"
            );
            return Path::new("/dev").join(name);
        }
        if !present && devices.is_empty() {
            return PathBuf::new();
        }
        assert!(
            started.elapsed() < Duration::from_secs(15),
            "USB presence never became {present}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub(super) fn checkpoint(
    gate: &Gate,
    service: &Service,
    operation: &str,
) -> crate::root::copy_gate::Checkpoint {
    gate.wait().unwrap_or_else(|error| {
        let current = wait_operation(service, operation, |_| true);
        panic!("Native mutation never reached its owned checkpoint: {error}; {current:?}")
    })
}

pub(super) fn detach(old_mount: MountIdentity) {
    crate::require_disposable_guest();
    assert_eq!(
        MountIdentity::directory(Path::new("/work/media")).unwrap(),
        old_mount
    );
    let unmounted = CommandRequest::new("/usr/bin/umount")
        .args(["--lazy", "--no-canonicalize", "/work/media"])
        .timeout(Duration::from_secs(5))
        .run()
        .unwrap();
    assert!(unmounted.status.success(), "{}", unmounted.stderr_lossy());
}
pub(super) fn mount_returned(filesystem: &str) -> GuestMount {
    let returned = replug();
    GuestMount::start(
        CommandRequest::new("/usr/bin/mount")
            .arg("--internal-only")
            .args(["-t", filesystem, "-o", "ro"])
            .arg(&returned),
        Path::new("/work/media"),
    )
}

pub(super) fn replug() -> PathBuf {
    eprintln!("LITTLE_CLIP_USB_REPLUG=1");
    device(true)
}

pub(super) fn unplug() {
    eprintln!("LITTLE_CLIP_USB_UNPLUG=1");
    device(false);
}
