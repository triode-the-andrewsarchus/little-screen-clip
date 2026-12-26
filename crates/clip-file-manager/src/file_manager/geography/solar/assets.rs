//! Size-limited, independently downloadable assets for a selected solar-system body.
use super::{Body, Id, Orbit};
use crate::file_manager::geography::sky;
use little_clip_core::file_source::read_file_snapshot;
use little_clip_core::jobs::task::Task;
use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{Cursor, Read},
    ops::RangeInclusive,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

pub(in crate::file_manager) const HORIZONS: &str = "https://ssd.jpl.nasa.gov/horizons/";
const EPHEMERIS_LIMIT: u64 = 128 * 1024;
// Horizons accepts at most 80 epochs in one URL-based TLIST request.
const EPHEMERIS_SAMPLES: usize = 80;

#[derive(Deserialize)]
pub(super) struct ImageAsset {
    id: Id,
    pub url: &'static str,
    pub source: &'static str,
    pub credit: &'static str,
    license: Option<&'static str>,
    pub bytes: u64,
    size: [u32; 2],
    file: Option<&'static str>,
    legacy: Option<LegacyImage>,
    original: Option<LegacyImage>,
    input_size: Option<[u32; 2]>,
    #[serde(default)]
    with_orbit: bool,
}

#[derive(Deserialize)]
struct LegacyImage {
    file: Option<&'static str>,
    size: [u32; 2],
    bytes: u64,
}

#[derive(Default)]
pub(super) struct Assets {
    pub texture: Option<sky::Texture>,
    pub ephemeris: Option<Vec<[f64; 3]>>,
    pub preferred: bool,
    pub shape: Option<super::mars::Relief>,
}

pub(in crate::file_manager) struct Download {
    pub folder: PathBuf,
    pub name: &'static str,
    pub url: String,
    pub size: RangeInclusive<u64>,
    pub preparation: Option<Preparation>,
}

pub(in crate::file_manager) const MAP_LIMIT: usize = 64_000_000;
pub(in crate::file_manager) const PREVIEW: &str = "preview-v2.jpg";
pub(in crate::file_manager) const PREVIEW_SIZE: [u32; 2] = [640, 320];

#[derive(serde::Serialize)]
pub(in crate::file_manager) struct Preparation {
    id: Id,
    input_size: [u32; 2],
    pub size: [u32; 2],
}

// PDS releases. Pin each table's exact byte length before parsing it.
const SHAPES: &[(Id, &str, u64)] = &[
    (401, "phobos_quad64q.tab", 963_338),
    (402, "m2deimos.tab", 86_432),
    (601, "mimas_quad64q.tab", 963_338),
    (607, "hyperion_30k_plt.tab", 2_195_250),
    (609, "phoebe_quad64q.tab", 963_338),
    (610, "janus_30k_plt.tab", 2_007_000),
    (611, "epimetheus_30k_plt.tab", 2_087_100),
    (612, "helene_30k_plt.tab", 2_024_100),
    (613, "telesto_30k_plt.tab", 2_070_450),
    (614, "calypso_30k_plt.tab", 2_120_850),
    (615, "atlas_30k_plt.tab", 2_024_400),
    (616, "prometheus_30k_plt.tab", 2_127_300),
    (617, "pandora_30k_plt.tab", 2_034_450),
    (618, "pan_30k_plt.tab", 2_060_250),
    (635, "daphnis_30k_plt.tab", 2_019_600),
];

fn shape_bytes(id: Id) -> u64 {
    SHAPES.iter().find(|s| s.0 == id).map_or(0, |s| s.2)
}

impl Download {
    pub fn shape(id: Id) -> Option<Self> {
        let &(_, name, bytes) = SHAPES.iter().find(|s| s.0 == id)?;
        let bundle = match id {
            401 => "non_mission/gaskell.phobos.shape-model",
            402 => "non_mission/ast-sat.thomas.shape-models_V1_0",
            601 => "non_mission/gaskell.mimas.shape-model",
            609 => "non_mission/gaskell.phoebe.shape-model",
            _ => "cassini/saturn_satellite_shape_models_V1_0",
        };
        Some(Self {
            folder: PathBuf::from("worlds-v1").join(id.to_string()),
            name,
            url: format!("https://sbnarchive.psi.edu/pds4/{bundle}/data/{name}"),
            size: bytes..=bytes,
            preparation: None,
        })
    }

    pub fn for_body(id: Id) -> Option<Self> {
        let folder = PathBuf::from("worlds-v1").join(id.to_string());
        if let Some(image) = image(id) {
            return Some(Self {
                folder: if id == super::MOON {
                    PathBuf::from(sky::DIRECTORY)
                } else {
                    folder
                },
                name: image.file.unwrap_or("image"),
                url: image.url.to_owned(),
                size: image.bytes..=image.bytes,
                preparation: image.input_size.map(|input_size| Preparation {
                    id,
                    input_size,
                    size: image.size,
                }),
            });
        }
        Self::orbit(id)
    }

    pub fn orbit(id: Id) -> Option<Self> {
        if image(id).is_some_and(|a| !a.with_orbit) {
            return None;
        }
        let folder = PathBuf::from("worlds-v1").join(id.to_string());
        let (orbit, center) = orbital_pack(super::body(id)?)?;
        let start = 2_451_545.0 + orbit.7;
        // Horizons stops at 2501-01-01 TDB for numbered minor planets.
        // Keep the available arc for long orbits such as Sedna and Eris.
        let span = if id > 2_000_000 {
            orbit.6.min(2_634_530.5 - start)
        } else {
            orbit.6
        };
        let epochs = (0..EPHEMERIS_SAMPLES)
            .map(|i| {
                format!(
                    "{:.8}",
                    start + span * i as f64 / (EPHEMERIS_SAMPLES - 1) as f64
                )
            })
            .collect::<Vec<_>>()
            .join("%20");
        // Horizons interprets an unqualified number as a major-body index.
        // Designation syntax selects a small body by its cataloged SPK ID.
        let target = if id > 2_000_000 {
            format!("DES%3D{id}%3B")
        } else {
            id.to_string()
        };
        let url = format!(
            "https://ssd.jpl.nasa.gov/api/horizons.api?format=json&COMMAND=%27{target}%27&CENTER=%27500%40{center}%27&EPHEM_TYPE=VECTORS&MAKE_EPHEM=YES&VEC_TABLE=1&CSV_FORMAT=YES&REF_PLANE=ECLIPTIC&OUT_UNITS=KM-S&TLIST_TYPE=JD&TLIST={epochs}"
        );
        Some(Self {
            folder,
            name: "horizons.json",
            url,
            size: 1..=EPHEMERIS_LIMIT,
            preparation: None,
        })
    }

    pub fn present(&self, root: &Path) -> bool {
        little_clip_core::kernel_interface::open_content(
            &root.join(&self.folder).join(self.name),
            false,
        )
        .ok()
        .is_some_and(|f| {
            if let Some(ref spec) = self.preparation {
                return prepared_image(&f, spec.size);
            }
            f.metadata().is_ok_and(|m| self.size.contains(&m.len())) && verify(self.name, &f)
        })
    }
}

pub(in crate::file_manager) fn prepared_image(file: &File, size: [u32; 2]) -> bool {
    use std::os::unix::fs::FileExt;
    let Ok(len) = file.metadata().map(|m| m.len()) else {
        return false;
    };
    if !(512..=MAP_LIMIT as u64).contains(&len) {
        return false;
    }
    let mut marker = [0; 2];
    let mut header = [0; 2048];
    let header = &mut header[..len.min(2048) as usize];
    file.read_exact_at(&mut marker, len - 2).is_ok()
        && marker == [255, 217]
        && file.read_exact_at(header, 0).is_ok()
        && image::ImageReader::with_format(Cursor::new(header), image::ImageFormat::Jpeg)
            .into_dimensions()
            .is_ok_and(|actual| actual == (size[0], size[1]))
}

pub(in crate::file_manager) fn verify(name: &str, file: &File) -> bool {
    if let Some(&(id, _, size)) = SHAPES.iter().find(|s| s.1 == name) {
        let mut data = Vec::new();
        return file.take(size + 1).read_to_end(&mut data).is_ok()
            && data.len() as u64 == size
            && super::mars::Relief::moon(id, &data).is_some();
    }
    if name != "horizons.json" {
        return true;
    }
    let mut bytes = Vec::new();
    file.take(EPHEMERIS_LIMIT + 1)
        .read_to_end(&mut bytes)
        .is_ok()
        && ephemeris(&bytes).is_some()
}

pub(in crate::file_manager::geography) fn information(
    body: &Body,
) -> Option<(&'static str, &'static str, &'static str, u64)> {
    if let Some(image) = image(body.id) {
        let kind = match body.id {
            599 | 699 | 799 | 899 => "Cloud map · modeled weather",
            401 | 601 | 609 => "Surface map + Gaskell shape",
            id if shape_bytes(id) > 0 => "Surface map + measured shape",
            299 => "Colorized radar surface",
            199 | 499 => "Enhanced surface map",
            _ if image.with_orbit => "Surface map + orbit",
            _ => "Surface map",
        };
        return Some((
            kind,
            image.credit,
            image.source,
            image.bytes + shape_bytes(body.id),
        ));
    }
    orbital_pack(body)?;
    let bytes = shape_bytes(body.id);
    if bytes > 0 {
        return Some((
            "Cassini shape + orbit",
            "Thomas et al. · PDS",
            "https://sbn.psi.edu/pds/resource/saturnsatshapes.html",
            bytes + EPHEMERIS_LIMIT,
        ));
    }
    Some(("Orbital data", "JPL Horizons", HORIZONS, EPHEMERIS_LIMIT))
}

pub(in crate::file_manager) fn bulk_worlds() -> impl Iterator<Item = (Id, u64)> {
    images()
        .iter()
        .map(|image| {
            (
                image.id,
                image.bytes
                    + shape_bytes(image.id)
                    + if image.with_orbit { EPHEMERIS_LIMIT } else { 0 },
            )
        })
        .chain(
            super::bodies()
                .iter()
                .filter(|body| image(body.id).is_none() && orbital_pack(body).is_some())
                .map(|body| (body.id, EPHEMERIS_LIMIT + shape_bytes(body.id))),
        )
}

pub(in crate::file_manager::geography) fn map_sources()
-> impl Iterator<Item = (&'static str, &'static str, &'static str, &'static str)> {
    images().iter().filter_map(|image| {
        Some((
            name(image.id)?,
            image.credit,
            image.license.unwrap_or("NASA / Public"),
            image.source,
        ))
    })
}

pub(in crate::file_manager) fn name(id: Id) -> Option<&'static str> {
    super::body(id).map(|body| body.name)
}

fn orbital_pack(body: &Body) -> Option<(Orbit, Id)> {
    (body.id > 0).then_some(())?;
    body.orbit.zip(body.parent)
}

fn image(id: Id) -> Option<&'static ImageAsset> {
    images().iter().find(|entry| entry.id == id)
}

fn images() -> &'static [ImageAsset] {
    static SOURCES: OnceLock<Vec<ImageAsset>> = OnceLock::new();
    SOURCES.get_or_init(|| {
        serde_json::from_str(include_str!("images.json"))
            .expect("valid bundled world imagery manifest")
    })
}

/// Texture ownership follows the map session across its individual views.
/// Small maps stay resident and large maps share a byte-bounded LRU.
#[derive(Default)]
pub(in crate::file_manager::geography) struct MapCache {
    maps: Mutex<Maps>,
    distant: Mutex<DistantReads>,
    pub(super) root: PathBuf,
    replacement_epoch: AtomicU64,
}

#[derive(Default)]
struct DistantReads {
    checked: HashSet<(Id, bool)>,
    task: Option<Task<()>>,
}

#[derive(Default)]
struct Maps {
    previews: HashMap<Id, sky::Texture>,
    detailed: HashMap<Id, (sky::Texture, u64)>,
    sequence: u64,
    detailed_bytes: usize,
}

const DETAILED_BUDGET: usize = 128 * 1024 * 1024;

impl MapCache {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            ..Self::default()
        }
    }

    pub fn refresh_installed(&self, changed: Option<Id>) {
        // Only a versioned replacement may supersede a currently usable map.
        // Existing textures for unchanged files keep their GPU identity.
        if let Ok(mut maps) = self.maps.lock() {
            if changed.is_none_or(|id| id == super::EARTH) {
                self.replacement_epoch.fetch_add(1, Ordering::Relaxed);
                maps.previews.remove(&super::EARTH);
            }
            let replaced = |image: &&ImageAsset| {
                image.legacy.is_some() && changed.is_none_or(|id| id == image.id)
            };
            for image in images().iter().filter(replaced) {
                self.replacement_epoch.fetch_add(1, Ordering::Relaxed);
                maps.previews.remove(&image.id);
                if let Some((map, _)) = maps.detailed.remove(&image.id) {
                    maps.detailed_bytes -= map.pixels.len();
                }
            }
        }
        if let Ok(mut distant) = self.distant.lock() {
            *distant = DistantReads::default();
        }
    }

    pub fn request_maps(
        self: &Arc<Self>,
        ctx: &egui::Context,
        small: bool,
        ids: impl IntoIterator<Item = Id>,
    ) {
        let Ok(mut distant) = self.distant.lock() else {
            return;
        };
        if distant.task.as_ref().and_then(Task::poll).is_some() {
            distant.task = None;
        }
        if distant.task.is_none()
            && let Some(id) = ids.into_iter().find(|id| {
                image(*id).is_some()
                    && self.map(*id, small).is_none()
                    && distant.checked.insert((*id, small))
            })
        {
            let cache = Arc::clone(self);
            distant.task = Some(Task::start(
                preview_workers(),
                Duration::from_secs(30),
                move |_| {
                    cache.load_map(&cache.root, id, small).ok();
                },
            ));
        }
        if distant.task.is_some() {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }

    pub fn preview(&self, id: Id) -> Option<sky::Texture> {
        self.maps.lock().ok()?.previews.get(&id).cloned()
    }

    pub fn map(&self, id: Id, small: bool) -> Option<sky::Texture> {
        let mut maps = self.maps.lock().ok()?;
        if small {
            return maps.previews.get(&id).cloned();
        }
        maps.sequence += 1;
        let use_at = maps.sequence;
        let (map, used) = maps.detailed.get_mut(&id)?;
        *used = use_at;
        Some(map.clone())
    }

    fn store(&self, id: Id, small: bool, map: sky::Texture, epoch: Option<u64>) -> sky::Texture {
        let Ok(mut maps) = self.maps.lock() else {
            return map;
        };
        if epoch.is_some_and(|epoch| epoch != self.replacement_epoch.load(Ordering::Relaxed)) {
            return map;
        }
        if small {
            return maps.previews.entry(id).or_insert(map).clone();
        }
        maps.sequence += 1;
        let use_at = maps.sequence;
        if let Some((current, used)) = maps.detailed.get_mut(&id) {
            *used = use_at;
            return current.clone();
        }
        while maps.detailed_bytes + map.pixels.len() > DETAILED_BUDGET {
            let Some(oldest) = maps
                .detailed
                .iter()
                .min_by_key(|(_, (_, used))| *used)
                .map(|(id, _)| *id)
            else {
                return map;
            };
            if let Some((removed, _)) = maps.detailed.remove(&oldest) {
                maps.detailed_bytes -= removed.pixels.len();
            }
        }
        maps.detailed_bytes += map.pixels.len();
        maps.detailed.insert(id, (map.clone(), use_at));
        map
    }

    pub fn load_map(
        &self,
        root: &Path,
        id: Id,
        small: bool,
    ) -> Result<Option<sky::Texture>, String> {
        if let Some(map) = self.map(id, small) {
            return Ok(Some(map));
        }
        let Some(asset) = image(id) else {
            return Ok(None);
        };
        let Some(download) = Download::for_body(id) else {
            return Ok(None);
        };
        let epoch = asset
            .legacy
            .as_ref()
            .map(|_| self.replacement_epoch.load(Ordering::Relaxed));
        if small
            && asset.input_size.is_some()
            && download.present(root)
            && let Ok(bytes) =
                read_file_snapshot(&root.join(&download.folder).join(PREVIEW), 1_000_000)
            && let Ok(rgb) = decode(bytes, id, PREVIEW_SIZE, true)
        {
            return Ok(Some(self.store(id, true, texture(rgb), epoch)));
        }
        let Some(rgb) = decode_installed(root, asset, download)? else {
            return Ok(None);
        };
        let preview = self.store(id, true, thumbnail(&rgb), epoch);
        if small {
            return Ok(Some(preview));
        }
        Ok(Some(self.store(id, false, texture(rgb), epoch)))
    }
}

fn decode_installed(
    root: &Path,
    asset: &ImageAsset,
    download: Download,
) -> Result<Option<image::RgbImage>, String> {
    let folder = root.join(&download.folder);
    if download.present(root) {
        let prepared = asset.input_size.is_some();
        let limit = if prepared {
            MAP_LIMIT
        } else {
            asset.bytes as usize
        };
        let bytes = read_file_snapshot(&folder.join(download.name), limit)?;
        if !prepared && bytes.len() != limit {
            return Err("World image changed during read".into());
        }
        return decode(bytes, asset.id, asset.size, prepared).map(Some);
    }
    for old in asset.legacy.iter().chain(&asset.original) {
        let path = folder.join(old.file.unwrap_or("image"));
        if let Ok(bytes) = read_file_snapshot(&path, old.bytes as usize)
            && bytes.len() as u64 == old.bytes
        {
            return decode(bytes, asset.id, old.size, false).map(Some);
        }
    }
    Ok(None)
}

// Speculative image reads have their own single worker. They never take the
// foreground slot needed by the selected world or the Earth map.
pub(super) fn preview_workers() -> &'static little_clip_core::BackgroundJobs {
    static POOL: std::sync::LazyLock<little_clip_core::BackgroundJobs> =
        std::sync::LazyLock::new(|| {
            little_clip_core::BackgroundJobs::shared(little_clip_core::jobs::Pool::Render, 1, 2)
        });
    &POOL
}
pub(super) fn overview_maps(
    cache: &MapCache,
    root: &Path,
    earth: Option<&little_clip_core::geography::basemap::EquirectTexture>,
    cancel: &AtomicBool,
) {
    let epoch = Some(cache.replacement_epoch.load(Ordering::Relaxed));
    if let Some(globe) = sky::blue_marble(&root.join(sky::DIRECTORY)) {
        cache.store(super::EARTH, true, globe, epoch);
    } else if let Some(earth) = earth {
        // Older installs can still use the Natural Earth raster.
        let size = [512, 256];
        let pixels: Vec<_> = (0..size[1])
            .flat_map(|y| {
                (0..size[0]).flat_map(move |x| {
                    earth
                        .sample_rgb(
                            90.0 - 180.0 * f64::from(y) / f64::from(size[1] - 1),
                            -180.0 + 360.0 * f64::from(x) / f64::from(size[0]),
                        )
                        .into_iter()
                })
            })
            .collect();
        cache.store(
            super::EARTH,
            true,
            sky::Texture {
                size,
                pixels: pixels.into(),
            },
            epoch,
        );
    }
    for image in images()
        .iter()
        .take_while(|_| !cancel.load(Ordering::Relaxed))
    {
        cache.load_map(root, image.id, true).ok();
    }
}

impl Assets {
    pub fn load(cache: &MapCache, root: &Path, id: Id) -> Result<Option<Self>, String> {
        let orbit = Download::orbit(id);
        let ephemeris = if let Some(download) = &orbit
            && download.present(root)
        {
            let path = root.join(&download.folder).join(download.name);
            ephemeris(&read_file_snapshot(&path, EPHEMERIS_LIMIT as usize)?)
        } else {
            None
        };
        let texture = cache.load_map(root, id, false)?;
        let shape = Download::shape(id).and_then(|d| {
            let bytes =
                read_file_snapshot(&root.join(d.folder).join(d.name), *d.size.end() as usize)
                    .ok()?;
            super::mars::Relief::moon(id, &bytes)
        });
        if shape.is_none() && texture.is_none() && ephemeris.is_none() {
            return Ok(None);
        }
        let preferred = (shape_bytes(id) == 0 || shape.is_some())
            && (orbit.is_none() || ephemeris.is_some())
            && (image(id).is_none() || Download::for_body(id).is_some_and(|d| d.present(root)));
        Ok(Some(Self {
            texture,
            shape,
            ephemeris,
            preferred,
        }))
    }
}

fn decode(
    bytes: Vec<u8>,
    id: Id,
    expected: [u32; 2],
    prepared: bool,
) -> Result<image::RgbImage, String> {
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|error| error.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(expected[0]);
    limits.max_image_height = Some(expected[1]);
    limits.max_alloc = Some(160 * 1024 * 1024);
    reader.limits(limits);
    let rgb = reader.decode().map_err(|error| error.to_string())?;
    if [rgb.width(), rgb.height()] != expected {
        return Err("Unexpected world image dimensions".into());
    }
    // The 8K Scope maps are complete RGB mosaics. Avoid an extra 128 MiB
    // RGBA conversion and the missing-data pass used for spacecraft imagery.
    if prepared || (expected == [8192, 4096] && matches!(id, 199 | 299 | 499)) {
        return Ok(rgb.into_rgb8());
    }
    super::coverage::albedo(rgb.into_rgba8(), id)
        .ok_or_else(|| "No observed world imagery".to_owned())
}

fn texture(rgb: image::RgbImage) -> sky::Texture {
    sky::Texture {
        size: [rgb.width() as i32, rgb.height() as i32],
        pixels: rgb.into_raw().into(),
    }
}

fn thumbnail(rgb: &image::RgbImage) -> sky::Texture {
    texture(image::imageops::resize(
        rgb,
        rgb.width().min(640),
        (rgb.height() * rgb.width().min(640) / rgb.width()).max(1),
        image::imageops::FilterType::Triangle,
    ))
}

fn ephemeris(bytes: &[u8]) -> Option<Vec<[f64; 3]>> {
    let response: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let text = response["result"].as_str()?;
    let rows = text
        .split_once("$$SOE")?
        .1
        .split_once("$$EOE")?
        .0
        .trim()
        .lines();
    let positions: Vec<[f64; 3]> = rows
        .map(|row| {
            let mut columns = row.split(',').skip(2);
            let mut xyz = [0.0_f64; 3];
            for axis in &mut xyz {
                *axis = columns.next()?.trim().parse().ok()?;
            }
            xyz.iter()
                .all(|coordinate| coordinate.is_finite())
                .then_some(xyz)
        })
        .collect::<Option<_>>()?;
    (positions.len() == EPHEMERIS_SAMPLES).then_some(positions)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overview_and_closeup_reuse_distinct_textures_after_an_unrelated_download() {
        let cache = MapCache::default();
        let texture = |color, width| sky::Texture {
            size: [width, 1],
            pixels: vec![color; 3 * width as usize].into(),
        };
        let thumbnail = cache.store(599, true, texture(26, 4), None);
        let detail = cache.store(599, false, texture(87, 8), None);
        let legacy = cache.store(801, true, texture(1, 4), Some(0));
        cache.refresh_installed(Some(801));
        assert!(cache.preview(801).is_none());
        cache.store(801, true, legacy, Some(0));
        assert!(cache.preview(801).is_none(), "a retired decode republished");
        assert!(Arc::ptr_eq(
            &cache.preview(599).unwrap().pixels,
            &thumbnail.pixels
        ));
        assert!(Arc::ptr_eq(
            &cache.map(599, false).unwrap().pixels,
            &detail.pixels
        ));
    }

    #[test]
    #[ignore = "requires installed 8K worlds"]
    fn installed_8k_worlds_decode_and_produce_previews() {
        let root = PathBuf::from(std::env::var_os("CLIP_TEST_LOLA_ROOT").unwrap());
        let cache = MapCache::new(root.clone());
        for id in [199, 299, 499] {
            let full = cache.load_map(&root, id, false).unwrap().unwrap();
            assert_eq!(full.size, [8192, 4096]);
            assert_eq!(cache.preview(id).unwrap().size, [640, 320]);
        }
    }

    #[test]
    fn every_moon_has_an_explicit_surface_or_orbit_policy() {
        for body in super::super::bodies()
            .iter()
            .filter(|b| b.kind() == super::super::Kind::Moon)
        {
            let Some(asset) = image(body.id) else {
                assert!(
                    body.id < 0 || Download::orbit(body.id).is_some(),
                    "{}",
                    body.name
                );
                continue;
            };
            assert!(asset.input_size.is_some());
            assert_eq!(asset.size[0], asset.size[1] * 2);
            let budget = if matches!(body.id, 301 | 401 | 501..=504) {
                1_000_000_000
            } else {
                100_000_000
            };
            assert!(information(body).unwrap().3 <= budget, "{}", body.name);
            assert_eq!(
                Download::orbit(body.id).is_some(),
                matches!(body.id, 402 | 505 | 607 | 609 | 611 | 808)
            );
        }
    }

    #[test]
    #[ignore = "requires the PDS moon shape tables"]
    fn measured_moon_models_decode_and_match_their_bodies() {
        let root = PathBuf::from(std::env::var_os("LITTLE_CLIP_STAR_FIXTURE").unwrap());
        for &(id, name, size) in SHAPES {
            let d = Download::shape(id).unwrap();
            let bytes = read_file_snapshot(&root.join(d.folder).join(name), size as usize).unwrap();
            assert_eq!(bytes.len(), size as usize);
            let shape = super::super::mars::Relief::moon(id, &bytes)
                .unwrap_or_else(|| panic!("cannot decode {name}"));
            let peak = shape.shape_m.unwrap()[0];
            assert!(peak > 200.);
            assert!((shape.height(0., -0.00001) - shape.height(0., 0.00001)).abs() < 1.);
            if id == 402 {
                assert!(shape.height(-90., 0.) < -2000.);
                assert!(shape.height(0., 0.) > 1000.);
            }
            assert!(super::super::mars::Relief::moon(id, &bytes[..bytes.len() / 2]).is_none());
        }
    }

    #[test]
    #[ignore = "requires the Phobos PDS quad grid"]
    fn measured_phobos_surface_has_relief_and_a_continuous_seam() {
        let root = PathBuf::from(std::env::var_os("LITTLE_CLIP_STAR_FIXTURE").unwrap());
        let source = Download::shape(401).unwrap();
        let bytes = read_file_snapshot(
            &root.join(source.folder).join(source.name),
            *source.size.end() as usize,
        )
        .unwrap();
        let relief = super::super::mars::Relief::moon(401, &bytes).unwrap();
        assert!(relief.height(90., 0.) < -650.);
        assert!(relief.height(0., 180.) > 1000.);
        assert!((relief.height(0., -0.0001) - relief.height(0., 0.0001)).abs() < 1.);
        assert!(super::super::mars::Relief::moon(401, &bytes[..bytes.len() / 2]).is_none());
    }

    #[test]
    #[ignore = "requires all prepared moon maps"]
    fn all_moon_maps_and_previews_load_offline() {
        let root = PathBuf::from(std::env::var_os("LITTLE_CLIP_STAR_FIXTURE").unwrap());
        let cache = MapCache::new(root.clone());
        for asset in images().iter().filter(|item| item.input_size.is_some()) {
            let id = asset.id;
            let dl = Download::for_body(id).unwrap();
            assert!(dl.present(&root), "missing prepared {id}");
            let preview = File::open(root.join(dl.folder).join(PREVIEW)).unwrap();
            assert!(prepared_image(&preview, PREVIEW_SIZE));
            assert_eq!(
                cache.load_map(&root, id, true).unwrap().unwrap().size,
                [640, 320]
            );
            let data = Assets::load(&cache, &root, id).unwrap().unwrap();
            assert_eq!(data.texture.unwrap().size, asset.size.map(|n| n as i32));
            assert!(data.preferred, "incomplete {id}");
            assert_eq!(data.ephemeris.is_some(), asset.with_orbit);
        }
    }

    #[test]
    fn downloadable_datasets_match_catalog_ids_and_fit_their_budgets() {
        for body in super::super::bodies() {
            if body.id < 0 || body.id == super::super::SUN {
                assert!(Download::for_body(body.id).is_none());
                continue;
            }
            let download = Download::for_body(body.id).unwrap();
            assert!(*download.size.end() < 4_000_000_000);
            if let Some(image) = image(body.id) {
                assert!(image.size[0] <= 8192 && image.size[1] <= 4096);
            }
            assert!(download.url.starts_with("https://"));
        }
    }

    #[test]
    fn observation_only_targets_use_procedural_worlds_without_a_reference_image() {
        for id in [2_136_108, 2_136_199, 2_136_472, -1, -2, -3, -4] {
            assert!(image(id).is_none());
        }
        let haumea = Download::for_body(2_136_108).unwrap();
        assert!(haumea.url.contains("COMMAND=%27DES%3D2136108%3B%27"));
    }

    #[test]
    #[ignore = "uses live NASA/JPL image and Horizons endpoints"]
    fn downloads_a_world_map_and_orbit_then_reuses_both_offline() {
        use crate::file_manager::geography_downloader::{AssetDownloader, DownloadPack};
        use little_clip_core::config::AppConfig;
        use std::{
            os::unix::fs::MetadataExt,
            time::{Duration, Instant},
        };
        let root = tempfile::tempdir().unwrap();
        let mut config = AppConfig::default();
        config.geography.assets_dir = Some(root.path().to_owned());
        let mut downloader = AssetDownloader::new(&config);
        let ctx = egui::Context::default();
        let mut install = |id| {
            downloader.start(DownloadPack::World(id), &config);
            let deadline = Instant::now() + Duration::from_secs(25);
            while downloader.active.is_some() {
                downloader.poll(&ctx);
                assert!(Instant::now() < deadline, "World {id} download timed out");
                std::thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(downloader.last_error, None);
        };
        for id in [599, 699, 799, 899, 505, 514] {
            install(id);
            let asset = Download::for_body(id).unwrap();
            let path = root.path().join(asset.folder).join(asset.name);
            let installed_inode = path.metadata().unwrap().ino();
            let data = Assets::load(&MapCache::default(), root.path(), id)
                .unwrap()
                .unwrap();
            if let Some(source) = image(id) {
                assert_eq!(data.ephemeris.is_some(), source.with_orbit);
                let texture = data.texture.unwrap();
                assert!(data.preferred);
                assert_eq!(texture.size, source.size.map(|v| v as i32));
                assert!(
                    texture
                        .pixels
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .all(|rgb| rgb.iter().any(|v| *v > 8))
                );
            } else {
                assert_eq!(data.ephemeris.unwrap().len(), EPHEMERIS_SAMPLES);
            }
            install(id);
            assert_eq!(path.metadata().unwrap().ino(), installed_inode);
        }
    }
}
