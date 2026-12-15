//! Offline Overture transportation tiles and Division labels.
pub mod import;
mod store;

use super::geometry::{Batch, Layer};
use little_clip_core::geography::basemap::{GlobeCamera, storage::AssetDirectory, tiles::TileId};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::{
        Arc, LazyLock,
        atomic::{AtomicBool, Ordering},
    },
};

pub const DATABASE: &str = "overture-2026-11-18-v1.sqlite";
pub const DOWNLOAD_BYTES: u64 = 73_356_433_173;
pub const STAGING_BYTES: u64 = 2 << 30;
pub const ESTIMATED_FINAL: u64 = 14 << 30;
pub const ESTIMATED_PEAK: u64 = ESTIMATED_FINAL + STAGING_BYTES;
pub const LEVEL: u8 = 10;
pub const MIN_ZOOM: f64 = 420.0;
pub const SIDE: f64 = 180.0 / (1u32 << LEVEL) as f64;
const COLS: u32 = 2 << LEVEL;
const MAX_VISIBLE: usize = 64;
const MAX_EDGES: usize = 270_000;
const MAX_LABELS: usize = 1_000;

pub const BRIDGE: u8 = 1;
pub const TUNNEL: u8 = 2;

#[derive(Deserialize)]
pub struct Manifest {
    pub release: String,
    pub base_url: String,
    pub attribution: String,
    pub sources: Vec<Object>,
}
#[derive(Deserialize)]
pub struct Object {
    pub kind: Kind,
    pub key: String,
    pub bytes: u64,
}
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Segment,
    Division,
}

pub fn manifest() -> &'static Manifest {
    static MANIFEST: LazyLock<Manifest> = LazyLock::new(|| {
        serde_json::from_str(include_str!("detail/overture-2026-11-18.json"))
            .expect("Checked-in Overture manifest")
    });
    &MANIFEST
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum Class {
    WaterRoute,
    Unknown,
    Track,
    Service,
    Pedestrian,
    LivingStreet,
    Residential,
    Unclassified,
    Tertiary,
    Secondary,
    Primary,
    Trunk,
    Motorway,
    Rail,
    Neighborhood,
    Town,
    City,
}

impl Class {
    const ALL: [Self; 17] = [
        Self::WaterRoute,
        Self::Unknown,
        Self::Track,
        Self::Service,
        Self::Pedestrian,
        Self::LivingStreet,
        Self::Residential,
        Self::Unclassified,
        Self::Tertiary,
        Self::Secondary,
        Self::Primary,
        Self::Trunk,
        Self::Motorway,
        Self::Rail,
        Self::Neighborhood,
        Self::Town,
        Self::City,
    ];

    pub fn is_place(self) -> bool {
        self >= Self::Neighborhood
    }

    pub fn is_road(self) -> bool {
        (Self::Unknown..=Self::Motorway).contains(&self)
    }
}

// The existing GPU line pass sorts by level first, then applies all casings
// before fills at that level. Tunnels keep a dashed fill and no solid casing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Stroke {
    pub stack: i8,
    pub fill: bool,
    pub class: Class,
    pub flags: u8,
}

impl Stroke {
    pub fn appearance(self, zoom: f64) -> ([f32; 4], f32, bool) {
        let (mut rgb, width) = match self.class {
            Class::Rail => ([0.84, 0.69, 0.86], 1.5),
            Class::WaterRoute => ([0.53, 0.84, 0.96], 1.55),
            Class::Motorway | Class::Trunk => ([1.0, 0.75, 0.40], 2.25),
            Class::Primary | Class::Secondary => ([0.99, 0.87, 0.65], 1.7),
            Class::Tertiary => ([0.94, 0.89, 0.77], 1.4),
            _ => ([0.88, 0.87, 0.83], 0.95),
        };
        let scale = (1.0 + 0.27 * (zoom / 850.0).log2().max(0.0)).min(2.1) as f32;
        if !self.fill {
            return ([0.17, 0.20, 0.25, 0.94], width * scale + 2.0, false);
        }
        let tunnel = self.flags & TUNNEL != 0;
        if tunnel {
            rgb = rgb.map(|value| 0.22 + value * 0.54);
        }
        let dashed = tunnel || self.class == Class::Rail || self.class == Class::WaterRoute;
        (
            [rgb[0], rgb[1], rgb[2], if tunnel { 0.74 } else { 0.93 }],
            width * scale,
            dashed,
        )
    }
}

#[derive(Clone, Debug)]
pub struct Label {
    pub class: Class,
    pub text: String,
    pub a: [f32; 2],
    pub b: [f32; 2],
}

pub struct Tile {
    pub batches: Vec<Batch>,
    pub labels: Vec<Label>,
}
impl Tile {
    pub fn has_settlements(&self) -> bool {
        self.labels
            .first()
            .is_some_and(|label| label.class >= Class::Town)
    }

    pub fn bytes(&self) -> usize {
        self.batches
            .iter()
            .map(|batch| batch.data.len() * 4)
            .sum::<usize>()
            + self
                .labels
                .iter()
                .map(|label| std::mem::size_of::<Label>() + label.text.len())
                .sum::<usize>()
            + std::mem::size_of::<Self>()
    }
}

pub fn database_bytes(dir: &little_clip_core::geography::basemap::storage::AssetDirectory) -> u64 {
    store::database_metadata(&dir.path().join(DATABASE)).map_or(0, |metadata| metadata.len())
}

#[derive(Default)]
pub struct Status {
    pub source: Option<Source>,
    pub bytes: u64,
}

impl Status {
    pub fn load(root: &Path) -> Self {
        let Ok(directory) = AssetDirectory::open(root) else {
            return Self::default();
        };
        let bytes = database_bytes(&directory);
        let source = (bytes > 0).then(|| Source::open(directory)).flatten();
        Self { source, bytes }
    }
}

pub fn free_space_for_import(index_bytes: u64) -> u64 {
    ESTIMATED_PEAK
        .saturating_sub(index_bytes)
        .max(STAGING_BYTES)
}

#[derive(Clone)]
pub struct Source {
    directory: Arc<AssetDirectory>,
}

impl Source {
    fn open(directory: AssetDirectory) -> Option<Self> {
        let db = store::read_only(&directory).ok()?;
        store::is_complete(&db).ok()?.then(|| Self {
            directory: Arc::new(directory),
        })
    }

    pub fn prepare(&self, id: TileId, cancel: &AtomicBool) -> Result<Tile, String> {
        let db = store::read_only(&self.directory)?;
        let mut tile = Tile {
            batches: Vec::new(),
            labels: Vec::new(),
        };
        let mut batches = BTreeMap::<Stroke, Vec<f32>>::new();
        let mut edges = 0usize;
        store::read(&db, id, |block| {
            if cancel.load(Ordering::Relaxed) {
                return Err("Transportation preparation cancelled".into());
            }
            for feature in store::records(block, id) {
                let feature = feature?;
                if let Some(label) = feature.label() {
                    if tile.labels.len() < MAX_LABELS * 2 {
                        tile.labels.push(label);
                    } else {
                        // Keep memory bounded even for dense cells.
                        retain_labels(&mut tile.labels);
                    }
                }
                edges += feature.points.len().saturating_sub(1);
                if edges > MAX_EDGES {
                    return Err("Transportation tile exceeds the preparation budget".into());
                }
                feature.append(&mut batches);
            }
            Ok(())
        })?;
        retain_labels(&mut tile.labels);
        tile.batches = batches
            .into_iter()
            .map(|(stroke, data)| Batch {
                tile: id,
                layer: Layer::Detailed(stroke),
                data,
            })
            .collect();
        Ok(tile)
    }
}

fn retain_labels(labels: &mut Vec<Label>) {
    labels.sort_unstable_by(Label::placement_order);
    labels.truncate(MAX_LABELS);
}

pub fn visible(camera: &GlobeCamera, [w, h]: [f32; 2], enabled: bool) -> BTreeSet<TileId> {
    if !enabled || camera.zoom < MIN_ZOOM {
        return BTreeSet::new();
    }
    let mut tiles = little_clip_core::geography::basemap::tiles::surface_tiles(camera, w, h, LEVEL);
    if tiles.len() > MAX_VISIBLE {
        let mut sorted: Vec<_> = tiles.into_iter().collect();
        let distance = |tile: &TileId| {
            let [lon, lat, side] = tile.bounds();
            let dx = little_clip_core::geography::basemap::wrap_lon_delta(
                lon + side * 0.5 - camera.center_lon,
            ) * camera.center_lat.to_radians().cos().abs().max(0.25);
            dx.hypot(lat - side * 0.5 - camera.center_lat)
        };
        sorted.sort_unstable_by(|a, b| distance(a).total_cmp(&distance(b)));
        tiles = sorted.into_iter().take(MAX_VISIBLE).collect();
    }
    tiles
}

impl Label {
    pub fn placement_order(&self, other: &Self) -> std::cmp::Ordering {
        let priority = |class| match class {
            Class::City => 6,
            Class::Town => 5,
            Class::Neighborhood => 4,
            Class::Rail | Class::WaterRoute => 3,
            Class::Motorway | Class::Trunk | Class::Primary | Class::Secondary => 2,
            _ => 1,
        };
        let len = |label: &Self| (label.a[0] - label.b[0]).hypot(label.a[1] - label.b[1]);
        priority(other.class)
            .cmp(&priority(self.class))
            .then_with(|| len(other).total_cmp(&len(self)))
    }

    pub fn min_zoom(&self) -> f64 {
        match self.class {
            Class::Neighborhood => 530.0,
            Class::Town
            | Class::City
            | Class::Motorway
            | Class::Trunk
            | Class::Rail
            | Class::WaterRoute => MIN_ZOOM,
            Class::Primary | Class::Secondary | Class::Tertiary => 580.0,
            _ => 1200.0,
        }
    }
}
