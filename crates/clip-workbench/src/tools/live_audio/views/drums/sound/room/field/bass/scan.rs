//! Frequency inspection of the low, resonant branch alone. A real source
//! excites the positive-frequency pole and its conjugate. Adding their
//! complex responses before taking a magnitude preserves cancellation
//! between modes, including the velocity pickup of a directional mic.
use super::*;

struct Contribution {
    pole: Complex,
    residue: Complex,
}

pub struct Resonances {
    terms: Vec<Contribution>,
    crossover: f32,
}

impl Resonances {
    pub fn new(bank: &Spectrum, g: &Geometry, id: usize, mic: Capsule, back: bool) -> Self {
        let delay = onset(g) + STEP;
        let volume = g.bounds.size.product();
        let terms = bank
            .modes
            .iter()
            .map(|&m| {
                let pole = Pole::new(m, volume, delay);
                let projection = Projection::new(m, &pole, id, &g.instruments[id]);
                let weight = if back {
                    projection.back
                } else {
                    projection.front
                };
                let [p, v] = m.pickup(mic);
                Contribution {
                    pole: pole.rotation,
                    residue: weight * Complex::new(v, -p) * 0.5,
                }
            })
            .collect();
        Self {
            terms,
            crossover: bank.crossover,
        }
    }

    /// Pressure magnitude per unit input at 1 m. Omit the common pure
    /// delay, retain its effect on every mode's phase at the late gate.
    pub fn magnitude(&self, frequency: f32) -> f32 {
        if self.crossover <= 0. {
            return 0.;
        }
        let omega = PI * frequency / RATE;
        let advance = Complex::from_polar(1., -2. * STEP as f32 * omega);
        let total = self
            .terms
            .iter()
            .map(|t| {
                t.residue / (1. - t.pole * advance)
                    + t.residue.conj() / (1. - t.pole.conj() * advance)
            })
            .sum::<Complex>();
        // Each of the triangular input and output kernels contributes
        // one squared, DC-normalized Dirichlet response.
        let a = if frequency == 0. {
            1.
        } else {
            (omega * STEP as f32).sin() / (STEP as f32 * omega.sin())
        };
        let cutoff = (PI * self.crossover / RATE).tan();
        total.norm() * a.powi(4) / (1. + (omega.tan() / cutoff).powi(8)).sqrt()
    }
}
