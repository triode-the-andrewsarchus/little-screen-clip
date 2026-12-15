//! One disposable GPU import/bake. The parent owns the frame directory.
use little_clip_scene::{OrbitCamera, SceneError, SplatRenderer, SplatScene};
use std::{path::Path, process::ExitCode, sync::Arc};

fn run() -> Result<(), SceneError> {
    little_clip_core::process::restrict_decoder().map_err(SceneError::Invalid)?;
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [input, extension, width, height, output] = args.as_slice() else {
        return Err(SceneError::Invalid(
            "Expected a scene, format, dimensions and output directory".into(),
        ));
    };
    let dimension = |value: &std::ffi::OsStr| {
        value
            .to_str()
            .and_then(|text| text.parse::<u32>().ok())
            .ok_or_else(|| SceneError::Invalid("Invalid orbit dimensions".into()))
    };
    let size = [dimension(width)?, dimension(height)?];
    let scene = SplatScene::load_format(Path::new(input), extension.to_str().unwrap_or_default())?;
    let mut renderer = SplatRenderer::new(Arc::new(scene))?;
    clip_orbit::worker::write_frames(Path::new(output), size, |index| {
        renderer.render(OrbitCamera::frame(index), size[0], size[1])
    })
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(SceneError::MeshGlb) => ExitCode::from(clip_orbit::worker::MESH_EXIT as u8),
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
