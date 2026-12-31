//! CPU-intensive preview algorithms over in-memory samples and pixels.
pub mod analysis;
#[cfg(feature = "compute")]
pub mod compute;
pub mod denoise;
pub mod glow;
pub mod mesh;
pub mod modal;
pub mod pixels;
pub mod spectrum;
pub mod types;
pub mod waveform;
