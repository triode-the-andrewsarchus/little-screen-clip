//! Build independent total-light measurements without assuming specific
//! analyzer azimuths. For each color solve Aᵀw = (1, 0, 0, 0) on short,
//! disjoint sets of calibrated exposures. Retarder pairs are allowed.
use super::super::Fit;
use nalgebra::{DMatrix, DVector};

const LUMA: [f64; 3] = [0.2126, 0.7152, 0.0722];

impl Fit {
    fn intensity(&self, slots: &[usize]) -> Option<Vec<f64>> {
        let n = if self.full { 4 } else { 3 };
        // Normalize the rows before solving, so relative exposure cannot
        // hide a nearly redundant polarization state.
        let a = DMatrix::from_fn(n, slots.len(), |i, j| {
            let row = self.rows[slots[j]];
            row[i] / row[0]
        });
        let mut target = DVector::zeros(n);
        target[0] = 1.;
        let w = a.clone().svd(true, true).solve(&target, 1e-8).ok()?;
        if (&a * &w - target).norm() > 1e-7 || w.iter().any(|&v| v <= 1e-8) {
            return None;
        }
        Some(
            slots
                .iter()
                .enumerate()
                .map(|(j, &k)| w[j] / self.rows[k][0])
                .collect(),
        )
    }
}

pub(super) struct Group {
    pub slots: Vec<usize>,
    weights: Vec<[f64; 3]>,
    black: f64,
    pub gain: f64,
}

impl Group {
    fn new(fits: &[Fit; 3], gains: &[f32], slots: Vec<usize>) -> Option<Self> {
        let [r, g, b] = fits.each_ref().map(|fit| fit.intensity(&slots));
        let rgb = [r?, g?, b?];
        let mut black = 0.;
        let mut variance = 0.;
        let mut weights = vec![];
        for (j, &slot) in slots.iter().enumerate() {
            weights.push(std::array::from_fn(|c| {
                let w = LUMA[c] * rgb[c][j];
                black += w * fits[c].black[slot];
                let k = w * f64::from(gains[slot]);
                // Scales describe the gain-corrected linear readings.
                variance += (w * fits[c].scales[slot]).powi(2);
                k
            }));
        }
        Some(Self {
            slots,
            weights,
            black,
            gain: variance.sqrt(),
        })
    }

    pub fn read(&self, mut sample: impl FnMut(usize) -> [f32; 3], white: f64) -> f32 {
        let mut value = -self.black;
        for (&k, weights) in self.slots.iter().zip(&self.weights) {
            let rgb = sample(k);
            for (v, w) in rgb.into_iter().zip(weights) {
                if f64::from(v) >= white {
                    return f32::NAN;
                }
                value += f64::from(v) * w;
            }
        }
        value as f32
    }
}

/// Prefer short brackets. Orthogonal axis pairs are tried first, then
/// triplets and four-state combinations. Each shot is used at most once.
pub(super) fn independent(fits: &[Fit; 3], gains: &[f32]) -> Vec<Group> {
    let count = gains.len();
    let mut candidates: Vec<(usize, Group)> = Vec::new();
    for size in 1..=4 {
        for mask in 1_usize..1 << count {
            if mask.count_ones() != size || candidates.iter().any(|(m, _)| m & mask == *m) {
                continue;
            }
            let slots = (0..count).filter(|&k| mask >> k & 1 == 1).collect();
            if let Some(g) = Group::new(fits, gains, slots) {
                candidates.push((mask, g));
            }
        }
    }
    let Some((first, _)) = candidates
        .iter()
        .find(|(m, _)| candidates.iter().any(|(p, _)| m & p == 0))
    else {
        return vec![];
    };
    let mut used = *first;
    let mut selected = Vec::new();
    for (mask, g) in candidates {
        if mask == used && selected.is_empty() || used & mask == 0 {
            used |= mask;
            selected.push(g);
        }
    }
    selected
}
