//! Optional, offline stellar parameters and 380–780 nm reference spectra.
use super::catalog::Star;
use little_clip_core::file_source::read_file_snapshot;
use serde::Deserialize;
use std::{collections::BTreeMap, path::Path};

#[derive(Default)]
pub struct Library {
    records: Vec<u8>,
    pub periodic: BTreeMap<u32, LightCurve>,
    reference: Reference,
}

#[derive(Default, Deserialize)]
struct Reference {
    measured: BTreeMap<u32, Vec<u8>>,
    templates: BTreeMap<String, Vec<u8>>,
    borders: Vec<(f64, f64, f64, String)>,
}

#[derive(Default)]
pub struct Properties<'a> {
    pub temperature: Option<f32>,
    pub mass: Option<f32>,
    pub radius: Option<f32>,
    pub luminosity: Option<f32>,
    pub age_gyr: Option<f32>,
    pub variable: &'a str,
    pub source: &'static str,
}

/// Hipparcos passband ephemeris, in days relative to J2000.
/// Only the extrema and timing are measured. The waveform is illustrative.
#[derive(Clone, Copy, Debug)]
pub struct LightCurve {
    pub days: f64,
    pub zero: f64,
    pub bright: f32,
    pub faint: f32,
    pub eclipsing: bool,
    pub pulsating: bool,
}

pub fn periodic_records(bytes: &[u8]) -> BTreeMap<u32, LightCurve> {
    type Row = (f64, f64, f32, f32, String);
    serde_json::from_slice::<BTreeMap<u32, Row>>(bytes)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(id, (days, zero, bright, faint, kind))| {
            if !(0.001..=1e5).contains(&days)
                || !zero.is_finite()
                || !(0.0..=20.).contains(&(faint - bright))
            {
                return None;
            }
            Some((
                id,
                LightCurve {
                    days,
                    zero,
                    bright,
                    faint,
                    eclipsing: kind.starts_with('E'),
                    pulsating: kind.starts_with("DCEP")
                        || kind.starts_with("RR")
                        || kind == "M"
                        || kind.starts_with("DSCT"),
                },
            ))
        })
        .collect()
}

impl LightCurve {
    pub fn magnitude(self, day: f64) -> f32 {
        let phase = ((day - self.zero) / self.days).rem_euclid(1.) as f32;
        let dim = if self.eclipsing {
            let eclipse = |d: f32| (-0.5 * (d / 0.042).powi(2)).exp();
            eclipse(phase.min(1. - phase)) + 0.23 * eclipse(phase - 0.5)
        } else {
            0.5 - 0.5 * (std::f32::consts::TAU * phase).cos()
        };
        self.bright + (self.faint - self.bright) * dim
    }
}

const RECORD: usize = 32;

pub(super) fn unpack(dir: &Path, file: &str, limit: usize) -> Option<Vec<u8>> {
    let data = read_file_snapshot(&dir.join(file), limit).ok()?;
    zstd::bulk::decompress(&data, limit).ok()
}

impl Library {
    pub(super) fn load(dir: &Path) -> Self {
        let records = unpack(dir, "hip-properties-v1.zst", 130_000 * RECORD)
            .filter(|bytes| bytes.len() % RECORD == 0)
            .unwrap_or_default();
        let reference = unpack(dir, "stellar-reference-v1.zst", 512 * 1024)
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        let periodic = read_file_snapshot(&dir.join("periodic-v1.json"), 512 * 1024)
            .map(|bytes| periodic_records(&bytes))
            .unwrap_or_default();
        Self {
            records,
            reference,
            periodic,
        }
    }

    fn record(&self, hip: u32) -> Option<Properties<'_>> {
        let rows = self.records.as_chunks::<RECORD>().0;
        let index = rows
            .binary_search_by_key(&hip, |row| u32::from_le_bytes(row[..4].try_into().unwrap()))
            .ok()?;
        let row = &rows[index];
        let field = |offset: usize| {
            let value = f32::from_le_bytes(row[offset..offset + 4].try_into().unwrap());
            (value.is_finite() && value > 0.).then_some(value)
        };
        Some(Properties {
            temperature: field(4),
            mass: field(8),
            radius: field(12),
            luminosity: field(16),
            age_gyr: field(20),
            variable: std::str::from_utf8(&row[25..]).ok()?.trim_end_matches('\0'),
            source: match row[24] {
                1 => "Gaia DR3 · FLAME",
                2 => "McDonald et al. (2012)",
                _ => "",
            },
        })
    }

    pub fn properties(&self, star: &Star) -> Properties<'_> {
        if let Some(focus) = star.binary
            && let Some(c) = focus.component()
        {
            return Properties {
                temperature: Some(c.temperature),
                mass: Some(c.mass),
                radius: Some(c.radius),
                luminosity: Some(c.luminosity()),
                source: focus.pair.source,
                ..Default::default()
            };
        }
        let mut p = star
            .hip
            .and_then(|hip| self.record(hip))
            .unwrap_or_default();
        // The brightest targets are frequently outside the Gaia parameter sample.
        match star.hip {
            Some(91262) => {
                // Volume-equivalent radius of the oblate CHARA model.
                p = Properties {
                    temperature: Some(9360.),
                    mass: Some(2.15),
                    radius: Some(2.62),
                    luminosity: Some(47.2),
                    age_gyr: Some(0.70),
                    source: "Monnier et al. (2012)",
                    ..p
                };
            }
            Some(32349) => {
                p = Properties {
                    temperature: Some(9845.),
                    mass: Some(2.063),
                    radius: Some(1.713),
                    luminosity: Some(24.7),
                    age_gyr: Some(0.228),
                    source: "Davis et al. · Bond et al.",
                    ..p
                };
            }
            Some(3419) => {
                p.mass = Some(3.5);
                p.source = "Tsvetkova et al. (2013) · HYG";
            }
            Some(11767) => {
                p.mass = Some(5.13);
                p.source = "Evans et al. (2024) · McDonald et al.";
            }
            Some(27989) => {
                p.radius = Some(764.);
                p.source = "Joyce et al. (2020) · McDonald et al.";
            }
            _ => {}
        }
        p.temperature = p.temperature.or_else(|| star.estimated_temperature());
        p.luminosity = p.luminosity.or_else(|| star.display_luminosity());
        p.radius = p
            .radius
            .or_else(|| Some(p.luminosity?.sqrt() * (5772. / p.temperature?).powi(2)));
        p
    }

    // Roman's IAU boundaries use the B1875 equator and equinox.
    pub fn constellation(&self, direction: [f32; 3]) -> Option<&str> {
        let rotation = erfa::prenut::precession_matrix_06(2_405_889.0, 0.258550475);
        let [x, y, z] =
            erfa::vectors_and_matrices::mat_mul_pvec(rotation, direction.map(f64::from));
        let ra = y.atan2(x).to_degrees().rem_euclid(360.) / 15.;
        let dec = z.atan2(x.hypot(y)).to_degrees();
        self.reference
            .borders
            .iter()
            .find(|(lo, hi, south, _)| *lo <= ra && ra < *hi && dec >= *south)
            .map(|row| row.3.as_str())
    }

    pub fn spectrum(&self, star: Option<&Star>) -> Option<(String, &[u8])> {
        let hip = star.map_or(Some(0), |s| s.hip);
        if let Some(data) = hip.and_then(|id| self.reference.measured.get(&id)) {
            return Some(("CALSPEC reference".into(), data));
        }
        let kind = &star?.spectral_type;
        let (class, subtype, group) = spectral_key(kind)?;
        let (name, data) = self
            .reference
            .templates
            .iter()
            .filter_map(|(name, data)| {
                let (c, n, g) = spectral_key(name)?;
                (class == c && group == g).then_some((name, data, n.abs_diff(subtype)))
            })
            .min_by_key(|entry| entry.2)
            .map(|(name, data, _)| (name, data))?;
        Some((format!("Pickles {name} template"), data))
    }
}

fn spectral_key(kind: &str) -> Option<(u8, u8, u8)> {
    let mut chars = kind.bytes();
    let class = chars.next()?;
    let n = chars.next()?.checked_sub(b'0')?;
    let group = if kind.contains("III") {
        3
    } else if kind.contains("IV") || kind.contains('V') {
        5
    } else if kind.contains('I') {
        1
    } else {
        5
    };
    (n <= 9).then_some((class, n, group))
}

#[cfg(test)]
#[test]
fn light_curve_extrema_and_reverse_time() {
    let curves = periodic_records(
        br#"{"1":[3.0,1.0,2.0,4.0,"M"],"2":[2.0,0.0,2.0,3.0,"EA/SD"],"3":[0,0,0,1,"M"]}"#,
    );
    assert_eq!(curves.len(), 2);
    assert_eq!(curves[&1].magnitude(-2.), 2.);
    assert_eq!(curves[&1].magnitude(2.5), 4.);
    assert_eq!(curves[&2].magnitude(0.), 3.);
    assert!(curves[&2].magnitude(0.5) < 2.01);
}

/// Display parameters for a resolved surface. Magnetic cycles modulate active
/// regions, independently of the integrated photometric modulation.
pub fn surface(hip: Option<u32>, radius: f32, temperature: f32, day: f64) -> [f32; 4] {
    // X-ray cycle periods constrain recurrence, not optical amplitude or phase.
    let cycle = activity_period(hip);
    let activity = cycle.map_or(0.65, |years| {
        0.56 + 0.44 * (std::f64::consts::TAU * day / (365.25 * years)).cos() as f32
    });
    [radius, temperature, activity, 1.]
}

pub fn activity_period(hip: Option<u32>) -> Option<f64> {
    match hip {
        Some(71681) => Some(8.2), // Ayres (2014)
        Some(70890) => Some(7.),  // Wargelin et al. (2017)
        Some(104214) => Some(7.3),
        Some(104217) => Some(11.7),
        _ => None,
    }
}

pub fn rotation(hip: Option<u32>, day: f64) -> f32 {
    let period = match hip {
        Some(91262) => 0.678,
        Some(71683) => 28.,
        Some(71681) => 36.,
        Some(70890) => 83.,
        Some(104214 | 104217) => 35.,
        Some(91768) => 103.1,
        Some(91772) => 105.1,
        _ => 25.1,
    };
    ((day / period).rem_euclid(1.) * std::f64::consts::TAU) as f32
}

#[cfg(test)]
#[test]
fn activity_changes_with_the_timeline_but_unknown_cycles_stay_constant() {
    let strength = |hip, day| surface(Some(hip), 1., 5000., day)[2];
    for id in [71681, 70890, 104214, 104217] {
        let period = activity_period(Some(id)).unwrap() * 365.25;
        assert!(strength(id, 0.) > strength(id, period / 2.) + 0.7);
        assert_eq!(strength(id, 0.), strength(id, -period));
    }
    assert_eq!(strength(32349, 0.), strength(32349, 700.));
}
