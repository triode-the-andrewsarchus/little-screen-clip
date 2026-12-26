//! Optional local volume, GCNS astrometry and McConnachie galaxy models.
mod disks;

use super::{Texture, catalog::Star, gaia::Source, profiles::unpack};
use little_clip_core::file_source::read_file_snapshot;
use serde::Deserialize;
use std::path::Path;

pub const AU_PER_PC: f64 = 206_264.806247;
pub const LY_PER_PC: f64 = 3.26156;
/// Galactic longitude zero, longitude 90°, and north pole in ICRS.
pub const GALACTIC: [[f32; 3]; 3] = [
    [-0.05487556, -0.8734371, -0.483835],
    [0.49410942, -0.44482964, 0.7469822],
    [-0.8676661, -0.19807637, 0.4559838],
];

// McConnachie M31 center in ICRS parsecs (10.684583°, +41.269167°, 783 kpc).
const M31: [f32; 3] = [578_314.5, 109_112.51, 516_464.7];

impl super::deep_sky::Object {
    /// Spatial grouping for the illustration, not a binding-energy test.
    pub fn in_m31_group(&self) -> bool {
        if self.galaxy.is_none() || self.pc < 500_000. {
            return false;
        }
        let dir = self.direction();
        let [x, y, z]: [f32; 3] = std::array::from_fn(|i| dir[i] * self.pc - M31[i]);
        x * x + y * y + z * z < 280_000_f32.powi(2)
    }
}

/// Illustrative motion in the present-day heliocentric frame. Never applied to
/// ephemeris dates or to individual astrometric catalog entries.
#[derive(Default, Clone, Copy)]
pub struct Epoch {
    pub myr: f32,
    pub pattern: f32,
    pub sun: [f32; 3],
    pub m31_shift: [f32; 3],
}

impl Epoch {
    pub fn at_myr(myr: f64) -> Self {
        // km/s to pc/Myr. Clockwise viewed from the north Galactic pole.
        let travel = myr * 1.022712;
        // Reid et al. (2019) circular orbit and Bobylev & Bajkova (2023)
        // rigid pattern speed. The Sun drifts relative to the spiral.
        let (s, c) = (-travel * 236. / 8150.).sin_cos();
        let sun = std::array::from_fn(|i| {
            8150. * (GALACTIC[0][i] * (1. - c as f32) - GALACTIC[1][i] * s as f32)
        });
        // van der Marel et al. (2012), radial component relative to the Galaxy.
        let toward: [f32; 3] = std::array::from_fn(|i| 8150. * GALACTIC[0][i] - M31[i]);
        let [x, y, z] = toward;
        let distance = x.hypot(y).hypot(z);
        Self {
            myr: myr as f32,
            pattern: (-travel * 24.26 / 1000.) as f32,
            sun,
            m31_shift: toward.map(|v| v / distance * (109.3 * travel) as f32),
        }
    }

    pub fn andromeda_distance_pc(&self) -> f32 {
        let [x, y, z]: [f32; 3] =
            std::array::from_fn(|i| M31[i] + self.m31_shift[i] - 8150. * GALACTIC[0][i]);
        x.hypot(y).hypot(z)
    }

    pub fn shift(&self, object: &super::deep_sky::Object) -> [f32; 3] {
        if object.in_m31_group() {
            self.m31_shift
        } else {
            [0.; 3]
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct Galaxy {
    pub radius: f32,
    pub pa: f32,
    pub inclination: f32,
    pub morph: String,
    /// Mean bar family index for the Spitzer sample.
    pub bar: Option<f32>,
    pub half_light: Option<f32>,
    pub velocity: Option<f32>,
    pub primary: bool,
    pub central_v: Option<f32>,
    pub mean_v: Option<f32>,
    pub axis_ratio: Option<f32>,
    pub stellar_mass: Option<f32>,
    pub hi_mass: Option<f32>,
    pub metallicity: Option<f32>,
    #[serde(default)]
    pub stream: bool,
}

#[derive(Default)]
pub struct Volume {
    /// ICRS positions in comoving Mpc. Spine weights are −1 to 0 for Sloan and below −1 for the model.
    pub web: Vec<[f32; 4]>,
    pub tracers: Vec<f32>,
    pub globular: Vec<f32>,
    pub disk: Option<Texture>,
    pub neighbors: Option<Texture>,
    pub dust: Option<Vec<u8>>,
    pub medium: Option<Vec<u8>>,
    tracks: [Vec<[f64; 4]>; 2],
}

pub const ORBIT_FRAMES: usize = 3001;

/// Rows of four floats for the tracer cloud, or 3001 consecutive
/// snapshots of every cluster's 3D position for the galactic timeline.
pub fn structure_data(name: &str, data: &[u8]) -> Option<Vec<f32>> {
    let (stride, rows) = match name {
        "modeled-web.zst" => (4, 100_000..=950_000),
        "tracers.zst" => (4, 55_000..=85_000),
        "globular.zst" => (ORBIT_FRAMES * 3, 160..=256),
        _ => return None,
    };
    let raw = zstd::bulk::decompress(data, 4 * stride * rows.end()).ok()?;
    if !raw.len().is_multiple_of(stride * 4) || !rows.contains(&(raw.len() / (stride * 4))) {
        return None;
    }
    let values: Vec<_> = raw
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .map(f32::from_le_bytes)
        .collect();
    let (points, _) = values.as_chunks::<4>();
    let valid = match name {
        "modeled-web.zst" => points.iter().all(|v| (-2.0..-1.0).contains(&v[3])),
        "tracers.zst" => points.iter().all(|v| (0.0..6.).contains(&v[3])),
        _ => true,
    };
    (valid && values.iter().any(|x| *x != 0.) && values.iter().all(|x| x.abs() < 4096.))
        .then_some(values)
}

impl Volume {
    pub fn has_structure(&self) -> bool {
        self.disk.is_some() || !self.web.is_empty() || self.dust.is_some() || self.medium.is_some()
    }

    pub(super) fn load(dir: &Path) -> Self {
        let disk = unpack(dir, "disk.zst", 3 * 1024 * 1024)
            .filter(|v| v.len() == 3 * 1024 * 1024)
            .map(|v| Texture {
                size: [1024, 1024],
                pixels: v.into(),
            });
        let dust = unpack(dir, "dust.zst", 256 * 256 * 256).filter(|v| v.len() == 256 * 256 * 256);
        let tracks = read_file_snapshot(&dir.join("voyager.json"), 512 * 1024)
            .ok()
            .and_then(|v| serde_json::from_slice(&v).ok())
            .unwrap_or_default();
        let neighbors = disk.as_ref().map(|_| Texture {
            size: disks::SIZE,
            pixels: disks::atlas().into(),
        });
        let mut web: Vec<[f32; 4]> = unpack(dir, "cosmic-web.zst", 400_000 * 16)
            .filter(|data| data.len() % 16 == 0)
            .map(|data| {
                data.as_chunks::<16>()
                    .0
                    .iter()
                    .filter_map(|row| {
                        let values: [f32; 4] =
                            std::array::from_fn(|i| f32::from_le_bytes(row.as_chunks::<4>().0[i]));
                        (values.iter().all(|v| v.abs() < 900.) && (-1.0..=9.0).contains(&values[3]))
                            .then_some(values)
                    })
                    .collect()
            })
            .unwrap_or_default();
        let structure = |file: &str| {
            read_file_snapshot(&dir.join(file), 16_000_000)
                .ok()
                .and_then(|data| structure_data(file, &data))
                .unwrap_or_default()
        };
        if !web.is_empty() {
            let model = structure("modeled-web.zst");
            web.extend_from_slice(model.as_chunks::<4>().0);
        }
        Self {
            medium: None,
            tracers: structure("tracers.zst"),
            globular: structure("globular.zst"),
            web,
            disk,
            neighbors,
            dust,
            tracks,
        }
    }
    /// Interpolate only inside the cached JPL sampling window.
    pub fn voyager(&self, index: usize, day: f64) -> Option<[f64; 3]> {
        crate::solar::missions::interpolate(self.tracks.get(index)?, day + 2451545.)
    }
}

pub(super) fn nearby(dir: &Path, mut insert: impl FnMut(Star)) {
    let Some(data) = unpack(dir, "nearby.zst", 340_000 * 40).filter(|v| v.len() % 40 == 0) else {
        return;
    };
    for row in data.as_chunks::<40>().0 {
        let source_id = u64::from_le_bytes(row[..8].try_into().unwrap());
        let [ra, dec, distance, g, color, plx, east, north] = row[8..]
            .as_chunks::<4>()
            .0
            .first_chunk::<8>()
            .unwrap()
            .map(f32::from_le_bytes);
        if !(0.0..360.).contains(&ra)
            || !(-90.0..=90.).contains(&dec)
            || !(0.01..1000.).contains(&distance)
            || !(-6.0..=25.).contains(&g)
        {
            continue;
        }
        let mut star = Source {
            source_id,
            ra,
            dec,
            phot_g_mean_mag: g,
            bp_rp: color.is_finite().then_some(color),
            parallax: plx.is_finite().then_some(plx),
            parallax_error: None,
            pmra: east.is_finite().then_some(east),
            pmdec: north.is_finite().then_some(north),
            has_xp_sampled: false,
        }
        .star();
        star.distance_parsecs = Some(distance);
        insert(star);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_filaments_cannot_claim_survey_weights() {
        let pack = |w: f32| {
            let row = [50_f32, 12., 32., w].map(f32::to_le_bytes);
            zstd::bulk::compress(&row.as_flattened().repeat(100_000), 1).unwrap()
        };
        for weight in [0., -0.4, -1., -2.1, f32::NAN] {
            assert!(structure_data("modeled-web.zst", &pack(weight)).is_none());
        }
        let data = pack(-1.4);
        assert!(structure_data("modeled-web.zst", &data).is_some());
        assert!(structure_data("tracers.zst", &data).is_none());
        assert!(structure_data("modeled-web.zst", &data[1..]).is_none());
    }

    #[test]
    fn galactic_motion_keeps_the_sun_on_its_orbit_and_closes_the_radial_gap() {
        assert_eq!(Epoch::at_myr(0.).sun, [0.; 3]);
        let epoch = Epoch::at_myr(1000.);
        let norm = |[x, y, z]: [f32; 3]| x.hypot(y).hypot(z);
        assert!(
            (norm(std::array::from_fn(
                |i| epoch.sun[i] - 8150. * GALACTIC[0][i]
            )) - 8150.)
                .abs()
                < 0.01
        );
        assert!((Epoch::at_myr(253.3).pattern + std::f32::consts::TAU).abs() < 0.002);
        let gap = |t| Epoch::at_myr(t).andromeda_distance_pc();
        assert!((gap(-1000.) - gap(1000.) - 223565.).abs() < 5.);
    }
}
