//! Heliocentric ecliptic orbital elements. Dates in the cache are Julian dates
//! in TDB, and the overview evaluates them on the scene's approximate clock.
use super::orbital_position;
use little_clip_core::file_source::read_file_snapshot;
use serde::Deserialize;
use std::{f64::consts::TAU, path::Path};

pub const DIRECTORY: &str = "solar-catalogs-v1";
pub const J2000: f64 = 2_451_545.0;
// Solar GM in AU³/day², JPL DE440.
const SOLAR_GM: f64 = 0.000_295_912_208_284_12;
const MAX_CATALOG_BYTES: usize = 24 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
pub enum Population {
    MainBelt,
    JupiterTrojan,
    Classical,
    Resonant,
    Scattering,
    Detached,
    OtherTno,
    Comet,
}

impl Population {
    pub fn label(self) -> &'static str {
        match self {
            Self::MainBelt => "Main belt",
            Self::JupiterTrojan => "Jupiter Trojan",
            Self::Classical => "Classical Kuiper Belt",
            Self::Resonant => "Resonant Kuiper Belt",
            Self::Scattering => "Scattering population",
            Self::Detached => "Detached population",
            Self::OtherTno => "Trans-Neptunian object",
            Self::Comet => "Comet",
        }
    }
}

#[derive(Debug)]
pub struct SmallBody {
    pub designation: Box<str>,
    pub name: Box<str>,
    pub population: Population,
    pub source: Box<str>,
    pub diameter_km: Option<f64>,
    pub absolute_magnitude: Option<f64>,
    pub elements: Elements,
    pub resonance: Option<f64>,
    pub comet_photometry: [Option<f64>; 2],
}

impl SmallBody {
    pub fn modeled_activity(&self, solar_distance: f64) -> f32 {
        let [m1, k1] = self.comet_photometry;
        let amplitude = m1.map_or(0.6, |value| {
            10.0_f64.powf((8.0 - value) / 8.0).clamp(0.10, 2.0)
        });
        let exponent = k1.map_or(1.8, |value| (0.4 * value).clamp(1.2, 4.0));
        (amplitude * solar_distance.max(0.15).powf(-exponent)).min(1.0) as f32
    }

    pub fn at(&self, day: f64) -> [f64; 3] {
        let day = self.resonance.map_or(day, |ratio| {
            // The synthetic model fixes the resonant phase at its reference
            // epoch. Advance mean longitude at the nominal ratio to Neptune.
            let epoch = 2453157.5 - J2000;
            let a = self.elements.q / (1.0 - self.elements.e);
            let period = TAU * (a.powi(3) / SOLAR_GM).sqrt();
            let neptune_period = super::body(899)
                .and_then(super::Body::orbit_days)
                .unwrap_or(60_190.0);
            epoch + (day - epoch) * ratio * period / neptune_period
        });
        self.elements.at(day)
    }
}

#[derive(Debug, Deserialize)]
pub struct Elements {
    pub q: f64,
    pub e: f64,
    pub inclination: f64,
    pub node: f64,
    pub apsis: f64,
    pub perihelion_jd: f64,
}

impl Elements {
    pub fn at(&self, day: f64) -> [f64; 3] {
        let elapsed = day - (self.perihelion_jd - J2000);
        let (x, y) = self.in_plane(elapsed);
        orbital_position(x, y, self.inclination, self.node, self.apsis)
    }

    fn in_plane(&self, elapsed: f64) -> (f64, f64) {
        let (q, e) = (self.q, self.e);
        let alpha = (1.0 - e) / q;
        if e <= 0.95 {
            let a = alpha.recip();
            let frequency = (SOLAR_GM / a.powi(3)).sqrt();
            let mean = (elapsed * frequency + TAU * 0.5).rem_euclid(TAU) - TAU * 0.5;
            let mut anomaly = mean + 0.85 * e * mean.sin().signum();
            for _ in 0..10 {
                let (sine, cosine) = anomaly.sin_cos();
                let correction = (anomaly - e * sine - mean) / (1.0 - e * cosine);
                anomaly -= correction;
                if correction.abs() < 1e-12 {
                    break;
                }
            }
            let (sine, cosine) = anomaly.sin_cos();
            return (a * (cosine - e), a * (1.0 - e * e).sqrt() * sine);
        }

        // Universal anomaly measured from perihelion. Stumpff series avoid
        // subtractive cancellation at e≈1 and also cover the parabolic orbit.
        let signed_time = if alpha > 0.0 {
            let period = TAU / (SOLAR_GM * alpha.powi(3)).sqrt();
            (elapsed + period * 0.5).rem_euclid(period) - period * 0.5
        } else {
            elapsed
        };
        let target = SOLAR_GM.sqrt() * signed_time.abs();
        let travel = |chi: f64| {
            let (_, s) = stumpff(alpha * chi * chi);
            q * chi + e * chi.powi(3) * s
        };
        let mut lo = 0.0;
        let mut hi = (target / q).min((6.0 * target / e).cbrt()).max(1e-12);
        while travel(hi) < target {
            hi *= 2.0;
        }
        for _ in 0..54 {
            let middle = (lo + hi) * 0.5;
            if travel(middle) < target {
                lo = middle;
            } else {
                hi = middle;
            }
        }
        let chi = (lo + hi) * 0.5 * signed_time.signum();
        let (c, s) = stumpff(alpha * chi * chi);
        let x = q - chi * chi * c;
        // Equivalent to the Lagrange g coefficient after using Kepler's equation.
        let y = ((1.0 + e) / q).sqrt() * (q * chi + (e - 1.0) * chi.powi(3) * s);
        (x, y)
    }

    fn valid(&self) -> bool {
        (0.00001..=10_000.0).contains(&self.q)
            && (0.0..=100.0).contains(&self.e)
            && (0.0..=180.0).contains(&self.inclination)
            && self.node.is_finite()
            && self.apsis.is_finite()
            && (0.0..=5_000_000.0).contains(&self.perihelion_jd)
    }
}

fn stumpff(z: f64) -> (f64, f64) {
    if z.abs() < 0.01 {
        (
            0.5 - z * (1.0 / 24.0 - z * (1.0 / 720.0 - z / 40_320.0)),
            1.0 / 6.0 - z * (1.0 / 120.0 - z * (1.0 / 5040.0 - z / 362_880.0)),
        )
    } else if z > 0.0 {
        let root = z.sqrt();
        ((1.0 - root.cos()) / z, (root - root.sin()) / root.powi(3))
    } else {
        let root = (-z).sqrt();
        (
            (root.cosh() - 1.0) / -z,
            (root.sinh() - root) / root.powi(3),
        )
    }
}

#[derive(Deserialize)]
struct Record {
    designation: Box<str>,
    name: Box<str>,
    population: Population,
    source: Box<str>,
    diameter_km: Option<f64>,
    absolute_magnitude: Option<f64>,
    q: f64,
    e: f64,
    inclination: f64,
    node: f64,
    apsis: f64,
    perihelion_jd: f64,
    resonance: Option<f64>,
    #[serde(default)]
    m1: Option<f64>,
    #[serde(default)]
    k1: Option<f64>,
}

impl From<Record> for SmallBody {
    fn from(record: Record) -> Self {
        Self {
            designation: record.designation,
            name: record.name,
            population: record.population,
            source: record.source,
            diameter_km: record.diameter_km,
            absolute_magnitude: record.absolute_magnitude,
            resonance: record.resonance,
            comet_photometry: [record.m1, record.k1].map(|v| v.filter(|v| v.is_finite())),
            elements: Elements {
                q: record.q,
                e: record.e,
                inclination: record.inclination,
                node: record.node,
                apsis: record.apsis,
                perihelion_jd: record.perihelion_jd,
            },
        }
    }
}

pub fn load(root: &Path, file: &str) -> Result<Vec<SmallBody>, String> {
    let bytes = read_file_snapshot(&root.join(DIRECTORY).join(file), MAX_CATALOG_BYTES)?;
    csv::Reader::from_reader(bytes.as_slice())
        .deserialize::<Record>()
        .map(|entry| {
            let body: SmallBody = entry.map_err(|error| error.to_string())?.into();
            if body.elements.valid()
                && body
                    .resonance
                    .is_none_or(|ratio| (0.0..1.0).contains(&ratio) && body.elements.e < 1.0)
                && body
                    .diameter_km
                    .is_none_or(|value| value.is_finite() && value > 0.0)
                && body.absolute_magnitude.is_none_or(f64::is_finite)
            {
                Ok(body)
            } else {
                Err(format!(
                    "Invalid orbital or physical data for {}",
                    body.designation
                ))
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crosses_the_parabolic_limit_continuously() {
        let mut orbit = Elements {
            q: 0.8,
            e: 1.0,
            inclination: 0.0,
            node: 0.0,
            apsis: 0.0,
            perihelion_jd: J2000,
        };
        let reference = orbit.at(365.0);
        for e in [0.999_999_9, 1.0, 1.000_000_1] {
            orbit.e = e;
            let [x, y, z] = orbit.at(365.0);
            assert!((x - reference[0]).abs() < 5e-6);
            assert!((y - reference[1]).abs() < 5e-6);
            assert_eq!(z, 0.0);
            let [before_x, before_y, _] = orbit.at(-365.0);
            assert!((before_x - x).abs() < 1e-9);
            assert!((before_y + y).abs() < 1e-9);
            assert!((orbit.at(0.0)[0] - 0.8).abs() < 1e-12);
        }
    }

    #[test]
    fn keeps_unbound_trajectories_open() {
        let orbit = Elements {
            q: 1.0,
            e: 1.6,
            inclination: 20.0,
            node: 30.0,
            apsis: 50.0,
            perihelion_jd: J2000,
        };
        let norm = |day| orbit.at(day).into_iter().map(|x| x * x).sum::<f64>().sqrt();
        assert!(norm(10_000.0) > norm(1000.0) * 5.0);
    }
}
