//! Exercise actual mount changes after provider discovery.
use super::*;
use crate::{root::catalog_paths::ProviderRoots, sync_edge_tests::native_fs::GuestMount};
use std::{sync::mpsc, thread};

#[test]
#[ignore = "requires the disposable FUSE guest and the current catalog helper"]
fn guest_late_catalog_binds_are_refused_before_descending_into_a_stopped_server() {
    crate::require_disposable_guest();
    let fixture = fixture();
    let catalog = fixture.capture(&DriveConfig::default()).unwrap();
    let version = fixture.backup().unwrap();
    let mut foreign = CatalogProcess::start(&fixture, &catalog);
    for target in [&version.path, version.path.parent().unwrap()] {
        let mut roots = ProviderRoots::observe(&fixture.state.path).unwrap();
        let bind = GuestMount::attach(&foreign.mount, target);
        let path = &version.path;
        let error = while_catalog_stopped(&mut foreign, move || roots.pin(path).err())
            .expect("catalog must not be admitted as a provider");
        assert!(
            error
                .to_string()
                .contains("cannot provide catalog contents"),
            "{error}"
        );
        drop(bind);
    }
}

#[test]
#[ignore = "requires the disposable FUSE guest and the current catalog helper"]
fn guest_retained_provider_does_not_enter_a_catalog_bound_over_its_parent() {
    crate::require_disposable_guest();
    let fixture = fixture();
    let saved = fixture.capture(&DriveConfig::default()).unwrap();
    let version = fixture.backup().unwrap();
    let other = fixture.capture(&DriveConfig::default()).unwrap();
    let server = CatalogProcess::start(&fixture, &saved);
    let mut foreign = CatalogProcess::start(&fixture, &other);
    let file = File::open(server.mount.join("file.txt")).unwrap();
    let bind = GuestMount::attach(&foreign.mount, version.path.parent().unwrap());
    let error = while_catalog_stopped(&mut foreign, || file.read_at(&mut [0; 15], 0))
        .expect_err("the provider path no longer reaches the retained directory");
    assert_eq!(error.raw_os_error(), Some(libc::ESTALE));
    drop(bind);
    let mut recovered = [0; 15];
    file.read_exact_at(&mut recovered, 0).unwrap();
    assert_eq!(&recovered, b"catalog payload");
}

fn while_catalog_stopped<T: Send>(
    catalog: &mut CatalogProcess,
    request: impl FnOnce() -> T + Send,
) -> T {
    let (send, receive) = mpsc::channel();
    thread::scope(|scope| {
        let mut result = None;
        crate::test_child::suspended(&mut catalog.child, || {
            scope.spawn(move || {
                let _ = send.send(request());
            });
            result = Some(receive.recv_timeout(Duration::from_secs(3)));
        });
        // Resume before joining even if a regression reached a FUSE lookup.
        result.unwrap()
    })
    .expect("provider request waited on the stopped catalog")
}

#[test]
#[ignore = "requires the disposable guest and an ordinary bind mount"]
fn guest_late_ordinary_bind_remains_available_as_a_provider_root() {
    crate::require_disposable_guest();
    let fixture = fixture();
    let version = fixture.backup().unwrap();
    let alias = fixture.temp.path().join("provider-alias");
    fs::create_dir(&alias).unwrap();
    let mut roots = ProviderRoots::observe(&fixture.state.path).unwrap();
    let _bind = GuestMount::attach(&version.path, &alias);
    let pin = roots.pin(&alias).unwrap();
    let selected = Root::open(&crate::root::anchor(&pin)).unwrap();
    assert_eq!(selected.path, alias);
    assert_eq!(
        selected.storage_identity().unwrap(),
        version.identity.unwrap()
    );
}
