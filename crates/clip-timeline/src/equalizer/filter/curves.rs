//! Frequency fitting and spectral factorization. References for matching in
//! sin²(w/2) and the Butterworth shelf fitting frequencies, Martin Vicanek,
//! <https://www.vicanek.de/articles/BiquadFits.pdf> and
//! <https://www.vicanek.de/articles/2poleShelvingFits.pdf> and
//! <https://www.vicanek.de/articles/ShelvingFits.pdf>.

use super::{Basis, Design, FRAC_1_SQRT_2, PI, Shape};

// A power polynomial a + b*t + c*t² in t = tan²(w/2), omitting the
// common (1+t)² denominator. A minimum-phase factor has power
// (dc - ny*t)² + mid²*t. Taking the positive roots places its zeros
// inside the unit circle, or on the circle for an exact null.
#[derive(Clone, Copy)]
struct Power(f64, f64, f64);

impl Power {
    fn factor(self) -> Basis {
        let dc = self.0.sqrt();
        let ny = self.2.sqrt();
        Basis {
            dc,
            ny,
            mid: (self.1 + 2. * dc * ny).max(0.).sqrt(),
        }
    }
}

#[derive(Clone, Copy)]
struct Fit {
    // The reference branch has unity DC gain, the other branch zero.
    reference: Power,
    other: Power,
}

fn phi(f: f64) -> f64 {
    (0.5 * PI * f).sin().powi(2)
}

impl Fit {
    fn sum(self, weight: f64) -> Basis {
        Power(
            1.,
            self.reference.1 + weight * self.other.1,
            self.reference.2 + weight * self.other.2,
        )
        .factor()
    }

    // For bands, fit the analog squared bandpass-to-notch ratio
    // (f*x / (f²-x²))² at a frequency on either side of the exact null.
    // Narrow filters weight the lower shoulder closer to the center.
    fn band(f: f64, q: f64) -> Self {
        let center = phi(f);
        let k = (1. - center) / center;
        let fit = |x| {
            let u = phi(x);
            let y = (center - u) * f * x / ((f * f - x * x) * center * q);
            (u, y * y / u)
        };
        let (a, low) = fit(f * (0.6 + 0.36 * q / (q + 4.)));
        let (b, high) = fit(f + 0.86 * (1. - f));
        let slope = (high - low) / (b - a);
        Self {
            reference: Power(1., -2. * k, k * k),
            other: Power(0., low - a * slope, high + (1. - b) * slope),
        }
    }

    // Fit the analog power ratio (x/f)^4 independently of the gain.
    // Normalize at the requested corner so cascades retain their cutoff.
    fn edge(f: f64) -> Self {
        let line = |x: f64| {
            let u = phi(x);
            (u, (x.powi(-4) - 1.) * u * u / (1. - u))
        };
        let (p, a) = line(f / (0.160 + 1.543 * f * f).sqrt());
        let (r, b) = line(f / (0.947 + 3.806 * f * f).sqrt());
        let end = (p - r) / (b * p - a * r);
        let middle = 1. + (end * a - 1.) / p;
        let k = (1. - phi(f)) / phi(f);
        Self {
            reference: Power(1., middle, end),
            other: Power(0., 0., k * (k + middle) + end),
        }
    }

    // A first-order fit using a low-frequency slope constraint and a
    // matching point at 90% of Nyquist. The common factor (1+t) cancels.
    fn first_order(f: f64, pin_midpoint: bool) -> Self {
        let slope = 4. / (PI * PI);
        let end = 1. + slope / 0.9_f64.powi(2) - 1. / phi(0.9);
        // Pin the midpoint for a single shelf. Flat tilt can also use
        // shelves beyond Nyquist, where only the lower wing is audible.
        let high = if pin_midpoint {
            (1. - phi(f)) / phi(f) + end
        } else {
            slope / (f * f)
        };
        Self {
            reference: Power(1., 1. + end, end),
            other: Power(0., high, high),
        }
    }

    // Factor the power sum R^n + gain H^n by pairing conjugate roots.
    // Each pair produces a real quartic |1 + b*t + c*t²|². Splitting
    // this into two quadratics avoids a general high-order root finder.
    fn factors(self, order: usize, gain: f64) -> [Basis; 8] {
        if gain == 0. {
            return [self.reference.factor(); 8];
        }
        let radius = if order == 1 {
            gain
        } else {
            gain.powf(1. / order as f64)
        };
        let mut out = [Basis::default(); 8];
        for i in 0..order / 2 {
            let (s, c) = (PI * (2 * i + 1) as f64 / order as f64).sin_cos();
            let coefficient = |a: f64, b: f64| (a - radius * c * b, radius * s * b);
            let linear = coefficient(self.reference.1, self.other.1);
            let square = coefficient(self.reference.2, self.other.2);
            let [first, second] = factor_pair(linear, square);
            out[2 * i] = first;
            out[2 * i + 1] = second;
        }
        if order % 2 == 1 {
            out[order - 1] = self.sum(radius);
        }
        out
    }
}

fn factor_pair((br, bi): (f64, f64), (cr, ci): (f64, f64)) -> [Basis; 2] {
    // Solve r² - b*r + c = 0. Obtain the smaller root by division to
    // preserve its precision when the roots have very different radii.
    let x = (br * br - bi * bi) * 0.25 - cr;
    let y = br * bi * 0.5 - ci;
    let norm = x.hypot(y);
    let re = ((norm + x) * 0.5).max(0.).sqrt();
    let im = ((norm - x) * 0.5).max(0.).sqrt().copysign(y);
    let sign = (br * re + bi * im).signum();
    let p = 0.5 * br + sign * re;
    let q = 0.5 * bi + sign * im;
    let d = p * p + q * q;
    let root = |r: f64, i: f64| {
        let ny = r.hypot(i);
        let half = if r < 0. { i * i / (ny - r) } else { ny + r };
        Basis {
            dc: 1.,
            ny,
            mid: (2. * half).sqrt(),
        }
    };
    [
        root(p, q),
        root((cr * p + ci * q) / d, (ci * p - cr * q) / d),
    ]
}

impl Design {
    pub(super) fn band(&mut self, shape: Shape, f: f64, gain: f64, q: f64, order: usize) {
        if shape == Shape::Bell {
            let fit = Fit::band(f, q);
            let num = fit.factors(order, gain);
            let den = fit.factors(order, gain.recip());
            for i in 0..order {
                self.push(num[i], den[i]);
            }
        } else {
            // Keep each pass/stop section bounded by unity during sweeps.
            // Compensate the width so cascading preserves the -3 dB edges.
            let width = (2_f64.powf(1. / order as f64) - 1.).sqrt();
            let stop = shape == Shape::Notch;
            let fit = Fit::band(f, if stop { q / width } else { q * width });
            let num = if stop { fit.reference } else { fit.other }.factor();
            for _ in 0..order {
                self.push(num, fit.sum(1.));
            }
        }
    }

    pub(super) fn all_pass(&mut self, f: f64, q: f64) {
        let den = Fit::band(f, q).sum(1.);
        self.push(
            Basis {
                mid: -den.mid,
                ..den
            },
            den,
        );
    }

    pub(super) fn edge(&mut self, shape: Shape, f: f64, gain: f64, q: f64, order: usize) {
        let fit = if order == 0 {
            Fit::first_order(f, true)
        } else {
            Fit::edge(f)
        };
        let count = order.max(1);
        let ratio = match shape {
            Shape::LowShelf => gain.recip(),
            Shape::Tilt => gain * gain,
            _ => gain,
        };
        let (num, den) = match shape {
            Shape::HighCut => (fit.factors(count, 0.), fit.factors(count, 1.)),
            Shape::LowCut => ([fit.other.factor(); 8], fit.factors(count, 1.)),
            _ => (fit.factors(count, ratio), fit.factors(count, ratio.recip())),
        };
        let scale = match shape {
            Shape::LowShelf => gain,
            Shape::Tilt => gain.recip(),
            _ => 1.,
        }
        .powf(1. / count as f64);
        for i in 0..count {
            let n = num[i];
            self.push(
                Basis {
                    dc: n.dc * scale,
                    ny: n.ny * scale,
                    mid: n.mid * scale,
                },
                den[i],
            );
        }
        if order == 0 || (q - FRAC_1_SQRT_2).abs() < 0.0002 {
            return;
        }
        if matches!(shape, Shape::LowCut | Shape::HighCut) {
            self.resonance(f, q, false);
        } else {
            let spread = ratio.powf(0.25 / count as f64);
            self.resonance(f / spread, q, true);
            self.resonance(f * spread, q, false);
        }
    }

    // Replace the neutral damping at one corner. A shelf has both
    // a pole corner and a zero corner, moving apart as its gain rises.
    fn resonance(&mut self, f: f64, q: f64, inverse: bool) {
        let fit = Fit::band(f.min(0.99998), 1.);
        let offset = (f - f.recip()).max(0.).powi(2);
        let neutral = fit.sum(2. + offset);
        let resonant = fit.sum(q.recip().powi(2) + offset);
        if inverse {
            self.push(resonant, neutral);
        } else {
            self.push(neutral, resonant);
        }
    }

    pub(super) fn flat_tilt(&mut self, f: f64, gain: f64) {
        // Eight overlapping, octave-spaced shelves approximate a straight
        // line in dB vs log frequency. Pin unity to the selected pivot.
        let step = gain.powf(0.25);
        for i in 0..8 {
            let center = f * 2_f64.powf(i as f64 - 3.5);
            let fit = Fit::first_order(center, false);
            self.push(fit.sum(step), fit.sum(step.recip()));
        }
        let (r, i) = self.response(f * self.rate * 0.5);
        let scale = r.hypot(i).powf(-0.125);
        for section in &mut self.sections[..self.count] {
            section.num.dc *= scale;
            section.num.ny *= scale;
            section.num.mid *= scale;
        }
    }
}
