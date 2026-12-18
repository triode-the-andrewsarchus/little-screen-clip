//! Independent ray powers. The two crystal channels are different paths.
//! Use the coherent solver when their mutual phase is observable.
use super::{Eigenwave, Face, V, reference};

#[derive(Clone, Copy, Debug)]
pub struct Arm {
    pub direction: V,
    pub stokes: [f64; 4],
    pub mode: Option<Eigenwave>,
    /// k · ray, the optical path accumulated per unit physical length.
    pub phase_index: f64,
    pub wave_normal: V,
    /// Polarization-independent importance probability.
    pub probability: f64,
}

fn transform([i, q, u, v]: [f64; 4], [a, b]: [f64; 2], [c, d]: [f64; 2]) -> [f64; 4] {
    // Real Jones matrix applied to the incident coherency matrix. A row
    // may be zero, e.g. when projecting onto one pure outgoing mode.
    let x = 0.5 * (i + q);
    let y = 0.5 * (i - q);
    let s = x * a * a + y * b * b + u * a * b;
    let p = x * c * c + y * d * d + u * c * d;
    [
        s + p,
        s - p,
        2. * (x * a * c + y * b * d) + u * (a * d + b * c),
        v * (a * d - b * c),
    ]
}

impl Face {
    /// Returns the air, ordinary and extraordinary outcomes. For incidence
    /// from the plate only the power of the given eigenwave is needed.
    pub fn separate(&self, input: Option<Eigenwave>, light: [f64; 4]) -> [Arm; 3] {
        let row = |j| match input {
            None => [self.ports[(j, 0)], self.ports[(j, 1)]],
            Some(Eigenwave::Ordinary) => [self.ports[(j, 2)], 0.],
            Some(Eigenwave::Extraordinary) => [self.ports[(j, 3)], 0.],
        };
        let light = if input.is_some() {
            [light[0], light[0], 0., 0.]
        } else {
            light
        };
        let weight = |[a, b]: [f64; 2]| (a * a + b * b) * if input.is_some() { 1. } else { 0.5 };
        let inside = |j: usize, mode| {
            let w = self.inner[j];
            let r = row(2 + j);
            let s = reference(w.ray);
            let x = w.e.dot(&s);
            let y = w.e.dot(&w.ray.cross(&s));
            Arm {
                direction: w.ray,
                stokes: transform(light, r.map(|z| z * x), r.map(|z| z * y)),
                mode: Some(mode),
                phase_index: w.k.dot(&w.ray),
                wave_normal: w.k.normalize(),
                probability: weight(r),
            }
        };
        [
            Arm {
                direction: self.air,
                stokes: transform(light, row(0), row(1)),
                mode: None,
                phase_index: 1.,
                wave_normal: self.air,
                probability: weight(row(0)) + weight(row(1)),
            },
            inside(0, Eigenwave::Ordinary),
            inside(1, Eigenwave::Extraordinary),
        ]
    }
}
