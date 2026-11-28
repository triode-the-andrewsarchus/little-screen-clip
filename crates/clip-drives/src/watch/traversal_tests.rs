//! Actual traversal failures must leave coverage incomplete until a bounded retry.
use super::*;
use std::{fs, os::unix::fs::PermissionsExt, path::Path};

fn assert_limited_tree_recovers(root: Arc<Root>, prune: &Path, inspect: impl FnOnce(&Watch)) {
    let independent = tempfile::tempdir().unwrap();
    let other = Arc::new(Root::open(independent.path()).unwrap());
    let mut watch = Watch::new().unwrap();
    watch.add(other.clone());
    watch.add(root.clone());
    overflow_tests::settle(&mut watch);
    assert!(watch.registration_incomplete);
    assert!(!watch.has_complete_coverage());
    assert!(watch.entries.len() <= 8192);
    assert!(watch.tracked_bytes <= 16 * 1024 * 1024);
    inspect(&watch);
    for _ in 0..3 {
        assert!(
            !watch.changes(false).full,
            "Incomplete coverage caused a retry loop"
        );
    }
    let notification = other.path.join("independent");
    fs::write(&notification, b"still observed").unwrap();
    assert!(watch.changes(false).paths.contains(&notification));
    // Removing thousands of watched directories at once can itself overflow
    // inotify and legitimately rebuild coverage before the periodic boundary.
    // Drain between batches to keep this scenario about traversal-limit retry.
    for (index, child) in fs::read_dir(prune).unwrap().enumerate() {
        fs::remove_dir_all(child.unwrap().path()).unwrap();
        if index % 64 == 0 {
            assert!(!watch.changes(false).kernel_overflow);
        }
    }
    fs::remove_dir(prune).unwrap();
    fs::create_dir_all(root.path.join("recovered/deep")).unwrap();
    overflow_tests::settle(&mut watch);
    assert!(!watch.has_complete_coverage());
    assert!(watch.changes(true).full);
    overflow_tests::settle(&mut watch);
    assert!(watch.has_complete_coverage());
    let notification = root.path.join("recovered/deep/later");
    fs::write(&notification, b"observed after periodic retry").unwrap();
    let changes = watch.changes(false);
    assert!(!changes.full);
    assert!(changes.paths.contains(&notification));
    watch.remove_scope(&root.scope());
    watch.remove_scope(&other.scope());
    assert_eq!(watch.tracked_bytes, 0);
    assert_eq!(Arc::strong_count(&root), 1);
    assert_eq!(Arc::strong_count(&other), 1);
}

#[test]
fn depth_budget_preserves_partial_coverage_and_periodic_recovery() {
    let temp = tempfile::tempdir().unwrap();
    let root = Arc::new(Root::open(temp.path()).unwrap());
    let prune = root.path.join("branch");
    let mut deep = prune.clone();
    for _ in 0..256 {
        deep.push("d");
    }
    fs::create_dir_all(deep).unwrap();
    assert_limited_tree_recovers(root, &prune, |watch| {
        assert_eq!(
            watch
                .entries
                .values()
                .map(|entry| entry.relative.components().count())
                .max(),
            Some(256)
        );
    });
}

#[test]
fn entry_budget_preserves_partial_coverage_and_periodic_recovery() {
    let temp = tempfile::tempdir().unwrap();
    let root = Arc::new(Root::open(temp.path()).unwrap());
    let prune = root.path.join("branch");
    fs::create_dir(&prune).unwrap();
    for index in 0..8192 {
        fs::create_dir(prune.join(format!("d-{index}"))).unwrap();
    }
    assert_limited_tree_recovers(root, &prune, |watch| {
        assert_eq!(watch.entries.len(), 8192);
    });
}

#[test]
fn path_byte_budget_preserves_partial_coverage_and_periodic_recovery() {
    let temp = tempfile::tempdir().unwrap();
    let root = Arc::new(Root::open(temp.path()).unwrap());
    let prune = root.path.join("branch");
    let mut wide = prune.clone();
    for _ in 0..14 {
        wide.push("d".repeat(200));
    }
    fs::create_dir_all(&wide).unwrap();
    for index in 0..800 {
        fs::create_dir(wide.join(format!("d-{index}"))).unwrap();
    }
    assert_limited_tree_recovers(root, &prune, |watch| {
        assert!(watch.tracked_bytes > 15 * 1024 * 1024);
        assert!(watch.entries.len() < 8192);
    });
}

#[test]
#[ignore = "requires an unprivileged user and a local filesystem enforcing directory permissions"]
fn denied_directory_retries_on_the_periodic_boundary_and_restores_nested_events() {
    let temp = tempfile::tempdir().unwrap();
    let root = Arc::new(Root::open(temp.path()).unwrap());
    let denied = root.path.join("denied");
    fs::create_dir_all(denied.join("deep")).unwrap();
    fs::set_permissions(&denied, fs::Permissions::from_mode(0o000)).unwrap();
    let denied_kind = fs::read_dir(&denied).err().map(|error| error.kind());
    let mut watch = Watch::new().unwrap();
    watch.add(root.clone());
    overflow_tests::settle(&mut watch);
    // Restore the owned fixture before assertions so normal cleanup remains possible.
    fs::set_permissions(&denied, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(denied_kind, Some(std::io::ErrorKind::PermissionDenied));
    assert!(watch.registration_incomplete);
    assert!(!watch.has_complete_coverage());
    overflow_tests::settle(&mut watch);
    assert!(!watch.has_complete_coverage());
    let file = denied.join("deep/later");
    fs::write(&file, b"not yet watched").unwrap();
    let changes = watch.changes(false);
    assert!(!changes.full);
    assert!(!changes.paths.contains(&file));
    assert!(watch.changes(true).full);
    overflow_tests::settle(&mut watch);
    assert!(watch.has_complete_coverage());
    fs::write(&file, b"recovered notification").unwrap();
    let changes = watch.changes(false);
    assert!(!changes.full);
    assert!(changes.paths.contains(&file));
}
