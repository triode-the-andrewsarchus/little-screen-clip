//! Installed basemap assets and local HGT terrain sampling.

#[cfg(test)]
use super::profile;
use super::{
    hgt::{self, hgt_samples},
    rasters::{
        CogDemPyramid, EquirectTexture, GlobalDemGrid, GlobalLandCoverGrid, Ne2FullSampler,
        cache_chunk, find_dem_file, load_global_dem, load_land_cover, load_ne2_overview,
    },
    river_masks::GrwlMaskStore,
    rivers::{GrwlSummaryIndex, HydroRiversIndex},
    storage::{self, AssetDirectory, find_first_with_ext},
    vectors::{
        BorderLine, CityPoint, LakePolygon, RoadLine, WaterPolygon, find_gshhg_file,
        load_borders_from_dir, load_cities_from_dir, load_lakes_from_dir, load_roads_from_dir,
        parse_gshhg_b,
    },
};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

/// One 1°×1° SRTM-style `.hgt` elevation tile (big-endian `i16` meters).
pub struct SrtmTile {
    pub lat_floor: i32,
    pub lon_floor: i32,
    pub samples: usize,
    pub heights: Arc<Vec<i16>>,
}

impl SrtmTile {
    /// Parses a standard SRTM1 (`3601×3601`) or SRTM3 (`1201×1201`) `.hgt` file.
    pub fn from_hgt_bytes(lat_floor: i32, lon_floor: i32, bytes: &[u8]) -> Option<Self> {
        if bytes.len() > 3601 * 3601 * 2
            || !(-90..90).contains(&lat_floor)
            || !(-180..180).contains(&lon_floor)
        {
            return None;
        }
        let samples = hgt_samples(bytes.len())?;
        let count = bytes.len() / 2;
        let mut heights = Vec::with_capacity(count);
        for pair in bytes.as_chunks::<2>().0 {
            heights.push(i16::from_be_bytes(*pair));
        }
        Some(Self {
            lat_floor,
            lon_floor,
            samples,
            heights: Arc::new(heights),
        })
    }

    /// Samples elevation in meters at `(lat, lon)` inside this 1°×1° tile.
    pub fn sample(&self, lat: f64, lon: f64) -> Option<f32> {
        if self.samples < 2
            || self.samples.checked_mul(self.samples) != Some(self.heights.len())
            || !lat.is_finite()
            || !lon.is_finite()
        {
            return None;
        }
        sample_hgt(
            self.samples,
            self.lat_floor,
            self.lon_floor,
            lat,
            lon,
            |i| self.heights[i],
        )
    }
}

// Shared bilinear interpolation for native samples and on-demand big-endian
// reads. Loading a tile need not convert all 13 million heights to sample four.
fn sample_hgt(
    samples: usize,
    lat_floor: i32,
    lon_floor: i32,
    lat: f64,
    lon: f64,
    height: impl Fn(usize) -> i16,
) -> Option<f32> {
    let fx = (lon - lon_floor as f64).clamp(0.0, 1.0) * (samples - 1) as f64;
    let fy = (1.0 - (lat - lat_floor as f64).clamp(0.0, 1.0)) * (samples - 1) as f64;
    let x0 = (fx.floor() as usize).min(samples - 1);
    let y0 = (fy.floor() as usize).min(samples - 1);
    let x1 = (x0 + 1).min(samples - 1);
    let y1 = (y0 + 1).min(samples - 1);
    let tx = (fx - x0 as f64) as f32;
    let ty = (fy - y0 as f64) as f32;

    let get = |x: usize, y: usize| -> Option<f32> {
        let v = height(y * samples + x);
        (v != -32768).then_some(v as f32)
    };
    let v00 = get(x0, y0)?;
    let v10 = get(x1, y0).unwrap_or(v00);
    let v01 = get(x0, y1).unwrap_or(v00);
    let v11 = get(x1, y1).unwrap_or(v00);
    let top = v00 * (1.0 - tx) + v10 * tx;
    let bot = v01 * (1.0 - tx) + v11 * tx;
    Some(top * (1.0 - ty) + bot * ty)
}

/// Lazy local HGT inventory with a byte-bounded tile cache.
#[derive(Default)]
pub struct HgtStore {
    sources: HashMap<(i32, i32), (Arc<AssetDirectory>, std::ffi::OsString)>,
    cache: Mutex<HgtCache>,
}
#[derive(Default)]
struct HgtCache {
    tiles: HashMap<(i32, i32), Arc<Vec<u8>>>,
    order: VecDeque<(i32, i32)>,
    // Failed payloads must not be reopened for every pixel. Asset reload starts
    // a fresh inventory/cache, including after successful downloads or retry.
    failed: HashSet<(i32, i32)>,
}
impl HgtStore {
    pub fn is_empty(&self) -> bool {
        self.sources.is_empty()
    }
    #[cfg(test)]
    fn sample(&self, lat: f64, lon: f64) -> Option<f32> {
        HgtSampler {
            store: self,
            last: None,
        }
        .sample(lat, lon)
    }
    fn tile(&self, key: (i32, i32)) -> Option<Arc<Vec<u8>>> {
        let (directory, name) = self.sources.get(&key)?;
        let mut cache = self.cache.lock().ok()?;
        if cache.failed.contains(&key) {
            return None;
        }
        if let Some(hit) = cache.tiles.get(&key) {
            let hit = hit.clone();
            cache.order.retain(|old| *old != key);
            cache.order.push_back(key);
            return Some(hit);
        }
        let Some(bytes) = load_hgt_tile(directory, name) else {
            cache.failed.insert(key);
            return None;
        };
        let HgtCache { tiles, order, .. } = &mut *cache;
        cache_chunk(tiles, order, key, bytes, 128 * 1024 * 1024)
    }
}

fn load_hgt_tile(directory: &AssetDirectory, name: &std::ffi::OsStr) -> Option<Vec<u8>> {
    let read = |name: &std::ffi::OsStr, compressed| {
        #[cfg(test)]
        let profile_start = std::time::Instant::now();
        let file = directory.open_file(name).ok()?;
        let (bytes, _) = hgt::read_stored(&file).ok()?;
        #[cfg(test)]
        let profile_read = profile_start.elapsed();
        #[cfg(test)]
        let stored_bytes = bytes.len();
        let mut bytes = hgt::decode(bytes, compressed).ok()?;
        // Snapshot reads grow geometrically; spare capacity must not evict useful tiles.
        bytes.shrink_to_fit();
        #[cfg(test)]
        profile::record(
            name,
            stored_bytes,
            profile_read,
            profile_start.elapsed() - profile_read,
        );
        Some(bytes)
    };
    // A converter can retire the raw name after open(), invalidating its guarded
    // snapshot. Retry the independently guarded, already-published frame before
    // recording a persistent failure in this asset generation.
    read(name, false).or_else(|| read(&hgt::compressed_name(name), true))
}

type SampledHgtTile = (usize, Arc<Vec<u8>>);

// A worker retains only its current degree tile. This avoids a global mutex,
// Arc traffic and shape validation for every pixel. Two raster workers retain
// at most 52 MB beyond the shared 128 MiB cache when their current tile is evicted.
struct HgtSampler<'a> {
    store: &'a HgtStore,
    last: Option<((i32, i32), Option<SampledHgtTile>)>,
}
impl HgtSampler<'_> {
    fn sample(&mut self, lat: f64, lon: f64) -> Option<f32> {
        if !lat.is_finite() || !lon.is_finite() {
            return None;
        }
        let key = (lat.floor() as i32, lon.floor() as i32);
        if self.last.as_ref().is_none_or(|(old, _)| *old != key) {
            // Drop the previous lease before admitting another tile.
            self.last = None;
            let tile = self
                .store
                .tile(key)
                .and_then(|bytes| Some((hgt_samples(bytes.len())?, bytes)));
            self.last = Some((key, tile));
        }
        let (samples, bytes) = self.last.as_ref()?.1.as_ref()?;
        sample_hgt(*samples, key.0, key.1, lat, lon, |i| {
            i16::from_be_bytes([bytes[i * 2], bytes[i * 2 + 1]])
        })
    }
}

/// Source of a terrain sample. GEBCO can include underwater bathymetry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElevationSource {
    Hgt1,
    Hgt3,
    Gebco,
}

/// Worker-local sampler retaining the last degree tile across nearby reads.
pub struct ElevationSampler<'a> {
    assets: &'a BasemapAssets,
    target: f64,
    hgt: Option<HgtSampler<'a>>,
}
impl ElevationSampler<'_> {
    /// Read the best available elevation. May perform blocking I/O.
    pub fn sample(&mut self, lat: f64, lon: f64) -> Option<f32> {
        self.sample_with_source(lat, lon).map(|(height, _)| height)
    }

    /// Returns the elevation in metres and the grid used for this point.
    pub fn sample_with_source(&mut self, lat: f64, lon: f64) -> Option<(f32, ElevationSource)> {
        if let Some(hgt) = &mut self.hgt
            && let Some(height) = hgt.sample(lat, lon)
        {
            let detailed = matches!(&hgt.last, Some((_, Some((3601, _)))));
            return Some((
                height,
                if detailed {
                    ElevationSource::Hgt1
                } else {
                    ElevationSource::Hgt3
                },
            ));
        }
        if (self.target > 5400.0 || self.assets.global_dem.is_none())
            && let Some(cog) = &self.assets.cog_dem
            && let Some(height) = cog.sample_at(lat, lon, self.target)
        {
            return Some((height, ElevationSource::Gebco));
        }
        self.assets
            .global_dem
            .as_ref()
            .and_then(|grid| grid.sample(lat, lon))
            .map(|h| (h, ElevationSource::Gebco))
    }
}

/// Optional global/local elevation & land-cover store.
#[derive(Default)]
pub struct BasemapAssets {
    pub assets_dir: PathBuf,
    pub ne2: Option<EquirectTexture>,
    pub ne2_full: Option<Ne2FullSampler>,
    pub cities: Vec<CityPoint>,
    pub country_borders: Vec<BorderLine>,
    pub state_borders: Vec<BorderLine>,
    pub roads: Vec<RoadLine>,
    pub lakes: Vec<LakePolygon>,
    pub coastlines: Vec<WaterPolygon>,
    pub terrain_tiles: HgtStore,
    pub global_dem: Option<GlobalDemGrid>,
    pub cog_dem: Option<CogDemPyramid>,
    pub land_cover: Option<GlobalLandCoverGrid>,
    pub rivers: Option<HydroRiversIndex>,
    pub grwl_summary: Option<GrwlSummaryIndex>,
    pub grwl_masks: Option<GrwlMaskStore>,
    pub has_hydrorivers: bool,
}
/// Status of offline basemap assets on disk.
#[derive(Clone, Debug, Default)]
pub struct AssetStatus {
    pub has_ne2: bool,
    pub has_cities: bool,
    pub has_borders: bool,
    pub has_roads_lakes: bool,
    pub has_grwl: bool,
    pub has_grwl_masks: bool,
    pub has_gshhg: bool,
    pub has_gebco: bool,
    pub has_full_gebco: bool,
    pub has_land_cover: bool,
    pub has_hydrorivers: bool,
    pub local_hgt_count: usize,
}

impl AssetStatus {
    pub fn has_quick_start(&self) -> bool {
        self.has_ne2 && self.has_cities
    }
}

impl BasemapAssets {
    /// Reports layers that the loaders accepted and can actually render.
    pub fn status(&self) -> AssetStatus {
        AssetStatus {
            has_ne2: self.ne2.is_some() || self.ne2_full.is_some(),
            has_cities: !self.cities.is_empty(),
            has_borders: !self.country_borders.is_empty() && !self.state_borders.is_empty(),
            has_roads_lakes: !self.roads.is_empty() && !self.lakes.is_empty(),
            has_grwl: self
                .grwl_summary
                .as_ref()
                .is_some_and(|r| !r.segments().is_empty()),
            has_grwl_masks: self.grwl_masks.is_some(),
            has_gshhg: !self.coastlines.is_empty(),
            has_gebco: self.global_dem.is_some() || self.cog_dem.is_some(),
            has_full_gebco: self
                .cog_dem
                .as_ref()
                .is_some_and(|cog| cog.has_resolution(86400, 43200)),
            has_land_cover: self.land_cover.is_some(),
            has_hydrorivers: self
                .rivers
                .as_ref()
                .is_some_and(|r| !r.segments().is_empty()),
            local_hgt_count: self.terrain_tiles.sources.len(),
        }
    }

    /// Checks the loaded HGT inventory for 1″ tiles across the given degree rectangle.
    /// This opens tile headers and is intended for a background worker.
    pub fn has_local_1_arcsecond_coverage(
        &self,
        [west, south, east, north]: [i32; 4],
        cancel: &AtomicBool,
    ) -> bool {
        south < north
            && west < east
            && (south..north).all(|lat| {
                (west..east).all(|lon| {
                    let lon = (lon + 180).rem_euclid(360) - 180;
                    !cancel.load(Ordering::Relaxed)
                        && self
                            .terrain_tiles
                            .sources
                            .get(&(lat, lon))
                            .is_some_and(|(dir, name)| {
                                hgt::present(dir, name, hgt::MAX_BYTES as u64)
                            })
                })
            })
    }

    /// Loads available offline basemap assets from `assets_dir` and optional `terrain_override_dir`.
    pub fn load(assets_dir: &Path, terrain_override_dir: Option<&Path>) -> Self {
        Self::load_with_cancel(
            assets_dir,
            terrain_override_dir,
            &std::sync::atomic::AtomicBool::new(false),
        )
    }
    pub fn load_with_cancel(
        assets_dir: &Path,
        terrain_override_dir: Option<&Path>,
        cancelled: &std::sync::atomic::AtomicBool,
    ) -> Self {
        Self::load_assets(assets_dir, cancelled, Some(terrain_override_dir))
    }

    /// Loads imagery and vector layers without opening elevation sources.
    pub fn load_surface(assets_dir: &Path, cancelled: &std::sync::atomic::AtomicBool) -> Self {
        Self::load_assets(assets_dir, cancelled, None)
    }

    fn load_assets(
        assets_dir: &Path,
        cancelled: &std::sync::atomic::AtomicBool,
        elevation: Option<Option<&Path>>,
    ) -> Self {
        let stopped = || cancelled.load(std::sync::atomic::Ordering::Relaxed);
        if stopped() {
            return Self::default();
        }
        let root = AssetDirectory::open(assets_dir).ok();
        let anchor = root.as_ref().map(AssetDirectory::path);
        let assets_dir = anchor.as_deref().unwrap_or(assets_dir);
        let ne2 = load_ne2_overview(assets_dir, cancelled);
        if stopped() {
            return Self::default();
        }
        // Prefer the most detailed source, including when a preview remains installed.
        let ne2_full = find_first_with_ext(assets_dir, &["tif", "tiff"])
            .and_then(|p| Ne2FullSampler::open(&p));
        if stopped() {
            return Self::default();
        }
        let cities = load_cities_from_dir(assets_dir);
        let country_borders = load_borders_from_dir(
            assets_dir,
            "borders_admin0.json",
            "ne_10m_admin_0_boundary_lines_land.geojson",
        );
        let state_borders = load_borders_from_dir(
            assets_dir,
            "borders_admin1.json",
            "ne_10m_admin_1_states_provinces_lines.geojson",
        );
        if stopped() {
            return Self::default();
        }
        let roads = load_roads_from_dir(assets_dir);
        let lakes = load_lakes_from_dir(assets_dir);
        let coastlines = find_gshhg_file(assets_dir)
            .and_then(|p| storage::read(p).ok())
            .map(|bytes| parse_gshhg_b(&bytes, 12_000))
            .unwrap_or_default();
        if stopped() {
            return Self::default();
        }
        let land_cover = load_land_cover(assets_dir);
        let rivers = HydroRiversIndex::load_or_build(assets_dir, cancelled);
        if stopped() {
            return Self::default();
        }
        let grwl_summary = GrwlSummaryIndex::load_or_build(assets_dir, cancelled);
        if stopped() {
            return Self::default();
        }
        let grwl_masks = GrwlMaskStore::load_or_index(assets_dir);
        let has_hydrorivers = rivers.as_ref().is_some_and(|r| !r.segments().is_empty());

        let mut assets = Self {
            assets_dir: root
                .as_ref()
                .map(|root| root.display_path().to_path_buf())
                .unwrap_or_else(|| assets_dir.to_path_buf()),
            ne2,
            ne2_full,
            cities,
            country_borders,
            state_borders,
            roads,
            lakes,
            coastlines,
            land_cover,
            rivers,
            grwl_summary,
            grwl_masks,
            has_hydrorivers,
            ..Self::default()
        };
        if let Some(override_dir) = elevation {
            assets.load_elevation(assets_dir, override_dir, cancelled);
        }
        assets
    }

    fn load_elevation(
        &mut self,
        dir: &Path,
        override_dir: Option<&Path>,
        cancelled: &std::sync::atomic::AtomicBool,
    ) {
        let stopped = || cancelled.load(std::sync::atomic::Ordering::Relaxed);
        if stopped() {
            return;
        }
        if let Some(dir) = override_dir {
            load_hgt_dir(dir, &mut self.terrain_tiles);
        }
        load_hgt_dir(&dir.join("terrain"), &mut self.terrain_tiles);
        load_hgt_dir(&dir.join("nasadem/terrain"), &mut self.terrain_tiles);
        if stopped() {
            return;
        }
        self.global_dem = load_global_dem(dir);
        self.cog_dem = find_dem_file(&dir.join("gebco")).and_then(|p| CogDemPyramid::open(&p));
    }

    pub fn has_elevation(&self) -> bool {
        self.global_dem.is_some() || self.cog_dem.is_some() || !self.terrain_tiles.is_empty()
    }

    /// Samples terrain elevation in meters at `(lat, lon)` from local overrides, COG pyramid, or
    /// overview DEM, returning `None` when no DEM is loaded.
    pub fn sample_elevation_at(&self, lat: f64, lon: f64, target_global_width: f64) -> Option<f32> {
        self.elevation_sampler(target_global_width).sample(lat, lon)
    }

    pub fn elevation_sampler(&self, target_global_width: f64) -> ElevationSampler<'_> {
        // Decide resolution once per source tile, not once per pixel.
        let global_width = self
            .cog_dem
            .as_ref()
            .and_then(CogDemPyramid::max_width)
            .or_else(|| self.global_dem.as_ref().map(|g| g.width))
            .unwrap_or(0);
        let use_hgt = target_global_width > global_width as f64
            && (global_width > 0 || target_global_width > 5400.0);
        ElevationSampler {
            assets: self,
            target: target_global_width,
            hgt: use_hgt.then_some(HgtSampler {
                store: &self.terrain_tiles,
                last: None,
            }),
        }
    }

    /// Samples terrain elevation in meters at `(lat, lon)`.
    pub fn sample_elevation_m(&self, lat: f64, lon: f64) -> Option<f32> {
        self.sample_elevation_at(lat, lon, 1_296_000.0)
    }

    /// Samples Natural Earth II RGB using the full 21600×10800 GeoTIFF when zoomed past the 4096×2048 overview.
    pub fn sample_ne2_at(&self, lat: f64, lon: f64, target_global_width: f64) -> Option<[u8; 3]> {
        if target_global_width > 4096.0
            && let Some(full) = &self.ne2_full
            && let Some(rgb) = full.sample_rgb(lat, lon)
        {
            return Some(rgb);
        }
        self.ne2.as_ref().map(|n| n.sample_rgb(lat, lon))
    }
}
fn load_hgt_dir(dir: &Path, out: &mut HgtStore) {
    let Ok(directory) = AssetDirectory::open(dir).map(Arc::new) else {
        return;
    };
    let before = fs::metadata(directory.path())
        .ok()
        .map(|m| crate::file_inventory::identity(&m));
    scan_hgt_dir(&directory, out);
    let after = fs::metadata(directory.path())
        .ok()
        .map(|m| crate::file_inventory::identity(&m));
    // Readdir is not a snapshot. During one-way raw -> compressed migration,
    // either name can disappear from its enumeration window. Merge a second pass
    // only when the directory changed; stable inventories keep one cheap pass.
    if before.is_none() || before != after {
        scan_hgt_dir(&directory, out);
    }
}

fn scan_hgt_dir(directory: &Arc<AssetDirectory>, out: &mut HgtStore) {
    let Ok(entries) = fs::read_dir(directory.path()) else {
        return;
    };
    for entry in entries.take(65_536).flatten() {
        if let Some((key, name)) = hgt_entry(directory, &entry) {
            out.sources
                .entry(key)
                .or_insert_with(|| (directory.clone(), name));
        }
    }
}

fn hgt_entry(
    directory: &AssetDirectory,
    entry: &fs::DirEntry,
) -> Option<((i32, i32), std::ffi::OsString)> {
    let path = entry.path();
    let raw_path = path.with_extension("");
    let hgt_path = if path.extension().is_some_and(|s| s == "zst") {
        &raw_path
    } else {
        &path
    };
    if !hgt_path
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.eq_ignore_ascii_case("hgt"))
    {
        return None;
    }
    let key = hgt_path
        .file_stem()
        .and_then(|s| s.to_str())
        .and_then(parse_hgt_name)?;
    let name = hgt_path.file_name()?;
    // Metadata stays no-follow. A stale raw DirEntry may refer to a name already
    // retired by migration; its verified replacement was installed first.
    let metadata = entry
        .metadata()
        .or_else(|_| fs::symlink_metadata(directory.path().join(hgt::compressed_name(name))))
        .ok()?;
    (metadata.is_file() && metadata.len() <= hgt::MAX_STORED_BYTES as u64)
        .then(|| (key, name.to_owned()))
}

/// Returns the southwest degree origin of a standard HGT tile filename stem.
pub fn parse_hgt_name(stem: &str) -> Option<(i32, i32)> {
    let b = stem.as_bytes();
    if b.len() != 7 || !b.is_ascii() || !b[1..3].iter().chain(&b[4..7]).all(u8::is_ascii_digit) {
        return None;
    }
    let ns = b[0] as char;
    let ew = b[3] as char;
    let lat: i32 = stem[1..3].parse().ok()?;
    let lon: i32 = stem[4..7].parse().ok()?;
    let lat = match ns.to_ascii_uppercase() {
        'N' => lat,
        'S' => -lat,
        _ => return None,
    };
    let lon = match ew.to_ascii_uppercase() {
        'E' => lon,
        'W' => -lon,
        _ => return None,
    };
    ((-90..90).contains(&lat) && (-180..180).contains(&lon)).then_some((lat, lon))
}

#[cfg(test)]
mod tests;
