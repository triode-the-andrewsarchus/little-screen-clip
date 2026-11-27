//! Perceptual similarity gallery layout and zoomable canvas.

mod cache;
pub mod canvas;
pub mod dhash;
pub mod embedding;
pub mod grid;
mod index;
mod layout;
pub mod scanner;
pub mod siglip;
#[cfg(test)]
pub mod tests;

pub(in crate::file_manager) use canvas::SimilarityCanvas;
