//! Consumer probes use the actual publisher only inside an owned native guest.
use little_clip_core::{
    drives::{DriveReply, DriveRequest, DriveStatus},
    ipc::{IpcRequest, IpcResponse},
};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

fn request(request: DriveRequest) -> DriveReply {
    let response = crate::desktop_ipc::request(
        &IpcRequest::drive(request, uuid::Uuid::new_v4()),
        Some(Duration::from_secs(3)),
        4 * 1024 * 1024,
        1024 * 1024,
    )
    .unwrap();
    match response {
        IpcResponse::Drives(reply) => reply,
        response => panic!("Owned policy daemon refused the request: {response:?}"),
    }
}

fn status() -> Box<DriveStatus> {
    match request(DriveRequest::Status { offset: 0 }) {
        DriveReply::Status(status) => status,
        reply => panic!("Expected owned daemon status: {reply:?}"),
    }
}

fn fixture_root() -> PathBuf {
    assert_eq!(std::env::var("LITTLE_CLIP_DRIVE_VM").as_deref(), Ok("1"));
    assert!(Path::new("/work/.owned-vm-fixture").is_file());
    assert_ne!(
        std::fs::read_to_string("/proc/sys/kernel/random/boot_id")
            .unwrap()
            .trim(),
        std::env::var("LITTLE_CLIP_HOST_BOOT_ID").unwrap()
    );
    let root = PathBuf::from(std::env::var_os("LITTLE_CLIP_INDEX_POLICY_TEST").unwrap());
    let state = little_clip_core::drives::state_directory();
    assert!(root.starts_with("/work") && state.starts_with("/work"));
    assert!(little_clip_core::ipc::socket_path().starts_with("/work"));
    root
}

pub(super) fn ready() {
    let root = fixture_root();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if little_clip_core::drives::state_directory()
            .join("index-policy.json")
            .is_file()
            && little_clip_core::drives::index_policy().is_some()
            && !little_clip_core::drives::index_excluded(&root)
        {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "Owned initial policy unavailable: {:?}",
            status().index_policy_error
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub(super) fn write(excluded: Vec<PathBuf>) {
    let root = fixture_root();
    let before = status();
    assert_eq!(before.drives.len(), 1);
    let drive = &before.drives[0].id;
    assert_eq!(drive, "part:portable-test");
    let original = before.drives[0].mount.as_ref().unwrap();
    let desired: BTreeSet<_> = excluded
        .iter()
        .map(|path| {
            let relative = path
                .strip_prefix(&root)
                .or_else(|_| path.strip_prefix(original))
                .unwrap()
                .to_owned();
            assert!(little_clip_core::drives::valid_relative(&relative));
            relative
        })
        .collect();
    let previous = before.rules.into_iter().map(|rule| {
        assert_eq!(&rule.drive, drive);
        assert!(
            rule.catalog,
            "Consumer probes must not change catalog policy"
        );
        rule.relative
    });
    let paths: BTreeSet<_> = previous.chain(desired.iter().cloned()).collect();
    for relative in paths {
        let index = !desired.contains(&relative);
        let id = match request(DriveRequest::Rule {
            drive: drive.clone(),
            relative: relative.clone(),
            catalog: true,
            index,
        }) {
            DriveReply::Accepted(id) => id,
            reply => panic!("Expected retained rule admission: {reply:?}"),
        };
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(operation) = status()
                .operations
                .into_iter()
                .find(|operation| operation.id == id && operation.finished.is_some())
            {
                assert_eq!(operation.state, "complete", "{}", operation.message);
                break;
            }
            assert!(
                Instant::now() < deadline,
                "Owned policy publication did not complete"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        eprintln!("NATIVE_CONSUMER_POLICY {relative:?} index={index}");
    }
}

#[test]
#[ignore = "requires an owned native guest and the desktop reader executable"]
fn daemon_policy_guards_search_inventory_and_extraction() {
    use clip_search::reader::{Reply, Request};
    use little_clip_core::process::CommandRequest;
    use std::sync::atomic::AtomicBool;

    let root = fixture_root();
    ready();
    let program = PathBuf::from(std::env::var_os("LITTLE_CLIP_POLICY_READER").unwrap());
    assert_eq!(program.file_name().unwrap(), "clip-file-manager");
    let read = |request: Request| -> Result<Reply, String> {
        let output = CommandRequest::new(&program)
            .arg("--internal-file-search-reader")
            .stdin_bytes(serde_json::to_vec(&request).unwrap())
            .die_with_parent()
            .own_process_group()
            .timeout(Duration::from_secs(10))
            .max_output_bytes(1024 * 1024)
            .run()
            .unwrap();
        assert!(output.status.success(), "{}", output.stderr_lossy());
        assert!(!output.stdout_truncated);
        serde_json::from_slice(&output.stdout).unwrap()
    };
    let Reply::Root(origin) = read(Request::Probe(root.clone())).unwrap() else {
        panic!("Expected an admitted search root");
    };
    // Reader clients use the admitted root spelling returned by the probe.
    let root = origin.path.clone();
    let excluded = root.join("excluded");
    std::fs::create_dir(&excluded).unwrap();
    let path = excluded.join("needle.txt");
    let content = "---\ndate: 2026-11-28\n---\nportable-policy-marker\n";
    std::fs::write(&path, content).unwrap();
    std::fs::write(root.join("visible.txt"), "independent content").unwrap();
    let entry = super::super::filesystem::read_directory(&excluded, &AtomicBool::new(false))
        .unwrap()
        .entries
        .remove(0);
    let listing = |path: &Path| Request::List {
        output: None,
        root: origin.clone(),
        path: path.into(),
        hidden: true,
        exclusions: Vec::new(),
    };
    let content_requests = [
        Request::Header {
            root: origin.clone(),
            entry: entry.clone(),
        },
        Request::Extract {
            root: origin.clone(),
            entry: entry.clone(),
            cursor: 0,
            text_only: true,
        },
        Request::Verify {
            root: origin.clone(),
            entry: entry.clone(),
        },
        Request::Fingerprint {
            root: origin.clone(),
            entry,
        },
    ];
    for enabled in [true, false, true] {
        write(if enabled {
            vec![]
        } else {
            vec![excluded.clone()]
        });
        let Reply::Directory(inventory) = read(listing(&root)).unwrap() else {
            panic!("Expected a bounded filename inventory");
        };
        let names: BTreeSet<_> = inventory
            .directory
            .entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        assert!(names.contains("visible.txt"));
        assert_eq!(names.contains("excluded"), enabled);
        assert_eq!(read(listing(&excluded)).is_ok(), enabled);
        assert_eq!(read(Request::Probe(excluded.clone())).is_ok(), enabled);
        for request in &content_requests {
            let result = read(request.clone());
            assert_eq!(result.is_ok(), enabled);
            match result {
                Ok(Reply::Header(text)) => assert_eq!(text, content),
                Ok(Reply::Prepared(prepared)) => {
                    assert!(prepared.text.contains("portable-policy-marker"));
                }
                Ok(Reply::Fingerprint(digest)) => assert!(digest.is_some()),
                _ => {}
            }
        }
        // Optional search exclusions must not become a general read prohibition.
        assert_eq!(
            crate::file_source::read_file_bytes(&path, 1024, false, false).unwrap(),
            content.as_bytes()
        );
    }
}
