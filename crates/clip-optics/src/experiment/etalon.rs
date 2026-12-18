//! Lossless two-port air etalon. Both internal reflection amplitudes
//! are +√R, the external ones −√R, and both transmissions +√(1−R).
//! A wedge is a local plane-parallel approximation with no ray walk-off.
use super::*;
use std::{
    f64::consts::{PI, TAU},
    sync::OnceLock,
};

/// The coherent Airy function averaged over a Gaussian spectral line.
/// Write δ for the round-trip phase and σ for its RMS spread. Pairing
/// round trips k orders apart in the intensity gives
///
/// T = (1−R)/(1+R) × (1 + 2 Σ Rᵏ cos(kδ) exp(−k²σ²/2)), k ≥ 1.
///
/// Direct summation needs hundreds of thousands of terms at high finesse.
/// Use the analytic Poisson kernel P(z) = (1+z)/(1−z) at z = R exp(iδ).
/// Averaging Re P(z exp(iσx)) under a unit normal x supplies exactly the
/// Gaussian weights. Shift x to x+iπ to move *away* from all poles. This
/// reduces the radius by exp(−πσ) and multiplies the density by
/// exp(π²/2−iπx). On the half-step grid the latter phase is ±1 or ±i.
///
/// By Poisson summation the aliases of each nonnegative harmonic have
/// magnitude exp(−(kσ+4πm)²/2+4π²m), m ≠ 0. Each first alias is at most
/// exp(−4π²). Tails beyond ±9 standard deviations are negligible. The
/// normalized harmonic weights before the Gaussian sum to one.
fn broadened(r: f64, phase: f64, sigma: f64) -> f64 {
    let mean = (1. - r) / (1. + r);
    if sigma >= 9. || r == 0. {
        return mean;
    }
    static WEIGHTS: OnceLock<[f64; 19]> = OnceLock::new();
    let weights = WEIGHTS.get_or_init(|| {
        std::array::from_fn(|j| {
            let x = 0.5 * j as f64;
            (0.5 * (PI * PI - x * x)).exp() / (2. * TAU.sqrt())
        })
    });
    let loss = (1. - r) - r * (-PI * sigma).exp_m1();
    let rho = 1. - loss;
    // Stable near resonance, including the smallest supported 1−R.
    let kernel = |t: f64, odd: bool| {
        let (s, c) = (0.5 * t).sin_cos();
        let num = if odd {
            4. * rho * s * c
        } else {
            loss * (1. + rho)
        };
        num / (loss * loss + 4. * rho * s * s)
    };
    let mut sum = kernel(phase, false) * weights[0];
    for (j, &w) in weights.iter().enumerate().skip(1) {
        let shift = 0.5 * j as f64 * sigma;
        let odd = j % 2 != 0;
        let a = kernel(phase + shift, odd);
        let b = kernel(phase - shift, odd);
        let pair = if odd { a - b } else { a + b };
        sum += if j & 2 == 0 { w * pair } else { -w * pair };
    }
    (mean * sum).clamp(0., 1.)
}

impl Experiment {
    /// Local intensity transmittance before the viewing analyzer. The
    /// overlap parameter describes a common mode fraction across all
    /// passes. The remaining passes add incoherently in intensity.
    pub fn etalon_transmission(&self, opd_mm: f64, nm: f64) -> f64 {
        let r = self.reflectivity;
        let mean = (1. - r) / (1. + r);
        if self.overlap == 0. {
            return mean;
        }
        let turns = opd_mm / (nm * 1e-6);
        let phase = TAU * (turns - turns.round());
        let common = if self.coherence_um == 0. {
            let loss = (1. - r).powi(2);
            loss / (loss + 4. * r * (0.5 * phase).sin().powi(2))
        } else {
            broadened(r, phase, 1000. * opd_mm.abs() / self.coherence_um)
        };
        mean + self.overlap * (common - mean)
    }

    fn port(&self, turns: f64) -> C {
        let r = self.reflectivity;
        let rt = phasor(turns);
        let numerator = if self.bright_port {
            r.sqrt() * (rt - C::from(1.))
        } else {
            (1. - r) * phasor(0.5 * turns)
        };
        numerator / (C::from(1.) - rt * r)
    }

    fn averaged_port(&self, input: &Jones, cancel: &AtomicBool) -> Result<Vec<[f64; 4]>, String> {
        let g = input.grid();
        let n = g.side();
        let fraction = |i| {
            let [x, y] = g.xy(i);
            let t = self.etalon_transmission(self.opd_mm(x, y), g.nm());
            if self.bright_port { 1. - t } else { t }
        };
        // Reuse each value across the invariant dimension of an aligned wedge.
        let vertical = self.angle_deg.rem_euclid(180.) == 90.;
        let aligned = self.tilt_mrad == 0. || self.angle_deg % 90. == 0.;
        let line = aligned.then(|| {
            (0..n)
                .map(|i| fraction(if vertical { i * n } else { i }))
                .collect::<Vec<_>>()
        });
        let [s, p] = input.components().map(Field::samples);
        let mut out = vec![[0.; 4]; g.size()];
        crate::try_tiles(out.chunks_mut(n).enumerate(), |(y, row)| {
            check(cancel)?;
            for (x, stokes) in row.iter_mut().enumerate() {
                let i = y * n + x;
                let factor = line
                    .as_ref()
                    .map_or_else(|| fraction(i), |v| v[if vertical { y } else { x }]);
                *stokes = jones::stokes([s[i], p[i]]).map(|v| factor * v);
            }
            Ok::<_, String>(())
        })?;
        Ok(out)
    }

    pub(super) fn etalon(
        &self,
        input: &Jones,
        mut warnings: Vec<String>,
        cancel: &AtomicBool,
    ) -> Result<Observation, String> {
        let g = input.grid();
        let lambda = g.wavelength_mm();
        let r = self.reflectivity;
        let slope = (self.tilt_mrad * 0.001).tan().abs();
        let (s, c) = self.angle_deg.to_radians().sin_cos();
        let extent = 0.5 * g.span_mm() * (s.abs() + c.abs());
        if self.delay_um * 0.001 <= slope * extent {
            return Err(
                "Increase the etalon gap. The wedge crosses zero thickness on the current grid."
                    .into(),
            );
        }
        let width = (1. - r) / (TAU * r.sqrt().max(1e-12));
        if 2. * slope * g.pitch_mm() / lambda > width * 0.5 {
            warnings.push("Narrow etalon resonances may be undersampled. Increase resolution or reduce reflectivity.".into());
        }
        let mut detector = input.clone();
        if let Some(axis) = self.analyzer {
            detector.analyzer(axis, 0.);
        }
        let ensemble = if self.overlap < 1. || self.coherence_um > 0. {
            Some(self.averaged_port(&detector, cancel)?)
        } else {
            None
        };
        let mut first = detector.clone();
        first.map(|x, y, v| v.map(|z| z * (1. - r) * phasor(0.5 * self.opd_mm(x, y) / lambda)));
        let mut prompt = detector.clone();
        prompt.map(|_, _, v| v.map(|z| -r.sqrt() * z));
        check(cancel)?;
        detector.map(|x, y, v| {
            let h = self.port(self.opd_mm(x, y) / lambda);
            v.map(|z| z * h)
        });
        Ok(Observation {
            intermediate: first,
            second: Some(prompt),
            detector,
            ensemble,
            warnings,
        })
    }
}
