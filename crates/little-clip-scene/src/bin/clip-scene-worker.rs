//! One disposable scene import, metadata scan or GPU bake.
mod assimp;
mod scene;
mod step;
mod usd;
use little_clip_scene::{OrbitCamera, SceneError, SplatRenderer, SplatScene};
use std::{path::Path, process::ExitCode, sync::Arc};

fn run() -> Result<ExitCode, SceneError> {
    little_clip_core::process::restrict_decoder().map_err(SceneError::Invalid)?;
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [mode] if mode == "--step-v1" => step::convert().map_err(SceneError::Invalid)?,
        [mode, ext] if mode == "--splat-stats-v1" => {
            let stats =
                SplatScene::inspect(std::io::stdin().lock(), ext.to_str().unwrap_or_default())?;
            serde_json::to_writer(std::io::stdout().lock(), &stats)
                .map_err(|e| SceneError::Invalid(e.to_string()))?;
        }
        [mode, path] if mode == "--assimp-v1" => {
            return assimp::convert(Path::new(path)).map_err(SceneError::Invalid);
        }
        [mode, path] if mode == "--usd-v1" => {
            return usd::convert(Path::new(path)).map_err(SceneError::Invalid);
        }
        [input, extension, width, height, output] => bake(
            Path::new(input),
            extension.to_str().unwrap_or_default(),
            width,
            height,
            Path::new(output),
        )?,
        _ => {
            return Err(SceneError::Invalid(
                "Expected a scene, format, dimensions and output directory".into(),
            ));
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn bake(
    input: &Path,
    extension: &str,
    width: &std::ffi::OsStr,
    height: &std::ffi::OsStr,
    output: &Path,
) -> Result<(), SceneError> {
    let dimension = |value: &std::ffi::OsStr| {
        value
            .to_str()
            .and_then(|text| text.parse::<u32>().ok())
            .ok_or_else(|| SceneError::Invalid("Invalid orbit dimensions".into()))
    };
    let size = [dimension(width)?, dimension(height)?];
    let scene = SplatScene::load_format(input, extension)?;
    let mut renderer = SplatRenderer::new(Arc::new(scene))?;
    clip_orbit::worker::write_frames(output, size, |index| {
        renderer.render(OrbitCamera::frame(index), size[0], size[1])
    })?;
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(SceneError::MeshGlb) => ExitCode::from(clip_orbit::worker::MESH_EXIT as u8),
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
