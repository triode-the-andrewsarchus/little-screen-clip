//! Hunt & Reffert groups and tangent-plane nebula cutouts in J2000.
use super::{Texture, catalog::Star, cosmos, gaia::Source, profiles::unpack};
use little_clip_core::file_source::read_file_snapshot;
use serde::Deserialize;
use std::{collections::HashSet, path::Path, sync::Arc};

#[derive(Deserialize, Debug)]
pub struct Object {
    pub galaxy: Option<cosmos::Galaxy>,
    pub medium: Option<Cutout>,
    pub plasma: Option<u8>,
    pub names: Vec<String>,
    pub kind: String,
    ra: f32,
    dec: f32,
    pub pc: f32,
    /// Full survey width, or four times a cluster's half-number radius, in degrees.
    pub span: f32,
    pub tile: Option<u8>,
    pub survey: Option<String>,
    pub major: Option<f32>,
    pub mag: Option<f32>,
    pub members: Option<usize>,
    pub sample: Option<usize>,
    pub age: Option<f32>,
    pub mass: Option<f32>,
    pub radius: Option<f32>,
}

#[derive(Debug, Deserialize)]
pub struct Cutout {
    pub size: [u16; 3],
    pub offset: [u16; 3],
    pub scale: f32,
}

impl Cutout {
    fn radius(&self, shell: bool) -> Option<f32> {
        let within_atlas = self
            .offset
            .iter()
            .zip(self.size)
            .all(|(&offset, size)| size >= 2 && u32::from(offset) + u32::from(size) <= 320);
        if !within_atlas || self.scale != if shell { 7.25 } else { 1. } {
            return None;
        }
        Some(f32::from(*self.size.iter().max()?) * self.scale * 0.5)
    }
}

pub fn medium(bytes: &[u8]) -> Option<Vec<Object>> {
    let objects: Vec<Object> = serde_json::from_slice(bytes).ok()?;
    if objects.len() != 11 {
        return None;
    }
    for (i, o) in objects.iter().enumerate() {
        let radius = o.medium.as_ref()?.radius(i == 0)?;
        if o.names.first()?.is_empty()
            || o.radius != Some(radius)
            || !(0.0..=700.).contains(&o.pc)
            || (o.pc == 0.) != (i == 0)
            || o.tile.is_some()
            || o.galaxy.is_some()
            || o.plasma.is_some()
        {
            return None;
        }
    }
    Some(objects)
}

impl Object {
    pub fn extent_pc(&self) -> Option<f32> {
        if self.medium.is_some() || self.plasma.is_some() {
            self.radius
        } else {
            self.galaxy.as_ref().map(|g| g.radius)
        }
    }

    pub fn direction(&self) -> [f32; 3] {
        if self.galaxy.as_ref().is_some_and(|g| g.primary) {
            return cosmos::GALACTIC[0];
        }
        let (s, c) = self.ra.to_radians().sin_cos();
        let (z, r) = self.dec.to_radians().sin_cos();
        [c * r, s * r, z]
    }

    pub fn half_span(&self) -> f32 {
        (self.span.to_radians() * 0.5).tan()
    }

    fn valid(&self) -> bool {
        !self.names.is_empty()
            && self.names.iter().all(|s| s.len() <= 128)
            && (0.0..360.0).contains(&self.ra)
            && self.dec.abs() <= 90.
            && self.valid_extent()
            && self.tile.is_none_or(|t| t < 36)
    }

    fn valid_extent(&self) -> bool {
        if let Some(g) = &self.galaxy {
            return (1.0..100_000.).contains(&g.radius)
                && (100.0..80_000_000.).contains(&self.pc)
                && self.tile.is_none()
                && (0.0..180.).contains(&self.span);
        }
        (0.01..90.).contains(&self.span) && (1.0..200_000.).contains(&self.pc)
    }
}

#[derive(Default)]
pub struct Catalog {
    pub volume: cosmos::Volume,
    pub objects: Vec<Arc<Object>>,
    pub atlas: Option<Texture>,
    pub member_ids: HashSet<u64>,
}

fn objects(root: &Path, file: &str) -> Vec<Arc<Object>> {
    read_file_snapshot(&root.join(file), 512 * 1024)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Vec<Object>>(&bytes).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(Object::valid)
        .map(Arc::new)
        .collect()
}

pub fn spitzer(bytes: &[u8]) -> Option<Vec<Object>> {
    let objects: Vec<Object> = serde_json::from_slice(bytes).ok()?;
    ((1000..=2500).contains(&objects.len())
        && objects.iter().all(|o| {
            o.valid()
                && o.pc >= 3_200_000.
                && o.galaxy
                    .as_ref()
                    .is_some_and(|g| !g.primary && g.bar.is_some_and(|v| (0.0..=1.0).contains(&v)))
        }))
    .then_some(objects)
}

/// A partial index must never map a valid sky position onto another image.
pub fn nebula_fields(data: &[u8]) -> Option<Vec<Object>> {
    let fields: Vec<Object> = serde_json::from_slice(data).ok()?;
    (fields.len() == 36
        && fields
            .iter()
            .enumerate()
            .all(|(i, f)| f.valid() && f.tile == Some(i as u8)))
    .then_some(fields)
}

impl Catalog {
    fn load_nebulae(&mut self, dir: &Path) {
        if let Ok(bytes) = read_file_snapshot(&dir.join("nebulae-v2.json"), 512 * 1024)
            && let Some(fields) = nebula_fields(&bytes)
            && let Ok(atlas) = super::read_texture(
                dir,
                "nebulae-v2.jpg",
                38_000_000,
                [6144; 2],
                image::ImageFormat::Jpeg,
            )
        {
            self.atlas = Some(atlas);
            self.objects.extend(fields.into_iter().map(Arc::new));
            return;
        }
        // Keep the old survey available until both replacement files validate.
        const BYTES: usize = 4096 * 3072 * 3;
        if let Some(data) = unpack(dir, "nebulae-rgb-v1.zst", BYTES).filter(|d| d.len() == BYTES) {
            self.atlas = Some(Texture {
                size: [4096, 3072],
                pixels: data.into(),
            });
            self.objects.extend(
                objects(dir, "nebulae-v1.json")
                    .into_iter()
                    .filter(|o| o.tile.is_some_and(|t| t < 12)),
            );
        }
    }

    pub(super) fn load(root: &Path, mut insert: impl FnMut(Star)) -> Self {
        let dir = root.join("deep-sky-v1");
        let space = root.join("cosmos-v1");
        let mut sky = Self {
            volume: cosmos::Volume::load(&space),
            ..Self::default()
        };
        let mut unique = |star: Star| {
            if let Some(id) = star.gaia_id
                && sky.member_ids.insert(id)
            {
                insert(star);
            }
        };
        cosmos::nearby(&space, &mut unique);
        if let Some(data) = unpack(&dir, "members-v1.zst", 150_000 * 28)
            && data.len() % 28 == 0
        {
            data.as_chunks::<28>()
                .0
                .iter()
                .filter_map(member)
                .for_each(unique);
            sky.objects.extend(objects(&dir, "clusters-v1.json"));
        }
        sky.load_nebulae(&dir);
        if let Ok(bytes) = read_file_snapshot(&space.join("medium.json"), 65536)
            && let Some(volumes) = medium(&bytes)
            && let Some(pixels) =
                unpack(&space, "medium.zst", 320usize.pow(3)).filter(|v| v.len() == 320usize.pow(3))
        {
            sky.volume.medium = Some(pixels);
            sky.objects.extend(volumes.into_iter().map(Arc::new));
        }
        if !sky.volume.web.is_empty() {
            let gas: Vec<Object> = serde_json::from_str(include_str!("cosmos/clusters.json"))
                .expect("built-in cluster profiles");
            sky.objects.extend(gas.into_iter().map(Arc::new));
        }
        sky.objects.extend(
            objects(&space, "galaxies.json")
                .into_iter()
                .filter(|o| o.galaxy.is_some())
                .take(256),
        );
        if let Ok(bytes) = read_file_snapshot(&space.join("spitzer.json"), 1_000_000)
            && let Some(galaxies) = spitzer(&bytes)
        {
            sky.objects.extend(galaxies.into_iter().map(Arc::new));
        }
        sky
    }
}

fn member(row: &[u8; 28]) -> Option<Star> {
    let source_id = u64::from_le_bytes(row[..8].try_into().ok()?);
    let [ra, dec, distance, phot_g_mean_mag, bp] = row[8..]
        .as_chunks::<4>()
        .0
        .first_chunk::<5>()?
        .map(f32::from_le_bytes);
    if !(0.0..360.).contains(&ra)
        || !(-90.0..=90.).contains(&dec)
        || !(0.01..200_000.).contains(&distance)
        || !(-5.0..=19.).contains(&phot_g_mean_mag)
    {
        return None;
    }
    let mut star = Source {
        source_id,
        ra,
        dec,
        phot_g_mean_mag,
        bp_rp: bp.is_finite().then_some(bp),
        parallax: None,
        parallax_error: None,
        pmra: None,
        pmdec: None,
        has_xp_sampled: false,
    }
    .star();
    star.distance_parsecs = Some(distance);
    Some(star)
}
