//! Real kernel queue loss is generated only inside an owned disposable guest.
use super::*;
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

pub(crate) fn settle(watch: &mut Watch) {
    // A real traversal-limit fixture can register up to 8,192 directories.
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let changes = watch.changes(false);
        if !watch.registration_pending() && !changes.full && changes.paths.is_empty() {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "watch registration did not settle"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn interrupted_rebuild_retains_pending_roots_and_releases_retired_scopes() {
    let temp = tempfile::tempdir().unwrap();
    let first = Arc::new(Root::create(&temp.path().join("first")).unwrap());
    let second = Arc::new(Root::create(&temp.path().join("second")).unwrap());
    let mut watch = Watch::new().unwrap();
    watch.add(first.clone());
    watch.add(second.clone());
    watch.rebuild().unwrap();
    assert!(watch.locations.is_empty());
    assert_eq!(watch.pending.len(), 2);
    watch.rebuild().unwrap();
    assert_eq!(watch.pending.len(), 2);
    watch.remove_scope(&first.scope());
    assert_eq!(Arc::strong_count(&first), 1);
    assert_eq!(watch.pending.len(), 1);
    settle(&mut watch);
    let file = second.path.join("still-observed");
    fs::write(&file, b"retained root").unwrap();
    let changes = watch.changes(false);
    assert!(!changes.full);
    assert!(changes.paths.contains(&file));
    watch.remove_scope(&second.scope());
    assert_eq!(Arc::strong_count(&second), 1);
}

#[test]
#[ignore = "changes inotify limits only inside a disposable guest"]
fn guest_watch_quota_recovery_retries_only_on_the_periodic_boundary() {
    crate::require_disposable_guest();
    let media = std::env::var_os("LITTLE_CLIP_DRIVE_TEST_SOURCE_DIR").unwrap();
    assert_eq!(Path::new(&media), Path::new("/work/media"));
    let temp = tempfile::tempdir_in(media).unwrap();
    let child = temp.path().join("child/deep");
    fs::create_dir_all(&child).unwrap();
    fs::write("/proc/sys/fs/inotify/max_user_watches", b"1").unwrap();
    let root = Arc::new(Root::open(temp.path()).unwrap());
    let mut watch = Watch::new().unwrap();
    watch.add(root.clone());
    settle(&mut watch);
    assert_eq!(watch.locations.len(), 1);
    assert!(watch.registration_incomplete);
    assert!(!watch.has_complete_coverage());
    fs::write("/proc/sys/fs/inotify/max_user_watches", b"128").unwrap();
    let file = child.join("later");
    fs::write(&file, b"not watched yet").unwrap();
    let changes = watch.changes(false);
    assert!(!changes.full);
    assert!(!changes.paths.contains(&file));
    assert!(!watch.has_complete_coverage());
    assert!(watch.changes(true).full);
    settle(&mut watch);
    assert!(watch.has_complete_coverage());
    assert_eq!(watch.locations.len(), 3);
    fs::write(&file, b"recovered notification").unwrap();
    assert!(watch.changes(false).paths.contains(&file));
    watch.remove_scope(&root.scope());
    settle(&mut watch);
    assert_eq!(Arc::strong_count(&root), 1);
}

#[test]
#[ignore = "changes inotify limits only inside a disposable guest"]
fn guest_queue_overflow_rebuilds_missed_nested_directory_watches() {
    crate::require_disposable_guest();
    let media = std::env::var_os("LITTLE_CLIP_DRIVE_TEST_SOURCE_DIR").unwrap();
    assert_eq!(Path::new(&media), Path::new("/work/media"));
    // The limit is captured at instance creation. Alternating names prevent
    // consecutive identical close events from being coalesced by the kernel.
    fs::write("/proc/sys/fs/inotify/max_queued_events", b"64").unwrap();
    let temp = tempfile::tempdir_in(media).unwrap();
    fs::create_dir(temp.path().join("existing")).unwrap();
    let root = Arc::new(Root::open(temp.path()).unwrap());
    let mut watch = Watch::new().unwrap();
    watch.add(root.clone());
    settle(&mut watch);
    for generation in 0..2 {
        for index in 0..256 {
            fs::write(root.path.join(format!("noise-{}", index % 2)), b"noise").unwrap();
        }
        let directories = [
            format!("dropped-{generation}/deep"),
            format!("existing/dropped-{generation}"),
        ];
        for directory in &directories {
            fs::create_dir_all(root.path.join(directory)).unwrap();
        }
        let changes = watch.changes(false);
        assert!(changes.kernel_overflow, "must consume a real IN_Q_OVERFLOW");
        assert!(changes.full);
        assert!(
            changes
                .paths
                .iter()
                .all(|path| !path.to_string_lossy().contains("dropped-")),
            "the directory creation events must actually have been lost"
        );
        settle(&mut watch);
        for directory in directories {
            let file = root.path.join(directory).join("later-edit");
            fs::write(&file, b"prompt notification after lost creation").unwrap();
            let changes = watch.changes(false);
            assert!(!changes.full, "registration must have completed");
            assert!(
                changes.paths.contains(&file),
                "missing recovered watch: {}",
                file.display()
            );
        }
    }
    watch.remove_scope(&root.scope());
    assert_eq!(Arc::strong_count(&root), 1);
    assert!(watch.locations.is_empty());
    assert!(watch.pending.is_empty());
    assert!(watch.working.is_empty());
}

#[test]
#[ignore = "requires the disposable native-filesystem guest and a real bind mount"]
fn guest_shared_descriptor_routes_every_alias_and_retains_the_remaining_registration() {
    crate::require_disposable_guest();
    let media = std::env::var_os("LITTLE_CLIP_DRIVE_TEST_SOURCE_DIR").unwrap();
    assert_eq!(Path::new(&media), Path::new("/work/media"));
    let source = tempfile::tempdir_in(media).unwrap();
    let alias = tempfile::tempdir().unwrap();
    let bind = crate::sync_edge_tests::native_fs::GuestMount::attach(source.path(), alias.path());
    let original = Arc::new(Root::open(source.path()).unwrap());
    let alternate = Arc::new(Root::open(alias.path()).unwrap());
    let mut watch = Watch::new().unwrap();
    watch.add(original.clone());
    watch.add(alternate.clone());
    settle(&mut watch);
    assert!(watch.has_complete_coverage());
    assert_eq!(
        watch.paths[&original.path], watch.paths[&alternate.path],
        "The kernel must actually share this inode's watch descriptor"
    );
    fs::write(
        original.path.join("both"),
        b"notify every observed spelling",
    )
    .unwrap();
    let changes = watch.changes(false);
    assert!(changes.paths.contains(&original.path.join("both")));
    assert!(changes.paths.contains(&alternate.path.join("both")));
    watch.forget_path(&original.path);
    fs::write(
        alternate.path.join("remaining"),
        b"retain the other registration",
    )
    .unwrap();
    let changes = watch.changes(false);
    assert!(!changes.full);
    assert!(changes.paths.contains(&alternate.path.join("remaining")));
    assert!(!changes.paths.contains(&original.path.join("remaining")));
    watch.remove_scope(&alternate.scope());
    drop(watch);
    drop(original);
    drop(alternate);
    drop(bind);
}
