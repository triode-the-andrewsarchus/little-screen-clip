//! Propagate independent reading errors through the calibrated linear fit.
//! The covariance is for the raw state, before any physical projection or
//! contrast suppression. Nonlinear observables use local derivatives as in
//! the [NIST uncertainty guide](https://physics.nist.gov/cuu/Uncertainty/combination.html).
use super::{Fit, dot};

#[derive(Clone, Copy, Debug)]
pub struct Covariance {
    matrix: [[f64; 4]; 4],
    full: bool,
}

/// One standard deviation in fractions or degrees. An absent entry
/// denotes an unmeasured parameter or an unreliable local linearization.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Precision {
    pub linear: Option<f64>,
    pub circular: Option<f64>,
    pub degree: Option<f64>,
    pub azimuth_deg: Option<f64>,
    pub ellipticity_deg: Option<f64>,
}

impl Fit {
    /// The demodulation matrix B already includes the row weights. With
    /// diagonal sensor covariance D, the state covariance is B D Bᵀ.
    /// A zero noise setting disables the absolute uncertainty estimate.
    pub fn covariance(&self, noise: f64) -> Option<Covariance> {
        if !noise.is_finite() || noise <= 0. {
            return None;
        }
        let mut matrix = [[0.; 4]; 4];
        for (column, &scale) in self.inverse.iter().zip(&self.scales) {
            let variance = (noise * scale).powi(2);
            for (row, &a) in matrix.iter_mut().zip(column) {
                for (value, &b) in row.iter_mut().zip(column) {
                    *value += a * b * variance;
                }
            }
        }
        matrix
            .iter()
            .flatten()
            .all(|v| v.is_finite())
            .then_some(Covariance {
                matrix,
                full: self.full,
            })
    }
}

impl Covariance {
    /// RGB channels are assumed independent. Demosaicing and shared
    /// gain errors can introduce correlations outside this model.
    pub fn combine_rgb(channels: [Self; 3], weights: [f64; 3]) -> Self {
        let matrix = std::array::from_fn(|i| {
            std::array::from_fn(|j| {
                let entries = channels.map(|c| c.matrix[i][j]);
                weights
                    .into_iter()
                    .zip(entries)
                    .map(|(w, x)| w * w * x)
                    .sum()
            })
        });
        let full = channels.iter().zip(weights).all(|(c, w)| c.full || w == 0.);
        Self { matrix, full }
    }

    /// Symmetric covariance in I,Q,U,V order. In a linear fit the zero V
    /// row and column express a constraint, never a measurement of V.
    pub fn matrix(&self) -> &[[f64; 4]; 4] {
        &self.matrix
    }

    pub fn components(&self) -> [Option<f64>; 4] {
        std::array::from_fn(|i| (i != 3 || self.full).then(|| self.matrix[i][i].sqrt()))
    }

    /// Standard uncertainty of a linear measurement with a known row,
    /// or of a scalar observable with the supplied gradient.
    pub fn deviation(&self, row: [f64; 4]) -> Option<f64> {
        if !self.full && row[3] != 0. {
            return None;
        }
        let variance = dot(row, self.matrix.map(|v| dot(v, row)));
        variance.is_finite().then(|| variance.max(0.).sqrt())
    }

    pub fn analyzer(&self, angle_deg: f64) -> Option<f64> {
        let (s, c) = (2. * angle_deg).to_radians().sin_cos();
        self.deviation([0.5, c * 0.5, s * 0.5, 0.])
    }

    /// Use a conservative three-standard-deviation floor for divisions
    /// by intensity and for the linear axis at a circular pole. Ratios
    /// describe the unsuppressed fit, including over-polarization.
    pub fn precision(&self, [i, q, u, v]: [f64; 4]) -> Precision {
        let mut result = Precision::default();
        if i <= 3. * self.matrix[0][0].sqrt() {
            return result;
        }
        let l = q.hypot(u);
        let r = l.hypot(v);
        let linear_noise = self.matrix[1][1] + self.matrix[2][2];
        if self.full {
            result.circular = self.deviation([-v / i.powi(2), 0., 0., 1. / i]);
            if r > 3. * (linear_noise + self.matrix[3][3]).sqrt() {
                let scale = 1. / (r * i);
                result.degree = self.deviation([-r / i.powi(2), q * scale, u * scale, v * scale]);
            }
        }
        if l > 3. * linear_noise.sqrt() {
            let scale = 1. / (l * i);
            result.linear = self.deviation([-l / i.powi(2), q * scale, u * scale, 0.]);
            let angle = 0.5_f64.to_degrees() / l.powi(2);
            result.azimuth_deg = self.deviation([0., -u * angle, q * angle, 0.]);
            if self.full {
                let angle = 0.5_f64.to_degrees() / r.powi(2);
                let tilt = -angle * v / l;
                result.ellipticity_deg = self.deviation([0., q * tilt, u * tilt, angle * l]);
            }
        }
        result
    }
}
