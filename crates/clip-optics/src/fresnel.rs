//! Flux-normalized Fresnel amplitudes for fields with exp(-iωt) time dependence.
//! The transverse basis is (s, k × s). Reflected p therefore reverses its
//! tangential component. Positive V means 2 Im(Ep conj(Es)) > 0.
pub mod dispersion;
pub mod layers;
use crate::C;

#[derive(Clone, Copy, Debug)]
pub struct Coefficients {
    pub r: [C; 2],
    pub t: [C; 2],
    pub cos_t: Option<f64>,
}

/// Squared longitudinal wave number in units of the vacuum wave number.
/// Near grazing incidence 1 − c² can round to one. Factor the index
/// difference there so a matched exit retains its small normal component.
fn longitudinal(a: f64, b: f64, c: f64) -> f64 {
    if c < 0.5 {
        (b - a) * (b + a) + (a * c).powi(2)
    } else {
        b * b - a * a * (1. - c * c)
    }
}

fn normal_squared(a: f64, n: C, c: f64) -> C {
    C::new(longitudinal(a, n.re, c) - n.im * n.im, 2. * n.re * n.im)
}

impl Coefficients {
    /// Incident and transmitted real indices and the absolute incident cosine.
    /// The transmission amplitudes include the square root of the normal
    /// power-flux ratio. Total reflection has no propagating output arm.
    pub fn bare([a, b]: [f64; 2], cos: f64) -> Self {
        let c = cos.abs().min(1.);
        if a == b {
            return Self {
                r: [C::default(); 2],
                t: [C::from(1.); 2],
                cos_t: Some(c),
            };
        }
        let q = longitudinal(a, b, c);
        if q <= 0. {
            let k = C::new(0., (-q).sqrt());
            let rs = (a * c - k) / (a * c + k);
            let rp = (b * b * c - a * k) / (b * b * c + a * k);
            return Self {
                r: [rs, rp],
                t: [C::default(); 2],
                cos_t: None,
            };
        }
        let bc = q.sqrt();
        let ct = bc / b;
        let den = [a * c + bc, b * c + a * ct];
        let flux = 2. * (a * c * bc).sqrt();
        Self {
            r: [
                C::from((a * c - bc) / den[0]),
                C::from((b * c - a * ct) / den[1]),
            ],
            t: den.map(|d| C::from(flux / d)),
            cos_t: Some(ct),
        }
    }

    /// Spectroscopic ellipsometry in degrees, using the tangential
    /// electric-field ratio −rₚ/rₛ. A dark port lacks an angle. A single
    /// surviving component has a limiting Ψ and no relative phase Δ.
    pub fn ellipsometry(self) -> Option<(f64, Option<f64>)> {
        let [s, p] = self.r;
        let [a, b] = self.r.map(|z| z.norm());
        if a.max(b) < 1e-12 {
            return None;
        }
        let psi = b.atan2(a).to_degrees();
        let delta = (a.min(b) >= 1e-12).then(|| (-p * s.conj()).arg().to_degrees());
        Some((psi, delta))
    }

    /// Relative complex index n + iκ of a passive, semi-infinite metal.
    pub fn conductor(index: C, cos: f64) -> [C; 2] {
        let c = cos.abs().min(1.);
        let n2 = index * index;
        let kz = normal_squared(1., index, c).sqrt();
        [(c - kz) / (c + kz), (n2 * c - kz) / (n2 * c + kz)]
    }
}

/// Diagonal Jones transfer on Stokes parameters in the local S/P frame.
pub fn transform([i, q, u, v]: [f64; 4], [s, p]: [C; 2]) -> [f64; 4] {
    let z = p * s.conj();
    let a = 0.5 * (i + q) * s.norm_sqr();
    let b = 0.5 * (i - q) * p.norm_sqr();
    [a + b, a - b, u * z.re - v * z.im, u * z.im + v * z.re]
}
