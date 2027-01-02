//! Matched minimum-phase sections and a normalized lattice for live modulation.

use std::f64::consts::{FRAC_1_SQRT_2, PI};

mod curves;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Shape {
    Bell,
    LowShelf,
    HighShelf,
    LowCut,
    HighCut,
    Notch,
    BandPass,
    Tilt,
    FlatTilt,
    AllPass,
}

// Eight biquads at 96 dB/octave, plus two for adjustable shelf resonance.
const CAPACITY: usize = 10;

#[derive(Clone, Debug)]
pub struct Design {
    rate: f64,
    sections: [Section; CAPACITY],
    count: usize,
}

// At angle w a section is the ratio of two complex values
// (dc cos²(w/2) - ny sin²(w/2)) + i mid sin(w)/2.
// Keeping the endpoints separate avoids cancellation at low frequencies.
#[derive(Clone, Copy, Debug, Default)]
struct Basis {
    dc: f64,
    ny: f64,
    mid: f64,
}

#[derive(Clone, Copy, Debug, Default)]
struct Section {
    num: Basis,
    den: Basis,
}

fn finite(value: f64, fallback: f64) -> f64 {
    if value.is_finite() { value } else { fallback }
}

impl Design {
    /// Builds a static filter. Slopes round to multiples of 12 dB/octave,
    /// with an additional 6 dB/octave option for cuts, shelves and tilt.
    pub fn new(shape: Shape, hz: f64, gain_db: f64, q: f64, slope: f64, rate: f64) -> Self {
        let rate = finite(rate, 48000.).clamp(1000., 768000.);
        let f = (2. * finite(hz, 1000.) / rate).clamp(1e-6, 0.99998);
        let gain = 10_f64.powf(finite(gain_db, 0.).clamp(-48., 48.) / 20.);
        let q = finite(q, FRAC_1_SQRT_2).clamp(0.025, 100.);
        let slope = finite(slope, 12.).clamp(6., 96.);
        let order = (slope / 12.).round() as usize;
        let mut design = Self {
            rate,
            sections: [Section::default(); CAPACITY],
            count: 0,
        };
        match shape {
            Shape::Bell | Shape::Notch | Shape::BandPass => design.band(shape, f, gain, q, order),
            Shape::AllPass => design.all_pass(f, q),
            Shape::FlatTilt => design.flat_tilt(f, gain),
            _ => design.edge(shape, f, gain, q, if slope < 9. { 0 } else { order }),
        }
        design
    }

    fn push(&mut self, num: Basis, den: Basis) {
        self.sections[self.count] = Section { num, den };
        self.count += 1;
    }

    /// Returns the Cartesian frequency response, including phase.
    pub fn response(&self, hz: f64) -> (f64, f64) {
        let w = PI * (finite(hz, 0.) / self.rate).clamp(-0.5, 0.5);
        let (s, c) = w.sin_cos();
        let evaluate = |p: Basis| (p.dc * (c * c) - p.ny * (s * s), p.mid * (s * c));
        let (mut re, mut im) = (1., 0.);
        for stage in &self.sections[..self.count] {
            let (a, b) = evaluate(stage.num);
            let (x, y) = evaluate(stage.den);
            let scale = (x * x + y * y).recip();
            let r = (a * x + b * y) * scale;
            let i = (b * x - a * y) * scale;
            (re, im) = (re * r - im * i, re * i + im * r);
        }
        (re, im)
    }
}

// A pair of normalized Schur reflections. Each is orthogonal, so even
// changing the poles every sample cannot amplify the stored state's energy.
type Coefficients = [f64; 7];
const THROUGH: Coefficients = [0., 1., 0., 1., 1., 0., 0.];

impl Section {
    fn lattice(self) -> Coefficients {
        let Self { num: n, den: d } = self;
        let sum = d.dc + d.ny;
        let norm = sum + d.mid;
        let k1 = (d.dc - d.ny) / sum;
        let c1 = 2. * (d.dc * d.ny).sqrt() / sum;
        let k2 = (sum - d.mid) / norm;
        let c2 = 2. * (sum * d.mid).sqrt() / norm;
        let direct = (n.dc + n.ny + n.mid) / norm;
        let first = 4. * (n.dc * d.ny - n.ny * d.dc) / (norm * sum * c1 * c2);
        let second = 2. * ((n.dc + n.ny) * d.mid - n.mid * sum) / (norm * norm * c2);
        [k1, c1, k2, c2, direct, first, second]
    }
}

#[derive(Clone, Debug)]
struct Stage {
    state: [f64; 2],
    current: Coefficients,
    target: Coefficients,
    step: Coefficients,
}

impl Stage {
    fn sample(&mut self, input: f64) -> f64 {
        let [k1, c1, k2, c2, direct, first, second] = self.current;
        let [s1, s2] = self.state;
        let v = c2 * input - k2 * s2;
        // Let an inaudible tail decay to silence before it reaches the
        // subnormal range, including on hosts without flush-to-zero enabled.
        self.state =
            [c1 * v - k1 * s1, k1 * v + c1 * s1].map(|x| if x.abs() < 1e-100 { 0. } else { x });
        direct * input + first * s1 + second * s2
    }
}

/// One channel of state. Share the immutable design between channels.
#[derive(Clone, Debug)]
pub struct Filter {
    stages: [Stage; CAPACITY],
    active: usize,
    destination: usize,
    remaining: usize,
}

impl Filter {
    pub fn new(design: &Design) -> Self {
        let stages = std::array::from_fn(|i| {
            let current = if i < design.count {
                design.sections[i].lattice()
            } else {
                THROUGH
            };
            Stage {
                state: [0.; 2],
                current,
                target: current,
                step: [0.; 7],
            }
        });
        Self {
            stages,
            active: design.count,
            destination: design.count,
            remaining: 0,
        }
    }

    /// Interpolates the two reflections and the output taps for half a
    /// millisecond. Convex combinations of reflections remain contractive.
    pub fn update(&mut self, design: &Design) {
        let count = self.active.max(design.count);
        let mut changed = self.destination != design.count;
        for (i, stage) in self.stages[..count].iter_mut().enumerate() {
            let target = if i < design.count {
                design.sections[i].lattice()
            } else {
                THROUGH
            };
            changed |= target != stage.target;
            stage.target = target;
        }
        if !changed {
            return;
        }
        self.active = count;
        self.destination = design.count;
        self.remaining = (design.rate / 2000.).round().max(1.) as usize;
        for stage in &mut self.stages[..count] {
            stage.step = std::array::from_fn(|i| {
                (stage.target[i] - stage.current[i]) / self.remaining as f64
            });
        }
    }

    fn advance(&mut self) {
        self.remaining -= 1;
        for stage in &mut self.stages[..self.active] {
            if self.remaining == 0 {
                stage.current = stage.target;
            } else {
                for (value, delta) in stage.current.iter_mut().zip(stage.step) {
                    *value += delta;
                }
            }
        }
        if self.remaining == 0 {
            for stage in &mut self.stages[self.destination..self.active] {
                stage.state = [0.; 2];
            }
            self.active = self.destination;
        }
    }

    pub fn sample(&mut self, input: f64) -> f64 {
        if self.remaining > 0 {
            self.advance();
        }
        let mut output = finite(input, 0.);
        for stage in &mut self.stages[..self.active] {
            output = stage.sample(output);
        }
        if !output.is_finite() {
            for stage in &mut self.stages[..self.active] {
                stage.state = [0.; 2];
            }
            return 0.;
        }
        output
    }
}

#[cfg(test)]
mod tests;
