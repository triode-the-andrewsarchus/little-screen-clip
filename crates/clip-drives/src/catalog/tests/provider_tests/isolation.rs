//! Exercise catalog requests while a separate owned provider is stalled in FUSE.
use super::*;
use crate::{RamBacking, ram};
use std::{sync::mpsc, thread, time::Instant};

struct FuseProvider {
    mounted: Option<ram::Mounted>,
    backing: RamBacking,
    id: String,
}

impl FuseProvider {
    fn new() -> Self {
        let base = ram::directory(&DriveConfig::default()).unwrap();
        let backing = ram::prepare(
            &base,
            &ram::Budget {
                bytes: 128 * 1024 * 1024,
                inodes: 4096,
            },
            |_| Ok(()),
        )
        .unwrap();
        let mut provider = Self {
            mounted: None,
            backing,
            id: uuid::Uuid::new_v4().to_string(),
        };
        provider.mounted =
            Some(ram::Mounted::start(&provider.backing, &provider.id, true, None).unwrap());
        provider
    }

    fn root(&self) -> Root {
        Root::open(&self.backing.directory.join("contents")).unwrap()
    }
}

impl Drop for FuseProvider {
    fn drop(&mut self) {
        drop(self.mounted.take());
        ram::discard(&self.backing, &self.id).unwrap();
    }
}

fn wait_for_provider_requests(count: usize) {
    let started = Instant::now();
    loop {
        let blocked = fs::read_dir("/proc/self/task")
            .unwrap()
            .filter_map(|thread| {
                let path = thread.ok()?.path();
                fs::read_to_string(path.join("comm"))
                    .ok()?
                    .starts_with("fuser-")
                    .then(|| fs::read_to_string(path.join("wchan")).ok())
                    .flatten()
            })
            .filter(|wait| wait.contains("request_wait_answer") || wait.contains("fuse_chan_send"))
            .count();
        if blocked >= count {
            return;
        }
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "Only {blocked} of {count} requests entered a provider kernel wait"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

fn assert_metadata_responsive<'scope, 'env>(
    scope: &'scope thread::Scope<'scope, 'env>,
    mount: &Path,
) {
    let mount = mount.to_owned();
    let (send, receive) = mpsc::channel();
    scope.spawn(move || {
        let result = (|| -> std::io::Result<_> {
            let entries = fs::read_dir(&mount)?.collect::<std::io::Result<Vec<_>>>()?;
            let found = entries
                .iter()
                .any(|entry| entry.file_name() == "metadata.txt");
            Ok((found, fs::metadata(mount.join("metadata.txt"))?.len()))
        })();
        let _ = send.send(result);
    });
    let actual = receive
        .recv_timeout(Duration::from_secs(2))
        .unwrap()
        .unwrap();
    assert_eq!(actual, (true, 12));
}

fn read_payload(file: &File) -> std::io::Result<[u8; 15]> {
    let mut bytes = [0; 15];
    file.read_exact_at(&mut bytes, 0)?;
    Ok(bytes)
}

#[test]
#[ignore = "requires /dev/fuse, the packaged RAM helper, and task wait observations"]
fn stalled_provider_requests_leave_metadata_and_an_independent_read_responsive() {
    let mut fixture = fixture();
    let mut provider = FuseProvider::new();
    fixture.source = provider.root();
    fixture.drive.mount = Some(fixture.source.path.clone());
    fs::write(fixture.source.path.join("file.txt"), b"catalog payload").unwrap();
    fs::write(
        fixture.source.path.join("backup-only.txt"),
        b"catalog payload",
    )
    .unwrap();
    fs::write(fixture.source.path.join("metadata.txt"), b"metadata row").unwrap();
    let catalog = fixture.capture(&DriveConfig::default()).unwrap();
    fixture.backup().unwrap();
    fs::remove_file(fixture.source.path.join("backup-only.txt")).unwrap();
    let mount = fixture.temp.path().join("catalog");
    fs::create_dir(&mount).unwrap();
    let fs = filesystem(&fixture.state.path, catalog.clone());
    let session =
        server::spawn_with_original(fs, &mount, &catalog.id, fixture.source.path.clone()).unwrap();
    let path = mount.join("file.txt");
    let fast = File::open(mount.join("backup-only.txt")).unwrap();
    let slow = File::open(&path).unwrap();

    // Let the provider's attribute cache expire. Require an observed kernel
    // wait below before testing latency, so a cache hit cannot pass the test.
    thread::sleep(Duration::from_secs(2));
    thread::scope(|scope| {
        let mut pending_read = None;
        let mut pending_opens = Vec::new();
        provider.mounted.as_mut().unwrap().with_suspended(|| {
            pending_read = Some(scope.spawn(|| read_payload(&slow)));
            wait_for_provider_requests(1);
            let (send, receive) = mpsc::channel();
            let fast = &fast;
            scope.spawn(move || {
                let _ = send.send(read_payload(fast));
            });
            assert_eq!(
                &receive
                    .recv_timeout(Duration::from_secs(2))
                    .unwrap()
                    .unwrap(),
                b"catalog payload"
            );
            for count in 2..=3 {
                pending_opens.push(scope.spawn(|| File::open(&path)));
                wait_for_provider_requests(count);
            }
            let (send, receive) = mpsc::channel();
            let path = &path;
            scope.spawn(move || {
                let _ = send.send(File::open(path));
            });
            let error = receive
                .recv_timeout(Duration::from_secs(2))
                .unwrap()
                .unwrap_err();
            assert_eq!(error.raw_os_error(), Some(libc::EAGAIN));
            assert_metadata_responsive(scope, &mount);
        });
        assert_eq!(
            &pending_read.unwrap().join().unwrap().unwrap(),
            b"catalog payload"
        );
        for open in pending_opens {
            assert_eq!(
                &read_payload(&open.join().unwrap().unwrap()).unwrap(),
                b"catalog payload"
            );
        }
    });
    drop(slow);
    drop(fast);
    session.umount_and_join().unwrap();
}
