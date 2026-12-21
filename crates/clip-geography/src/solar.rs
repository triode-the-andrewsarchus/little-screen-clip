mod rotation;
pub use rotation::{SurfaceAxes, giant_meridians};
pub mod missions;
pub mod small_bodies;

use chrono::{DateTime, Utc};
use serde::Deserialize;
use std::{f64::consts::TAU, sync::OnceLock};

pub type Id = i32;
pub use little_clip_core::geography::AU_KM;
pub const SUN: Id = 10;
pub const EARTH: Id = 399;
pub const MOON: Id = 301;

// Eastward degrees per Earth day, in order from Jupiter to Neptune.
// IAU System III rates, with the Lamy et al. (2025) Uranus period.
pub const GIANT_SPIN: [f64; 4] = [870.536, 810.7939024, -8640.0 / 17.247864, 536.3128492];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Star,
    Planet,
    DwarfPlanet,
    Moon,
}

#[derive(Deserialize)]
pub struct Body {
    pub id: Id,
    pub name: &'static str,
    pub parent: Option<Id>,
    /// Mean spherical radius in kilometers where one is available.
    pub radius: Option<f64>,
    /// IAU triaxial radii (NAIF pck00011). Haumea follows Ortiz et al. 2017.
    /// Pluto's smaller moons use New Horizons (doi:10.3847/PSJ/acde77).
    pub semiaxes_km: Option<[f64; 3]>,
    pub orbit: Option<Orbit>,
    #[serde(default)]
    pub dwarf_candidate: bool,
    frame_pole: Option<[f64; 2]>,
}

#[derive(Clone, Copy, Deserialize)]
pub struct Orbit(
    pub f64, // Semi-major axis (AU around the Sun, km around a parent).
    pub f64, // Eccentricity.
    f64,     // Inclination.
    f64,     // Longitude of the ascending node.
    f64,     // Argument of periapsis.
    f64,     // Mean anomaly at epoch.
    pub f64, // Period in days.
    pub f64, // Epoch, days since J2000.
);

impl Body {
    pub fn axis_ratios(&self) -> [f64; 3] {
        self.semiaxes_km
            .zip(self.radius)
            .map_or([1.; 3], |(axes, r)| axes.map(|a| a / r))
    }

    pub fn kind(&self) -> Kind {
        match self.parent {
            None => Kind::Star,
            Some(SUN) if matches!(self.id, 199 | 299 | 399 | 499 | 599 | 699 | 799 | 899) => {
                Kind::Planet
            }
            Some(SUN) => Kind::DwarfPlanet,
            Some(_) => Kind::Moon,
        }
    }

    /// Numbered minor planets have a 2,000,000 offset in this catalog.
    pub fn minor_planet_number(&self) -> Option<Id> {
        match self.id {
            999 => Some(134_340), // Pluto also has a major-body identifier.
            id if id > 2_000_000 => Some(id - 2_000_000),
            _ => None,
        }
    }

    pub fn semimajor(&self) -> f64 {
        self.orbit.map_or(0.0, |orbit| orbit.0)
    }

    pub fn orbit_days(&self) -> Option<f64> {
        self.orbit.map(|orbit| orbit.6)
    }

    pub fn orbit_point(&self, anomaly: f64) -> [f64; 3] {
        let Some(Orbit(a, e, inclination, node, apsis, ..)) = self.orbit else {
            return [0.0; 3];
        };
        let (sin, cos) = anomaly.sin_cos();
        let (x, y) = (a * (cos - e), a * (1.0 - e * e).sqrt() * sin);
        let [x, y, z] = orbital_position(x, y, inclination, node, apsis);
        let Some([ra, dec]) = self.frame_pole else {
            return [x, y, z];
        };
        // The catalog gives pole coordinates in ICRF for Laplace-frame orbits.
        // Rotate from that plane and then from equatorial to ecliptic coordinates.
        SurfaceAxes::equator(ra, dec).to_space([x, y, z])
    }

    pub fn at(&self, days: f64) -> [f64; 3] {
        let Some(Orbit(_, e, _, _, _, mean, period, epoch)) = self.orbit else {
            return [0.0; 3];
        };
        let mean =
            (mean.to_radians() + (days - epoch).rem_euclid(period) * TAU / period).rem_euclid(TAU);
        self.orbit_point(eccentric_anomaly(mean, e))
    }
}

pub(crate) fn eccentric_anomaly(mean: f64, e: f64) -> f64 {
    let mut anomaly = mean;
    for _ in 0..8 {
        anomaly -= (anomaly - e * anomaly.sin() - mean) / (1.0 - e * anomaly.cos());
    }
    anomaly
}

pub(crate) fn orbital_position(
    x: f64,
    y: f64,
    inclination: f64,
    node: f64,
    apsis: f64,
) -> [f64; 3] {
    let (sw, cw) = apsis.to_radians().sin_cos();
    let (si, ci) = inclination.to_radians().sin_cos();
    let (sn, cn) = node.to_radians().sin_cos();
    let (u, v) = (cw * x - sw * y, sw * x + cw * y);
    [cn * u - sn * ci * v, sn * u + cn * ci * v, si * v]
}

/// Mean solar days in Earth hours. Gas-giant values use the conventional rotation period.
pub fn mean_day_hours(target: &Body) -> Option<f64> {
    // NASA planetary fact sheets and dwarf-planet fact pages.
    // https://nssdc.gsfc.nasa.gov/planetary/factsheet/
    // https://science.nasa.gov/dwarf-planets/
    let hours = match target.id {
        SUN => 25.1 * 24.0,
        199 => 4222.6,
        299 => 2802.0,
        EARTH => 24.0,
        MOON => 708.7,
        499 => 24.6597,
        599 | 699 | 799 | 899 => 8640.0 / GIANT_SPIN[((target.id - 599) / 100) as usize].abs(),
        999 => 153.3,
        2_000_001 => 9.075,
        2_136_108 => 3.91534, // Ortiz et al., doi:10.1038/nature24051
        2_136_472 => 22.5,
        2_136_199 => 15.786 * 24.0, // Bernstein et al., doi:10.3847/PSJ/acdd5f
        // Candidate spins are light-curve estimates. Orcus in particular has
        // several proposed periods (arXiv:1010.6187).
        2_090_482 => 10.47,
        2_050_000 => 17.6788,
        2_225_088 => 44.81,
        2_090_377 => 10.273,
        // Known synchronous moons. Combine the spin and the parent's solar year;
        // Triton's retrograde motion makes its solar day slightly shorter.
        401
        | 402
        | 501..=505
        | 514..=516
        | 601..=606
        | 608
        | 610..=618
        | 701..=705
        | 801
        | 808
        | 901 => {
            let spin = target.orbit_days()?;
            let year = body(target.parent?)?.orbit_days()?;
            let solar_rate = if target.id == 801 { -1.0 } else { 1.0 };
            24.0 / (spin.recip() - solar_rate / year)
        }
        _ => return None,
    };
    Some(hours)
}

pub fn scene_day(time: DateTime<Utc>) -> f64 {
    (time.timestamp_millis() as f64 * 0.001 - 946_728_000.0) / 86_400.0
}

pub fn clock(time: DateTime<Utc>, animation_seconds: f64) -> [f32; 2] {
    [
        scene_day(time) as f32,
        animation_seconds.rem_euclid(4096.0) as f32,
    ]
}

pub fn position_au(body: &Body, day: f64) -> [f64; 3] {
    let primary = body.parent.and_then(self::body).filter(|p| p.id != SUN);
    primary.map_or_else(
        || body.at(day),
        |p| {
            let center = p.at(day);
            let relative = body.at(day);
            std::array::from_fn(|i| center[i] + relative[i] / AU_KM)
        },
    )
}

pub fn sunlight(body: &Body, day: f64) -> ([f32; 3], f32) {
    let position = position_au(body, day);
    let distance = position.iter().map(|v| v * v).sum::<f64>().sqrt();
    if distance <= 0.0 {
        return ([0.811, 0.324, 0.487], 0.0);
    }
    let direction = position.map(|value| (-value / distance) as f32);
    // A compressed angular scale keeps the Sun recognizable beyond Jupiter.
    // It still shrinks monotonically with heliocentric distance.
    let radius = (0.068 / distance.powf(0.62)).min(0.22) as f32;
    (direction, radius)
}

pub fn bodies() -> &'static [Body] {
    // Published JPL mean elements and physical parameters, captured 2026-11-20.
    // https://ssd.jpl.nasa.gov/planets/approx_pos.html
    // https://ssd.jpl.nasa.gov/sats/elem/
    // https://ssd.jpl.nasa.gov/sats/phys_par/
    // Dwarf planet orbits from https://ssd.jpl.nasa.gov/tools/sbdb_lookup.html
    // Candidate orbits use the same SBDB elements as known-tnos.csv,
    // converted from q and time of perihelion to a and M at JD 2461200.5.
    // Size estimates: arXiv:2503.00874, 2304.09237, 1204.0899 and
    // https://english.nao.cas.cn/ne2015/News2015/202003/t20200304_230554.html
    // Additional dwarf satellites use the orbital estimates in arXiv:0903.4213,
    // arXiv:2009.13733 and doi:10.3847/2041-8205/825/1/L9.
    static CATALOG: OnceLock<Vec<Body>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        serde_json::from_str(include_str!("solar/catalog.json"))
            .expect("the bundled orbital catalog passed validation")
    })
}

pub fn body(id: Id) -> Option<&'static Body> {
    bodies().iter().find(|body| body.id == id)
}

pub fn satellites(id: Id) -> impl Iterator<Item = &'static Body> + Clone {
    bodies().iter().filter(move |body| body.parent == Some(id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn apparent_sun_shrinks_from_mercury_to_neptune() {
        let sizes = [199, 399, 599, 899].map(|id| sunlight(body(id).unwrap(), 9_600.0).1);
        assert!(sizes.windows(2).all(|pair| pair[0] > pair[1]));
        assert!(sizes[3] > 0.005);
    }

    #[test]
    fn bundled_catalog_has_valid_orbits_and_unique_targets() {
        let mut seen = HashSet::new();
        assert_eq!(satellites(SUN).count(), 17);
        assert!(satellites(599).count() >= 100);
        assert!(satellites(699).count() >= 290);
        for body_entry in bodies() {
            assert!(seen.insert(body_entry.id), "{}", body_entry.name);
            if let Some(parent) = body_entry.parent {
                assert!(body(parent).is_some());
                let orbit = body_entry.orbit.unwrap();
                assert!(orbit.0 > 0.0 && (0.0..1.0).contains(&orbit.1) && orbit.6 > 0.0);
                let position = body_entry.at(10_000.0);
                let distance = position.iter().map(|x| x * x).sum::<f64>().sqrt();
                assert!((distance / orbit.0 - 1.0).abs() <= orbit.1 + 1e-9);
                let repeated = body_entry.at(10_000.0 + orbit.6);
                assert!(
                    position
                        .iter()
                        .zip(repeated)
                        .all(|(a, b)| (a - b).abs() <= 1e-7 * orbit.0)
                );
            }
        }
    }
}
