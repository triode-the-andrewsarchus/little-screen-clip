//! Spatial windowing and discovery of conjugate frequency pairs in a texture.
use super::{C, Field};
use crate::field::Grid;
use serde::{Deserialize, Serialize};

/// The location belongs to a pair. Opposite peaks need not have equal
/// powers for a complex object. Strength is the sum, relative to the
/// strongest resolved pair in this patch.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Peak {
    pub frequency: [f64; 2],
    pub relative_power: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Region {
    pub center_mm: [f64; 2],
    pub size_mm: [f64; 2],
}

impl Region {
    pub fn valid(&self) -> bool {
        self.center_mm.iter().all(|v| v.abs() <= 1000.)
            && self.size_mm.iter().all(|v| (1e-9..=2000.).contains(v))
    }

    /// Apodize the patch with a separable Hann window, optionally removing
    /// the weighted mean. Precompute weights once per row and column.
    pub fn window(self, object: &Field, remove_mean: bool) -> Field {
        let g = object.grid;
        let n = g.side();
        let weights = |k: usize, stride: usize| {
            (0..n)
                .map(|i| {
                    let t = (g.xy(i * stride)[k] - self.center_mm[k]) / self.size_mm[k];
                    if t.abs() < 0.5 {
                        0.5 + 0.5 * (std::f64::consts::TAU * t).cos()
                    } else {
                        0.
                    }
                })
                .collect::<Vec<_>>()
        };
        let col = weights(0, 1);
        let row = weights(1, n);
        let weight = |i: usize| col[i % n] * row[i / n];
        let mut mean = C::default();
        if remove_mean {
            let mut sum = 0.;
            for (i, &z) in object.data.iter().enumerate() {
                let w = weight(i);
                if w > 0. {
                    sum += w;
                    mean += (z - mean) * (w / sum);
                }
            }
        }
        let mut out = object.clone();
        for (i, value) in out.data.iter_mut().enumerate() {
            *value = (*value - mean) * weight(i);
        }
        out
    }

    /// Up to six distinct local maxima beyond the DC lobe, ranked by
    /// paired power. The -28 dB floor excludes the first sidelobe of an
    /// isolated Hann-windowed sinusoid. These are candidates, not a test
    /// of periodicity or of statistical significance.
    pub fn peaks(self, object: &Field) -> Vec<Peak> {
        let mut patch = self.window(object, true);
        // Suppress pure round-off after undoing a known carrier.
        if patch.power() <= 1e-26 * object.power() {
            return vec![];
        }
        patch.fft(false);
        let g = patch.grid;
        let power = pair_power(&mut patch);
        let mut candidates = (0..g.size())
            .filter(|&i| power[i].re > 0. && representative(g, i))
            .filter(|&i| local_maximum(power, g.side(), i))
            .filter(|&i| self.resolved(g.frequency(i)))
            .collect::<Vec<_>>();
        let mut peaks: Vec<Peak> = vec![];
        let mut strongest = 0.;
        while let Some(&best) = candidates
            .iter()
            .max_by(|&&a, &&b| power[a].re.total_cmp(&power[b].re))
        {
            let value = power[best].re;
            if peaks.is_empty() {
                strongest = value;
            } else if value < strongest * 10f64.powf(-2.8) {
                break;
            }
            let frequency = refine(g, power, best);
            peaks.push(Peak {
                frequency,
                relative_power: value / strongest,
            });
            if peaks.len() == 6 {
                break;
            }
            candidates.retain(|&i| i != best && self.distinct(g.frequency(i), frequency));
        }
        peaks
    }

    // First zeros of the Hann transform are two cycles across the patch.
    // An elongated patch resolves finer frequencies along its long axis.
    fn resolved(self, [x, y]: [f64; 2]) -> bool {
        (x * self.size_mm[0]).powi(2) + (y * self.size_mm[1]).powi(2) > 4.
    }

    fn distinct(self, [x, y]: [f64; 2], [a, b]: [f64; 2]) -> bool {
        self.resolved([x - a, y - b]) && self.resolved([x + a, y + b])
    }
}

// Reuse the complex array as symmetric power samples. A Nyquist bin
// coinciding with its own inversion contributes only once.
fn pair_power(field: &mut Field) -> &[C] {
    for i in 0..field.grid.size() {
        let j = field.grid.opposite(i);
        if i <= j {
            let mut p = field.data[i].norm_sqr();
            if i != j {
                p += field.data[j].norm_sqr();
            }
            field.data[i] = C::from(p);
            field.data[j] = C::from(p);
        }
    }
    &field.data
}

fn representative(g: Grid, i: usize) -> bool {
    let n = g.side();
    let x = i % n;
    if x == 0 || x == n / 2 {
        let y = i / n;
        y >= n / 2 || y == 0
    } else {
        x > n / 2
    }
}

fn local_maximum(power: &[C], n: usize, i: usize) -> bool {
    let x = i % n;
    let y = i / n;
    let neighbors = |t: usize| [(t + n - 1) % n, t, (t + 1) % n];
    for row in neighbors(y) {
        for col in neighbors(x) {
            if power[row * n + col].re > power[i].re {
                return false;
            }
        }
    }
    true
}

// Parabolic interpolation of log power in a three-bin neighborhood.
fn refine(g: Grid, power: &[C], best: usize) -> [f64; 2] {
    let n = g.side();
    let mut freq = g.frequency(best);
    for (k, stride) in [1, n].into_iter().enumerate() {
        let j = best / stride % n;
        if j == 0 || j + 1 == n {
            continue;
        }
        let [a, b, c] =
            [best - stride, best, best + stride].map(|i| power[i].re.max(f64::MIN_POSITIVE).ln());
        let den = a - 2. * b + c;
        if den < -1e-10 {
            freq[k] += (0.5 * (a - c) / den).clamp(-0.5, 0.5) / g.span_mm();
        }
    }
    freq
}
