//! Perceptual similarity gallery layout and zoomable canvas.

use clip_similarity::cache;
pub mod canvas;
pub use clip_similarity::dhash;
pub use clip_similarity::embedding;
pub mod grid;
mod index;
mod layout;
pub mod scanner;
pub use clip_similarity::siglip;
#[cfg(test)]
pub mod tests;

pub(in crate::file_manager) use canvas::SimilarityCanvas;
