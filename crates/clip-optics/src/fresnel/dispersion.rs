//! Visible-range optical constants in the n + iκ convention. Keep each
//! editable prescription and its validated samples together. Project files
//! store only the source, and all worker threads share the samples.
use crate::{C, formula::Scope};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::sync::Arc;

pub const MAX_TABLE_BYTES: usize = 24 * 1024;
pub const MAX_ROWS: usize = 1024;

/// Room-temperature data, Johnson and Christy, Phys. Rev. B 6, 4370 (1972),
/// DOI 10.1103/PhysRevB.6.4370. CC0 refractiveindex.info database, files
/// main/{Ag,Au,Cu}/nk/Johnson.yml. Wavelengths converted from μm to nm,
/// retaining the two outside samples bracketing the visible range.
pub const NOBLE_METALS: [(&str, &str); 3] = [
    ("Gold", include_str!("dispersion/au.tsv")),
    ("Silver", include_str!("dispersion/ag.tsv")),
    ("Copper", include_str!("dispersion/cu.tsv")),
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    Formula { n: String, k: String },
    Table(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Medium {
    Dielectric,
    Opaque,
    Film,
}

#[derive(Debug)]
struct Data {
    source: Source,
    samples: Vec<(f64, C)>,
}

#[derive(Clone, Debug)]
pub struct Curve(Arc<Data>);

impl PartialEq for Curve {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.source() == other.source()
    }
}

impl Serialize for Curve {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.source().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Curve {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::new(Source::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

impl Curve {
    /// Sample formulas at one-nanometer intervals once, before tracing.
    /// Tabulated inputs retain their original nonuniform spacing.
    pub fn new(source: Source) -> Result<Self, String> {
        let samples = match &source {
            Source::Formula { n, k } => {
                let n = Scope::Spectrum.cached(n).map_err(|e| format!("n · {e}"))?;
                let k = Scope::Spectrum.cached(k).map_err(|e| format!("κ · {e}"))?;
                (380..=780)
                    .map(|i| {
                        let nm = i as f64;
                        (nm, C::new(n.at(0., 0., nm), k.at(0., 0., nm)))
                    })
                    .collect()
            }
            Source::Table(text) => table(text)?,
        };
        for &(nm, z) in &samples {
            if !(0.01..=10.).contains(&z.re) || !(0.0..=20.).contains(&z.im) {
                return Err(format!(
                    "At {nm} nm use n from 0.01 to 10 and κ from 0 to 20."
                ));
            }
        }
        Ok(Self(Arc::new(Data { source, samples })))
    }

    pub fn source(&self) -> &Source {
        &self.0.source
    }

    pub fn range_nm(&self) -> [f64; 2] {
        let rows = &self.0.samples;
        [rows[0].0, rows[rows.len() - 1].0]
    }

    /// Bounds of the real index across the full data, including endpoints
    /// outside the visible interval. Linear interpolation stays inside them.
    pub fn n_bounds(&self) -> [f64; 2] {
        self.0
            .samples
            .iter()
            .fold([f64::INFINITY, 0.0], |[lo, hi], (_, z)| {
                [lo.min(z.re), hi.max(z.re)]
            })
    }

    /// Linear interpolation is passive at every intermediate wavelength.
    /// Hold the nearest endpoint outside the measured range.
    pub fn at(&self, nm: f64) -> C {
        let rows = &self.0.samples;
        let i = rows.partition_point(|&(wave, _)| wave < nm);
        if i == 0 {
            return rows[0].1;
        }
        let (a, left) = rows[i - 1];
        let Some(&(b, right)) = rows.get(i) else {
            return left;
        };
        if nm == b {
            return right;
        }
        let f = (nm - a) / (b - a);
        left * (1. - f) + right * f
    }

    /// Bulk losses use real-index ray directions, valid for small κ.
    /// A semi-infinite conductor must have a decaying transmitted field.
    pub fn check(&self, medium: Medium) -> Result<(), String> {
        for &(nm, z) in &self.0.samples {
            match medium {
                Medium::Opaque if z.im <= 0. => {
                    return Err(format!("At {nm} nm a metal backing needs κ above zero."));
                }
                Medium::Dielectric if !(1.001..=5.).contains(&z.re) || z.im > 0.001 => {
                    return Err(format!(
                        "At {nm} nm use glass n from 1.001 to 5 and κ up to 0.001. Use a film or conductor for stronger absorption."
                    ));
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Intensity left after traveling distance_mm through the bulk,
    /// excluding both boundary reflections.
    pub fn transmission(&self, nm: f64, distance_mm: f64) -> f64 {
        (-4. * std::f64::consts::PI * self.at(nm).im * distance_mm * 1e6 / nm).exp()
    }
}

#[derive(Default)]
struct Columns(Option<usize>);

impl Columns {
    fn read(&mut self, line: &str, number: usize) -> Result<Option<(f64, C)>, String> {
        let fields: Vec<_> = if line.contains(',') {
            line.split(',').map(str::trim).collect()
        } else if line.contains('\t') {
            line.split('\t').map(str::trim).collect()
        } else {
            line.split_whitespace().collect()
        };
        let count = fields.len();
        if self.0.is_none() {
            self.0 = Some(count);
            let names = fields.join(" ").to_lowercase();
            if matches!(names.as_str(), "nm n" | "nm n k" | "nm n κ") {
                return Ok(None);
            }
        }
        if self.0 != Some(count) {
            return Err(format!("Column count changes on row {number}."));
        }
        let read = |s: &str| {
            s.parse::<f64>()
                .map_err(|_| format!("Row {number} needs numeric nm, n and optional κ."))
        };
        let pair = match fields.as_slice() {
            [nm, n] => (read(nm)?, C::from(read(n)?)),
            [nm, n, k] => (read(nm)?, C::new(read(n)?, read(k)?)),
            _ => return Err(format!("Row {number} needs two or three columns.")),
        };
        Ok(Some(pair))
    }
}

fn table(text: &str) -> Result<Vec<(f64, C)>, String> {
    if text.len() > MAX_TABLE_BYTES {
        return Err("Table exceeds 24 KiB.".into());
    }
    let mut rows = Vec::new();
    let mut columns = Columns::default();
    let mut last = 0.;
    for (i, line) in text.lines().enumerate() {
        let line = line.split_once('#').map_or(line, |v| v.0).trim();
        if line.is_empty() {
            continue;
        }
        let Some((nm, z)) = columns.read(line, i + 1)? else {
            continue;
        };
        if rows.len() == MAX_ROWS {
            return Err(format!("Use at most {MAX_ROWS} samples."));
        }
        if !nm.is_finite() || nm <= last {
            return Err(format!(
                "Row {} needs an increasing, positive wavelength in nm.",
                i + 1
            ));
        }
        last = nm;
        rows.push((nm, z));
    }
    if rows.len() < 2 {
        return Err("Enter two or more optical samples.".into());
    }
    if rows[0].0 > 780. || last < 380. {
        return Err("Include visible wavelengths in nm (380–780).".into());
    }
    Ok(rows)
}

#[cfg(test)]
mod tests;
