//! Shared native scene rendering for workbench viewports and finite display previews.
//!
//! GPU projection, spherical harmonics, sorting and blending come from
//! `wgpu-3dgs-viewer`. Callers run loading and readback on background workers.

mod glb;
mod renderer;
mod sh_rotation;
mod sog;
mod spark;
mod splat;
mod spz;

pub use clip_orbit::{ORBIT_FRAME_COUNT, OrbitLoop, SceneError};
pub use renderer::{OrbitCamera, SplatRenderer};
pub use splat::{SplatScene, point_count, splat_header};

/// Reads a container without allowing a growing file to exceed its byte budget.
pub(crate) fn read_bounded(
    reader: impl std::io::Read,
    limit: u64,
    format: &str,
) -> Result<Vec<u8>, SceneError> {
    use std::io::Read;
    let mut bytes = Vec::new();
    reader.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(SceneError::Invalid(format!(
            "{format} exceeds its {limit}-byte import budget"
        )));
    }
    Ok(bytes)
}

pub use little_clip_core::file_format::is_splat_file;
