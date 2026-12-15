//! Dimension-agnostic 2D dimensionality reduction via Principal Component Analysis (PCA).
//!
//! Supports arbitrary feature dimensions (e.g. 64-bit d-hash bit-vectors, or 1536-dimensional
//! SigLIP image/text embeddings) without materializing large covariance matrices.

/// Dimension of a difference hash expanded into floating-point coordinates.
pub const DHASH_DIMENSION: usize = 64;
const POWER_ITERATION_MAX_STEPS: usize = 40;
const MIN_NORM_EPSILON: f32 = 1e-7;
const MIN_SPAN_EPSILON: f32 = 1e-5;
const PAIRWISE_DIFF_EPSILON: f32 = 1e-6;
const JITTER_SCALE: f32 = 0.001;
const JITTER_FREQUENCY: f32 = 0.0001;

use std::sync::atomic::{AtomicBool, Ordering};

/// A generalized feature vector representation for similarity clustering.
#[derive(Clone, Debug, PartialEq)]
pub enum FeatureVector {
    /// 64-bit difference hash expanded into 64 zero-centered float coordinates.
    DHash(u64),
    /// Dense float embedding vector (e.g. 1536-dimensional SigLIP embedding).
    Dense(std::sync::Arc<[f32]>),
}

impl FeatureVector {
    /// Converts the feature into a continuous floating-point vector.
    pub fn to_vec(&self) -> Vec<f32> {
        match self {
            Self::DHash(hash) => {
                let mut v = Vec::with_capacity(DHASH_DIMENSION);
                for b in 0..DHASH_DIMENSION {
                    v.push(if (hash & (1u64 << b)) != 0 { 0.5 } else { -0.5 });
                }
                v
            }
            Self::Dense(dense) => dense.to_vec(),
        }
    }

    /// Returns the dimensionality of this feature representation.
    pub fn dimension(&self) -> usize {
        match self {
            Self::DHash(_) => DHASH_DIMENSION,
            Self::Dense(dense) => dense.len(),
        }
    }
}

trait FeatureRow {
    fn dim(&self) -> usize;
    fn dot(&self, v: &[f32]) -> f32;
    fn accumulate(&self, weight: f32, dst: &mut [f32]);
    fn sum_diff_sq(&self, other: &Self, d: usize) -> f32;
}

impl FeatureRow for Vec<f32> {
    fn dim(&self) -> usize {
        self.len()
    }

    fn dot(&self, v: &[f32]) -> f32 {
        self.iter().zip(v.iter()).map(|(a, b)| a * b).sum()
    }

    fn accumulate(&self, weight: f32, dst: &mut [f32]) {
        for (dst_j, &val) in dst.iter_mut().zip(self.iter()) {
            *dst_j += weight * val;
        }
    }

    fn sum_diff_sq(&self, other: &Self, d: usize) -> f32 {
        (0..d)
            .map(|j| {
                let a = self.get(j).copied().unwrap_or(0.0);
                let b = other.get(j).copied().unwrap_or(0.0);
                (a - b).powi(2)
            })
            .sum()
    }
}

impl FeatureRow for FeatureVector {
    fn dim(&self) -> usize {
        self.dimension()
    }

    fn dot(&self, v: &[f32]) -> f32 {
        match self {
            Self::DHash(hash) => {
                let mut acc = 0.0f32;
                for (b, &vb) in v.iter().enumerate().take(DHASH_DIMENSION) {
                    let bit = if (hash & (1u64 << b)) != 0 { 0.5 } else { -0.5 };
                    acc += bit * vb;
                }
                acc
            }
            Self::Dense(dense) => dense.iter().zip(v.iter()).map(|(a, b)| a * b).sum(),
        }
    }

    fn accumulate(&self, weight: f32, dst: &mut [f32]) {
        match self {
            Self::DHash(hash) => {
                for (b, dst_j) in dst.iter_mut().enumerate().take(DHASH_DIMENSION) {
                    let bit = if (hash & (1u64 << b)) != 0 { 0.5 } else { -0.5 };
                    *dst_j += weight * bit;
                }
            }
            Self::Dense(dense) => {
                for (dst_j, &val) in dst.iter_mut().zip(dense.iter()) {
                    *dst_j += weight * val;
                }
            }
        }
    }

    fn sum_diff_sq(&self, other: &Self, d: usize) -> f32 {
        let get = |fv: &FeatureVector, j: usize| -> f32 {
            match fv {
                FeatureVector::DHash(hash) => {
                    if j < DHASH_DIMENSION {
                        if (hash & (1u64 << j)) != 0 { 0.5 } else { -0.5 }
                    } else {
                        0.0
                    }
                }
                FeatureVector::Dense(dense) => dense.get(j).copied().unwrap_or(0.0),
            }
        };
        (0..d).map(|j| (get(self, j) - get(other, j)).powi(2)).sum()
    }
}

/// Projects arbitrary feature vectors into continuous 2D coordinates `(x, y)`.
///
/// Computes the principal components via matrix-free power iteration:
/// $C v = \frac{1}{N} X^T (X v)$
/// which scales as $O(N \cdot D)$ rather than $O(D^2)$, gracefully handling 64-d hashes,
/// 728-d Gemma embeddings, or 1536-d embeddings without copying feature matrices.
#[cfg(any(test, feature = "test-support"))]
pub fn project_features_to_2d(features: &[Vec<f32>], cancelled: &AtomicBool) -> Vec<(f32, f32)> {
    project_rows_to_2d(features, cancelled)
}

/// Projects [`FeatureVector`] slices directly into 2D coordinates without copying dense matrices.
pub fn project_feature_vectors_to_2d(
    features: &[FeatureVector],
    cancelled: &AtomicBool,
) -> Vec<(f32, f32)> {
    project_rows_to_2d(features, cancelled)
}

fn project_rows_to_2d<F: FeatureRow>(features: &[F], cancelled: &AtomicBool) -> Vec<(f32, f32)> {
    if cancelled.load(Ordering::Relaxed) {
        return Vec::new();
    }
    let n = features.len();
    if n == 0 {
        return Vec::new();
    }
    if n == 1 {
        return vec![(0.0, 0.0)];
    }

    let d = features.iter().map(FeatureRow::dim).max().unwrap_or(0);
    if d == 0 {
        return vec![(0.0, 0.0); n];
    }

    if n == 2 {
        let diff = features[0].sum_diff_sq(&features[1], d);
        if diff < PAIRWISE_DIFF_EPSILON {
            return vec![(-0.5, 0.0), (0.5, 0.0)];
        }
        return vec![(-1.0, 0.0), (1.0, 0.0)];
    }

    let inv_n = 1.0 / n as f32;
    let Some(means) = compute_means(features, d, cancelled) else {
        return Vec::new();
    };

    // 3. Power iteration for 1st principal component e1
    // Matrix-free: C v = 1/N * X_centered^T * (X_centered * v)
    let Some(e1) = power_iteration(features, &means, d, None, 0.0, cancelled) else {
        return Vec::new();
    };

    // Lambda1 = 1/N * ||X_centered * e1||^2
    let Some(x_e1) = centered_mat_vec_mul(features, &means, &e1, cancelled) else {
        return Vec::new();
    };
    let lambda1: f32 = x_e1.iter().map(|&val| val * val).sum::<f32>() * inv_n;

    // 4. Power iteration for 2nd principal component e2 with deflation
    let Some(e2) = power_iteration(features, &means, d, Some(&e1), lambda1, cancelled) else {
        return Vec::new();
    };

    // 5. Project each sample onto e1 and e2
    let mean_e1: f32 = means.iter().zip(e1.iter()).map(|(m, &a)| m * a).sum();
    let mean_e2: f32 = means.iter().zip(e2.iter()).map(|(m, &a)| m * a).sum();
    let mut coords = Vec::with_capacity(n);
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;

    for (i, row) in features.iter().enumerate() {
        if i & 255 == 0 && cancelled.load(Ordering::Relaxed) {
            return Vec::new();
        }
        let mut x = row.dot(&e1) - mean_e1;
        let mut y = row.dot(&e2) - mean_e2;

        // Deterministic tiny jitter so duplicate points don't occupy identical float coords
        let jitter = (i as f32 * JITTER_FREQUENCY).sin() * JITTER_SCALE;
        x += jitter;
        y += (i as f32 * JITTER_FREQUENCY).cos() * JITTER_SCALE;

        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
        coords.push((x, y));
    }

    // 6. Normalize to [-1.0, 1.0]
    let span_x = (max_x - min_x).max(MIN_SPAN_EPSILON);
    let span_y = (max_y - min_y).max(MIN_SPAN_EPSILON);
    for (x, y) in &mut coords {
        *x = ((*x - min_x) / span_x) * 2.0 - 1.0;
        *y = ((*y - min_y) / span_y) * 2.0 - 1.0;
    }

    coords
}

/// Projects 64-bit difference hashes into continuous 2D coordinates.
#[cfg(any(test, feature = "test-support"))]
pub fn project_hashes_to_2d(hashes: &[u64]) -> Vec<(f32, f32)> {
    let features: Vec<Vec<f32>> = hashes
        .iter()
        .map(|&h| FeatureVector::DHash(h).to_vec())
        .collect();
    project_features_to_2d(&features, &AtomicBool::new(false))
}

fn compute_means<F: FeatureRow>(
    features: &[F],
    d: usize,
    cancelled: &AtomicBool,
) -> Option<Vec<f32>> {
    let n = features.len();
    let mut means = vec![0.0f32; d];
    for (i, feat) in features.iter().enumerate() {
        if i & 255 == 0 && cancelled.load(Ordering::Relaxed) {
            return None;
        }
        feat.accumulate(1.0, &mut means);
    }
    let inv_n = 1.0 / (n as f32);
    for m in &mut means {
        *m *= inv_n;
    }
    Some(means)
}

fn power_iteration<F: FeatureRow>(
    features: &[F],
    means: &[f32],
    d: usize,
    deflate_against: Option<&[f32]>,
    deflate_lambda: f32,
    cancelled: &AtomicBool,
) -> Option<Vec<f32>> {
    let mut v = vec![0.0f32; d];
    for (i, val) in v.iter_mut().enumerate() {
        // Aperiodic deterministic seed so block-symmetric clusters never start orthogonal to PC1.
        let idx = i as f32 + 1.0;
        *val = (idx * std::f32::consts::LN_2).sin() + 0.35 * (idx * std::f32::consts::SQRT_2).cos();
    }
    if let Some(other) = deflate_against {
        orthogonalize(&mut v, other);
    }
    normalize(&mut v);

    let n = features.len();
    let inv_n = 1.0 / (n as f32);

    for _ in 0..POWER_ITERATION_MAX_STEPS {
        if cancelled.load(Ordering::Relaxed) {
            return None;
        }
        // y = X_centered * v (N x 1)
        let y = centered_mat_vec_mul(features, means, &v, cancelled)?;

        // w = 1/N * X_centered^T * y = 1/N * (X^T * y - (sum y) * mean)
        let mut w = vec![0.0f32; d];
        let mut sum_y = 0.0f32;
        for (i, row) in features.iter().enumerate() {
            if i & 255 == 0 && cancelled.load(Ordering::Relaxed) {
                return None;
            }
            let y_i = y[i];
            sum_y += y_i;
            row.accumulate(y_i, &mut w);
        }
        for (wj, &mj) in w.iter_mut().zip(means.iter()) {
            *wj = (*wj - sum_y * mj) * inv_n;
        }

        // Deflate if needed: w' = w - lambda * e1 * (e1 . v)
        if let Some(other) = deflate_against {
            let dot: f32 = other.iter().zip(v.iter()).map(|(a, b)| a * b).sum();
            let factor = deflate_lambda * dot;
            for (wj, &oj) in w.iter_mut().zip(other.iter()) {
                *wj -= factor * oj;
            }
            orthogonalize(&mut w, other);
        }

        if !normalize(&mut w) {
            break;
        }
        v = w;
    }
    Some(v)
}

fn centered_mat_vec_mul<F: FeatureRow>(
    features: &[F],
    means: &[f32],
    v: &[f32],
    cancelled: &AtomicBool,
) -> Option<Vec<f32>> {
    let mean_dot_v: f32 = means.iter().zip(v.iter()).map(|(m, &vi)| m * vi).sum();
    let mut y = Vec::with_capacity(features.len());
    for (i, row) in features.iter().enumerate() {
        if i & 255 == 0 && cancelled.load(Ordering::Relaxed) {
            return None;
        }
        y.push(row.dot(v) - mean_dot_v);
    }
    Some(y)
}

fn orthogonalize(v: &mut [f32], other: &[f32]) {
    let dot: f32 = v.iter().zip(other.iter()).map(|(a, b)| a * b).sum();
    for (vi, &oi) in v.iter_mut().zip(other.iter()) {
        *vi -= dot * oi;
    }
}

fn normalize(v: &mut [f32]) -> bool {
    let norm_sq: f32 = v.iter().map(|&x| x * x).sum();
    let norm = norm_sq.sqrt();
    if norm < MIN_NORM_EPSILON {
        return false;
    }
    let inv_norm = 1.0 / norm;
    for x in v.iter_mut() {
        *x *= inv_norm;
    }
    true
}
