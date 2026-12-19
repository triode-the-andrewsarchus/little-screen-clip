//! Reconstruct the selected raw fit from the original calibrated readings.
//! The virtual analyzer sees the processed source. Its uncertainty band
//! describes the fit before projection and optional suppression.
use super::*;
use clip_optics::polarimetry::{Analyzer, Covariance, Estimate, LUMA};

pub(super) struct Observation {
    pub angle: f64,
    pub measured: f64,
    pub predicted: f64,
    pub plain: Option<f64>,
    pub retarder: bool,
    pub clipped: bool,
    pub excluded: u8,
}

pub(super) struct Measurement {
    pub raw: [f64; 4],
    pub rows: Vec<Observation>,
    pub covariance: Option<Covariance>,
    pub chi2: [Option<f64>; 3],
}

struct Sample {
    sensor: solve::Readings,
    fits: [Estimate; 3],
    omitted: [u16; 3],
    weights: [f64; 3],
}

impl Sample {
    fn combine(&self, value: impl Fn(usize) -> f64) -> f64 {
        self.weights
            .iter()
            .enumerate()
            .map(|(i, &w)| w * value(i))
            .sum()
    }

    fn row(&self, k: usize, a: &Analyzer) -> Observation {
        let used = |i: usize| self.weights[i] > 0.;
        let retarder = (0..3).any(|i| used(i) && a.delay[i] != 0.);
        let clipped = (0..3).any(|i| used(i) && self.sensor.clipped[i] & (1 << k) != 0);
        let plain = (!retarder && a.leakage < 1. && !clipped).then(|| {
            self.combine(|i| {
                let normalized =
                    (self.sensor.channels[i][k] - a.black[i]) / (a.exposure * a.transmission);
                (normalized - a.leakage * self.fits[i].raw[0]) / (1. - a.leakage)
            })
        });
        Observation {
            angle: a.angle.rem_euclid(180.),
            measured: self.combine(|i| self.sensor.channels[i][k]),
            predicted: self.combine(|i| a.predict(i, self.fits[i].raw)),
            plain,
            retarder,
            clipped,
            excluded: (0..3)
                .filter(|&i| used(i) && self.omitted[i] & (1 << k) != 0)
                .fold(0u8, |bits, i| bits | 1 << i),
        }
    }
}

pub(super) fn readings(
    c: &Capture,
    map: &solve::Map,
    x: u32,
    y: u32,
    channel: Option<usize>,
) -> Option<Measurement> {
    let reg = map.registration.as_ref()?;
    if c.dirty || c.job.is_some() || !c.ready() || reg.poses.len() != c.options.count {
        return None;
    }
    let o = &c.options;
    let frames = c.shots[..o.count]
        .iter()
        .map(|shot| Some(shot.as_ref()?.frame(o.linear, reg.working == reg.original)))
        .collect::<Option<Vec<_>>>()?;
    let sensor = reg.record(&frames, x, y, o.white);
    let [r, g, b] = [0, 1, 2].map(|i| reg.estimate(&sensor, i, o).ok());
    let weights = channel.map_or(LUMA, |k| std::array::from_fn(|i| f64::from(i == k)));
    let solved = [r?, g?, b?];
    let sample = Sample {
        sensor,
        fits: solved.map(|s| s.estimate),
        omitted: solved.map(|s| s.omitted),
        weights,
    };
    let valid = (0..3).all(|i| weights[i] == 0. || !sample.fits[i].clipped);
    let covariance = if valid {
        let [r, g, b] = solved.map(|s| s.fit.covariance(o.noise));
        r.zip(g)
            .zip(b)
            .map(|((r, g), b)| Covariance::combine_rgb([r, g, b], weights))
    } else {
        None
    };
    Some(Measurement {
        raw: std::array::from_fn(|k| sample.combine(|c| sample.fits[c].raw[k])),
        rows: reg
            .calibration
            .instrument()
            .iter()
            .enumerate()
            .map(|(k, a)| sample.row(k, a))
            .collect(),
        covariance,
        chi2: sample
            .fits
            .map(|fit| if fit.clipped { None } else { fit.reduced_chi2 }),
    })
}

impl Measurement {
    pub fn predict(&self, deg: f64) -> f64 {
        let (s, c) = (2. * deg).to_radians().sin_cos();
        let [i, q, u, _] = self.raw;
        0.5 * (i + q * c + u * s)
    }

    pub fn band(&self) -> Vec<[f64; 2]> {
        let Some(cov) = self.covariance else {
            return Vec::new();
        };
        (0..=360)
            .map(|k| {
                let angle = k as f64 * 0.5;
                let value = self.predict(angle);
                let sigma = cov.analyzer(angle).unwrap_or(f64::NAN);
                [value - sigma, value + sigma]
            })
            .collect()
    }

    pub fn describe(&self, ui: &mut Ui, angle: f64) {
        let Some(cov) = self.covariance else {
            ui.weak(if self.rows.iter().any(|r| r.clipped) {
                "Clipped readings prevent a reliable noise estimate in this channel."
            } else {
                "Set Noise RMS to estimate fit uncertainty."
            });
            return;
        };
        if let Some(sigma) = cov.analyzer(angle) {
            ui.monospace(format!("Raw fit {:.6} ± {sigma:.6}", self.predict(angle)));
        }
        ui.collapsing("Fit uncertainty · 1σ", |ui| {
            ui.weak("Shading shows one standard deviation of the raw fit. The model assumes independent linear readings and RGB channels. Registration and calibration errors can be larger.");
            let [i,q,u,v] = cov.components();
            let p = cov.precision(self.raw);
            let entries = [
                ("I", i, ""), ("Q", q, ""), ("U", u, ""), ("V", v, ""),
                ("Linear fraction", p.linear, ""), ("Circular fraction", p.circular, ""),
                ("Degree", p.degree, ""), ("Orientation", p.azimuth_deg, "°"),
                ("Ellipticity", p.ellipticity_deg, "°"),
            ];
            egui::Grid::new("fit-precision").striped(true).show(ui, |ui| {
                for (label, value, units) in entries {
                    if let Some(sigma) = value {
                        ui.label(label);
                        ui.monospace(format!("± {sigma:.6}{units}"));
                        ui.end_row();
                    }
                }
            });
            if v.is_none() {
                ui.weak("Linear fit assumes V = 0. Circular uncertainty is unavailable.");
            }
            if p.azimuth_deg.is_none() {
                ui.weak("Too little resolved linear polarization to assign an axis error.");
            }
            if self.chi2.iter().any(Option::is_some) {
                let [r,g,b] = self.chi2.map(|x| x.map_or_else(|| "—".into(), |v| format!("{v:.2}")));
                ui.monospace(format!("Reduced χ² RGB  {r}  {g}  {b}"));
                ui.weak("Expect about 1 over many pixels for a calibrated noise model. Motion, incorrect settings and underestimated noise can all raise this value.");
            }
        });
    }
}
