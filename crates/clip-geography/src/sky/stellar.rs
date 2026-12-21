//! Focusable local scenes. Positions stay in AU relative to the selected
//! component until projection, even for a 12 km star several kpc away.
use super::{catalog::Star, cosmos::AU_PER_PC};
use crate::solar::{eccentric_anomaly, orbital_position};
use little_clip_core::file_source::read_file_snapshot;
use serde::Deserialize;
use std::{
    path::Path,
    sync::{Arc, LazyLock},
};

pub const FILES: [&str; 2] = ["exoplanets-v1.json", "pulsars-v1.json"];
pub const SOLAR_AU: f32 = 0.00465047;
pub const MAX_BODIES: usize = 12;
pub static FEATURED: LazyLock<Vec<Arc<System>>> =
    LazyLock::new(|| parse(include_bytes!("stellar.json")));

/// Discriminants match stellar.frag.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[repr(u8)]
pub enum Kind {
    Star,
    Planet,
    Brown,
    BlackHole,
    Jet,
    Pulsar,
    Magnetar,
    Nursery,
    Shell,
    Contact,
    Accretor,
    Donor,
    Wind,
    Carbon,
    Eruptive,
    Flare,
    Dark,
}

#[derive(Debug, Deserialize)]
pub struct Body {
    pub name: String,
    pub kind: Kind,
    /// Physical radius in AU, or the outer extent for a resolved volume.
    pub radius: f32,
    #[serde(default)]
    pub mass: f32,
    #[serde(default)]
    pub temp: f32,
    #[serde(default)]
    pub spin: f64,
    #[serde(default)]
    pub detail: String,
    /// Signed a in AU, e, period (days), periapsis (days since J2000), i, Ω, ω (degrees).
    pub orbit: Option<[f64; 7]>,
    /// Year of explosion for shells, otherwise a rendering profile.
    #[serde(default)]
    pub profile: f32,
    /// Planet family (0–8), reflectivity, clouds, and synchronous rotation proxy.
    /// The last three components are unit-interval rendering parameters.
    pub appearance: Option<[f32; 4]>,
}

#[derive(Debug, Deserialize)]
pub struct System {
    pub name: String,
    pub category: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub note: String,
    pub source: String,
    pub hip: Option<u32>,
    pub location: [f64; 3],
    pub bodies: Vec<Body>,
    pub pole: Option<[f64; 2]>,
    #[serde(skip)]
    id: u32,
}

pub fn parse(bytes: &[u8]) -> Vec<Arc<System>> {
    let Ok(records) = serde_json::from_slice::<Vec<System>>(bytes) else {
        return vec![];
    };
    records
        .into_iter()
        .filter(System::valid)
        .map(|mut entry| {
            // A stable local key for camera selection, independent of catalog ordering.
            let hash = entry.name.bytes().fold(2166136261u32, |h, b| {
                (h ^ u32::from(b)).wrapping_mul(16777619)
            });
            entry.id = 0x80000000 | (hash & 0x7ffffff0);
            Arc::new(entry)
        })
        .collect()
}

pub(super) fn load(dir: &Path) -> Vec<Arc<System>> {
    FILES
        .into_iter()
        .filter_map(|name| read_file_snapshot(&dir.join(name), 16_000_000).ok())
        .flat_map(|data| parse(&data))
        .collect()
}

impl Body {
    fn valid(&self) -> bool {
        !self.name.is_empty()
            && self.name.len() < 160
            && (1e-13..1e10).contains(&self.radius)
            && (0.0..1e12).contains(&self.spin)
            && (!matches!(self.kind, Kind::Pulsar | Kind::Magnetar) || self.spin > 0.)
            && (self.kind != Kind::Shell || self.profile < 2025.)
            && (0.0..1e9).contains(&self.temp)
            && self.valid_appearance()
            && self.orbit.is_none_or(|[a, e, p, t, _, _, _]| {
                (0.0..1.).contains(&e)
                    && a.abs() < 1e7
                    && t.abs() < 1e10
                    && (1e-6..1e11).contains(&p)
            })
    }

    fn valid_appearance(&self) -> bool {
        let Some([family, reflectivity, clouds, lock]) = self.appearance else {
            return true;
        };
        self.kind == Kind::Planet
            && (0.0..=8.0).contains(&family)
            && family.fract() == 0.
            && [reflectivity, clouds, lock]
                .into_iter()
                .all(|v| (0.0..=1.0).contains(&v))
    }

    pub fn spin_phase(&self, day: f64) -> f32 {
        if self.spin <= 0. {
            return 0.;
        }
        ((day * 86400.).rem_euclid(self.spin) / self.spin) as f32
    }

    pub fn radius_at(&self, day: f64) -> f32 {
        if self.kind != Kind::Shell {
            return self.radius;
        }
        let age = 2000. + day / 365.25 - self.profile as f64;
        self.radius * (age / (2025. - self.profile as f64)).max(0.).powf(0.74) as f32
    }
}

impl System {
    fn valid(&self) -> bool {
        let [ra, dec, pc] = self.location;
        (0.0..=360.).contains(&ra)
            && dec.abs() <= 90.
            && (0.01..1e9).contains(&pc)
            && !self.name.is_empty()
            && (1..=MAX_BODIES).contains(&self.bodies.len())
            && self.bodies.iter().all(Body::valid)
    }

    pub fn basis(&self) -> [[f64; 3]; 3] {
        let (s, c) = self.location[0].to_radians().sin_cos();
        let (u, v) = self.location[1].to_radians().sin_cos();
        [[-c * u, -s * u, v], [-s, c, 0.], [c * v, s * v, u]]
    }

    pub fn inertial(&self, [n, e, r]: [f64; 3]) -> [f64; 3] {
        let [north, east, ray] = self.basis();
        std::array::from_fn(|k| n * north[k] + e * east[k] + r * ray[k])
    }

    pub fn position(&self, i: usize, day: f64) -> [f64; 3] {
        let Some([axis, e, period, epoch, inc, node, w]) = self.bodies[i].orbit else {
            return [0.; 3];
        };
        let mean = (day - epoch).rem_euclid(period) * std::f64::consts::TAU / period;
        let (s, c) = eccentric_anomaly(mean, e).sin_cos();
        self.inertial(orbital_position(
            axis * (c - e),
            axis * (1. - e * e).sqrt() * s,
            inc,
            node,
            w,
        ))
    }

    pub fn extent(&self) -> f32 {
        self.bodies
            .iter()
            .map(|b| b.radius + b.orbit.map_or(0., |o| (o[0].abs() * (1. + o[1])) as f32))
            .fold(0., f32::max)
    }

    pub fn target(self: &Arc<Self>, member: Option<usize>) -> Star {
        let member = member.or_else(|| (self.bodies.len() == 1).then_some(0));
        let body = member.map(|i| &self.bodies[i]);
        Star {
            stellar: Some(Focus {
                system: self.clone(),
                member,
            }),
            binary: None,
            id: self.id + member.map_or(0, |i| i as u32 + 1),
            gaia_id: None,
            gaia_spectrum: false,
            gaia_color: None,
            parallax_mas: None,
            direction: self.basis()[2].map(|v| v as f32),
            name: body.map_or(&self.name, |b| &b.name).as_str().into(),
            hip: None,
            hr: None,
            magnitude: 0.,
            color_index: None,
            luminosity_solar: None,
            spectral_type: self.category.as_str().into(),
            distance_parsecs: Some(self.location[2] as f32),
            proper_motion_mas_yr: [None; 2],
        }
    }
}

#[derive(Clone, Debug)]
pub struct Focus {
    pub system: Arc<System>,
    pub member: Option<usize>,
}

impl Focus {
    pub fn body(&self) -> Option<&Body> {
        self.member.map(|i| &self.system.bodies[i])
    }

    pub fn range_pc(&self) -> f32 {
        let au = match self.body() {
            None => self.system.extent() * 2.35,
            Some(b) => {
                b.radius
                    * match b.kind {
                        Kind::BlackHole | Kind::Jet | Kind::Dark => 24.,
                        Kind::Pulsar | Kind::Magnetar | Kind::Accretor => 12.,
                        Kind::Nursery | Kind::Shell => 2.55,
                        Kind::Star | Kind::Planet => 6.5,
                        _ => 7.5,
                    }
            }
        };
        au / AU_PER_PC as f32
    }

    pub fn rays(&self, day: f64, offset: [f32; 3]) -> Vec<[f32; 3]> {
        let pivot = self
            .member
            .map_or([0.; 3], |i| self.system.position(i, day));
        (0..self.system.bodies.len())
            .map(|i| {
                let p = self.system.position(i, day);
                std::array::from_fn(|k| offset[k] + (p[k] - pivot[k]) as f32)
            })
            .collect()
    }
}

#[derive(Clone, Debug)]
pub struct Scene {
    pub focus: Focus,
    pub center: [f32; 3],
    pub rays: Vec<[f32; 3]>,
    pub day: f64,
    pub phase: Option<f32>,
}

impl Scene {
    pub fn new(focus: &Focus, day: f64, offset: [f32; 3], phase: Option<f32>) -> Self {
        let pivot = focus
            .member
            .map_or([0.; 3], |i| focus.system.position(i, day));
        Self {
            focus: focus.clone(),
            day,
            phase,
            center: std::array::from_fn(|i| offset[i] - pivot[i] as f32),
            rays: focus.rays(day, offset),
        }
    }

    pub fn range(&self, i: usize) -> f32 {
        let [x, y, z] = self.rays[i];
        x.hypot(y).hypot(z).max(1e-15)
    }
    pub fn angular(&self, i: usize) -> f32 {
        self.focus.system.bodies[i].radius_at(self.day) / self.range(i)
    }
    pub fn nearest(&self) -> Vec<usize> {
        let mut order: Vec<_> = (0..self.rays.len()).collect();
        order.sort_by(|&i, &j| {
            self.range(i).total_cmp(&self.range(j)).then_with(|| {
                // Keep the central protostar visible at the origin of its disk.
                let volume = |k: usize| self.focus.system.bodies[k].kind == Kind::Nursery;
                volume(i).cmp(&volume(j))
            })
        });
        order
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_featured_scene_has_valid_scale_and_reversible_elements() {
        assert_eq!(FEATURED.len(), 19);
        for system in FEATURED.iter() {
            assert!(system.extent() > 0.);
            for (i, b) in system.bodies.iter().enumerate() {
                if let Some([a, e, p, epoch, ..]) = b.orbit {
                    for t in [epoch, epoch - p, epoch + p] {
                        let [x, y, z] = system.position(i, t);
                        assert!(
                            (x.hypot(y).hypot(z) - a.abs() * (1. - e)).abs() < 1e-6,
                            "{}",
                            b.name
                        );
                    }
                }
            }
        }
    }
    #[test]
    fn local_offsets_survive_orbital_and_interstellar_scale_changes() {
        for system in FEATURED.iter() {
            for i in 0..system.bodies.len() {
                let target = system.target(Some(i));
                let focus = target.stellar.unwrap();
                let offset = [0., 0., focus.range_pc() * AU_PER_PC as f32];
                for day in [-10000., 0., 10000.] {
                    let scene = Scene::new(&focus, day, offset, None);
                    assert_eq!(scene.rays[i], offset);
                    assert!(scene.angular(i).is_finite());
                }
            }
        }
    }

    #[test]
    fn expansion_is_causal_and_malformed_orbits_are_rejected() {
        let mut b: Body =
            serde_json::from_str(r#"{"name":"shell","kind":"Shell","radius":12,"profile":1987}"#)
                .unwrap();
        assert_eq!(b.radius_at(-20. * 365.25), 0.);
        assert!(b.radius_at(0.) > 0.);
        assert_eq!(b.radius_at(25. * 365.25), 12.);
        b.orbit = Some([0.; 7]);
        assert!(!b.valid());
    }

    #[test]
    fn planet_appearance_is_optional_and_validated() {
        let mut body: Body =
            serde_json::from_str(r#"{"name":"Planet b","kind":"Planet","radius":0.00004}"#)
                .unwrap();
        assert!(body.appearance.is_none());
        assert!(body.valid());
        body.appearance = Some([8., 0.1, 0.8, 1.]);
        assert!(body.valid());
        for appearance in [[-1., 0.1, 0.8, 1.], [2.4, 0.1, 0.8, 1.], [1., 0.1, 1.8, 1.]] {
            body.appearance = Some(appearance);
            assert!(!body.valid());
        }
        body.appearance = Some([1., 0.1, 0.8, 1.]);
        body.kind = Kind::Star;
        assert!(!body.valid());
    }
}
