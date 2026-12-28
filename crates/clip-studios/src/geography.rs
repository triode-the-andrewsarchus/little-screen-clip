//! Offline geography and astronomy views and browser previews.

pub(super) mod detail;
mod finder;
use clip_geography::geometry;
pub(super) mod gpu;
mod labels;
pub(super) mod lunar_terrain;
mod map_camera;
mod overlay;
mod radiation;

pub(super) use clip_geography::sky;
mod sky_state;
pub(super) mod solar;
mod strip_preview;
mod strips;
mod terrain_download;
mod tiles;
mod timeline;
mod viewer;

pub use crate::geography_downloader::nasadem::cli as download_nasadem;
pub use gpu::Runtime;
#[cfg(feature = "docs")]
pub use gpu::headless::serve;
pub use strip_preview::{Preview, load, show_list};
pub use strips::Strips;
pub use viewer::{PhotoLayer, Viewer};

use clip_ui::ui_ext::preview_hovered;
