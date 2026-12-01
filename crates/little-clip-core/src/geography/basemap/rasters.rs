//! Global raster sampling and bounded TIFF chunk caches.

use super::storage::{self, AssetDirectory, find_first_with_ext};
use std::{
    collections::{HashMap, VecDeque},
    fs,
    io::BufReader,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, atomic::AtomicBool},
};

fn grid_position(width: u32, height: u32, lat: f64, lon: f64) -> Option<[f64; 2]> {
    if !lat.is_finite() || !lon.is_finite() || width == 0 || height == 0 {
        return None;
    }
    Some([
        ((lon + 180.0) / 360.0).rem_euclid(1.0) * f64::from(width - 1),
        ((90.0 - lat).clamp(0.0, 180.0) / 180.0) * f64::from(height - 1),
    ])
}

struct Bilinear {
    x: [u32; 2],
    y: [u32; 2],
    fraction: [f32; 2],
}

impl Bilinear {
    fn at(width: u32, height: u32, lat: f64, lon: f64) -> Option<Self> {
        let [u, v] = grid_position(width, height, lat, lon)?;
        let x0 = u.floor() as u32;
        let y0 = v.floor() as u32;
        Some(Self {
            x: [x0, (x0 + 1) % width],
            y: [y0, (y0 + 1).min(height - 1)],
            fraction: [(u - f64::from(x0)) as f32, (v - f64::from(y0)) as f32],
        })
    }

    fn blend(&self, [c00, c10, c01, c11]: [f32; 4]) -> f32 {
        let [fx, fy] = self.fraction;
        let top = c00 * (1.0 - fx) + c10 * fx;
        let bottom = c01 * (1.0 - fx) + c11 * fx;
        top * (1.0 - fy) + bottom * fy
    }

    fn rgb(&self, colors: [[f32; 3]; 4]) -> [u8; 3] {
        std::array::from_fn(|ch| self.blend(colors.map(|rgb| rgb[ch])).clamp(0.0, 255.0) as u8)
    }
}

// Compact overview grids must fit the bounded in-memory representation.
fn grid_len(width: u32, height: u32, channels: usize) -> Option<usize> {
    if width == 0 || height == 0 {
        return None;
    }
    let length = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(channels)?;
    (length <= 128 * 1024 * 1024).then_some(length)
}

pub(super) fn tiff_limits(bytes: usize) -> tiff::decoder::Limits {
    let mut limits = tiff::decoder::Limits::default();
    limits.decoding_buffer_size = bytes;
    limits.intermediate_buffer_size = bytes;
    limits
}

// Shared byte accounting for decoded TIFF chunks. Large chunks are rejected by
// decoder limits before allocation; eviction accounts for retained capacities.
pub(super) fn cache_chunk<K: Copy + Eq + std::hash::Hash, T>(
    cache: &mut HashMap<K, Arc<Vec<T>>>,
    order: &mut VecDeque<K>,
    key: K,
    values: Vec<T>,
    budget: usize,
) -> Option<Arc<Vec<T>>> {
    let bytes = values.capacity().checked_mul(std::mem::size_of::<T>())?;
    if bytes > budget {
        return None;
    }
    let mut used: usize = cache
        .values()
        .map(|v| v.capacity() * std::mem::size_of::<T>())
        .sum();
    while used + bytes > budget {
        let old = order.pop_front()?;
        if let Some(v) = cache.remove(&old) {
            used -= v.capacity() * std::mem::size_of::<T>();
        }
    }
    let values = Arc::new(values);
    order.push_back(key);
    cache.insert(key, values.clone());
    Some(values)
}

/// Collapsed 5-class global land cover (from Copernicus/ESA 300 m CCI).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum LandCoverClass {
    Ocean = 0,
    Forest = 1,
    GrassCrops = 2,
    Scrub = 3,
    BareGround = 4,
    SnowIce = 5,
}

impl LandCoverClass {
    /// Maps an ESA CCI 300 m land-cover class code to the collapsed 5-class palette.
    pub fn from_esa_cci(code: u8) -> Self {
        match code {
            0 | 210 => Self::Ocean,
            50..=100 | 160 | 170 => Self::Forest,
            10..=40 | 130 | 180 => Self::GrassCrops,
            110..=122 | 140..=153 => Self::Scrub,
            190..=202 => Self::BareGround,
            220 => Self::SnowIce,
            _ => Self::Scrub,
        }
    }

    /// Natural RGB color for each collapsed land-cover class.
    pub fn rgb(self) -> [u8; 3] {
        match self {
            Self::Ocean => [26, 62, 108],
            Self::Forest => [54, 98, 56],
            Self::GrassCrops => [124, 152, 86],
            Self::Scrub => [158, 144, 98],
            Self::BareGround => [186, 166, 134],
            Self::SnowIce => [236, 242, 248],
        }
    }
}

/// Loaded Natural Earth II equirectangular overview texture.
#[derive(Clone)]
pub struct EquirectTexture {
    pub width: u32,
    pub height: u32,
    /// RGB24 pixels, row-major from north (+90°) to south (-90°), west (-180°) to east (+180°).
    pub rgb: Arc<Vec<u8>>,
}

impl EquirectTexture {
    /// Reads the installed Natural Earth overview without decoding the source raster.
    pub fn cached_overview(dir: &Path) -> Option<Self> {
        let bytes =
            crate::file_source::read_file_snapshot(&dir.join("ne2_overview.rgb"), 32 << 20).ok()?;
        Self::from_cached_bytes(&bytes)
    }

    fn from_cached_bytes(bytes: &[u8]) -> Option<Self> {
        let (header, rgb) = bytes.split_at_checked(8)?;
        let w = u32::from_le_bytes(header[0..4].try_into().ok()?);
        let h = u32::from_le_bytes(header[4..8].try_into().ok()?);
        (grid_len(w, h, 3) == Some(rgb.len())).then(|| Self {
            width: w,
            height: h,
            rgb: Arc::new(rgb.to_vec()),
        })
    }

    /// Bilinearly samples `(lat, lon)` in degrees.
    pub fn sample_rgb(&self, lat: f64, lon: f64) -> [u8; 3] {
        if grid_len(self.width, self.height, 3) != Some(self.rgb.len()) {
            return [26, 62, 108];
        }
        let Some(pixel) = Bilinear::at(self.width, self.height, lat, lon) else {
            return [26, 62, 108];
        };
        let Bilinear {
            x: [x0, x1],
            y: [y0, y1],
            ..
        } = pixel;

        let p = |x: u32, y: u32| -> [f32; 3] {
            let i = ((y * self.width + x) as usize) * 3;
            [
                self.rgb[i] as f32,
                self.rgb[i + 1] as f32,
                self.rgb[i + 2] as f32,
            ]
        };
        let c00 = p(x0, y0);
        let c10 = p(x1, y0);
        let c01 = p(x0, y1);
        let c11 = p(x1, y1);
        pixel.rgb([c00, c10, c01, c11])
    }
}

#[derive(Clone, Debug)]
struct CogLevel {
    ifd_index: usize,
    width: u32,
    height: u32,
    chunk_w: u32,
    chunk_h: u32,
    tiles_across: u32,
}

struct CogDemInner {
    decoder: tiff::decoder::Decoder<BufReader<fs::File>>,
    current_ifd: usize,
    cache: HashMap<(usize, u32), Arc<Vec<i16>>>,
    order: VecDeque<(usize, u32)>,
}

/// Multi-resolution Cloud-Optimized GeoTIFF DEM pyramid (e.g. `GEBCO_2025.tif` up to 86400×43200).
pub struct CogDemPyramid {
    levels: Vec<CogLevel>,
    inner: Mutex<CogDemInner>,
}

impl CogDemPyramid {
    pub(super) fn has_resolution(&self, width: u32, height: u32) -> bool {
        self.levels
            .iter()
            .any(|level| level.width >= width && level.height >= height)
    }

    pub(super) fn max_width(&self) -> Option<u32> {
        self.levels.last().map(|level| level.width)
    }

    pub fn open(tif_path: &Path) -> Option<Self> {
        let file = crate::kernel_interface::open_content(tif_path, true).ok()?;
        let mut decoder = tiff::decoder::Decoder::new(BufReader::new(file))
            .ok()?
            .with_limits(tiff_limits(16 * 1024 * 1024));
        let mut levels = Vec::new();
        for idx in 0..16usize {
            if idx > 0 && decoder.seek_to_image(idx).is_err() {
                break;
            }
            if let Ok((width, height)) = decoder.dimensions() {
                let (chunk_w, chunk_h) = decoder.chunk_dimensions();
                if width > 0
                    && width <= 1_000_000
                    && height > 0
                    && height <= 1_000_000
                    && chunk_w > 0
                    && chunk_h > 0
                    && (chunk_w as u64) * (chunk_h as u64) <= 4 * 1024 * 1024
                    && (width.div_ceil(chunk_w) as u64) * (height.div_ceil(chunk_h) as u64)
                        <= u32::MAX as u64
                    && matches!(decoder.colortype().ok(), Some(tiff::ColorType::Gray(_)))
                {
                    levels.push(CogLevel {
                        ifd_index: idx,
                        width,
                        height,
                        chunk_w,
                        chunk_h,
                        tiles_across: width.div_ceil(chunk_w),
                    });
                }
            }
        }
        if levels.is_empty() {
            return None;
        }
        // Sort coarsest-to-finest by width so picking `width >= target_width` is trivial.
        levels.sort_by_key(|l| l.width);
        let _ = decoder.seek_to_image(0);
        Some(Self {
            levels,
            inner: Mutex::new(CogDemInner {
                decoder,
                current_ifd: 0,
                cache: HashMap::new(),
                order: VecDeque::new(),
            }),
        })
    }

    pub fn sample_at(&self, lat: f64, lon: f64, target_global_width: f64) -> Option<f32> {
        if !target_global_width.is_finite() {
            return None;
        }
        let level = self
            .levels
            .iter()
            .find(|l| l.width as f64 >= target_global_width)
            .or_else(|| self.levels.last())?;
        let pixel = Bilinear::at(level.width, level.height, lat, lon)?;
        let Bilinear {
            x: [x0, x1],
            y: [y0, y1],
            ..
        } = pixel;

        let mut guard = self.inner.lock().ok()?;
        let get = |guard: &mut CogDemInner, x: u32, y: u32| -> Option<f32> {
            let tx = x / level.chunk_w;
            let ty = y / level.chunk_h;
            let chunk_idx = ty * level.tiles_across + tx;
            let key = (level.ifd_index, chunk_idx);
            let chunk = if let Some(hit) = guard.cache.get(&key) {
                hit.clone()
            } else {
                if guard.current_ifd != level.ifd_index {
                    guard.decoder.seek_to_image(level.ifd_index).ok()?;
                    guard.current_ifd = level.ifd_index;
                }
                let decoded = guard.decoder.read_chunk(chunk_idx).ok()?;
                let vals: Vec<i16> = match decoded {
                    tiff::decoder::DecodingResult::I16(v) => v,
                    tiff::decoder::DecodingResult::U16(v) => {
                        v.into_iter().map(|p| p as i16).collect()
                    }
                    tiff::decoder::DecodingResult::I32(v) => v
                        .into_iter()
                        .map(|p| p.clamp(-12000, 10000) as i16)
                        .collect(),
                    tiff::decoder::DecodingResult::F32(v) => v
                        .into_iter()
                        .map(|p| p.round().clamp(-12000.0, 10000.0) as i16)
                        .collect(),
                    _ => return None,
                };
                let CogDemInner { cache, order, .. } = &mut *guard;
                cache_chunk(cache, order, key, vals, 64 * 1024 * 1024)?
            };
            let lx = x % level.chunk_w;
            let ly = y % level.chunk_h;
            let actual_w = (level.width - tx * level.chunk_w).min(level.chunk_w);
            let idx = (ly * actual_w + lx) as usize;
            chunk.get(idx).map(|&h| h as f32)
        };

        let c00 = get(&mut guard, x0, y0)?;
        let c10 = get(&mut guard, x1, y0).unwrap_or(c00);
        let c01 = get(&mut guard, x0, y1).unwrap_or(c00);
        let c11 = get(&mut guard, x1, y1).unwrap_or(c00);
        Some(pixel.blend([c00, c10, c01, c11]))
    }
}

struct Ne2FullInner {
    decoder: tiff::decoder::Decoder<BufReader<fs::File>>,
    cache: HashMap<u32, Arc<Vec<u8>>>,
    order: VecDeque<u32>,
}

/// On-demand full-resolution (`21600×10800`) Natural Earth II GeoTIFF strip sampler.
pub struct Ne2FullSampler {
    width: u32,
    height: u32,
    chunk_h: u32,
    inner: Mutex<Ne2FullInner>,
}

impl Ne2FullSampler {
    pub fn open(tif_path: &Path) -> Option<Self> {
        let file = crate::kernel_interface::open_content(tif_path, true).ok()?;
        let mut decoder = tiff::decoder::Decoder::new(BufReader::new(file))
            .ok()?
            .with_limits(tiff_limits(16 * 1024 * 1024));
        let (width, height) = decoder.dimensions().ok()?;
        if decoder.colortype().ok()? != tiff::ColorType::RGB(8) {
            return None;
        }
        let (chunk_w, chunk_h) = decoder.chunk_dimensions();
        if !(8192..=1_000_000).contains(&width)
            || height == 0
            || height > 1_000_000
            || chunk_w != width
            || chunk_h == 0
            || (width as u64) * (chunk_h as u64) * 3 > 16 * 1024 * 1024
        {
            return None;
        }
        Some(Self {
            width,
            height,
            chunk_h,
            inner: Mutex::new(Ne2FullInner {
                decoder,
                cache: HashMap::new(),
                order: VecDeque::new(),
            }),
        })
    }

    pub fn sample_rgb(&self, lat: f64, lon: f64) -> Option<[u8; 3]> {
        let pixel = Bilinear::at(self.width, self.height, lat, lon)?;
        let Bilinear {
            x: [x0, x1],
            y: [y0, y1],
            ..
        } = pixel;

        let mut guard = self.inner.lock().ok()?;
        let get = |guard: &mut Ne2FullInner, x: u32, y: u32| -> Option<[f32; 3]> {
            let chunk_idx = y / self.chunk_h;
            let chunk = if let Some(hit) = guard.cache.get(&chunk_idx) {
                hit.clone()
            } else {
                let decoded = guard.decoder.read_chunk(chunk_idx).ok()?;
                let tiff::decoder::DecodingResult::U8(bytes) = decoded else {
                    return None;
                };
                let Ne2FullInner { cache, order, .. } = &mut *guard;
                cache_chunk(cache, order, chunk_idx, bytes, 64 * 1024 * 1024)?
            };
            let ly = y % self.chunk_h;
            let idx = ((ly * self.width + x) as usize) * 3;
            if idx + 2 >= chunk.len() {
                return None;
            }
            Some([
                chunk[idx] as f32,
                chunk[idx + 1] as f32,
                chunk[idx + 2] as f32,
            ])
        };

        let c00 = get(&mut guard, x0, y0)?;
        let c10 = get(&mut guard, x1, y0).unwrap_or(c00);
        let c01 = get(&mut guard, x0, y1).unwrap_or(c00);
        let c11 = get(&mut guard, x1, y1).unwrap_or(c00);
        Some(pixel.rgb([c00, c10, c01, c11]))
    }
}

/// Compact global equirectangular `i16` elevation grid (e.g. downsampled GEBCO 2026 overview).
pub struct GlobalDemGrid {
    pub width: u32,
    pub height: u32,
    pub heights: Vec<i16>,
}

impl GlobalDemGrid {
    /// Samples elevation in meters at `(lat, lon)`.
    pub fn sample(&self, lat: f64, lon: f64) -> Option<f32> {
        if grid_len(self.width, self.height, 1) != Some(self.heights.len()) {
            return None;
        }
        let pixel = Bilinear::at(self.width, self.height, lat, lon)?;
        let Bilinear {
            x: [x0, x1],
            y: [y0, y1],
            ..
        } = pixel;
        let get = |x: u32, y: u32| self.heights[(y * self.width + x) as usize] as f32;
        Some(pixel.blend([get(x0, y0), get(x1, y0), get(x0, y1), get(x1, y1)]))
    }
}

/// Compact global 1-byte-per-cell land-cover grid (`LandCoverClass` values).
pub struct GlobalLandCoverGrid {
    pub width: u32,
    pub height: u32,
    pub classes: Vec<u8>,
}

impl GlobalLandCoverGrid {
    pub fn sample(&self, lat: f64, lon: f64) -> LandCoverClass {
        if grid_len(self.width, self.height, 1) != Some(self.classes.len()) {
            return LandCoverClass::Ocean;
        }
        let Some([u, v]) = grid_position(self.width, self.height, lat, lon) else {
            return LandCoverClass::Ocean;
        };
        let x = u.round() as u32;
        let y = v.round() as u32;
        match self.classes[(y * self.width + x) as usize] {
            0 => LandCoverClass::Ocean,
            1 => LandCoverClass::Forest,
            2 => LandCoverClass::GrassCrops,
            3 => LandCoverClass::Scrub,
            4 => LandCoverClass::BareGround,
            5 => LandCoverClass::SnowIce,
            _ => LandCoverClass::Scrub,
        }
    }
}

pub(super) fn find_dem_file(dir: &Path) -> Option<PathBuf> {
    let directory = AssetDirectory::open(dir).ok()?;
    fs::read_dir(directory.path())
        .ok()?
        .take(65_536)
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let path = dir.join(&name);
            let ext = path.extension()?.to_str()?;
            if !["tif", "tiff"]
                .iter()
                .any(|want| ext.eq_ignore_ascii_case(want))
            {
                return None;
            }
            let file = directory.open_file(&name).ok()?;
            let mut decoder = tiff::decoder::Decoder::new(BufReader::new(file)).ok()?;
            let (width, height) = decoder.dimensions().ok()?;
            if !matches!(decoder.colortype().ok(), Some(tiff::ColorType::Gray(_))) {
                return None;
            }
            Some((u64::from(width) * u64::from(height), path))
        })
        .max_by_key(|(pixels, _)| *pixels)
        .map(|(_, path)| path)
}
pub(super) fn load_ne2_overview(dir: &Path, cancelled: &AtomicBool) -> Option<EquirectTexture> {
    let cached = dir.join("ne2_overview.rgb");
    if let Ok(bytes) = storage::read(&cached)
        && let Some(texture) = EquirectTexture::from_cached_bytes(&bytes)
    {
        return Some(texture);
    }
    let img_path = find_first_with_ext(dir, &["png", "jpg", "jpeg", "tif", "tiff"])?;
    let file = crate::kernel_interface::open_content(&img_path, true).ok()?;
    let rgb = if let Some(sampler) = Ne2FullSampler::open(&img_path) {
        let mut rgb = Vec::with_capacity(4096 * 2048 * 3);
        for y in 0..2048 {
            if cancelled.load(std::sync::atomic::Ordering::Relaxed) {
                return None;
            }
            for x in 0..4096 {
                rgb.extend_from_slice(&sampler.sample_rgb(
                    90.0 - (y as f64 + 0.5) * 180.0 / 2048.0,
                    (x as f64 + 0.5) * 360.0 / 4096.0 - 180.0,
                )?);
            }
        }
        rgb
    } else {
        let mut reader = image::ImageReader::new(BufReader::new(file))
            .with_guessed_format()
            .ok()?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(32768);
        limits.max_image_height = Some(16384);
        limits.max_alloc = Some(128 * 1024 * 1024);
        reader.limits(limits);
        let decoded = reader.decode().ok()?;
        decoded
            .resize_exact(4096, 2048, image::imageops::FilterType::Triangle)
            .to_rgb8()
            .into_raw()
    };
    let mut blob = Vec::with_capacity(8 + rgb.len());
    blob.extend_from_slice(&4096u32.to_le_bytes());
    blob.extend_from_slice(&2048u32.to_le_bytes());
    blob.extend_from_slice(&rgb);
    let _ = storage::write(&cached, &blob);
    Some(EquirectTexture {
        width: 4096,
        height: 2048,
        rgb: Arc::new(rgb),
    })
}
pub(super) fn load_global_dem(dir: &Path) -> Option<GlobalDemGrid> {
    let path = dir.join("gebco_overview.i16");
    if let Ok(bytes) = storage::read(&path)
        && bytes.len() >= 8
    {
        let width = u32::from_le_bytes(bytes[0..4].try_into().ok()?);
        let height = u32::from_le_bytes(bytes[4..8].try_into().ok()?);
        if grid_len(width, height, 2).and_then(|n| n.checked_add(8)) == Some(bytes.len()) {
            let heights = bytes[8..]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| i16::from_le_bytes(*p))
                .collect();
            return Some(GlobalDemGrid {
                width,
                height,
                heights,
            });
        }
    }

    // Extract an overview IFD (around 2400..=6000 px wide) from downloaded GEBCO GeoTIFF.
    let tif_path = find_dem_file(&dir.join("gebco"))?;
    let file = crate::kernel_interface::open_content(&tif_path, true).ok()?;
    let mut decoder = tiff::decoder::Decoder::new(file)
        .ok()?
        .with_limits(tiff_limits(128 * 1024 * 1024));
    let mut best_ifd = None;
    let mut best_diff = u32::MAX;
    for idx in 0..16usize {
        if idx > 0 && decoder.seek_to_image(idx).is_err() {
            break;
        }
        if let Ok((w, h)) = decoder.dimensions() {
            let diff = w.abs_diff(5400);
            if w <= 6000 && grid_len(w, h, 4).is_some() && diff < best_diff {
                best_diff = diff;
                best_ifd = Some(idx);
            }
        }
    }
    // A plain global TIFF without an overview is sampled by chunks on demand.
    // Never fall back to allocating its full-resolution image.
    decoder.seek_to_image(best_ifd?).ok()?;
    let (width, height) = decoder.dimensions().ok()?;
    let decoded = decoder.read_image().ok()?;
    let heights: Vec<i16> = match decoded {
        tiff::decoder::DecodingResult::I16(v) => v,
        tiff::decoder::DecodingResult::U16(v) => v.into_iter().map(|x| x as i16).collect(),
        tiff::decoder::DecodingResult::I32(v) => v
            .into_iter()
            .map(|x| x.clamp(-12000, 10000) as i16)
            .collect(),
        tiff::decoder::DecodingResult::F32(v) => v
            .into_iter()
            .map(|x| x.round().clamp(-12000.0, 10000.0) as i16)
            .collect(),
        _ => return None,
    };
    if heights.len() != (width as usize) * (height as usize) {
        return None;
    }
    let mut blob = Vec::with_capacity(8 + heights.len() * 2);
    blob.extend_from_slice(&width.to_le_bytes());
    blob.extend_from_slice(&height.to_le_bytes());
    for h in &heights {
        blob.extend_from_slice(&h.to_le_bytes());
    }
    let _ = storage::write(&path, &blob);
    Some(GlobalDemGrid {
        width,
        height,
        heights,
    })
}

pub(super) fn load_land_cover(dir: &Path) -> Option<GlobalLandCoverGrid> {
    let path = dir.join("land_cover.u8");
    let bytes = storage::read(path).ok()?;
    if bytes.len() < 8 {
        return None;
    }
    let width = u32::from_le_bytes(bytes[0..4].try_into().ok()?);
    let height = u32::from_le_bytes(bytes[4..8].try_into().ok()?);
    if grid_len(width, height, 1).and_then(|n| n.checked_add(8)) != Some(bytes.len()) {
        return None;
    }
    Some(GlobalLandCoverGrid {
        width,
        height,
        classes: bytes[8..].to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_resolution_ne2_rejects_nonfinite_coordinates() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("ne2.tif");
        let mut encoder =
            tiff::encoder::TiffEncoder::new(fs::File::create(&path).unwrap()).unwrap();
        encoder
            .write_image::<tiff::encoder::colortype::RGB8>(8192, 1, &vec![80; 8192 * 3])
            .unwrap();
        drop(encoder);
        let sampler = Ne2FullSampler::open(&path).unwrap();
        assert_eq!(sampler.sample_rgb(0.0, 0.0), Some([80; 3]));
        for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(sampler.sample_rgb(invalid, 0.0), None);
            assert_eq!(sampler.sample_rgb(0.0, invalid), None);
        }
    }
    #[test]
    fn plain_dem_without_an_overview_is_sampled_by_chunks() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("gebco")).unwrap();
        let path = root.path().join("gebco/plain.tif");
        let file = fs::File::create(&path).unwrap();
        let mut encoder = tiff::encoder::TiffEncoder::new(file).unwrap();
        let mut image = encoder
            .new_image::<tiff::encoder::colortype::GrayI16>(6001, 4)
            .unwrap();
        image.rows_per_strip(1).unwrap();
        image.write_data(&vec![123i16; 6001 * 4]).unwrap();
        drop(encoder);
        assert!(load_global_dem(root.path()).is_none());
        let pyramid = CogDemPyramid::open(&path).unwrap();
        assert_eq!(pyramid.sample_at(0.0, 0.0, 5400.0), Some(123.0));
        assert!(
            pyramid
                .inner
                .lock()
                .unwrap()
                .cache
                .values()
                .map(|v| v.capacity() * 2)
                .sum::<usize>()
                <= 64 * 1024 * 1024
        );
    }
}
