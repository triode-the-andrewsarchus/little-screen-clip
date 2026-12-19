//! Calibrated linear and full-Stokes reconstruction for independent analyzer
//! exposures. The instrument matrix is inverted once per color channel.
//! The Jones convention is shared with [crate::field::jones].
pub mod capture;
pub mod motion;
mod uncertainty;
use nalgebra::DMatrix;
use serde::{Deserialize, Serialize};
pub use uncertainty::{Covariance, Precision};

pub const MAX_EXPOSURES: usize = 12;
/// Linear sRGB luminance weights for information from independent bands.
pub const LUMA: [f64; 3] = [0.2126, 0.7152, 0.0722];

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Analyzer {
    /// Linear analyzer azimuth (degrees from S toward P).
    pub angle: f64,
    /// Fast axis of a retarder placed before the analyzer.
    pub axis: f64,
    /// Calibrated slow-axis phase relative to the fast axis, RGB degrees.
    pub delay: [f64; 3],
    /// Relative exposure, including sensor gain.
    pub exposure: f64,
    /// Pass-axis intensity transmission.
    pub transmission: f64,
    /// Ratio of blocked to passed intensity (inverse extinction ratio).
    pub leakage: f64,
    /// Additive offset in linear, recorded units.
    pub black: [f64; 3],
    /// Relative standard deviation of independent linear RGB readings.
    /// Each fitted row is divided by its scale before the SVD.
    pub noise_scale: [f64; 3],
}
impl Default for Analyzer {
    fn default() -> Self {
        Self {
            angle: 0.,
            axis: 0.,
            delay: [0.; 3],
            exposure: 1.,
            transmission: 1.,
            leakage: 0.,
            black: [0.; 3],
            noise_scale: [1.; 3],
        }
    }
}
impl Analyzer {
    pub fn linear(angle: f64) -> Self {
        Self {
            angle,
            ..Default::default()
        }
    }

    pub fn valid(self) -> bool {
        self.angle.abs() <= 360.
            && self.axis.abs() <= 360.
            && self.delay.iter().all(|v| v.abs() <= 3600.)
            && (1e-6..=1e6).contains(&self.exposure)
            && (1e-6..=1.).contains(&self.transmission)
            && (0.0..=1.).contains(&self.leakage)
            && self.black.iter().all(|v| v.abs() <= 1e4)
            && self.noise_scale.iter().all(|v| (1e-3..=1e3).contains(v))
    }

    /// Maps incident [I,Q,U,V] to the recorded value before adding black.
    pub fn response(self, channel: usize) -> [f64; 4] {
        let (s, c) = (2. * self.axis).to_radians().sin_cos();
        let (b, a) = (2. * (self.angle - self.axis)).to_radians().sin_cos();
        let (sin, cos) = self.delay[channel].to_radians().sin_cos();
        let gain = 0.5 * self.exposure * self.transmission;
        let contrast = gain * (1. - self.leakage);
        [
            gain * (1. + self.leakage),
            contrast * (a * c - b * s * cos),
            contrast * (a * s + b * c * cos),
            -contrast * b * sin,
        ]
    }

    pub fn predict(self, channel: usize, stokes: [f64; 4]) -> f64 {
        self.black[channel] + dot(self.response(channel), stokes)
    }
}

fn dot(a: [f64; 4], b: [f64; 4]) -> f64 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}

/// One prepared solve for a single calibrated sensor channel.
#[derive(Clone, Debug)]
pub struct Fit {
    rows: Vec<[f64; 4]>,
    inverse: Vec<[f64; 4]>,
    black: Vec<f64>,
    scales: Vec<f64>,
    pub full: bool,
    /// Condition number of the whitened response matrix.
    pub condition: f64,
    /// Largest component standard deviation at unit reference noise.
    pub noise_gain: f64,
}
#[derive(Clone, Copy, Debug)]
pub struct Estimate {
    /// Unprojected least squares estimate, including any over-polarization.
    pub raw: [f64; 4],
    pub rms: f64,
    /// Relative residual in whitened sensor units.
    pub relative: f64,
    /// Sum of squared standardized residuals per redundant equation.
    pub reduced_chi2: Option<f64>,
    pub consistency: Option<f64>,
    pub confidence: f64,
    pub clipped: bool,
    pub dark: bool,
    pub nonphysical: bool,
}

impl Estimate {
    /// Bound DoP by one. Optional suppression is conservative and leaves I
    /// unchanged. Diagnostics always describe the original unconstrained fit.
    pub fn physical(self, protect: bool) -> [f64; 4] {
        let [i, q, u, v] = self.raw;
        let i = i.max(0.);
        let degree = q.hypot(u).hypot(v);
        let scale = (i / degree.max(1e-30)).min(1.) * if protect { self.confidence } else { 1. };
        [i, q * scale, u * scale, v * scale]
    }
}

impl Fit {
    pub fn prepare(measurements: &[Analyzer], channel: usize, full: bool) -> Result<Self, String> {
        let n = measurements.len();
        let dimensions = if full { 4 } else { 3 };
        if channel >= 3
            || !(dimensions..=MAX_EXPOSURES).contains(&n)
            || !measurements.iter().all(|m| m.valid())
        {
            return Err(format!(
                "Use {dimensions}–{MAX_EXPOSURES} calibrated exposures for this reconstruction."
            ));
        }
        let rows = measurements
            .iter()
            .map(|m| m.response(channel))
            .collect::<Vec<_>>();
        let scales: Vec<_> = measurements
            .iter()
            .map(|m| m.noise_scale[channel])
            .collect();
        let matrix = DMatrix::from_fn(n, dimensions, |i, j| rows[i][j] / scales[i]);
        let svd = matrix.svd(true, true);
        let top = svd.singular_values.max();
        let bottom = svd.singular_values.min();
        if bottom <= top * 1e-6 || !bottom.is_finite() {
            return Err(if full {"Full Stokes needs four independent responses. Add calibrated retarder measurements sensitive to circular polarization."}
              else {"Choose at least three independent analyzer responses. Repeated or opposite axes alone are insufficient."}.into());
        }
        let pinv = svd.pseudo_inverse(top * 1e-6).map_err(str::to_owned)?;
        let inverse = (0..n)
            .map(|j| {
                std::array::from_fn(|i| {
                    if i < dimensions {
                        pinv[(i, j)] / scales[j]
                    } else {
                        0.
                    }
                })
            })
            .collect();
        let noise_gain = pinv.row_iter().map(|r| r.norm()).fold(0., f64::max);
        let black = measurements.iter().map(|m| m.black[channel]).collect();
        Ok(Self {
            rows,
            inverse,
            scales,
            black,
            full,
            condition: top / bottom,
            noise_gain,
        })
    }

    pub fn redundancy(&self) -> usize {
        self.rows.len() - if self.full { 4 } else { 3 }
    }

    /// Computes the least squares estimate and independent quality indicators.
    /// A saturated sample invalidates absolute confidence. With no redundant
    /// exposure a small residual is guaranteed and has no diagnostic value.
    pub fn solve(&self, values: &[f64], white: f64, noise: f64) -> Result<Estimate, String> {
        if values.len() != self.rows.len()
            || !values.iter().all(|v| v.is_finite())
            || !white.is_finite()
            || white <= 0.
            || !noise.is_finite()
            || noise < 0.
        {
            return Err("Invalid linear sensor samples or calibration.".into());
        }
        let mut raw = [0.; 4];
        let mut clipped = false;
        let mut energy = 0.;
        for (j, &v) in values.iter().enumerate() {
            let y = v - self.black[j];
            clipped |= v >= white;
            energy += (y / self.scales[j]).powi(2);
            for (c, weight) in raw.iter_mut().zip(self.inverse[j]) {
                *c += y * weight;
            }
        }
        let n = values.len() as f64;
        let mut residual = 0.;
        let mut weighted = 0.;
        for (j, &v) in values.iter().enumerate() {
            let error = v - self.black[j] - dot(self.rows[j], raw);
            residual += error * error;
            weighted += (error / self.scales[j]).powi(2);
        }
        let rms = (residual / n).sqrt();
        let relative = (weighted / n).sqrt() / (noise.max(1e-12) + (energy / n).sqrt());
        let extra = self.redundancy();
        let reduced_chi2 =
            (extra > 0 && noise > 0.).then(|| weighted / (noise * noise * extra as f64));
        let consistency = (extra > 0).then(|| (1.25 - 8. * relative).clamp(0., 1.));
        let [i, q, u, v] = raw;
        let deviation = self.noise_gain * noise;
        let excess = (q.hypot(u).hypot(v) - i).max(0.);
        let dark = i <= 4. * deviation;
        let nonphysical = excess > 3. * deviation + 1e-8;
        let reliability = (i / (10. * deviation).max(1e-12)).clamp(0., 1.);
        let physical =
            (1. - (excess - 3. * deviation).max(0.) / (i.abs() + deviation + 1e-9)).clamp(0., 1.);
        let confidence = if clipped {
            0.
        } else {
            consistency.unwrap_or(1.) * reliability * physical
        };
        Ok(Estimate {
            raw,
            rms,
            relative,
            reduced_chi2,
            consistency,
            confidence,
            clipped,
            dark,
            nonphysical,
        })
    }
}

#[cfg(test)]
mod tests;
