//! Observe actual watcher recovery before releasing an owned in-flight copy.
use super::*;
use crate::root::copy_gate::Gate;
use std::process::Child;

pub(super) const FILE: &str = "a-active-copy";
pub(super) const BYTES: usize = 2 * 1024 * 1024;

#[test]
#[ignore = "changes inotify limits and suspends only its owned daemon in a disposable guest"]
fn guest_event_loss_while_copy_active_recovers_both_directions() {
    for direction in ["portable", "local"] {
        eprintln!("ACTIVE_OVERFLOW_COPY_DIRECTION={direction}");
        exercise_overflow(Some(direction));
    }
}

pub(super) fn hold_if_requested(root: &Path, portable: &Path) {
    let requested = root.join("hold-copy");
    if !requested.exists() {
        return;
    }
    let local = root.join("local");
    let (source, destination) = match fs::read_to_string(requested).unwrap().as_str() {
        "portable" => (portable, local.as_path()),
        "local" => (local.as_path(), portable),
        other => panic!("Unknown owned copy direction: {other}"),
    };
    let target = Root::open(destination).unwrap();
    let mut gate = Gate::arm(&target, Path::new(FILE), 1);
    let payload = vec![0x5a; BYTES];
    fs::write(source.join(FILE), &payload).unwrap();
    let checkpoint = gate
        .wait()
        .expect("Automatic copy did not reach its owned checkpoint");
    assert!(checkpoint.written > 0 && checkpoint.written < BYTES as u64);
    assert_eq!(
        checkpoint.file.metadata().unwrap().len(),
        checkpoint.written
    );
    assert!(!destination.join(FILE).exists());
    eprintln!("ACTIVE_OVERFLOW_COPY_HELD={}/{}", checkpoint.written, BYTES);
    fs::write(root.join("copy-held"), b"held").unwrap();
    wait_contents(&root.join("release-copy"), b"release");
    assert!(
        !destination.join(FILE).exists(),
        "Copy escaped its gate before release"
    );
    gate.release();
    wait_contents(&destination.join(FILE), &payload);
}

pub(in crate::service::tests) fn wait_watched(mut owner: Option<&mut Child>, path: &Path) {
    let metadata = fs::metadata(path).unwrap();
    // fdinfo prints the kernel's 12:20 dev_t, not userspace's st_dev layout.
    let device =
        (u64::from(libc::major(metadata.dev())) << 20) | u64::from(libc::minor(metadata.dev()));
    let fields = [
        format!("ino:{:x}", metadata.ino()),
        format!("sdev:{device:x}"),
    ];
    let pid = owner
        .as_ref()
        .map_or_else(std::process::id, |child| child.id());
    let process = PathBuf::from(format!("/proc/{pid}"));
    let started = Instant::now();
    loop {
        if let Some(child) = owner.as_deref_mut() {
            assert!(
                child.try_wait().unwrap().is_none(),
                "Owned watcher exited before registration"
            );
        }
        for entry in fs::read_dir(process.join("fdinfo")).unwrap() {
            let entry = entry.unwrap();
            if fs::read_link(process.join("fd").join(entry.file_name()))
                .ok()
                .as_deref()
                != Some(Path::new("anon_inode:inotify"))
            {
                continue;
            }
            // A retiring instance can close between inventory and fdinfo read.
            let Ok(info) = fs::read_to_string(entry.path()) else {
                continue;
            };
            if info.lines().any(|line| {
                line.starts_with("inotify ")
                    && fields
                        .iter()
                        .all(|field| line.split_ascii_whitespace().any(|word| word == field))
            }) {
                eprintln!(
                    "ACTIVE_OVERFLOW_WATCH_REGISTERED={} fields={fields:?}",
                    path.display()
                );
                return;
            }
        }
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "Missing live watch for {} with fields {fields:?}",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}
