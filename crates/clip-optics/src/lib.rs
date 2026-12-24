//! Physical optics for the Little Screen Clip workbench.
//!
//! Lengths are millimeters unless a name includes a unit suffix. Complex
//! amplitudes use exp(−iωt). Arrays are row major, with x right and y down.
//! Each incoherent mode and wavelength owns its own field until detection.
pub use num_complex::Complex64 as C;
pub mod archive;
pub mod crystal;
pub mod depth;
pub mod experiment;
pub mod field;
pub mod formula;
pub mod fresnel;
pub mod gradient;
pub mod hybrid;
pub mod illumination;
pub mod lightfield;
pub mod mask;
pub mod microfacet;
pub mod observer;
pub mod photoelastic;
pub mod polarimetry;
pub mod pupil;
pub mod relay;
pub mod sampling;

use std::sync::{
    OnceLock,
    atomic::{AtomicBool, Ordering},
};

fn check_cancelled(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("Cancelled".into())
    } else {
        Ok(())
    }
}

fn workers() -> Option<&'static rayon::ThreadPool> {
    static POOL: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();
    POOL.get_or_init(|| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(std::thread::available_parallelism().map_or(1, |n| n.get().min(4)))
            .thread_name(|i| format!("optics-cpu-{i}"))
            .build()
            .ok()
    })
    .as_ref()
}

/// Distribute disjoint strips of a photographic field over the same
/// bounded CPU pool as the FFTs. Fall back to serial work if threads
/// are unavailable. An error stops further admission as soon as possible.
pub fn try_tiles<T: Send, E: Send>(
    mut tiles: impl Iterator<Item = T> + Send,
    work: impl Fn(T) -> Result<(), E> + Sync + Send,
) -> Result<(), E> {
    use rayon::prelude::*;
    if let Some(pool) = workers() {
        pool.install(|| tiles.par_bridge().try_for_each(work))
    } else {
        tiles.try_for_each(work)
    }
}
