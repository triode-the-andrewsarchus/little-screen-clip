//! Passive coherent films on a lossless dielectric or opaque substrate.
//!
//! Carry a tangential electric and magnetic field pair from the substrate
//! back to the incident face. Factor exp(i δ) into each characteristic
//! matrix, where δ is the complex phase thickness. This leaves only
//! bounded exponentials even for many skin depths or evanescent waves.
//! Record the scale at each step to recover the physical forward flux.
//! See [Byrnes](https://arxiv.org/abs/1603.02720) for basis and power.
use super::{C, Coefficients};
use std::f64::consts::TAU;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Layer {
    /// Positive real refractive index with nonnegative extinction coefficient.
    pub index: C,
    /// A zero thickness disables this slot regardless of index.
    pub thickness_nm: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct Response<const N: usize> {
    /// A lossy semi-infinite substrate has no outgoing ray.
    pub ports: Coefficients,
    /// Per-layer fractions of incident S and P power, in incident order.
    pub absorption: [[f64; 2]; N],
    /// Power dissipated in the opaque substrate, excluding the films.
    pub substrate: [f64; 2],
}

#[derive(Clone, Copy)]
struct Pair {
    e: C,
    h: C,
}

impl Pair {
    fn flux(self) -> f64 {
        (self.e * self.h.conj()).re
    }

    fn cross(&mut self, m: Matrix) -> C {
        let e = m.diag * self.e + m.eh * self.h;
        let h = m.he * self.e + m.diag * self.h;
        // Normalize the two fields together. No division by a possibly
        // vanishing electric field at a standing-wave node.
        let norm = e.norm().max(h.norm());
        *self = Self {
            e: e / norm,
            h: h / norm,
        };
        m.factor / norm
    }
}

#[derive(Clone, Copy)]
struct Matrix {
    diag: C,
    eh: C,
    he: C,
    factor: C,
}

impl Layer {
    fn matrices(self, incident: f64, cosine: f64, nm: f64) -> [Matrix; 2] {
        let n2 = self.index * self.index;
        let q2 = super::normal_squared(incident, self.index, cosine);
        let q = q2.sqrt();
        let k = TAU * self.thickness_nm / nm;
        let phase = q * k;
        let factor = C::from_polar((-phase.im).exp(), phase.re);
        let round = factor * factor;
        let diag = (1. + round) * 0.5;
        // At a layer's critical angle q tends to zero. Evaluate sinc
        // there to avoid both 0/0 and subtraction of nearby phasors.
        let y = if phase.norm_sqr() < 1e-6 {
            let z = phase * phase;
            -C::i() * k * factor * (1. - z / 6. + z * z / 120.)
        } else {
            (1. - round) / (2. * q)
        };
        [
            Matrix {
                diag,
                eh: y,
                he: y * q2,
                factor,
            },
            Matrix {
                diag,
                eh: y * q2 / n2,
                he: y * n2,
                factor,
            },
        ]
    }
}

#[derive(Clone, Copy, Default)]
struct Step {
    scale: [C; 2],
    loss: [f64; 2],
}

impl Step {
    fn through(layer: Layer, pair: &mut [Pair; 2], incident: f64, cosine: f64, nm: f64) -> Self {
        if layer.thickness_nm == 0. {
            return Self {
                scale: [C::from(1.); 2],
                loss: [0.; 2],
            };
        }
        let mut step = Self::default();
        for (i, m) in layer.matrices(incident, cosine, nm).into_iter().enumerate() {
            let far = pair[i].flux();
            let scale = pair[i].cross(m);
            step.scale[i] = scale;
            if layer.index.im > 0. {
                step.loss[i] = (pair[i].flux() - scale.norm_sqr() * far).max(0.);
            }
        }
        step
    }
}

/// Evaluate an ordered stack. Supply layers in launch order and a positive
/// real incident index. All media are passive, isotropic and nonmagnetic.
/// An exit index with positive imaginary part represents a semi-infinite
/// absorber. Only real propagating exit channels carry a transmission port.
pub fn solve<const N: usize>(
    incident: f64,
    exit: C,
    layers: [Layer; N],
    cosine: f64,
    nm: f64,
) -> Response<N> {
    let c = cosine.abs().min(1.);
    let mut result = Response {
        ports: Coefficients::bare([incident, exit.re], c),
        absorption: [[0.; 2]; N],
        substrate: [0.; 2],
    };
    if exit.im > 0. {
        result.ports.t = [C::default(); 2];
        result.ports.cos_t = None;
        result.ports.r = Coefficients::conductor(exit / incident, c);
        result.substrate = result.ports.r.map(|r| (1. - r.norm_sqr()).max(0.));
    }
    if layers.iter().all(|layer| layer.thickness_nm == 0.) {
        return result;
    }
    if c == 0. {
        result.ports.r = [C::from(-1.); 2];
        result.ports.t = [C::default(); 2];
        result.substrate = [0.; 2];
        return result;
    }

    let q = super::normal_squared(incident, exit, c).sqrt();
    let mut fields = [
        Pair {
            e: C::from(1.),
            h: q,
        },
        Pair {
            e: q / exit,
            h: exit,
        },
    ];
    let load = fields.map(Pair::flux);
    let mut steps = [Step::default(); N];
    for i in (0..N).rev() {
        steps[i] = Step::through(layers[i], &mut fields, incident, c, nm);
    }
    let flux = incident * c;
    let [s, p] = fields;
    // E and H tangential projections of the reflected P component have
    // the opposite signs to those for S because P = k × S.
    let boundary = [(flux * s.e, s.h), (c * p.h, incident * p.e)];
    for (i, (left, right)) in boundary.into_iter().enumerate() {
        let denominator = left + right;
        result.ports.r[i] = (left - right) / denominator;
        let mut amplitude = 2. * flux / denominator;
        for (absorption, step) in result.absorption.iter_mut().zip(&steps) {
            absorption[i] = amplitude.norm_sqr() * step.loss[i] / flux;
            amplitude *= step.scale[i];
        }
        let transmitted = amplitude * (load[i].max(0.) / flux).sqrt();
        if exit.im > 0. {
            result.substrate[i] = transmitted.norm_sqr();
        } else if result.ports.cos_t.is_some() {
            result.ports.t[i] = transmitted;
        }
    }
    result
}

#[cfg(test)]
mod tests;
