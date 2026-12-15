//! Bounded transfer between the scene process and the display cache.
use crate::{OrbitLoop, SceneError, validate_raster_budget};
use image::RgbaImage;
use little_clip_core::{
    CommandRequest,
    ipc::{RuntimeDirectory, socket_path},
};
use std::{path::Path, sync::atomic::AtomicBool, time::Duration};

pub const MESH_EXIT: i32 = 3;

/// The parent owns the staging directory for the entire command, including
/// cancellation and reaping. Acquire only complete, validated frames.
pub fn bake(
    worker: &Path,
    path: &Path,
    size: [u32; 2],
    cancel: &AtomicBool,
) -> Result<OrbitLoop, SceneError> {
    validate_raster_budget(size)?;
    let runtime = RuntimeDirectory::create()?;
    let staging = OrbitLoop::storage(&runtime)?;
    let name = staging
        .path()
        .file_name()
        .ok_or_else(|| SceneError::Invalid("Missing orbit directory".into()))?;
    let output = socket_path().with_file_name(name);
    let result = CommandRequest::new(worker)
        .arg_content_file(path)?
        .arg(path.extension().unwrap_or_default())
        .arg(size[0].to_string())
        .arg(size[1].to_string())
        .arg(&output)
        .own_process_group()
        .die_with_parent()
        .timeout(Duration::from_secs(120))
        .max_output_bytes(4096)
        .run_cancellable(cancel)
        .map_err(|error| match error {
            little_clip_core::CommandError::Cancelled => SceneError::Cancelled,
            other => SceneError::Gpu(other.to_string()),
        })?;
    if result.status.code() == Some(MESH_EXIT) {
        return Err(SceneError::MeshGlb);
    }
    if !result.status.success() {
        return Err(SceneError::Gpu(format!(
            "Scene worker {}: {}",
            result.status,
            result.stderr_lossy()
        )));
    }
    OrbitLoop::from_shared_directory(&output, size)
}

/// Accept only a private orbit directory under the user's runtime root.
/// Never truncate files, even when a worker is invoked independently.
pub fn write_frames(
    path: &Path,
    size: [u32; 2],
    render: impl FnMut(usize) -> Result<RgbaImage, SceneError>,
) -> Result<(), SceneError> {
    validate_raster_budget(size)?;
    let directory = OrbitLoop::open_source(&RuntimeDirectory::open()?, path)?;
    OrbitLoop::write_frames(&directory.anchor(), size, render)?;
    Ok(())
}
