//! Literal cleanup is offline; unknown aliases cannot borrow a later mount lifetime.
use super::*;
use crate::sync_edge_tests::native_fs::{GuestMount, flat_source_mount};
use little_clip_core::process::CommandRequest;

#[test]
#[ignore = "requires the disposable native-filesystem guest; remounts only its owned source"]
fn native_offline_redaction_preserves_alias_intents_across_remount_and_reused_paths() {
    let (native, mut fixture) = native_fixture();
    std::fs::create_dir(native.path().join("Saved")).unwrap();
    let payload = b"retained source bytes after metadata cleanup";
    std::fs::write(native.path().join("Saved/secret"), payload).unwrap();
    let catalogs: [Catalog; 2] =
        std::array::from_fn(|_| fixture.capture(&DriveConfig::default()).unwrap());
    // The second snapshot represents a legacy catalog with no live alias context.
    {
        let path = fixture
            .state
            .path
            .join("catalogs")
            .join(format!("{}.sqlite", catalogs[1].id));
        Store::existing(&path, false)
            .unwrap()
            .remove("source", "redaction-context")
            .unwrap();
    }
    let observed = flat_source_mount();
    let old = native.path().to_path_buf();
    let relative = old.strip_prefix("/work/media").unwrap().to_path_buf();
    // Retire the content pin before the real unmount; catalog state stays local.
    fixture.source = Root::open(fixture.temp.path()).unwrap();
    let unmounted = CommandRequest::new("/usr/bin/umount")
        .arg("/work/media")
        .run()
        .unwrap();
    assert!(unmounted.status.success(), "{}", unmounted.stderr_lossy());
    let target = tempfile::tempdir_in("/work").unwrap();
    let local_target =
        little_clip_core::kernel_interface::MountIdentity::directory(target.path()).unwrap();
    let mut mounted = None;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // An unrelated ordinary tree occupies exactly the old source address.
        std::fs::create_dir_all(old.join("Saved")).unwrap();
        std::fs::write(old.join("Saved/secret"), b"unrelated path occupant").unwrap();
        exclude(&fixture, Path::new("SAVED"));
        let aliases = fixture
            .db
            .list::<Intent>("catalog-redaction", 0, 10)
            .unwrap();
        assert_eq!(aliases.len(), 2);
        for intent in &aliases {
            let error = apply(&fixture, intent).unwrap_err();
            redaction::failure(&fixture.db, intent, error.to_string()).unwrap();
            let pending: Catalog = fixture.db.get("catalog", &intent.catalog).unwrap().unwrap();
            assert_eq!(pending.pending_redactions, 1);
            assert!(pending.redaction_error.is_some());
            assert!(pending.redacted.is_none());
        }
        mounted = Some(GuestMount::start(
            GuestMount::mount_request(&observed),
            target.path(),
        ));
        // Neither the returning filesystem nor the old spelling supplies the
        // captured lifetime. A missing legacy context cannot be reconstructed.
        for intent in &aliases {
            let error = apply(&fixture, intent).unwrap_err();
            let expected = if intent.catalog == catalogs[0].id {
                "original source is unavailable or changed"
            } else {
                "no verified name-resolution context"
            };
            assert!(error.to_string().contains(expected), "{error}");
            let pending: Catalog = fixture.db.get("catalog", &intent.catalog).unwrap().unwrap();
            assert_eq!(pending.pending_redactions, 1);
            assert_eq!(pending.redaction_generation, 0);
            assert!(
                scan::entry(
                    &saved(&fixture, &intent.catalog),
                    "catalog",
                    Path::new("Saved/secret")
                )
                .unwrap()
                .is_some()
            );
        }
        // Retire the returning view as well: literal cleanup is genuinely
        // offline, rather than quietly borrowing the relocated filesystem.
        drop(mounted.take());
        assert!(
            !crate::mounts::inventory()
                .unwrap()
                .iter()
                .any(|mount| mount.source == observed.source)
        );
        exclude(&fixture, Path::new("Saved"));
        let exact: Vec<_> = fixture
            .db
            .list::<Intent>("catalog-redaction", 0, 10)
            .unwrap()
            .into_iter()
            .filter(|intent| intent.relative == Path::new("Saved"))
            .collect();
        assert_eq!(exact.len(), 2);
        for intent in &exact {
            assert!(apply(&fixture, intent).unwrap());
        }
        mounted = Some(GuestMount::start(
            GuestMount::mount_request(&observed),
            target.path(),
        ));
        for intent in &exact {
            crate::catalog::test_assertions::redacted_leaf(
                &fixture.state.path,
                &intent.catalog,
                Path::new("Saved/secret"),
                &target.path().join(&relative),
                payload,
            );
            assert!(
                scan::entry(
                    &saved(&fixture, &intent.catalog),
                    "catalog",
                    Path::new("file.txt")
                )
                .unwrap()
                .is_some()
            );
        }
        drop(mounted.take());
        assert_eq!(
            little_clip_core::kernel_interface::MountIdentity::directory(target.path()).unwrap(),
            local_target,
            "Whole-catalog cleanup must run after the source view is retired"
        );
        exclude(&fixture, Path::new(""));
        let roots = fixture
            .db
            .list::<Intent>("catalog-redaction", 0, 10)
            .unwrap();
        for intent in roots
            .iter()
            .filter(|intent| intent.relative.as_os_str().is_empty())
        {
            assert!(apply(&fixture, intent).unwrap());
        }
        for intent in &aliases {
            assert!(apply(&fixture, intent).unwrap());
        }
        assert!(
            fixture
                .db
                .list::<Intent>("catalog-redaction", 0, 10)
                .unwrap()
                .is_empty()
        );
        for catalog in &catalogs {
            let current: Catalog = fixture.db.get("catalog", &catalog.id).unwrap().unwrap();
            assert!(current.root_excluded && current.entries == 0);
            assert_eq!(current.pending_redactions, 0);
            assert_eq!(current.captured, catalog.captured);
            assert!(current.redacted.unwrap() >= current.captured);
            assert!(current.redaction_error.is_none());
        }
        assert_eq!(
            std::fs::read(old.join("Saved/secret")).unwrap(),
            b"unrelated path occupant"
        );
    }));
    drop(mounted);
    std::fs::remove_dir_all(&old).unwrap();
    let restored = GuestMount::mount_request(&observed)
        .arg("/work/media")
        .run()
        .unwrap();
    assert!(restored.status.success(), "{}", restored.stderr_lossy());
    if let Err(error) = result {
        std::panic::resume_unwind(error);
    }
    assert_eq!(std::fs::read(old.join("Saved/secret")).unwrap(), payload);
}
