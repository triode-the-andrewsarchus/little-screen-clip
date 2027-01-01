//! Decode a splat only in the isolated scene worker, and only on request.
//! Worker output is one small JSON object, no rendered frames or GPU state.
use super::super::{cad, model_worker};
use super::{AtomicBool, File, Ordering, read_held_snapshot};
use std::time::Duration;

/// Aggregate scale, color and point distribution in the viewer's coordinates.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct SplatStats {
    pub radius: f32,
    pub mean_radius: f64,
    pub median_radius: f64,
    pub min_scale: f32,
    pub max_scale: f32,
    pub mean_alpha: f64,
    pub mean_rgb: [f32; 3],
    pub density: Option<f64>,
}

/// All decoders operate on the same snapshot. An unavailable worker or
/// incomplete response does not invalidate the separate structural fields.
pub fn splat_stats(file: &mut File, ext: &str, cancel: &AtomicBool) -> Option<SplatStats> {
    if !matches!(ext, "splat" | "sog" | "spz" | "ply" | "glb") || cancel.load(Ordering::Relaxed) {
        return None;
    }
    let worker = model_worker("clip-scene-worker")?;
    let (bytes, _) = read_held_snapshot(file, 32 << 20).ok()?;
    let reply = cad::isolated("/")
        .ok()?
        .arg("--ro-bind")
        .arg(worker)
        .args([
            "/scene",
            "--setenv",
            "RAYON_NUM_THREADS",
            "1",
            "--",
            "/scene",
            "--splat-stats-v1",
            ext,
        ])
        .timeout(Duration::from_secs(5))
        .max_output_bytes(2048)
        .stdin_bytes(bytes)
        .run_cancellable(cancel)
        .ok()?;
    if !reply.status.success() || reply.stdout_truncated {
        return None;
    }
    serde_json::from_slice(&reply.stdout).ok()
}
