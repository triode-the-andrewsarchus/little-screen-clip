//! Application configuration definitions and TOML serialization/deserialization.
//!
//! Defines schemas and default values for display preferences, appearance, audio settings,
//! image/vector external editors, workbench text editors, and automatic clipboard actions.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tracing::{info, warn};

mod persistence;

/// Root application configuration holding all sub-configurations.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AppConfig {
    /// Daemon-owned portable drive services; all enrollment is explicit.
    #[serde(default)]
    pub drives: crate::drives::DriveConfig,
    /// Display options (rotation, animations, debug badges, elision character).
    #[serde(default)]
    pub display: DisplayConfig,
    /// Audio preview, capture, and waveform settings.
    #[serde(default)]
    pub audio: AudioConfig,
    /// Workbench editor integrations.
    #[serde(default)]
    pub workbench: WorkbenchConfig,
    /// Raster/vector image editor and viewer tool paths.
    #[serde(default)]
    pub image: ImageConfig,
    /// Text preview and external editor configuration.
    #[serde(default)]
    pub text: TextConfig,
    /// Dual-stack slot history depths.
    #[serde(default)]
    pub slots: SlotsConfig,
    /// Automatic clip actions (e.g. link tracking parameter stripping).
    #[serde(default)]
    pub auto_actions: AutoActionsConfig,
    /// 3D model preview and inspection configuration.
    #[serde(default, alias = "model_3d", alias = "model")]
    pub model3d: Model3dConfig,
    /// Standalone Files media browsing preferences.
    #[serde(default)]
    pub file_manager: FileManagerConfig,
    /// AI/ONNX neural network model download URL configuration.
    #[serde(default, alias = "models")]
    pub ai_models: AiModelsConfig,
    /// Offline globe/map basemap and terrain asset configuration.
    #[serde(default)]
    pub geography: GeographyConfig,
}

/// Standalone Files media view preferences.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct FileManagerConfig {
    pub inline_container_previews: bool,
    pub small_container_items: u8,
    /// Render file-manager audio strips as spectra instead of waveforms.
    pub audio_spectrum: bool,
    /// Prefer Dadaspec for audio strips; takes precedence over audio_spectrum.
    pub audio_dadaspec: bool,
    /// Timeline pixels per sample: 1, 2, 4, 8, or 16 (default: 1).
    pub video_timeline_decimation: u8,
    /// Enable embedded video subtitles on open; changed only by editing the config.
    pub video_subtitles_enabled: bool,
    /// Four rows of four logical characters, bottom to top, for constellation pads.
    /// Letters are case-insensitive; Shift assigns a sample instead of playing it.
    #[serde(deserialize_with = "deserialize_constellation_pad_keys")]
    pub constellation_pad_keys: [String; 4],
    /// Photo gallery layout mode: "masonry" (default) or "similarity".
    pub photo_mode: String,
    /// Whether the photo similarity canvas recurses into subdirectories.
    pub photo_recurse: bool,
    /// Render Image sections as an inline masonry grid in type-sorted list view.
    pub inline_image_masonry: bool,
    /// Maximum number of photos collected by a recursive similarity scan (default: 10,000).
    pub photo_recursive_limit: usize,
    /// Maximum subdirectory depth for a recursive similarity scan (default: 16).
    pub photo_recursive_depth: usize,
    /// Similarity scan and indexing timeout in seconds; 0 disables it (default: 3600).
    pub photo_recursive_timeout_seconds: u64,
    /// Explicitly enrolled search roots; empty by default.
    pub search: FileSearchConfig,
}
impl Default for FileManagerConfig {
    fn default() -> Self {
        Self {
            inline_container_previews: true,
            small_container_items: 8,
            audio_spectrum: false,
            audio_dadaspec: false,
            video_timeline_decimation: 1,
            video_subtitles_enabled: false,
            constellation_pad_keys: ["zxcv", "asdf", "qwer", "1234"].map(str::to_owned),
            photo_mode: "masonry".to_string(),
            photo_recurse: false,
            inline_image_masonry: false,
            photo_recursive_limit: 10_000,
            photo_recursive_depth: 16,
            photo_recursive_timeout_seconds: 3600,
            search: FileSearchConfig::default(),
        }
    }
}

/// Rejects ambiguous bindings before application startup; no layout presets are needed.
fn deserialize_constellation_pad_keys<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<[String; 4], D::Error> {
    let rows = <[String; 4]>::deserialize(deserializer)?;
    let mut seen = std::collections::HashSet::new();
    for row in &rows {
        if row.chars().count() != 4 {
            return Err(serde::de::Error::custom(
                "constellation_pad_keys needs four rows of four characters, bottom to top",
            ));
        }
        for key in row.chars() {
            if !key.is_ascii_graphic() || !seen.insert(key.to_ascii_lowercase()) {
                return Err(serde::de::Error::custom(
                    "constellation_pad_keys must contain 16 distinct ASCII letters, digits, or punctuation characters",
                ));
            }
        }
    }
    Ok(rows)
}

/// Optional local file-search indexing preferences.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileSearchConfig {
    /// Reversible browser addresses for explicitly enrolled content directories.
    pub roots: Vec<String>,
    /// Extra ordinary folders searched by automatic filename fallback, without indexing.
    pub always_search: Vec<String>,
    /// Exact reversible addresses excluded from background search, including descendants.
    pub excluded_paths: Vec<String>,
    pub include_hidden: bool,
    pub paused: bool,
    pub keep_model_loaded: bool,
    pub show_offline_results: bool,
    pub limits: FileSearchLimits,
    /// Per-modality cosine overrides, independent of stored vectors.
    pub semantic_floors: std::collections::BTreeMap<String, f32>,
}

impl FileSearchConfig {
    /// Returns the provisional default cosine cutoff for a semantic modality.
    ///
    /// Unknown modalities use `1.0`. This function does not enable unsupported modalities.
    pub fn default_semantic_floor(modality: &str) -> f32 {
        match modality {
            "text" => 0.72,
            "image" => 0.65,
            "audio" => 0.64,
            _ => 1.0,
        }
    }
}

/// Soft limits for generated search data; model weights are accounted separately.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileSearchLimits {
    pub max_mib: u64,
    pub max_vectors: u64,
}
impl Default for FileSearchLimits {
    fn default() -> Self {
        Self {
            max_mib: 10_240,
            max_vectors: 1_000_000,
        }
    }
}

/// Persists search preferences while preserving enrollment and unrelated settings.
pub fn save_file_search_preferences(
    config: &FileSearchConfig,
) -> Result<(), Box<dyn std::error::Error>> {
    save_settings_to_file(&file_search_preferences(config))
}

fn file_search_preferences(
    config: &FileSearchConfig,
) -> Vec<(&'static str, &'static str, toml::Value)> {
    let mut values = vec![
        (
            "file_manager.search",
            "always_search",
            toml::Value::Array(
                config
                    .always_search
                    .iter()
                    .cloned()
                    .map(toml::Value::String)
                    .collect(),
            ),
        ),
        (
            "file_manager.search",
            "excluded_paths",
            toml::Value::Array(
                config
                    .excluded_paths
                    .iter()
                    .cloned()
                    .map(toml::Value::String)
                    .collect(),
            ),
        ),
        (
            "file_manager.search",
            "include_hidden",
            config.include_hidden.into(),
        ),
        ("file_manager.search", "paused", config.paused.into()),
        (
            "file_manager.search",
            "show_offline_results",
            config.show_offline_results.into(),
        ),
        (
            "file_manager.search",
            "keep_model_loaded",
            config.keep_model_loaded.into(),
        ),
    ];
    values.push((
        "file_manager.search.limits",
        "max_mib",
        toml::Value::Integer(i64::try_from(config.limits.max_mib).unwrap_or(i64::MAX)),
    ));
    values.push((
        "file_manager.search.limits",
        "max_vectors",
        toml::Value::Integer(i64::try_from(config.limits.max_vectors).unwrap_or(i64::MAX)),
    ));
    for modality in ["text", "image", "audio"] {
        values.push((
            "file_manager.search.semantic_floors",
            modality,
            toml::Value::Float(f64::from(
                config
                    .semantic_floors
                    .get(modality)
                    .copied()
                    .unwrap_or_else(|| FileSearchConfig::default_semantic_floor(modality)),
            )),
        ));
    }
    values
}

/// Persists explicit enrollment without rewriting unrelated application settings.
pub fn save_file_search_roots(roots: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    save_setting_to_file(
        "file_manager.search",
        "roots",
        toml::Value::Array(roots.iter().cloned().map(toml::Value::String).collect()),
    )
}

/// Slot depth configuration for the dual-stack model.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SlotsConfig {
    /// Number of prior history slots for Left Hand (default: 3).
    #[serde(default = "default_left_priors")]
    pub left_priors: usize,
    /// Number of prior history slots for Right Hand (default: 1).
    #[serde(default = "default_right_priors")]
    pub right_priors: usize,
}

fn default_left_priors() -> usize {
    3
}

fn default_right_priors() -> usize {
    1
}

impl Default for SlotsConfig {
    fn default() -> Self {
        Self {
            left_priors: default_left_priors(),
            right_priors: default_right_priors(),
        }
    }
}

/// Automatic mutation actions executed upon copying new items.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutoActionsConfig {
    /// Automatically strip tracking query parameters (`utm_*`, `fbclid`, `si`, etc.) from copied URLs.
    #[serde(default = "default_true")]
    pub trim_link_tracking: bool,
}

fn default_true() -> bool {
    true
}

impl Default for AutoActionsConfig {
    fn default() -> Self {
        Self {
            trim_link_tracking: true,
        }
    }
}

pub const DEFAULT_BIG_LAMA_MODEL_URL: &str = "https://huggingface.co/smile-forge/big-lama-onnx/resolve/4211d2c742f0e3c1076f7e53fcea6cc374addbe8/inpainter/inpainter.onnx";
pub const DEFAULT_FEYNOBG_FP16_MODEL_URL: &str =
    "https://huggingface.co/PinkPixel/fey-nobg-onnx/resolve/main/model_fp16.onnx";
pub const DEFAULT_RMBG_14_MODEL_URL: &str = DEFAULT_FEYNOBG_FP16_MODEL_URL;
pub const DEFAULT_DEPTH_ANYTHING_V3_MODEL_URL: &str = "https://huggingface.co/zerochocobo/DepthAnything3_ONNX/resolve/1b9497b3fe0ef102692dbcaa5e0ce5639c861b41/da3_small.onnx";
/// Default download URL for the MobileSAM encoder ONNX model.
pub const DEFAULT_MOBILE_SAM_ENCODER_MODEL_URL: &str =
    "https://huggingface.co/Acly/MobileSAM/resolve/main/mobile_sam_image_encoder.onnx";
/// Default download URL for the MobileSAM decoder ONNX model.
pub const DEFAULT_MOBILE_SAM_DECODER_MODEL_URL: &str =
    "https://huggingface.co/Acly/MobileSAM/resolve/main/sam_mask_decoder_single.onnx";
/// Default download URL for the FP16 SigLIP 2 Giant vision encoder ONNX graph.
pub const DEFAULT_SIGLIP2_GIANT_MODEL_URL: &str = "https://huggingface.co/onnx-community/siglip2-giant-opt-patch16-256-ONNX/resolve/main/onnx/vision_model_fp16.onnx";
/// Default download URL for the FP16 SigLIP 2 Giant vision encoder weights.
pub const DEFAULT_SIGLIP2_GIANT_MODEL_DATA_URL: &str = "https://huggingface.co/onnx-community/siglip2-giant-opt-patch16-256-ONNX/resolve/main/onnx/vision_model_fp16.onnx_data";
/// Default download URL for the SigLIP 2 Giant text encoder ONNX model.
pub const DEFAULT_SIGLIP2_GIANT_TEXT_MODEL_URL: &str = "https://huggingface.co/onnx-community/siglip2-giant-opt-patch16-256-ONNX/resolve/main/onnx/text_model_quantized.onnx";
/// Default download URL for the SigLIP 2 Giant tokenizer JSON configuration.
pub const DEFAULT_SIGLIP2_GIANT_TOKENIZER_URL: &str = "https://huggingface.co/onnx-community/siglip2-giant-opt-patch16-256-ONNX/resolve/main/tokenizer.json";

/// AI/ONNX model download URL overrides.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct AiModelsConfig {
    /// Optional URL override for downloading the Big-LaMa inpainting ONNX model.
    #[serde(alias = "big_lama_url", alias = "lama_model_url")]
    pub lama_url: Option<String>,
    /// Optional URL override for downloading the background removal (FeyNoBg) ONNX model.
    #[serde(
        alias = "rmbg_url",
        alias = "rmbg_14_url",
        alias = "rmbg_model_url",
        alias = "feynobg_url",
        alias = "bg_removal_url"
    )]
    pub rmbg_url: Option<String>,
    /// Optional URL override for downloading the Depth Anything V3 Small depth estimation ONNX model.
    #[serde(alias = "depth_anything_url", alias = "depth_model_url")]
    pub depth_url: Option<String>,
    /// Optional URL override for downloading the MobileSAM encoder ONNX model.
    #[serde(alias = "sam_encoder_model_url", alias = "sam_url")]
    pub sam_encoder_url: Option<String>,
    /// Optional URL override for downloading the MobileSAM decoder ONNX model.
    #[serde(alias = "sam_decoder_model_url")]
    pub sam_decoder_url: Option<String>,
    /// Optional URL override for downloading the SigLIP 2 Giant vision encoder ONNX model.
    #[serde(
        alias = "siglip2_url",
        alias = "siglip2_giant_url",
        alias = "siglip_giant_url",
        alias = "siglip_url"
    )]
    pub siglip2_giant_url: Option<String>,
    /// Optional URL override for the external FP16 SigLIP 2 Giant vision weights.
    pub siglip2_giant_data_url: Option<String>,
    /// Optional URL override for downloading the SigLIP 2 Giant text encoder ONNX model.
    #[serde(
        alias = "siglip2_text_url",
        alias = "siglip2_giant_text_url",
        alias = "siglip_text_url"
    )]
    pub siglip2_giant_text_url: Option<String>,
    /// Optional URL override for downloading the SigLIP 2 Giant tokenizer JSON.
    #[serde(
        alias = "siglip2_tokenizer_url",
        alias = "siglip2_giant_tokenizer_url",
        alias = "siglip_tokenizer_url"
    )]
    pub siglip2_giant_tokenizer_url: Option<String>,
}

/// Default URL for Natural Earth II shaded-relief/water/vegetation global texture.
pub const DEFAULT_GEO_NE2_TEXTURE_URL: &str =
    "https://naciscdn.org/naturalearth/10m/raster/NE2_HR_LC_SR_W_DR.zip";
/// Default URL for Natural Earth 10m Populated Places (filtered to POP_MAX >= 250,000).
pub const DEFAULT_GEO_CITIES_URL: &str = "https://raw.githubusercontent.com/nvkelso/natural-earth-vector/master/geojson/ne_10m_populated_places_simple.geojson";
/// Default URL for Natural Earth 1:10m Admin 0 country land boundary lines (no maritime borders).
pub const DEFAULT_GEO_COUNTRIES_URL: &str = "https://raw.githubusercontent.com/nvkelso/natural-earth-vector/master/geojson/ne_10m_admin_0_boundary_lines_land.geojson";
/// Default URL for Natural Earth 1:10m Admin 1 state/province boundary lines (global coverage).
pub const DEFAULT_GEO_STATES_URL: &str = "https://raw.githubusercontent.com/nvkelso/natural-earth-vector/master/geojson/ne_10m_admin_1_states_provinces_lines.geojson";
/// Default URL for Natural Earth 1:10m global roads (major & secondary highways).
pub const DEFAULT_GEO_ROADS_URL: &str = "https://raw.githubusercontent.com/nvkelso/natural-earth-vector/master/geojson/ne_10m_roads.geojson";
/// Default URL for Natural Earth 1:10m lakes & reservoirs.
pub const DEFAULT_GEO_LAKES_URL: &str = "https://raw.githubusercontent.com/nvkelso/natural-earth-vector/master/geojson/ne_10m_lakes.geojson";
/// Default URL for Global River Widths from Landsat (GRWL) simplified summary centerlines (43.3 MB).
pub const DEFAULT_GEO_GRWL_SUMMARY_URL: &str =
    "https://zenodo.org/api/records/18624542/files/GRWL_summaryStats_V01.02.zip/content";
/// Default URL for GRWL 30 m water mask GeoTIFF archive (394 MB).
pub const DEFAULT_GEO_GRWL_MASK_URL: &str =
    "https://zenodo.org/api/records/18624542/files/GRWL_mask_V01.01.zip/content";
/// Default URL for GSHHG coastlines and lake outlines (GMT binary archive).
pub const DEFAULT_GEO_GSHHG_WATER_URL: &str =
    "https://www.soest.hawaii.edu/pwessel/gshhg/gshhg-bin-2.3.7.zip";
/// Default URL for HydroRIVERS global river network shapefile archive (optional).
pub const DEFAULT_GEO_HYDRORIVERS_URL: &str =
    "https://data.hydrosheds.org/file/HydroRIVERS/HydroRIVERS_v10_shp.zip";
/// Default URL for GEBCO 2025 sub-ice global 15 arc-second terrain grid (Cloud-Optimized GeoTIFF mirror).
pub const DEFAULT_GEO_GEBCO_TERRAIN_URL: &str =
    "https://data.source.coop/ausantarctic/gebco/GEBCO_2025.tif";
/// Default URL for Copernicus/ESA CCI 300 m global land cover snapshot (public Zenodo mirror).
pub const DEFAULT_GEO_LAND_COVER_URL: &str =
    "https://zenodo.org/api/records/21694233/files/land_cover_lccs_class_2020_v2_1_1.nc/content";

/// Default additional disk budget per Get all base maps run (18 GiB).
pub const DEFAULT_GEO_MAX_ASSETS_BYTES: u64 = 18 * 1024 * 1024 * 1024;

/// Stores optional NASA Earthdata download credentials.
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct EarthdataCredentials {
    pub username: String,
    pub password: String,
}
impl std::fmt::Debug for EarthdataCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EarthdataCredentials")
            .field(
                "configured",
                &(!self.username.is_empty() && !self.password.is_empty()),
            )
            .finish_non_exhaustive()
    }
}

/// Offline 3D globe / 2D map basemap and elevation asset configuration.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct GeographyConfig {
    /// Earthdata credentials for optional authenticated NASADEM downloads.
    pub earthdata: EarthdataCredentials,
    /// Display units for map distances, elevations and scale bars.
    pub units: crate::geography::units::Units,
    /// Directory where downloaded basemap assets are stored (outside git).
    /// Defaults to `$XDG_DATA_HOME/little-screen-clip/geography`.
    pub assets_dir: Option<PathBuf>,
    /// Optional local directory containing higher-resolution DEM overrides (`.hgt`, `.tif`, `.raw16`).
    pub terrain_override_dir: Option<PathBuf>,
    /// Prompt to download missing offline basemap assets when opening a geography file.
    pub prompt_on_open: bool,
    /// Maximum additional on-disk bytes per Get all base maps run (default: 18 GiB).
    pub max_assets_bytes: u64,
    /// Maximum additional on-disk bytes per individual pack, including staging.
    pub max_pack_bytes: u64,
    /// Optional URL override for the Natural Earth II global texture archive.
    pub ne2_texture_url: Option<String>,
    /// Optional URL override for Natural Earth Populated Places GeoJSON.
    pub cities_url: Option<String>,
    /// Optional URL override for Natural Earth 1:10m Admin 0 country land boundary lines.
    pub countries_url: Option<String>,
    /// Optional URL override for Natural Earth 1:10m Admin 1 state/province boundary lines.
    pub states_url: Option<String>,
    /// Optional URL override for Natural Earth 1:10m global roads GeoJSON.
    pub roads_url: Option<String>,
    /// Optional URL override for Natural Earth 1:10m lakes GeoJSON.
    pub lakes_url: Option<String>,
    /// Optional URL override for GRWL summary centerlines (`width_med`).
    pub grwl_summary_url: Option<String>,
    /// Optional URL override for GRWL 30 m water masks.
    pub grwl_mask_url: Option<String>,
    /// Optional URL override for GSHHG coastlines & lakes binary archive.
    pub gshhg_water_url: Option<String>,
    /// Optional URL override for HydroRIVERS shapefile archive.
    pub hydrorivers_url: Option<String>,
    /// Optional URL override for GEBCO 2026 15" ice-surface terrain grid.
    pub gebco_terrain_url: Option<String>,
    /// Optional URL override for Copernicus/ESA 300 m global land cover.
    pub land_cover_url: Option<String>,
}

impl Default for GeographyConfig {
    fn default() -> Self {
        Self {
            earthdata: EarthdataCredentials::default(),
            units: crate::geography::units::Units::default(),
            assets_dir: None,
            terrain_override_dir: None,
            prompt_on_open: true,
            max_assets_bytes: DEFAULT_GEO_MAX_ASSETS_BYTES,
            max_pack_bytes: DEFAULT_GEO_MAX_ASSETS_BYTES,
            ne2_texture_url: None,
            cities_url: None,
            countries_url: None,
            states_url: None,
            roads_url: None,
            lakes_url: None,
            grwl_summary_url: None,
            grwl_mask_url: None,
            gshhg_water_url: None,
            hydrorivers_url: None,
            gebco_terrain_url: None,
            land_cover_url: None,
        }
    }
}

/// External tool paths for image viewing, editing, and background removal.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageConfig {
    /// Preferred raster image editor (e.g. "krita", "gimp"). Defaults to "krita".
    #[serde(default = "default_image_editor")]
    pub external_editor: String,
    /// Preferred vector / SVG editor (e.g. "inkscape"). Defaults to "inkscape".
    #[serde(default = "default_svg_editor")]
    pub svg_editor: String,
    /// Preferred image viewer (e.g. "nomacs", "eog", "feh"). Defaults to "nomacs".
    #[serde(default = "default_image_viewer")]
    pub viewer: String,
    /// Background removal executable or script (e.g. "scripts/remove_bg.py" or custom command).
    /// If left None, automatically checks for local script or system Python with nobg.
    #[serde(default)]
    pub bg_removal_cmd: Option<String>,
    /// LaMa inpainting executable or script (e.g. "scripts/inpaint_lama.py" or custom command).
    /// If left None, automatically checks for local script or system Python with onnxruntime.
    #[serde(default)]
    pub lama_inpaint_cmd: Option<String>,
    /// Optional URL override for downloading the Big-LaMa inpainting ONNX model.
    #[serde(default)]
    pub lama_model_url: Option<String>,
    /// Optional URL override for downloading the RMBG-1.4 background removal ONNX model.
    #[serde(default)]
    pub rmbg_model_url: Option<String>,
    /// Optional URL override for downloading the Depth Anything V3 Small depth estimation ONNX model.
    #[serde(default)]
    pub depth_model_url: Option<String>,
    /// Optional URL override for downloading the MobileSAM encoder ONNX model.
    #[serde(default)]
    pub sam_encoder_model_url: Option<String>,
    /// Optional URL override for downloading the MobileSAM decoder ONNX model.
    #[serde(default)]
    pub sam_decoder_model_url: Option<String>,
}

fn default_image_editor() -> String {
    "krita".to_string()
}

fn default_svg_editor() -> String {
    "inkscape".to_string()
}

fn default_image_viewer() -> String {
    "nomacs".to_string()
}

impl Default for ImageConfig {
    fn default() -> Self {
        Self {
            external_editor: default_image_editor(),
            svg_editor: default_svg_editor(),
            viewer: default_image_viewer(),
            bg_removal_cmd: None,
            lama_inpaint_cmd: None,
            lama_model_url: None,
            rmbg_model_url: None,
            depth_model_url: None,
            sam_encoder_model_url: None,
            sam_decoder_model_url: None,
        }
    }
}

/// Shared appearance choice for the workbench and hardware display.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum WorkbenchAppearance {
    #[default]
    Dark,
    Light,
}

impl WorkbenchAppearance {
    pub fn toggled(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }
}

/// Workbench application editor settings.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct WorkbenchConfig {
    /// Last fretboard session. Its instrument and effect data belong to the workbench.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fretboard: Option<toml::Value>,
    /// Named guitars. Older configurations may also store bass setups here.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub guitars: std::collections::BTreeMap<String, toml::Value>,
    /// Named bass setups, independent of guitar names.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub basses: std::collections::BTreeMap<String, toml::Value>,
    /// Named PipeWire ports and optional effect files for the live rig.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub live_audio: std::collections::BTreeMap<String, String>,
    /// Explicit iperf3 destination, including port. Absent disables LAN tests.
    pub lan_speed_target: Option<String>,
    /// Optional SSH alias for a short-lived, single-client iperf3 server.
    pub lan_speed_ssh: Option<String>,
    /// Preferred text editor command (e.g. "code", "subl", "gedit", "kate", "nano", "nvim")
    /// Defaults to None, which falls back to $VISUAL, $EDITOR, or "xdg-open".
    #[serde(default)]
    pub editor: Option<String>,
    /// Fixed Light/Dark palette used by both workbench and display.
    #[serde(default)]
    pub appearance: WorkbenchAppearance,
}

impl WorkbenchConfig {
    /// Resolves the command to launch the user's preferred text editor.
    pub fn resolve_editor(&self) -> String {
        resolve_editor_command(self.editor.as_deref(), "xdg-open")
    }
}

/// External text editor settings for big text preview escape hatch.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextConfig {
    /// Preferred external text editor command (e.g. "code", "subl", "gedit", "kate", "nano", "nvim").
    /// Defaults to "code".
    #[serde(default = "default_text_editor")]
    pub editor: String,
}

fn default_text_editor() -> String {
    "code".to_string()
}

impl Default for TextConfig {
    fn default() -> Self {
        Self {
            editor: default_text_editor(),
        }
    }
}

impl TextConfig {
    /// Resolves the command to launch the user's preferred text editor.
    pub fn resolve_editor(&self) -> String {
        resolve_editor_command(Some(&self.editor), "code")
    }
}

fn resolve_editor_command(configured: Option<&str>, fallback: &str) -> String {
    if let Some(command) = configured.and_then(trim_nonempty) {
        return command.to_owned();
    }
    ["VISUAL", "EDITOR"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .find_map(|command| trim_nonempty(&command).map(str::to_owned))
        .unwrap_or_else(|| fallback.to_owned())
}

/// 3D model loading, turntable preview, and workbench rendering configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Model3dConfig {
    /// Maximum number of triangle facets rendered in the rotating preview card.
    /// Higher values increase geometric fidelity for intricate models; lower values
    /// reduce CPU usage on weaker machines. (default: 10,000).
    #[serde(
        default = "default_preview_triangle_limit",
        alias = "max_preview_triangles",
        alias = "max_thumbnail_triangles",
        alias = "triangle_limit"
    )]
    pub preview_triangle_limit: usize,

    /// Maximum number of triangle facets rendered in the interactive 3D workbench studio viewer.
    /// (default: 150,000).
    #[serde(
        default = "default_workbench_triangle_limit",
        alias = "max_workbench_triangles",
        alias = "workbench_triangle_limit"
    )]
    pub workbench_triangle_limit: usize,

    /// Optional GPU budget for the full viewer. Existing configuration files
    /// without this setting retain their original workbench limit.
    #[serde(default)]
    pub gpu_triangle_limit: Option<usize>,
}

fn default_preview_triangle_limit() -> usize {
    10_000
}

fn default_workbench_triangle_limit() -> usize {
    150_000
}

impl Default for Model3dConfig {
    fn default() -> Self {
        Self {
            preview_triangle_limit: default_preview_triangle_limit(),
            workbench_triangle_limit: default_workbench_triangle_limit(),
            gpu_triangle_limit: Some(1_000_000),
        }
    }
}

/// Preferred position for sampling a preview snippet in long audio tracks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[derive(Default)]
pub enum AudioSamplePosition {
    /// Sample the snippet centered around the track's midpoint.
    #[default]
    Middle,
    /// Sample the snippet starting from the track's beginning.
    Start,
}

/// Audio decoding, rolling capture, and waveform preview configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioConfig {
    /// Use mirrored RGB mel thumbnails on the screen and as the rolling default.
    #[serde(default)]
    pub dadaspec: bool,
    /// Threshold (in seconds) above which audio clips use a snippet preview instead of full waveform (default: 300 = 5 min).
    #[serde(default = "default_max_full_waveform_sec")]
    pub max_full_waveform_sec: u64,
    /// Duration (in seconds) of the snippet to preview for long audio files (default: 30).
    #[serde(default = "default_snippet_duration_sec")]
    pub snippet_duration_sec: u64,
    /// Where to sample the snippet from for long audio files: "middle" (default) or "start".
    #[serde(default)]
    pub sample_position: AudioSamplePosition,
    /// Continuous rolling capture duration in seconds (default: 30).
    #[serde(default = "default_rolling_capture_duration_sec")]
    pub rolling_capture_duration_sec: u64,
    /// Whether background rolling audio capture is enabled (default: true).
    #[serde(default = "default_rolling_capture_enabled")]
    pub rolling_capture_enabled: bool,
    /// Optional specific capture device/sink name (default: None, captures `@DEFAULT_SINK@`).
    #[serde(default)]
    pub rolling_capture_device: Option<String>,
    /// Preferred external audio editor escape hatch (e.g. "audacity"). Defaults to "audacity".
    #[serde(default = "default_audio_editor")]
    pub editor: String,
}

fn default_max_full_waveform_sec() -> u64 {
    300
}

fn default_snippet_duration_sec() -> u64 {
    30
}

fn default_rolling_capture_duration_sec() -> u64 {
    30
}

fn default_rolling_capture_enabled() -> bool {
    true
}

fn default_audio_editor() -> String {
    "audacity".to_string()
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            dadaspec: false,
            max_full_waveform_sec: 300,
            snippet_duration_sec: 30,
            sample_position: AudioSamplePosition::Middle,
            rolling_capture_duration_sec: 30,
            rolling_capture_enabled: true,
            rolling_capture_device: None,
            editor: default_audio_editor(),
        }
    }
}

/// Display rendering preferences for the small USB screen and Workbench canvas.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DisplayConfig {
    /// Invert the display 180 degrees (true for standard Trofeo Vision mounting).
    pub rotate_180: bool,
    /// Display active handler badge in bottom-left corner.
    pub show_debug_handler: bool,
    /// Minimum interval between animation frame updates to the small USB display in milliseconds (default: 350ms).
    #[serde(default = "default_animation_interval_ms")]
    pub animation_interval_ms: u64,
    /// Character / glyph used for truncating long filenames (default: "▸").
    #[serde(default = "default_elision_char")]
    pub elision_char: String,
    /// Color for the elision character: "border" to dynamically match the slot box's border color (default),
    /// or any hex color code (e.g. "#f59e0b", "#38bdf8").
    #[serde(default = "default_elision_color")]
    pub elision_color: String,
}

fn default_animation_interval_ms() -> u64 {
    350
}

fn default_elision_char() -> String {
    "▸".to_string()
}

fn default_elision_color() -> String {
    "border".to_string()
}

impl Default for DisplayConfig {
    fn default() -> Self {
        Self {
            rotate_180: true,
            show_debug_handler: true,
            animation_interval_ms: 350,
            elision_char: "▸".to_string(),
            elision_color: "border".to_string(),
        }
    }
}

impl AppConfig {
    /// Loads configuration from either:
    /// 1. Local `./config.toml`
    /// 2. User config at `$XDG_CONFIG_HOME/little-screen-clip/config.toml`
    /// 3. Creates default template if neither exists
    pub fn load() -> Self {
        let local_path = Path::new("config.toml");
        if local_path.exists() {
            match Self::load_from_path(local_path) {
                Ok(config) => {
                    info!("Loaded configuration from local ./config.toml");
                    return config;
                }
                Err(error) => warn!(
                    "Rejected local configuration at {}: {error}; trying user configuration",
                    local_path.display()
                ),
            }
        }

        if let Some(user_path) = get_user_config_path() {
            if user_path.exists() {
                match Self::load_from_path(&user_path) {
                    Ok(config) => {
                        info!("Loaded configuration from {}", user_path.display());
                        return config;
                    }
                    Err(error) => warn!(
                        "Rejected user configuration at {}: {error}; using defaults",
                        user_path.display()
                    ),
                }
            } else {
                // Auto-create default config template
                let default_cfg = Self::default();
                match toml::to_string_pretty(&default_cfg) {
                    Ok(text) => match persistence::write_template(&user_path, &text) {
                        Ok(true) => info!(
                            "Created default configuration file at {}",
                            user_path.display()
                        ),
                        Ok(false) => {
                            if let Ok(config) = Self::load_from_path(&user_path) {
                                return config;
                            }
                        }
                        Err(error) => {
                            warn!(%error, path = %user_path.display(), "Could not create configuration template")
                        }
                    },
                    Err(error) => warn!(%error, "Failed to serialize default configuration"),
                }
                return default_cfg;
            }
        }

        warn!("Using in-memory default configuration");
        Self::default()
    }

    /// Deserializes an `AppConfig` from a TOML file path.
    ///
    /// # Errors
    ///
    /// Returns an error if the file cannot be read or if TOML deserialization fails.
    pub fn load_from_path(path: &Path) -> Result<Self, Box<dyn std::error::Error>> {
        let contents = std::fs::read_to_string(path)?;
        let config: AppConfig = toml::from_str(&contents)?;
        Ok(config)
    }

    /// Resolves the shared fixed Light/Dark colors for the workbench and display.
    pub fn resolve_palette(&self) -> crate::palette::AppPalette {
        crate::palette::AppPalette::for_appearance(self.workbench.appearance)
    }

    /// Update the last session independently of named instruments and live routing.
    pub fn save_fretboard(session: toml::Value) -> Result<(), Box<dyn std::error::Error>> {
        save_setting_to_file("workbench", "fretboard", session)
    }

    /// Save a named guitar or bass, or remove just that entry when given None.
    pub fn save_instrument(
        name: &str,
        bass: bool,
        setup: Option<toml::Value>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let path = active_config_path().ok_or("No user configuration directory is available")?;
        persistence::edit(&path, |doc| edit_instrument(doc, name, bass, setup))
    }

    /// Apply only the aliases managed by the rig, retaining extensions and unrelated settings.
    pub fn save_live_audio_routing(
        routing: &std::collections::BTreeMap<String, String>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let path = active_config_path().ok_or("No user configuration directory is available")?;
        persistence::edit(&path, |doc| {
            for (name, value) in routing {
                if value.is_empty() {
                    if let Some(table) = doc
                        .get_mut("workbench")
                        .and_then(|w| w.get_mut("live_audio"))
                        .and_then(|v| v.as_table_like_mut())
                    {
                        table.remove(name);
                    }
                } else {
                    update_setting(
                        doc,
                        "workbench.live_audio",
                        name,
                        &toml::Value::String(value.clone()),
                    )?;
                }
            }
            Ok(())
        })
    }

    /// Save the shared appearance choice, preserving all other settings.
    pub fn save_workbench_appearance_to_file(
        appearance: WorkbenchAppearance,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let value = match appearance {
            WorkbenchAppearance::Dark => "dark",
            WorkbenchAppearance::Light => "light",
        };
        save_setting_to_file("workbench", "appearance", value)
    }

    /// Saves URL tracking cleanup preference while preserving unrelated settings.
    ///
    /// # Errors
    /// Returns an error if the active configuration cannot be parsed or written.
    pub fn save_trim_link_tracking_to_file(
        enabled: bool,
    ) -> Result<(), Box<dyn std::error::Error>> {
        save_setting_to_file("auto_actions", "trim_link_tracking", enabled)
    }

    /// Save the Files audio-strip preference, preserving unrelated settings.
    pub fn save_file_manager_audio_spectrum_to_file(
        spectrum: bool,
    ) -> Result<(), Box<dyn std::error::Error>> {
        save_setting_to_file("file_manager", "audio_spectrum", spectrum)
    }

    /// Save a Files audio view atomically, preserving unrelated settings.
    pub fn save_file_manager_audio_view_to_file(
        spectrum: bool,
        dadaspec: bool,
    ) -> Result<(), Box<dyn std::error::Error>> {
        save_settings_to_file(&[
            ("file_manager", "audio_spectrum", spectrum.into()),
            ("file_manager", "audio_dadaspec", dadaspec.into()),
        ])
    }

    /// Saves the Files photo-gallery layout mode preference ("masonry" or "similarity").
    ///
    /// # Errors
    ///
    /// Returns an error if writing to the configuration file fails.
    pub fn save_file_manager_photo_mode_to_file(
        photo_mode: &str,
    ) -> Result<(), Box<dyn std::error::Error>> {
        save_setting_to_file("file_manager", "photo_mode", photo_mode)
    }

    /// Saves the Files photo-gallery subfolder recursion preference.
    ///
    /// # Errors
    ///
    /// Returns an error if writing to the configuration file fails.
    pub fn save_file_manager_photo_recurse_to_file(
        recurse: bool,
    ) -> Result<(), Box<dyn std::error::Error>> {
        save_setting_to_file("file_manager", "photo_recurse", recurse)
    }

    /// Saves the Files preference for rendering Image sections as an inline masonry grid
    /// in type-sorted list view.
    ///
    /// # Errors
    ///
    /// Returns an error if writing to the configuration file fails.
    pub fn save_file_manager_inline_image_masonry_to_file(
        enabled: bool,
    ) -> Result<(), Box<dyn std::error::Error>> {
        save_setting_to_file("file_manager", "inline_image_masonry", enabled)
    }

    /// Returns the URL for downloading the Big-LaMa inpainting ONNX model.
    pub fn lama_model_url(&self) -> &str {
        self.ai_models
            .lama_url
            .as_deref()
            .and_then(trim_nonempty)
            .or_else(|| self.image.lama_model_url.as_deref().and_then(trim_nonempty))
            .unwrap_or(DEFAULT_BIG_LAMA_MODEL_URL)
    }

    /// Resolves the local directory for offline globe/map basemap and terrain assets.
    pub fn geo_assets_dir(&self) -> PathBuf {
        if let Some(dir) = &self.geography.assets_dir {
            return dir.clone();
        }
        std::env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .filter(|v| !v.is_empty())
                    .map(|home| PathBuf::from(home).join(".local/share"))
            })
            .unwrap_or_else(|| PathBuf::from("."))
            .join("little-screen-clip")
            .join("geography")
    }

    /// Returns the Natural Earth II texture download URL.
    pub fn geo_ne2_texture_url(&self) -> &str {
        self.geography
            .ne2_texture_url
            .as_deref()
            .filter(|u| !u.trim().is_empty())
            .unwrap_or(DEFAULT_GEO_NE2_TEXTURE_URL)
    }

    /// Returns the Natural Earth Populated Places download URL.
    pub fn geo_cities_url(&self) -> &str {
        self.geography
            .cities_url
            .as_deref()
            .filter(|u| !u.trim().is_empty())
            .unwrap_or(DEFAULT_GEO_CITIES_URL)
    }

    /// Returns the Natural Earth 1:10m Admin 0 country land boundary lines URL.
    pub fn geo_countries_url(&self) -> &str {
        self.geography
            .countries_url
            .as_deref()
            .filter(|u| !u.trim().is_empty())
            .unwrap_or(DEFAULT_GEO_COUNTRIES_URL)
    }

    /// Returns the Natural Earth 1:10m Admin 1 state/province boundary lines URL.
    pub fn geo_states_url(&self) -> &str {
        self.geography
            .states_url
            .as_deref()
            .filter(|u| !u.trim().is_empty())
            .unwrap_or(DEFAULT_GEO_STATES_URL)
    }

    /// Returns the Natural Earth 1:10m global roads GeoJSON URL.
    pub fn geo_roads_url(&self) -> &str {
        self.geography
            .roads_url
            .as_deref()
            .filter(|u| !u.trim().is_empty())
            .unwrap_or(DEFAULT_GEO_ROADS_URL)
    }

    /// Returns the Natural Earth 1:10m lakes GeoJSON URL.
    pub fn geo_lakes_url(&self) -> &str {
        self.geography
            .lakes_url
            .as_deref()
            .filter(|u| !u.trim().is_empty())
            .unwrap_or(DEFAULT_GEO_LAKES_URL)
    }

    /// Returns the GRWL summary centerlines download URL.
    pub fn geo_grwl_summary_url(&self) -> &str {
        self.geography
            .grwl_summary_url
            .as_deref()
            .filter(|u| !u.trim().is_empty())
            .unwrap_or(DEFAULT_GEO_GRWL_SUMMARY_URL)
    }

    /// Returns the GRWL 30 m water masks download URL.
    pub fn geo_grwl_mask_url(&self) -> &str {
        self.geography
            .grwl_mask_url
            .as_deref()
            .filter(|u| !u.trim().is_empty())
            .unwrap_or(DEFAULT_GEO_GRWL_MASK_URL)
    }

    /// Returns the GSHHG coastlines/lakes archive download URL.
    pub fn geo_gshhg_water_url(&self) -> &str {
        self.geography
            .gshhg_water_url
            .as_deref()
            .filter(|u| !u.trim().is_empty())
            .unwrap_or(DEFAULT_GEO_GSHHG_WATER_URL)
    }

    /// Returns the optional HydroRIVERS shapefile archive download URL.
    pub fn geo_hydrorivers_url(&self) -> &str {
        self.geography
            .hydrorivers_url
            .as_deref()
            .filter(|u| !u.trim().is_empty())
            .unwrap_or(DEFAULT_GEO_HYDRORIVERS_URL)
    }

    /// Returns the GEBCO 2026 15" ice-surface terrain download URL.
    pub fn geo_gebco_terrain_url(&self) -> &str {
        self.geography
            .gebco_terrain_url
            .as_deref()
            .filter(|u| !u.trim().is_empty())
            .unwrap_or(DEFAULT_GEO_GEBCO_TERRAIN_URL)
    }

    /// Returns the Copernicus/ESA 300 m land-cover download URL.
    pub fn geo_land_cover_url(&self) -> &str {
        self.geography
            .land_cover_url
            .as_deref()
            .filter(|u| !u.trim().is_empty())
            .unwrap_or(DEFAULT_GEO_LAND_COVER_URL)
    }

    /// Returns the URL for downloading the background removal (FeyNoBg) ONNX model.
    pub fn rmbg_model_url(&self) -> &str {
        self.ai_models
            .rmbg_url
            .as_deref()
            .and_then(trim_nonempty)
            .or_else(|| self.image.rmbg_model_url.as_deref().and_then(trim_nonempty))
            .unwrap_or(DEFAULT_FEYNOBG_FP16_MODEL_URL)
    }

    /// Returns the URL for downloading the background removal (FeyNoBg) ONNX model.
    pub fn bg_removal_model_url(&self) -> &str {
        self.rmbg_model_url()
    }

    /// Returns the URL for downloading the Depth Anything V3 Small depth estimation ONNX model.
    pub fn depth_model_url(&self) -> &str {
        self.ai_models
            .depth_url
            .as_deref()
            .and_then(trim_nonempty)
            .or_else(|| {
                self.image
                    .depth_model_url
                    .as_deref()
                    .and_then(trim_nonempty)
            })
            .unwrap_or(DEFAULT_DEPTH_ANYTHING_V3_MODEL_URL)
    }

    /// Returns the URL for downloading the MobileSAM encoder ONNX model.
    pub fn sam_encoder_model_url(&self) -> &str {
        self.ai_models
            .sam_encoder_url
            .as_deref()
            .and_then(trim_nonempty)
            .or_else(|| {
                self.image
                    .sam_encoder_model_url
                    .as_deref()
                    .and_then(trim_nonempty)
            })
            .unwrap_or(DEFAULT_MOBILE_SAM_ENCODER_MODEL_URL)
    }

    /// Returns the URL for downloading the MobileSAM decoder ONNX model.
    pub fn sam_decoder_model_url(&self) -> &str {
        self.ai_models
            .sam_decoder_url
            .as_deref()
            .and_then(trim_nonempty)
            .or_else(|| {
                self.image
                    .sam_decoder_model_url
                    .as_deref()
                    .and_then(trim_nonempty)
            })
            .unwrap_or(DEFAULT_MOBILE_SAM_DECODER_MODEL_URL)
    }

    /// Returns the URL for downloading the SigLIP 2 Giant vision encoder ONNX model.
    pub fn siglip2_giant_model_url(&self) -> &str {
        self.ai_models
            .siglip2_giant_url
            .as_deref()
            .and_then(trim_nonempty)
            .unwrap_or(DEFAULT_SIGLIP2_GIANT_MODEL_URL)
    }

    /// Returns the configured or default FP16 SigLIP vision weights URL.
    pub fn siglip2_giant_model_data_url(&self) -> &str {
        self.ai_models
            .siglip2_giant_data_url
            .as_deref()
            .and_then(trim_nonempty)
            .unwrap_or(DEFAULT_SIGLIP2_GIANT_MODEL_DATA_URL)
    }

    /// Returns the URL for downloading the SigLIP 2 Giant text encoder ONNX model.
    pub fn siglip2_giant_text_model_url(&self) -> &str {
        self.ai_models
            .siglip2_giant_text_url
            .as_deref()
            .and_then(trim_nonempty)
            .unwrap_or(DEFAULT_SIGLIP2_GIANT_TEXT_MODEL_URL)
    }

    /// Returns the URL for downloading the SigLIP 2 Giant tokenizer JSON.
    pub fn siglip2_giant_tokenizer_url(&self) -> &str {
        self.ai_models
            .siglip2_giant_tokenizer_url
            .as_deref()
            .and_then(trim_nonempty)
            .unwrap_or(DEFAULT_SIGLIP2_GIANT_TOKENIZER_URL)
    }
}

fn trim_nonempty(value: &str) -> Option<&str> {
    let value = value.trim();
    (!value.is_empty()).then_some(value)
}

/// Finds the active config file path, prioritizing local `config.toml` if present.
pub fn find_config_file_path() -> PathBuf {
    active_config_path().unwrap_or_else(|| PathBuf::from("config.toml"))
}

fn active_config_path() -> Option<PathBuf> {
    let local = PathBuf::from("config.toml");
    if local.exists() {
        Some(local)
    } else {
        get_user_config_path()
    }
}

fn save_setting_to_file(
    table: &str,
    setting: &str,
    value: impl Into<toml::Value>,
) -> Result<(), Box<dyn std::error::Error>> {
    save_settings_to_file(&[(table, setting, value.into())])
}

fn save_settings_to_file(
    settings: &[(&str, &str, toml::Value)],
) -> Result<(), Box<dyn std::error::Error>> {
    let path = active_config_path().ok_or("No user configuration directory is available")?;
    persistence::save_settings(&path, settings)
}

/// Saves an explicitly selected backup directory, preserving unrelated preferences.
///
/// The host supplies its active configuration path so a service does not select a
/// different file after a working-directory change. A symlink keeps pointing to
/// its guarded target. Existing revisions are checked before atomic replacement.
///
/// # Errors
/// Returns invalid TOML, changed/protected sources, missing parents or write errors.
pub fn save_drive_backup_directory_at(
    path: &Path,
    destination: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    #[derive(Serialize)]
    struct Directory<'a> {
        #[serde(with = "crate::path_serde")]
        backup_directory: &'a Path,
    }
    let value = toml::Value::try_from(Directory {
        backup_directory: destination,
    })?;
    let value = value
        .get("backup_directory")
        .ok_or("Missing backup directory")?
        .clone();
    save_settings_at(path, |current| {
        update_setting_in_text(current, "drives", "backup_directory", value)
    })
}

fn save_settings_at(
    path: &Path,
    edit: impl FnOnce(&str) -> Result<String, Box<dyn std::error::Error>>,
) -> Result<(), Box<dyn std::error::Error>> {
    use crate::{file_source, kernel_interface};
    use std::os::fd::AsRawFd;

    let path = std::path::absolute(path)?;
    let (directory, _, _lock) =
        persistence::lock_config(&path, kernel_interface::pin_content_directory)?;
    let identity = kernel_interface::MountIdentity::pinned(&directory)?;
    let observed = persistence::guarded_snapshot(&path)?;
    let destination = observed
        .as_ref()
        .map_or(path.as_path(), |(_, source)| source.path());
    let parent = destination.parent().ok_or("Missing configuration parent")?;
    if kernel_interface::MountIdentity::directory(parent)? != identity {
        return Err("Configuration directory changed before taking the write lock".into());
    }
    let current = observed
        .as_ref()
        .map_or(Ok(""), |(bytes, _)| std::str::from_utf8(bytes))?;
    let current = edit(current)?;
    let _: toml::Value = toml::from_str(&current)?;
    if kernel_interface::MountIdentity::directory(parent)? != identity {
        return Err("Configuration directory changed while saving".into());
    }
    if let Some((_, source)) = &observed {
        if file_source::FileSource::capture(&path)? != *source {
            return Err("Configuration target changed while saving".into());
        }
        source.write_in(destination, current.as_bytes(), &directory)?;
    } else {
        file_source::create_file_in(destination, current.as_bytes(), &directory)?;
    }
    // Staging fsyncs the file; persist the containing-directory installation too.
    std::fs::File::open(format!("/proc/self/fd/{}", directory.as_raw_fd()))?.sync_all()?;
    Ok(())
}

fn update_setting_in_text(
    text: &str,
    table: &str,
    setting: &str,
    value: impl Into<toml::Value>,
) -> Result<String, Box<dyn std::error::Error>> {
    let mut document = text.parse::<toml_edit::DocumentMut>()?;
    update_setting(&mut document, table, setting, &value.into())?;
    Ok(document.to_string())
}

// Move a legacy bass only when its name is edited or reused for a guitar.
// This happens inside the same atomic edit as the requested save/remove.
fn edit_instrument(
    doc: &mut toml_edit::DocumentMut,
    name: &str,
    bass: bool,
    setup: Option<toml::Value>,
) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(workbench) = doc.get_mut("workbench") {
        migrate_legacy_bass(workbench, name, bass)?;
    }
    let group = if bass { "basses" } else { "guitars" };
    if let Some(value) = setup {
        update_setting(doc, &format!("workbench.{group}"), name, &value)?;
    } else if let Some(table) = doc
        .get_mut("workbench")
        .and_then(|w| w.get_mut(group))
        .and_then(|v| v.as_table_like_mut())
    {
        table.remove(name);
    }
    Ok(())
}

fn migrate_legacy_bass(
    workbench: &mut toml_edit::Item,
    name: &str,
    bass: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let legacy = ["guitars", name, "instrument", "neck", "layout", "bass"]
        .into_iter()
        .try_fold(&*workbench, |item, key| item.get(key))
        .and_then(toml_edit::Item::as_bool);
    if legacy != Some(true) {
        return Ok(());
    }
    if workbench
        .get("basses")
        .is_some_and(|b| b.get(name).is_some())
    {
        return Err("Duplicate legacy bass name in config.toml".into());
    }
    let old = workbench["guitars"]
        .as_table_like_mut()
        .and_then(|g| g.remove(name))
        .ok_or("Cannot move legacy bass")?;
    if !bass {
        let table = workbench
            .as_table_like_mut()
            .ok_or("Invalid workbench table")?;
        if !table.contains_key("basses") {
            table.insert("basses", toml_edit::Item::Table(toml_edit::Table::new()));
        }
        table
            .get_mut("basses")
            .and_then(|v| v.as_table_like_mut())
            .ok_or("Invalid bass table")?
            .insert(name, old);
    }
    Ok(())
}

/// Update a setting while retaining comments and unrelated TOML formatting.
fn update_setting(
    document: &mut toml_edit::DocumentMut,
    table: &str,
    setting: &str,
    value: &toml::Value,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut current = document.as_item_mut();
    for part in table.split('.') {
        if current.is_none() {
            let mut table = toml_edit::Table::new();
            table.set_implicit(true);
            *current = toml_edit::Item::Table(table);
        }
        let parent = current
            .as_table_like_mut()
            .ok_or("Configuration parent is not a table")?;
        if !parent.contains_key(part) {
            let mut table = toml_edit::Table::new();
            table.set_implicit(true);
            parent.insert(part, toml_edit::Item::Table(table));
        }
        current = parent
            .get_mut(part)
            .ok_or("Cannot edit configuration table")?;
    }
    let parsed = value.serialize(toml_edit::ser::ValueSerializer::new())?;
    let parent = current
        .as_table_like_mut()
        .ok_or("Configuration destination is not a table")?;
    parent.insert(setting, toml_edit::Item::Value(parsed));
    Ok(())
}

/// Computes the default user configuration file path according to XDG base directory specifications.
pub fn get_user_config_path() -> Option<PathBuf> {
    absolute_env_dir("XDG_CONFIG_HOME")
        .or_else(|| absolute_env_dir("HOME").map(|home| home.join(".config")))
        .map(|base| base.join("little-screen-clip/config.toml"))
}

/// Absolute XDG cache base. Unlike transient staging, private resource
/// caches must never fall back to a shared temporary directory.
pub fn user_cache_dir() -> Option<PathBuf> {
    absolute_env_dir("XDG_CACHE_HOME")
        .or_else(|| absolute_env_dir("HOME").map(|home| home.join(".cache")))
}

pub(crate) fn absolute_env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_resolution_preserves_precedence_and_per_caller_defaults() {
        const CHILD: &str = "LITTLE_CLIP_TEST_EDITOR_EXPECTED";
        if let Ok(expected) = std::env::var(CHILD) {
            let configured = WorkbenchConfig {
                editor: Some("  custom editor  ".into()),
                ..Default::default()
            };
            assert_eq!(configured.resolve_editor(), "custom editor");
            let workbench = WorkbenchConfig::default().resolve_editor();
            let text = TextConfig {
                editor: "  ".into(),
            }
            .resolve_editor();
            if expected.is_empty() {
                assert_eq!((workbench.as_str(), text.as_str()), ("xdg-open", "code"));
            } else {
                assert_eq!(workbench, expected);
                assert_eq!(text, expected);
            }
            assert_eq!(TextConfig::default().resolve_editor(), "code");
            return;
        }
        for (visual, editor, expected) in [
            (" visual ", " second ", "visual"),
            (" ", " second ", "second"),
            ("", " ", ""),
        ] {
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "config::tests::editor_resolution_preserves_precedence_and_per_caller_defaults",
                ])
                .env(CHILD, expected)
                .env("VISUAL", visual)
                .env("EDITOR", editor)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stdout)
            );
        }
    }

    #[test]
    fn empty_and_relative_xdg_paths_use_the_absolute_home_configuration() {
        const CHILD: &str = "LITTLE_CLIP_TEST_XDG_FALLBACK";
        if std::env::var_os(CHILD).is_none() {
            let scratch = tempfile::tempdir().unwrap();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "config::tests::empty_and_relative_xdg_paths_use_the_absolute_home_configuration"])
                .env(CHILD, "1")
                .env("HOME", scratch.path().join("home"))
                .env("XDG_CONFIG_HOME", "")
                .env("XDG_CACHE_HOME", "relative-cache")
                .current_dir(scratch.path())
                .output().unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stdout)
            );
            assert!(!scratch.path().join("config.toml").exists());
            return;
        }
        let home = absolute_env_dir("HOME").unwrap();
        assert_eq!(
            get_user_config_path(),
            Some(home.join(".config/little-screen-clip/config.toml"))
        );
        assert_eq!(
            crate::staging::dirs_or_fallback_cache(),
            home.join(".cache")
        );
        save_setting_to_file("display", "rotate_180", false).unwrap();
        assert!(!AppConfig::load().display.rotate_180);
    }

    #[test]
    fn earthdata_credentials_round_trip_without_debug_disclosure() {
        let config: AppConfig = toml::from_str(
            r#"[geography.earthdata]
username = "test-nasa-account"
password = "test-pass-with-quotes\\and!"
"#,
        )
        .unwrap();
        let encoded = toml::to_string(&config).unwrap();
        let loaded: AppConfig = toml::from_str(&encoded).unwrap();
        assert_eq!(loaded.geography.earthdata, config.geography.earthdata);
        let debug = format!("{config:?}");
        assert!(!debug.contains("test-nasa-account"));
        assert!(!debug.contains("test-pass-with-quotes"));
    }

    #[test]
    fn drive_directory_save_preserves_comments_modes_links_and_raw_path_bytes() {
        use std::os::unix::{
            ffi::OsStringExt,
            fs::{PermissionsExt, symlink},
        };
        let temp = tempfile::tempdir().unwrap();
        let target = temp.path().join("settings.toml");
        let path = temp.path().join("config.toml");
        let original = "# personal settings\n[audio]\nsample_rate = 48000 # retain this\n\n[drives]\nram_capacity_limit = 2000000000\n";
        std::fs::write(&target, original).unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o640)).unwrap();
        let held = temp.path().join("old-hard-link");
        std::fs::hard_link(&target, &held).unwrap();
        symlink(&target, &path).unwrap();
        let destination = PathBuf::from(std::ffi::OsString::from_vec(b"/backup/\xff".to_vec()));
        save_drive_backup_directory_at(&path, &destination).unwrap();
        assert_eq!(std::fs::read_link(&path).unwrap(), target);
        assert_eq!(std::fs::read_to_string(&held).unwrap(), original);
        let updated = std::fs::read_to_string(&path).unwrap();
        assert!(updated.contains("# personal settings"));
        assert!(updated.contains("sample_rate = 48000 # retain this"));
        let config: AppConfig = toml::from_str(&updated).unwrap();
        assert_eq!(config.drives.backup_directory, Some(destination));
        assert_eq!(config.drives.ram_capacity_limit, 2_000_000_000);
        assert_eq!(
            std::fs::metadata(&target).unwrap().permissions().mode() & 0o777,
            0o640
        );
    }

    #[test]
    fn settings_save_refuses_invalid_text_and_external_edits_without_overwriting() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("config.toml");
        std::fs::write(&path, "invalid [").unwrap();
        assert!(save_drive_backup_directory_at(&path, Path::new("/backup")).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "invalid [");
        std::fs::write(&path, "# old\n").unwrap();
        let result = save_settings_at(&path, |_| {
            std::fs::write(&path, "# concurrent\n")?;
            Ok("# pending\n".into())
        });
        assert!(result.is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "# concurrent\n");
        std::fs::remove_file(&path).unwrap();
        let result = save_settings_at(&path, |_| {
            std::fs::write(&path, "# appeared during edit\n")?;
            Ok("# pending\n".into())
        });
        assert!(result.is_err());
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "# appeared during edit\n"
        );
    }

    #[test]
    fn settings_save_refuses_replaced_directories_and_retargeted_symlinks() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let parent = temp.path().join("parent");
        std::fs::create_dir(&parent).unwrap();
        let path = parent.join("config.toml");
        let result = save_settings_at(&path, |_| {
            std::fs::rename(&parent, temp.path().join("old-parent"))?;
            std::fs::create_dir(&parent)?;
            Ok("# pending\n".into())
        });
        assert!(result.is_err());
        assert!(!path.exists());
        assert!(!temp.path().join("old-parent/config.toml").exists());
        let first = temp.path().join("first.toml");
        let second = temp.path().join("second.toml");
        std::fs::write(&first, "# first\n").unwrap();
        std::fs::write(&second, "# second\n").unwrap();
        symlink(&first, &path).unwrap();
        let result = save_settings_at(&path, |_| {
            std::fs::remove_file(&path)?;
            symlink(&second, &path)?;
            Ok("# pending\n".into())
        });
        assert!(result.is_err());
        assert_eq!(std::fs::read_to_string(&first).unwrap(), "# first\n");
        assert_eq!(std::fs::read_to_string(&second).unwrap(), "# second\n");
    }

    #[test]
    fn constellation_pad_keys_support_direct_hardware_remaps_and_reject_ambiguity() {
        let default = AppConfig::default();
        assert_eq!(
            default.file_manager.constellation_pad_keys,
            ["zxcv", "asdf", "qwer", "1234"]
        );
        let configured: AppConfig = toml::from_str(
            r#"[file_manager]
constellation_pad_keys = [";qjk", "aoeu", "',.p", "1234"]
"#,
        )
        .unwrap();
        assert_eq!(
            configured.file_manager.constellation_pad_keys,
            [";qjk", "aoeu", "',.p", "1234"]
        );
        for rows in [
            r#"["zxcv", "asdf", "qwer", "123z"]"#,
            r#"["zxcv", "asdf", "qwer", "123Z"]"#,
            r#"["zxc", "asdf", "qwer", "1234"]"#,
            r#"["zx v", "asdf", "qwer", "1234"]"#,
        ] {
            assert!(
                toml::from_str::<AppConfig>(&format!(
                    "[file_manager]\nconstellation_pad_keys = {rows}"
                ))
                .is_err()
            );
        }
    }

    #[test]
    fn search_defaults_enroll_nothing_and_preserve_explicit_choices() {
        let config: AppConfig = toml::from_str("").unwrap();
        assert!(config.file_manager.search.roots.is_empty());
        assert!(!config.file_manager.search.include_hidden);
        assert!(!config.file_manager.search.keep_model_loaded);
        assert!(!config.file_manager.search.show_offline_results);
        assert_eq!(config.file_manager.search.limits.max_mib, 10_240);
        assert_eq!(config.file_manager.search.limits.max_vectors, 1_000_000);
        let updated = update_setting_in_text(
            "[audio]\nsample_rate = 48000\n",
            "file_manager.search",
            "roots",
            toml::Value::Array(vec![toml::Value::String("/home/test/Documents".into())]),
        )
        .unwrap();
        let config: AppConfig = toml::from_str(&updated).unwrap();
        assert_eq!(config.file_manager.search.roots, ["/home/test/Documents"]);
        assert!(updated.contains("sample_rate = 48000"));
    }

    #[test]
    fn search_preferences_preserve_multiline_enrollment_comments_and_inline_tables() {
        let original = "# keep this comment\n[audio]\nsample_rate = 48000\n[file_manager.search]\nroots = [\n  \"/home/test/Indexed\",\n]\nalways_search = [\n  \"/home/test/Old\",\n]\nsemantic_floors = { text = 0.4 }\n";
        let preferences = FileSearchConfig {
            paused: true,
            include_hidden: true,
            keep_model_loaded: true,
            show_offline_results: true,
            always_search: vec!["/home/test/New".into()],
            excluded_paths: vec!["/home/test/Indexed/Private".into()],
            ..Default::default()
        };
        let mut updated = original.to_owned();
        for (table, setting, value) in file_search_preferences(&preferences) {
            updated = update_setting_in_text(&updated, table, setting, value).unwrap();
        }
        let config: AppConfig = toml::from_str(&updated).unwrap();
        assert_eq!(config.file_manager.search.roots, ["/home/test/Indexed"]);
        assert_eq!(
            config.file_manager.search.always_search,
            preferences.always_search
        );
        assert_eq!(
            config.file_manager.search.excluded_paths,
            preferences.excluded_paths
        );
        assert!(config.file_manager.search.paused);
        assert!(config.file_manager.search.keep_model_loaded);
        assert!(config.file_manager.search.show_offline_results);
        assert!(config.file_manager.search.include_hidden);
        assert_eq!(
            config.file_manager.search.semantic_floors["text"],
            FileSearchConfig::default_semantic_floor("text")
        );
        assert!(updated.contains("# keep this comment"));
        assert!(updated.contains("sample_rate = 48000"));
        assert!(updated.contains("roots = [\n  \"/home/test/Indexed\",\n]"));
        let invalid = update_setting_in_text(
            "[file_manager]\nsearch = 4\n",
            "file_manager.search",
            "paused",
            true,
        );
        assert!(invalid.is_err());
    }

    #[test]
    fn audio_spectrum_persists_as_a_boolean_without_rewriting_other_settings() {
        let defaults: AppConfig = toml::from_str("").unwrap();
        assert!(!defaults.file_manager.audio_spectrum);
        let original = "# custom preferences\n[workbench]\nappearance = \"light\"\n[file_manager]\n# timeline quality\nvideo_timeline_decimation = 4\n";
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        let enabled =
            update_setting_in_text(original, "file_manager", "audio_spectrum", true).unwrap();
        assert!(enabled.contains("audio_spectrum = true"));
        assert!(enabled.starts_with(original.trim_end()));
        std::fs::write(&path, &enabled).unwrap();
        let loaded = AppConfig::load_from_path(&path).unwrap();
        assert!(loaded.file_manager.audio_spectrum);
        assert_eq!(loaded.file_manager.video_timeline_decimation, 4);
        assert_eq!(loaded.workbench.appearance, WorkbenchAppearance::Light);
        let disabled =
            update_setting_in_text(&enabled, "file_manager", "audio_spectrum", false).unwrap();
        assert_eq!(disabled.matches("audio_spectrum =").count(), 1);
        std::fs::write(&path, disabled).unwrap();
        assert!(
            !AppConfig::load_from_path(&path)
                .unwrap()
                .file_manager
                .audio_spectrum
        );
    }

    #[test]
    fn obsolete_music_threshold_does_not_break_existing_configuration() {
        let configured: AppConfig = toml::from_str(
            "[file_manager]\nmusic_threshold_percent = 60\nvideo_timeline_decimation = 4\n",
        )
        .unwrap();
        assert_eq!(configured.file_manager.video_timeline_decimation, 4);
        assert!(
            !toml::to_string(&configured.file_manager)
                .unwrap()
                .contains("music_threshold")
        );
    }

    #[test]
    fn files_video_decimation_defaults_to_native_resolution() {
        let defaults: AppConfig = toml::from_str("").unwrap();
        assert_eq!(defaults.file_manager.video_timeline_decimation, 1);
        assert!(!defaults.file_manager.video_subtitles_enabled);
        let subtitles: AppConfig =
            toml::from_str("[file_manager]\nvideo_subtitles_enabled = true\n").unwrap();
        assert!(subtitles.file_manager.video_subtitles_enabled);
        for factor in [1, 2, 4, 8, 16] {
            let configured: AppConfig = toml::from_str(&format!(
                "[file_manager]\nvideo_timeline_decimation = {factor}\n"
            ))
            .unwrap();
            assert_eq!(configured.file_manager.video_timeline_decimation, factor);
        }
    }

    #[test]
    fn files_photo_mode_and_recurse_defaults_and_updates() {
        let defaults: AppConfig = toml::from_str("").unwrap();
        assert_eq!(defaults.file_manager.photo_mode, "masonry");
        assert!(!defaults.file_manager.photo_recurse);
        assert!(!defaults.file_manager.inline_image_masonry);
        assert_eq!(defaults.file_manager.photo_recursive_limit, 10_000);
        assert_eq!(defaults.file_manager.photo_recursive_depth, 16);
        assert_eq!(defaults.file_manager.photo_recursive_timeout_seconds, 3600);
        let original = "[file_manager]\nphoto_mode = \"similarity\"\nphoto_recurse = true\ninline_image_masonry = true\nphoto_recursive_limit = 12000\nphoto_recursive_depth = 24\nphoto_recursive_timeout_seconds = 0\n";
        let configured: AppConfig = toml::from_str(original).unwrap();
        assert_eq!(configured.file_manager.photo_mode, "similarity");
        assert!(configured.file_manager.photo_recurse);
        assert!(configured.file_manager.inline_image_masonry);
        assert_eq!(configured.file_manager.photo_recursive_limit, 12_000);
        assert_eq!(configured.file_manager.photo_recursive_depth, 24);
        assert_eq!(configured.file_manager.photo_recursive_timeout_seconds, 0);

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        let updated =
            update_setting_in_text(original, "file_manager", "photo_mode", "masonry").unwrap();
        let updated =
            update_setting_in_text(&updated, "file_manager", "photo_recurse", false).unwrap();
        let updated =
            update_setting_in_text(&updated, "file_manager", "inline_image_masonry", false)
                .unwrap();
        std::fs::write(&path, updated).unwrap();
        let loaded = AppConfig::load_from_path(&path).unwrap();
        assert_eq!(loaded.file_manager.photo_mode, "masonry");
        assert!(!loaded.file_manager.photo_recurse);
        assert!(!loaded.file_manager.inline_image_masonry);
        assert_eq!(loaded.file_manager.photo_recursive_limit, 12_000);
        assert_eq!(loaded.file_manager.photo_recursive_depth, 24);
        assert_eq!(loaded.file_manager.photo_recursive_timeout_seconds, 0);
    }

    #[test]
    fn fretboard_updates_preserve_named_instruments_and_live_audio() {
        let text =
            "[workbench.guitars]\nStage = { frets = 21 }\n[workbench.live_audio]\nRATE = '48000'\n";
        let state = toml::toml! { bass_active = true
            [bass]
            amp = "Harbor"
        };
        let updated =
            update_setting_in_text(text, "workbench", "fretboard", state.clone()).unwrap();
        let workbench = toml::from_str::<AppConfig>(&updated).unwrap().workbench;
        assert_eq!(workbench.fretboard, Some(state.into()));
        assert_eq!(workbench.guitars["Stage"]["frets"].as_integer(), Some(21));
        assert_eq!(workbench.live_audio["RATE"], "48000");
    }

    #[test]
    fn workbench_appearance_save_preserves_unrelated_config() {
        let original = "[colors]\ntheme = \"zenburn\"\n\n[workbench]\n# editor preference\neditor = \"code\"\n";
        let updated = update_setting_in_text(original, "workbench", "appearance", "light").unwrap();
        assert!(updated.contains("theme = \"zenburn\""));
        assert!(updated.contains("# editor preference\neditor = \"code\""));
        let config: AppConfig = toml::from_str(&updated).unwrap();
        assert_eq!(config.workbench.appearance, WorkbenchAppearance::Light);

        let reversed = update_setting_in_text(&updated, "workbench", "appearance", "dark").unwrap();
        assert_eq!(reversed.matches("appearance =").count(), 1);
        assert_eq!(
            toml::from_str::<AppConfig>(&reversed)
                .unwrap()
                .workbench
                .appearance,
            WorkbenchAppearance::Dark
        );
    }

    #[test]
    fn fixed_display_palette_follows_shared_appearance_and_ignores_legacy_colors() {
        let config: AppConfig = toml::from_str(
            r##"[colors]
theme = "zenburn"
background = "#010101"

[workbench]
appearance = "light"
"##,
        )
        .unwrap();
        let light = config.resolve_palette();
        assert_eq!(light.colors.canvas, "#eeeeee");
        assert_ne!(light.colors.canvas, "#010101");
        assert!(!light.is_dark);

        let mut dark_config = config;
        dark_config.workbench.appearance = WorkbenchAppearance::Dark;
        let dark = dark_config.resolve_palette();
        assert_eq!(dark.colors.canvas, "#1f1f1f");
        assert!(dark.is_dark);
        assert_ne!(light.colors.canvas, dark.colors.canvas);
    }

    #[test]
    fn test_model3d_config_defaults_and_overrides() {
        let default_cfg: AppConfig = toml::from_str("").unwrap();
        assert_eq!(default_cfg.model3d.preview_triangle_limit, 10_000);
        assert_eq!(default_cfg.model3d.workbench_triangle_limit, 150_000);
        assert_eq!(default_cfg.model3d.gpu_triangle_limit, Some(1_000_000));

        let custom_toml = r#"
[model3d]
preview_triangle_limit = 4000
workbench_triangle_limit = 80000
"#;
        let custom_cfg: AppConfig = toml::from_str(custom_toml).unwrap();
        assert_eq!(custom_cfg.model3d.preview_triangle_limit, 4000);
        assert_eq!(custom_cfg.model3d.workbench_triangle_limit, 80_000);
        assert_eq!(custom_cfg.model3d.gpu_triangle_limit, None);
        let gpu: Model3dConfig = toml::from_str("gpu_triangle_limit = 500000").unwrap();
        assert_eq!(gpu.gpu_triangle_limit, Some(500_000));

        // Test alias support: triangle_limit under [model_3d]
        let alias_toml = r#"
[model_3d]
triangle_limit = 2500
"#;
        let alias_cfg: AppConfig = toml::from_str(alias_toml).unwrap();
        assert_eq!(alias_cfg.model3d.preview_triangle_limit, 2500);
    }

    #[test]
    fn blank_model_urls_fall_back_through_legacy_settings_and_defaults() {
        let cfg: AppConfig = toml::from_str(
            r#"
[image]
rmbg_model_url = " https://example.com/model.onnx "
depth_model_url = " "
[ai_models]
lama_url = ""
rmbg_url = " "
depth_url = ""
sam_encoder_url = " "
sam_decoder_url = ""
siglip2_giant_url = " "
siglip2_giant_data_url = ""
siglip2_giant_text_url = " "
siglip2_giant_tokenizer_url = ""
"#,
        )
        .unwrap();
        assert_eq!(cfg.rmbg_model_url(), "https://example.com/model.onnx");
        let defaults = AppConfig::default();
        assert_eq!(
            [
                cfg.lama_model_url(),
                cfg.depth_model_url(),
                cfg.sam_encoder_model_url(),
                cfg.sam_decoder_model_url(),
                cfg.siglip2_giant_model_url(),
                cfg.siglip2_giant_model_data_url(),
                cfg.siglip2_giant_text_model_url(),
                cfg.siglip2_giant_tokenizer_url(),
            ],
            [
                defaults.lama_model_url(),
                defaults.depth_model_url(),
                defaults.sam_encoder_model_url(),
                defaults.sam_decoder_model_url(),
                defaults.siglip2_giant_model_url(),
                defaults.siglip2_giant_model_data_url(),
                defaults.siglip2_giant_text_model_url(),
                defaults.siglip2_giant_tokenizer_url(),
            ],
        );
    }

    #[test]
    fn test_ai_model_url_defaults_and_overrides() {
        let default_cfg: AppConfig = toml::from_str("").unwrap();
        assert_eq!(default_cfg.lama_model_url(), DEFAULT_BIG_LAMA_MODEL_URL);
        assert_eq!(default_cfg.rmbg_model_url(), DEFAULT_RMBG_14_MODEL_URL);
        assert_eq!(
            default_cfg.depth_model_url(),
            DEFAULT_DEPTH_ANYTHING_V3_MODEL_URL
        );
        assert_eq!(
            default_cfg.sam_encoder_model_url(),
            DEFAULT_MOBILE_SAM_ENCODER_MODEL_URL
        );
        assert_eq!(
            default_cfg.sam_decoder_model_url(),
            DEFAULT_MOBILE_SAM_DECODER_MODEL_URL
        );
        assert_eq!(
            default_cfg.siglip2_giant_model_url(),
            DEFAULT_SIGLIP2_GIANT_MODEL_URL
        );
        assert_eq!(
            default_cfg.siglip2_giant_model_data_url(),
            DEFAULT_SIGLIP2_GIANT_MODEL_DATA_URL
        );
        assert_eq!(
            default_cfg.siglip2_giant_text_model_url(),
            DEFAULT_SIGLIP2_GIANT_TEXT_MODEL_URL
        );
        assert_eq!(
            default_cfg.siglip2_giant_tokenizer_url(),
            DEFAULT_SIGLIP2_GIANT_TOKENIZER_URL
        );

        // Test overrides under [ai_models]
        let ai_models_toml = r#"
[ai_models]
lama_url = "https://custom.mirror/lama.onnx"
feynobg_url = "https://custom.mirror/feynobg.onnx"
depth_url = "https://custom.mirror/depth.onnx"
sam_encoder_url = "https://custom.mirror/sam_enc.onnx"
sam_decoder_url = "https://custom.mirror/sam_dec.onnx"
siglip2_giant_url = "https://custom.mirror/siglip2.onnx"
siglip2_giant_data_url = "https://custom.mirror/siglip2.onnx_data"
siglip2_giant_text_url = "https://custom.mirror/siglip2_text.onnx"
siglip2_giant_tokenizer_url = "https://custom.mirror/siglip2_tokenizer.json"
"#;
        let ai_cfg: AppConfig = toml::from_str(ai_models_toml).unwrap();
        assert_eq!(ai_cfg.lama_model_url(), "https://custom.mirror/lama.onnx");
        assert_eq!(
            ai_cfg.rmbg_model_url(),
            "https://custom.mirror/feynobg.onnx"
        );
        assert_eq!(
            ai_cfg.bg_removal_model_url(),
            "https://custom.mirror/feynobg.onnx"
        );
        assert_eq!(ai_cfg.depth_model_url(), "https://custom.mirror/depth.onnx");
        assert_eq!(
            ai_cfg.sam_encoder_model_url(),
            "https://custom.mirror/sam_enc.onnx"
        );
        assert_eq!(
            ai_cfg.sam_decoder_model_url(),
            "https://custom.mirror/sam_dec.onnx"
        );
        assert_eq!(
            ai_cfg.siglip2_giant_model_url(),
            "https://custom.mirror/siglip2.onnx"
        );
        assert_eq!(
            ai_cfg.siglip2_giant_model_data_url(),
            "https://custom.mirror/siglip2.onnx_data"
        );
        assert_eq!(
            ai_cfg.siglip2_giant_text_model_url(),
            "https://custom.mirror/siglip2_text.onnx"
        );
        assert_eq!(
            ai_cfg.siglip2_giant_tokenizer_url(),
            "https://custom.mirror/siglip2_tokenizer.json"
        );

        // Test overrides under [image]
        let image_toml = r#"
[image]
lama_model_url = "https://image.mirror/lama.onnx"
rmbg_model_url = "https://image.mirror/rmbg.onnx"
depth_model_url = "https://image.mirror/depth.onnx"
sam_encoder_model_url = "https://image.mirror/sam_enc.onnx"
sam_decoder_model_url = "https://image.mirror/sam_dec.onnx"
"#;
        let img_cfg: AppConfig = toml::from_str(image_toml).unwrap();
        assert_eq!(img_cfg.lama_model_url(), "https://image.mirror/lama.onnx");
        assert_eq!(img_cfg.rmbg_model_url(), "https://image.mirror/rmbg.onnx");
        assert_eq!(img_cfg.depth_model_url(), "https://image.mirror/depth.onnx");
        assert_eq!(
            img_cfg.sam_encoder_model_url(),
            "https://image.mirror/sam_enc.onnx"
        );
        assert_eq!(
            img_cfg.sam_decoder_model_url(),
            "https://image.mirror/sam_dec.onnx"
        );

        // Test [ai_models] taking precedence over [image]
        let both_toml = r#"
[image]
lama_model_url = "https://image.mirror/lama.onnx"

[ai_models]
lama_url = "https://ai.mirror/lama.onnx"
"#;
        let both_cfg: AppConfig = toml::from_str(both_toml).unwrap();
        assert_eq!(both_cfg.lama_model_url(), "https://ai.mirror/lama.onnx");
    }
    #[test]
    fn dadaspec_defaults_and_saved_preferences_preserve_legacy_spectrum_choice() {
        let defaults: AppConfig = toml::from_str("").unwrap();
        assert!(!defaults.audio.dadaspec);
        assert!(!defaults.file_manager.audio_dadaspec);
        let old = "[file_manager]\naudio_spectrum = true\n[workbench]\neditor = 'keep-me'\n";
        let text = update_setting_in_text(old, "file_manager", "audio_dadaspec", true).unwrap();
        let config: AppConfig = toml::from_str(&text).unwrap();
        assert!(config.file_manager.audio_dadaspec);
        assert!(config.file_manager.audio_spectrum);
        assert!(text.contains("editor = 'keep-me'"));
        let text = update_setting_in_text(&text, "audio", "dadaspec", true).unwrap();
        assert!(toml::from_str::<AppConfig>(&text).unwrap().audio.dadaspec);
    }
}

#[test]
fn same_name_guitar_preserves_legacy_bass_across_saves_and_removal() {
    let mut doc = "[workbench.guitars.Stage.instrument.neck.layout]\nbass = true\ncount = 5"
        .parse::<toml_edit::DocumentMut>()
        .unwrap();
    let guitar = toml::from_str("instrument.neck.layout.bass = false").unwrap();
    edit_instrument(&mut doc, "Stage", false, Some(guitar)).unwrap();
    let mut doc = doc.to_string().parse::<toml_edit::DocumentMut>().unwrap();
    assert_eq!(
        doc["workbench"]["basses"]["Stage"]["instrument"]["neck"]["layout"]["count"].as_integer(),
        Some(5)
    );
    edit_instrument(&mut doc, "Stage", true, None).unwrap();
    assert_eq!(
        doc["workbench"]["guitars"]["Stage"]["instrument"]["neck"]["layout"]["bass"].as_bool(),
        Some(false)
    );
    assert!(doc["workbench"]["basses"].get("Stage").is_none());
}
