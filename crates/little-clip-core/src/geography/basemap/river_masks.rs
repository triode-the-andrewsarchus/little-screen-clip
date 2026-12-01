//! Cached GRWL river mask tiles and georeferencing.

use super::{
    rasters::{cache_chunk, tiff_limits},
    spatial_grid::{COLUMNS, ROWS, cell_x, cell_y, index_points},
    storage,
    storage::AssetDirectory,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, VecDeque},
    fs,
    io::BufReader,
    path::Path,
    sync::{Arc, Mutex},
};

#[derive(Clone, Serialize, Deserialize)]
struct GrwlMaskEntry {
    file: String,
    epsg: u16,
    origin: [f64; 2],
    scale: [f64; 2],
    #[serde(skip)]
    projection: Option<proj4rs::Proj>,
    width: u32,
    height: u32,
    min_lon: f64,
    max_lon: f64,
    min_lat: f64,
    max_lat: f64,
}

fn mask_geokeys(decoder: &mut tiff::decoder::Decoder<BufReader<fs::File>>) -> Option<(u16, f64)> {
    let keys = decoder
        .get_tag_u16_vec(tiff::tags::Tag::Unknown(34735))
        .ok()?;
    if keys.len() < 4 || keys[0] != 1 || keys.len() != 4 + keys[3] as usize * 4 {
        return None;
    }
    let key = |id| {
        keys[4..]
            .as_chunks::<4>()
            .0
            .iter()
            .find(|k| k[0] == id && k[1] == 0 && k[2] == 1)
            .map(|k| k[3])
    };
    let epsg = match key(1024)? {
        1 => key(3072)?,
        2 => key(2048)?,
        _ => return None,
    };
    let point = match key(1025).unwrap_or(1) {
        1 => 0.0,
        2 => 0.5,
        _ => return None,
    };
    Some((epsg, point))
}

impl GrwlMaskEntry {
    fn read(path: &Path, name: &str) -> Option<Self> {
        let file = crate::kernel_interface::open_content(path, true).ok()?;
        let mut decoder = tiff::decoder::Decoder::new(BufReader::new(file)).ok()?;
        let (width, height) = decoder.dimensions().ok()?;
        if decoder.colortype().ok()? != tiff::ColorType::Gray(8) {
            return None;
        }
        let (epsg, point) = mask_geokeys(&mut decoder)?;
        let scale = decoder
            .get_tag_f64_vec(tiff::tags::Tag::Unknown(33550))
            .ok()?;
        let tie = decoder
            .get_tag_f64_vec(tiff::tags::Tag::Unknown(33922))
            .ok()?;
        if scale.len() < 2 || tie.len() < 6 {
            return None;
        }
        let mut mask = Self {
            file: name.into(),
            width,
            height,
            epsg,
            origin: [
                tie[3] - (tie[0] + point) * scale[0],
                tie[4] + (tie[1] + point) * scale[1],
            ],
            scale: [scale[0], scale[1]],
            projection: None,
            min_lon: 0.,
            max_lon: 0.,
            min_lat: 0.,
            max_lat: 0.,
        };
        let geographic = proj4rs::Proj::from_proj_string("+proj=longlat +datum=WGS84").ok()?;
        mask.prepare(&geographic)?;
        Some(mask)
    }
    fn prepare(&mut self, geographic: &proj4rs::Proj) -> Option<()> {
        if self.width == 0
            || self.height == 0
            || self.width > 1_000_000
            || self.height > 1_000_000
            || !self.origin.iter().all(|x| x.is_finite())
            || !self.scale.iter().all(|x| x.is_finite() && *x > 0.)
        {
            return None;
        }
        self.projection = match self.epsg {
            4326 => None,
            32601..=32660 | 32701..=32760 => Some(
                proj4rs::Proj::from_proj_string(&format!(
                    "+proj=utm +zone={} {} +datum=WGS84 +units=m",
                    self.epsg % 100,
                    if self.epsg >= 32700 { "+south" } else { "" }
                ))
                .ok()?,
            ),
            _ => return None,
        };
        let bounds = self.geographic_bounds(geographic)?;
        // Cover rounding and extrema between the bounded edge samples.
        self.min_lon = (bounds[0] - 0.001).max(-180.);
        self.max_lon = (bounds[2] + 0.001).min(180.);
        self.min_lat = (bounds[1] - 0.001).max(-90.);
        self.max_lat = (bounds[3] + 0.001).min(90.);
        Some(())
    }
    fn geographic_bounds(&self, geographic: &proj4rs::Proj) -> Option<[f64; 4]> {
        let mut bounds = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        // UTM tile edges curve in geographic coordinates: include edge interiors.
        for i in 0..=16 {
            let t = i as f64 / 16.;
            for (x, y) in [(t, 0.), (t, 1.), (0., t), (1., t)] {
                let mut point = (
                    self.origin[0] + x * self.width as f64 * self.scale[0],
                    self.origin[1] - y * self.height as f64 * self.scale[1],
                    0.,
                );
                if let Some(projection) = &self.projection {
                    proj4rs::transform::transform(projection, geographic, &mut point).ok()?;
                    point.0 = point.0.to_degrees();
                    point.1 = point.1.to_degrees();
                }
                if !(-180.0..=180.0).contains(&point.0) || !(-90.0..=90.0).contains(&point.1) {
                    return None;
                }
                bounds[0] = bounds[0].min(point.0);
                bounds[1] = bounds[1].min(point.1);
                bounds[2] = bounds[2].max(point.0);
                bounds[3] = bounds[3].max(point.1);
            }
        }
        Some(bounds)
    }
    fn pixel(&self, lat: f64, lon: f64, geographic: &proj4rs::Proj) -> Option<(u32, u32)> {
        let mut point = (lon, lat, 0.);
        if let Some(projection) = &self.projection {
            point.0 = lon.to_radians();
            point.1 = lat.to_radians();
            proj4rs::transform::transform(geographic, projection, &mut point).ok()?;
        }
        let x = ((point.0 - self.origin[0]) / self.scale[0]).floor();
        let y = ((self.origin[1] - point.1) / self.scale[1]).floor();
        (x >= 0. && y >= 0. && x < self.width as f64 && y < self.height as f64)
            .then_some((x as u32, y as u32))
    }

    fn open_decoder(
        &self,
        directory: &AssetDirectory,
    ) -> Option<tiff::decoder::Decoder<BufReader<fs::File>>> {
        let file = directory.open_file(std::ffi::OsStr::new(&self.file)).ok()?;
        let mut decoder = tiff::decoder::Decoder::new(BufReader::new(file))
            .ok()?
            .with_limits(tiff_limits(16 * 1024 * 1024));
        (decoder.dimensions().ok()? == (self.width, self.height)
            && decoder.colortype().ok()? == tiff::ColorType::Gray(8))
        .then_some(decoder)
    }
}

/// On-demand 30 m GRWL GeoTIFF water-mask store (`GRWL_mask_V01.01`).
pub struct GrwlMaskStore {
    mask_dir: Arc<AssetDirectory>,
    entries: Vec<GrwlMaskEntry>,
    geographic: proj4rs::Proj,
    cells: Vec<Vec<u32>>,
    inner: Mutex<MaskInner>,
}

struct MaskInner {
    decoders: HashMap<usize, tiff::decoder::Decoder<BufReader<fs::File>>>,
    cache: HashMap<(usize, u32), Arc<Vec<u8>>>,
    order: VecDeque<(usize, u32)>,
}

impl GrwlMaskStore {
    pub fn load_or_index(dir: &Path) -> Option<Self> {
        let mask_dir = Arc::new(AssetDirectory::open(&dir.join("grwl_masks")).ok()?);
        let idx_path = dir.join("grwl_masks_idx_v2.json");
        if let Ok(bytes) = storage::read(&idx_path)
            && let Ok(entries) = serde_json::from_slice::<Vec<GrwlMaskEntry>>(&bytes)
            && !entries.is_empty()
            && entries.len() <= 65_536
            && entries.iter().all(|e| {
                e.width > 0
                    && e.height > 0
                    && e.min_lon.is_finite()
                    && e.max_lon.is_finite()
                    && e.min_lat.is_finite()
                    && e.max_lat.is_finite()
                    && e.min_lon < e.max_lon
                    && e.min_lat < e.max_lat
                    && Path::new(&e.file).file_name() == Some(std::ffi::OsStr::new(&e.file))
            })
            && let Some(store) = Self::from_entries(mask_dir.clone(), entries)
        {
            return Some(store);
        }
        let mut entries = Vec::new();
        for entry in fs::read_dir(mask_dir.path()).ok()?.flatten() {
            let p = entry.path();
            if !p
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.eq_ignore_ascii_case("tif") || s.eq_ignore_ascii_case("tiff"))
            {
                continue;
            }
            if let Some(mask) = GrwlMaskEntry::read(&p, entry.file_name().to_str()?) {
                entries.push(mask);
            }
        }
        if entries.is_empty() {
            return None;
        }
        if let Ok(encoded) = serde_json::to_vec(&entries) {
            let _ = storage::write(&idx_path, encoded);
        }
        Self::from_entries(mask_dir, entries)
    }

    fn from_entries(
        mask_dir: Arc<AssetDirectory>,
        mut entries: Vec<GrwlMaskEntry>,
    ) -> Option<Self> {
        let geographic = proj4rs::Proj::from_proj_string("+proj=longlat +datum=WGS84").ok()?;
        for entry in &mut entries {
            entry.prepare(&geographic)?;
        }
        let mut cells = vec![Vec::new(); COLUMNS * ROWS];
        let mut memberships = 0;
        for (i, e) in entries.iter().enumerate() {
            memberships += index_points(
                &mut cells,
                i as u32,
                &[
                    [e.min_lon as f32, e.min_lat as f32],
                    [e.max_lon as f32, e.max_lat as f32],
                ],
                1_000_000 - memberships,
            )?;
        }
        Some(Self {
            mask_dir,
            entries,
            geographic,
            cells,
            inner: Mutex::new(MaskInner {
                decoders: HashMap::new(),
                cache: HashMap::new(),
                order: VecDeque::new(),
            }),
        })
    }

    /// Returns `Some(true)` for water, `Some(false)` for land/island inside a 30 m mask tile,
    /// or `None` if no mask tile covers `(lat, lon)`.
    pub fn sample_water(&self, lat: f64, lon: f64) -> Option<bool> {
        if !lat.is_finite() || !lon.is_finite() {
            return None;
        }
        let cell = cell_y(lat) * COLUMNS + cell_x(lon);
        let mut candidates = self.cells[cell].iter().filter_map(|&i| {
            let e = &self.entries[i as usize];
            if lon < e.min_lon || lon > e.max_lon || lat < e.min_lat || lat > e.max_lat {
                return None;
            }
            e.pixel(lat, lon, &self.geographic)
                .map(|(x, y)| (i as usize, x, y))
        });
        let first = candidates.next()?;
        let mut inner = self.inner.lock().ok()?;
        // Adjacent GRWL rasters have overlapping projected bounds. A zero in
        // one raster's padding must not hide water observed in its neighbor.
        let mut observed = std::iter::once(first)
            .chain(candidates)
            .filter_map(|(idx, px, py)| self.sample_pixel(&mut inner, idx, px, py));
        observed
            .next()
            .map(|water| water || observed.any(|water| water))
    }

    fn sample_pixel(&self, inner: &mut MaskInner, idx: usize, px: u32, py: u32) -> Option<bool> {
        let entry = &self.entries[idx];
        if !inner.decoders.contains_key(&idx) {
            let decoder = entry.open_decoder(&self.mask_dir)?;
            if inner.decoders.len() >= 8 {
                inner.decoders.clear();
            }
            inner.decoders.insert(idx, decoder);
        }
        let (cw, ch) = inner.decoders.get(&idx)?.chunk_dimensions();
        if cw == 0 || ch == 0 || (cw as u64) * (ch as u64) > 16 * 1024 * 1024 {
            return None;
        }
        let chunk_id = (py / ch)
            .checked_mul(entry.width.div_ceil(cw))?
            .checked_add(px / cw)?;
        let key = (idx, chunk_id);
        let data = if let Some(hit) = inner.cache.get(&key) {
            hit.clone()
        } else {
            let tiff::decoder::DecodingResult::U8(bytes) =
                inner.decoders.get_mut(&idx)?.read_chunk(chunk_id).ok()?
            else {
                return None;
            };
            let MaskInner { cache, order, .. } = inner;
            cache_chunk(cache, order, key, bytes, 32 * 1024 * 1024)?
        };
        let actual_w = (entry.width - (px / cw) * cw).min(cw);
        data.get(((py % ch) as usize) * (actual_w as usize) + (px % cw) as usize)
            .map(|&v| v > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_geokeys_locate_northern_and_southern_utm_pixels_and_survive_index_reload() {
        for (epsg, lat, lon, easting, northing) in [
            (32618u16, 40.0, -75.0, 500000.0, 4427757.218738),
            (32756, -33.8688, 151.2093, 334368.633648, 6250948.345385),
        ] {
            let root = tempfile::tempdir().unwrap();
            fs::create_dir(root.path().join("grwl_masks")).unwrap();
            let file = fs::File::create(root.path().join("grwl_masks/mask.tif")).unwrap();
            let mut encoder = tiff::encoder::TiffEncoder::new(file).unwrap();
            let mut image = encoder
                .new_image::<tiff::encoder::colortype::Gray8>(2, 2)
                .unwrap();
            image
                .encoder()
                .write_tag(
                    tiff::tags::Tag::Unknown(34735),
                    &[
                        1u16, 1, 0, 3, 1024, 0, 1, 1, 1025, 0, 1, 1, 3072, 0, 1, epsg,
                    ][..],
                )
                .unwrap();
            image
                .encoder()
                .write_tag(tiff::tags::Tag::Unknown(33550), &[30.0f64, 30.0, 0.0][..])
                .unwrap();
            image
                .encoder()
                .write_tag(
                    tiff::tags::Tag::Unknown(33922),
                    &[0.0f64, 0.0, 0.0, easting - 15.0, northing + 15.0, 0.0][..],
                )
                .unwrap();
            image.write_data(&[1, 0, 1, 0]).unwrap();
            drop(encoder);
            // Reference coordinates were obtained independently with PROJ/GDAL.
            for _ in 0..2 {
                let masks = GrwlMaskStore::load_or_index(root.path()).unwrap();
                assert_eq!(masks.sample_water(lat, lon), Some(true));
                assert_eq!(masks.sample_water(lat, lon + 0.0004), Some(false));
                assert_eq!(masks.sample_water(lat + 0.001, lon), None);
            }
            assert!(root.path().join("grwl_masks_idx_v2.json").exists());
        }
    }

    #[test]
    fn masks_decode_only_requested_strips_and_index_coverage() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("mask.tif");
        let file = fs::File::create(&path).unwrap();
        let mut encoder = tiff::encoder::TiffEncoder::new(file).unwrap();
        let mut image = encoder
            .new_image::<tiff::encoder::colortype::Gray8>(8, 8)
            .unwrap();
        image.rows_per_strip(2).unwrap();
        let pixels: Vec<_> = (0..64).map(|i| if i % 8 < 4 { 255 } else { 0 }).collect();
        image.write_data(&pixels).unwrap();
        drop(encoder);
        let store = GrwlMaskStore::from_entries(
            Arc::new(AssetDirectory::open(root.path()).unwrap()),
            vec![GrwlMaskEntry {
                file: "mask.tif".into(),
                epsg: 4326,
                origin: [0., 8.],
                scale: [1., 1.],
                projection: None,
                width: 8,
                height: 8,
                min_lon: 0.0,
                max_lon: 8.0,
                min_lat: 0.0,
                max_lat: 8.0,
            }],
        )
        .unwrap();
        assert_eq!(store.sample_water(7.5, 0.5), Some(true));
        assert_eq!(store.sample_water(7.5, 5.5), Some(false));
        assert_eq!(store.sample_water(0.5, 0.5), Some(true));
        assert_eq!(store.sample_water(30.0, 30.0), None);
        assert_eq!(
            store
                .inner
                .lock()
                .unwrap()
                .cache
                .values()
                .map(|v| v.len())
                .sum::<usize>(),
            32
        );
    }

    #[test]
    fn overlapping_grwl_masks_keep_water_from_either_tile() {
        let root = tempfile::tempdir().unwrap();
        for (name, pixels) in [("padding.tif", [0, 0, 0, 0]), ("river.tif", [0, 1, 0, 1])] {
            let file = fs::File::create(root.path().join(name)).unwrap();
            tiff::encoder::TiffEncoder::new(file)
                .unwrap()
                .write_image::<tiff::encoder::colortype::Gray8>(2, 2, &pixels)
                .unwrap();
        }
        let entry = |file: &str, west: f64| GrwlMaskEntry {
            file: file.into(),
            epsg: 4326,
            origin: [west, 2.],
            scale: [1., 1.],
            width: 2,
            height: 2,
            projection: None,
            min_lon: 0.,
            max_lon: 0.,
            min_lat: 0.,
            max_lat: 0.,
        };
        let dir = Arc::new(AssetDirectory::open(root.path()).unwrap());
        for mut entries in [
            vec![entry("padding.tif", 0.), entry("river.tif", -0.5)],
            vec![entry("river.tif", -0.5), entry("padding.tif", 0.)],
        ] {
            entries.insert(0, entry("missing.tif", 0.));
            let store = GrwlMaskStore::from_entries(dir.clone(), entries).unwrap();
            assert_eq!(store.sample_water(1., 1.), Some(true));
            assert_eq!(store.sample_water(1., 0.2), Some(false));
            assert_eq!(store.sample_water(1., 2.5), None);
        }
    }

    #[test]
    #[ignore = "requires the installed GRWL masks"]
    fn grwl_mask_overlaps_restore_columbia_and_platte_river_crossings() {
        let root = std::env::var_os("LITTLE_CLIP_WATER_FIXTURE").unwrap();
        let store = GrwlMaskStore::load_or_index(Path::new(&root)).unwrap();
        for (lat, lon) in [
            (47.99630339, -119.64288965),
            (47.36670103, -120.14544937),
            (41.06561119, -96.03071672),
        ] {
            assert_eq!(store.sample_water(lat, lon), Some(true), "{lat}, {lon}");
        }
    }
}
