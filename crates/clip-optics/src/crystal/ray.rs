//! Independent ray powers. The two crystal channels are different paths.
//! Use the coherent solver when their mutual phase is observable.
use super::{C, Eigenwave, Face, V, reference};

#[derive(Clone, Copy, Debug)]
pub struct Arm {
    pub direction: V,
    pub stokes: [f64; 4],
    pub mode: Option<Eigenwave>,
    /// k · ray, the optical path accumulated per unit physical length.
    pub phase_index: f64,
    pub wave_normal: V,
    /// Real part of k in units of 2π/λ₀ for tangential matching at curved/prism exit faces.
    pub wave_vector: V,
    /// Polarization-independent importance probability.
    pub probability: f64,
}

fn transform([i, q, u, v]: [f64; 4], [a, b]: [C; 2], [c, d]: [C; 2]) -> [f64; 4] {
    // Exact complex coherency transform ρ' = J ρ J† under exp(-iωt) convention
    // (|e_p, e_s> with ρ_01 = 0.5 * (u - i v)).
    let r00 = C::from(0.5 * (i + q));
    let r11 = C::from(0.5 * (i - q));
    let r01 = C::new(0.5 * u, -0.5 * v);
    let r10 = r01.conj();
    let jr00 = a * r00 + b * r10;
    let jr01 = a * r01 + b * r11;
    let jr10 = c * r00 + d * r10;
    let jr11 = c * r01 + d * r11;
    let p00 = (jr00 * a.conj() + jr01 * b.conj()).re;
    let p11 = (jr10 * c.conj() + jr11 * d.conj()).re;
    let p01 = jr00 * c.conj() + jr01 * d.conj();
    [p00 + p11, p00 - p11, 2. * p01.re, -2. * p01.im]
}

impl Face {
    /// Returns the air, ordinary/fast and extraordinary/slow outcomes. For incidence
    /// from the plate only the power of the given eigenwave is needed.
    pub fn separate(&self, input: Option<Eigenwave>, light: [f64; 4]) -> [Arm; 3] {
        let zero = C::default();
        let row = |j| match input {
            None => [self.ports[(j, 0)], self.ports[(j, 1)]],
            Some(Eigenwave::Ordinary) => [self.ports[(j, 2)], zero],
            Some(Eigenwave::Extraordinary) => [self.ports[(j, 3)], zero],
        };
        let light = if input.is_some() {
            [light[0], light[0], 0., 0.]
        } else {
            light
        };
        let weight =
            |[a, b]: [C; 2]| (a.norm_sqr() + b.norm_sqr()) * if input.is_some() { 1. } else { 0.5 };
        let inside = |j: usize, mode| {
            let w = self.inner[j];
            let k_re = w.k.map(|z| z.re);
            if !w.propagating {
                return Arm {
                    direction: w.ray,
                    stokes: [0.; 4],
                    mode: Some(mode),
                    phase_index: 0.,
                    wave_normal: w.ray,
                    wave_vector: k_re,
                    probability: 0.,
                };
            }
            let r = row(2 + j);
            let s = reference(w.ray);
            let x = w.e.dot(&s.cast());
            let y = w.e.dot(&w.ray.cross(&s).cast());
            Arm {
                direction: w.ray,
                stokes: transform(light, r.map(|z| z * x), r.map(|z| z * y)),
                mode: Some(mode),
                phase_index: k_re.dot(&w.ray),
                wave_normal: k_re.try_normalize(1e-12).unwrap_or(w.ray),
                wave_vector: k_re,
                probability: weight(r),
            }
        };
        let air_arm = if self.air_propagating {
            Arm {
                direction: self.air,
                stokes: transform(light, row(0), row(1)),
                mode: None,
                phase_index: 1.,
                wave_normal: self.air,
                wave_vector: self.air,
                probability: weight(row(0)) + weight(row(1)),
            }
        } else {
            Arm {
                direction: self.air,
                stokes: [0.; 4],
                mode: None,
                phase_index: 0.,
                wave_normal: self.air,
                wave_vector: self.air,
                probability: 0.,
            }
        };
        [
            air_arm,
            inside(0, Eigenwave::Ordinary),
            inside(1, Eigenwave::Extraordinary),
        ]
    }
}
