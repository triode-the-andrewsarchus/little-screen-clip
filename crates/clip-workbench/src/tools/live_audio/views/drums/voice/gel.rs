//! A soft patch follows the local membrane velocity with a lag. Only modes
//! moving under its footprint exchange momentum with the attached mass.
use super::*;

#[derive(Clone)]
pub(super) struct Pad {
    gel: Gel,
    weights: Field,
    inverse_mass: f32,
    relative_inverse_mass: f32,
    impulse_scale: f32,
    compression: f32,
    speed: f32,
}

// Estimated material parameters, not a fit to a particular brand.
const OMEGA: f32 = TAU * 420.;
const ELASTIC: f32 = OMEGA * OMEGA / RATE;
const DRAG: f32 = (0.9 * OMEGA + ELASTIC) / RATE;

impl Default for Pad {
    fn default() -> Self {
        Self {
            gel: Gel::default(),
            weights: [[0.; 2]; PARTS],
            inverse_mass: 0.,
            relative_inverse_mass: 0.,
            impulse_scale: 0.,
            compression: 0.,
            speed: 0.,
        }
    }
}

impl Pad {
    pub(super) fn rest(&mut self) {
        self.compression = 0.;
        self.speed = 0.;
    }

    pub(super) fn retune(&mut self, prepared: &Self) {
        if self.gel != prepared.gel {
            self.rest();
        }
        *self = Self {
            speed: self.speed,
            compression: self.compression,
            ..*prepared
        };
    }

    pub(super) fn configure(
        &mut self,
        id: usize,
        size: f32,
        gel: Gel,
        modes: &[Mode],
        bank: &Motion,
        construction: Option<&Solution>,
    ) {
        if self.gel != gel {
            self.rest();
            self.gel = gel;
        }
        if gel.grams == 0. {
            return;
        }
        let [x, y] = gel.xy;
        // Five quadrature points spread over an approximately 25 mm patch.
        let d = 0.008 / (size * 0.0127);
        self.inverse_mass = 1000. / gel.grams;
        self.relative_inverse_mass = self.inverse_mass;
        let spots = [(x, y), (x + d, y), (x - d, y), (x, y + d), (x, y - d)].map(|(a, b)| {
            let (r, theta) = (a.hypot(b).min(1.), b.atan2(a));
            (r, theta, construction.map(|s| s.sample(r, theta)))
        });
        for (k, (w, m)) in self.weights.iter_mut().zip(modes).enumerate() {
            *w = [0.; 2];
            for &(r, theta, ref sample) in &spots {
                let shape = sample
                    .as_ref()
                    .map_or_else(|| surface::basis(id, k, r, theta), |f| f[k]);
                for i in 0..2 {
                    w[i] += 0.2 * m.participation * shape[i];
                }
            }
            self.relative_inverse_mass += dot(*w, *w) * bank.inverse_mass[k];
        }
        self.impulse_scale = 1. / (self.inverse_mass + DRAG * self.relative_inverse_mass);
    }

    pub(super) fn advance(&mut self, bank: &mut Motion, count: usize) {
        if self.gel.grams == 0. {
            return;
        }
        let relative =
            (0..count).fold(-self.speed, |v, k| v + dot(bank.y.pair(k), self.weights[k]));
        // Implicit spring and dashpot. Solve with the inverse mass of BOTH
        // bodies, then apply equal and opposite impulses at this same patch.
        let impulse = (ELASTIC * self.compression + DRAG * relative) * self.impulse_scale;
        self.compression += (relative - impulse * self.relative_inverse_mass) / RATE;
        self.speed += impulse * self.inverse_mass;
        for k in 0..count {
            bank.y
                .add(k, -impulse * bank.inverse_mass[k], self.weights[k]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pad_on_a_nodal_line_spares_that_direction_of_motion() {
        let mut p = Kit::default().pieces[2];
        p.gels[0] = Gel {
            xy: [0.58, 0.],
            grams: 3.,
        };
        let mut voice = Voice::new(2, p);
        voice.bank.y.set(1, [1., 1.]);
        voice.pads[0].advance(&mut voice.bank, voice.count);
        let [across, along] = voice.bank.y.pair(1);
        assert!(across < 0.999 && (along - 1.).abs() < 1e-6);
        assert!(voice.pads[0].speed > 0.);
        let speed = voice.pads[0].speed;
        p.close += 2.;
        voice.configure(p);
        assert_eq!(speed, voice.pads[0].speed);
        p.gels[0] = Gel::default();
        voice.configure(p);
        assert_eq!(voice.pads[0].speed, 0.);
    }

    #[test]
    fn pad_contact_cannot_add_mechanical_energy() {
        for (id, size, grams) in [(2, 6., 10.), (KICK, 22., 3.), (TIMP, 30., 0.5)] {
            let mut p = Kit::default().pieces[id];
            p.size = size;
            p.gels = [
                Gel {
                    xy: [0.4, -0.2],
                    grams,
                },
                Gel {
                    xy: [0.36, -0.2],
                    grams,
                },
            ];
            let mut v = Voice::new(id, p);
            v.bank.y.first[0] = 1.;
            let mut last = 1. / v.bank.inverse_mass[0];
            for _ in 0..2048 {
                for pad in &mut *v.pads {
                    pad.advance(&mut v.bank, v.count);
                }
                let heads = (0..v.count)
                    .filter(|&i| v.bank.inverse_mass[i] > 0.)
                    .map(|i| v.bank.motion_squared(i) / v.bank.inverse_mass[i])
                    .sum::<f32>();
                let pads = v
                    .pads
                    .iter()
                    .map(|g| (g.speed.powi(2) + (OMEGA * g.compression).powi(2)) / g.inverse_mass)
                    .sum::<f32>();
                assert!(heads + pads <= last * 1.00001);
                last = heads + pads;
                for i in 0..v.count {
                    v.bank.step(i, 1.);
                }
            }
        }
    }
}
