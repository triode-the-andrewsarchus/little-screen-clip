//! Photo feature extraction, revision-keyed storage and projection.
//! The host provides source authorization for each image, including retries.
use clip_inference::onnx_runtime;
use little_clip_core::file_source;
pub mod cache;
pub mod dhash;
pub mod embedding;
pub mod siglip;
