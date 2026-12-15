//! Real child dispatch, including the ordinary-mesh return to the CPU renderer.
use clip_orbit::{SceneError, worker};
use std::{path::Path, sync::atomic::AtomicBool};

#[test]
fn pinned_glb_reports_mesh_and_pre_cancelled_requests_never_bake() {
    let worker = Path::new(env!("CARGO_BIN_EXE_clip-scene-worker"));
    let path = Path::new("tests/fixtures/mesh.glb");
    assert!(matches!(
        worker::bake(worker, path, [97, 64], &AtomicBool::new(false)),
        Err(SceneError::MeshGlb)
    ));
    assert!(matches!(
        worker::bake(worker, path, [97, 64], &AtomicBool::new(true)),
        Err(SceneError::Cancelled)
    ));
    assert!(matches!(
        worker::bake(worker, path, [u32::MAX; 2], &AtomicBool::new(false)),
        Err(SceneError::Invalid(_))
    ));
}
