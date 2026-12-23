//! Variance-guided SVGF-style edge-stopping à-trous wavelet denoiser in linear RGB.
use std::sync::atomic::{AtomicBool, Ordering};

const KERNEL_1D: [f32; 3] = [0.25, 0.5, 0.25];

/// Smooth noisy regions weighted by per-pixel sample variance while leaving
/// near-zero-variance pixels (`<= 1e-8`) bit-exact and stopping at sharp edges.
pub fn atrous_variance_guided(
    linear: &[[f32; 3]],
    variance: &[f32],
    width: usize,
    height: usize,
    strength: f32,
    passes: usize,
    cancel: &AtomicBool,
) -> Option<Vec<[f32; 3]>> {
    let count = width.saturating_mul(height);
    if width == 0
        || height == 0
        || linear.len() != count
        || variance.len() != count
        || !strength.is_finite()
        || strength <= 0.0
        || passes == 0
    {
        return Some(linear.to_vec());
    }

    let sharp: Vec<bool> = variance
        .iter()
        .map(|&v| !v.is_finite() || v <= 1e-8)
        .collect();
    let mut var_cur = prefilter_variance(variance, width, height);
    let mut var_next = vec![0.0_f32; count];
    let mut src = linear.to_vec();
    let mut dst = vec![[0.0_f32; 3]; count];

    for pass in 0..passes.min(6) {
        let step = (1usize << pass) as isize;
        for y in 0..height {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            for x in 0..width {
                let idx = y * width + x;
                let center_var = var_cur[idx];
                if sharp[idx] || center_var <= 1e-8 {
                    dst[idx] = src[idx];
                    var_next[idx] = 0.0;
                    continue;
                }
                let c0 = src[idx];
                let l0 = luma(c0);
                let sigma = (1.5 * strength * center_var.sqrt()).max(1e-5);
                let inv_sigma = 1.0 / sigma;

                let mut sum_rgb = [0.0_f32; 3];
                let mut sum_w = 0.0_f32;
                let mut sum_w2_v = 0.0_f32;

                for (ky, &wy) in KERNEL_1D.iter().enumerate() {
                    let ny = y as isize + (ky as isize - 1) * step;
                    if ny < 0 || ny >= height as isize {
                        continue;
                    }
                    let row = ny as usize * width;
                    for (kx, &wx) in KERNEL_1D.iter().enumerate() {
                        let nx = x as isize + (kx as isize - 1) * step;
                        if nx < 0 || nx >= width as isize {
                            continue;
                        }
                        let n_idx = row + nx as usize;
                        let c1 = src[n_idx];
                        let dist = if n_idx == idx {
                            0.0
                        } else {
                            let d_luma = (luma(c1) - l0).abs();
                            let d_max = (c1[0] - c0[0])
                                .abs()
                                .max((c1[1] - c0[1]).abs())
                                .max((c1[2] - c0[2]).abs());
                            0.5 * (d_luma + d_max)
                        };
                        let w = wx * wy * (-dist * inv_sigma).exp();
                        for c in 0..3 {
                            sum_rgb[c] += c1[c] * w;
                        }
                        sum_w += w;
                        sum_w2_v += w * w * var_cur[n_idx].max(0.0);
                    }
                }
                if sum_w > 0.0 {
                    let inv_w = 1.0 / sum_w;
                    dst[idx] = [sum_rgb[0] * inv_w, sum_rgb[1] * inv_w, sum_rgb[2] * inv_w];
                    var_next[idx] = sum_w2_v * inv_w * inv_w;
                } else {
                    dst[idx] = c0;
                    var_next[idx] = center_var;
                }
            }
        }
        std::mem::swap(&mut src, &mut dst);
        std::mem::swap(&mut var_cur, &mut var_next);
    }

    Some(src)
}

fn prefilter_variance(variance: &[f32], width: usize, height: usize) -> Vec<f32> {
    let mut out = vec![0.0_f32; variance.len()];
    for y in 0..height {
        for x in 0..width {
            let mut sum = 0.0_f32;
            let mut wsum = 0.0_f32;
            for (ky, &wy) in KERNEL_1D.iter().enumerate() {
                let ny = y as isize + ky as isize - 1;
                if ny < 0 || ny >= height as isize {
                    continue;
                }
                let row = ny as usize * width;
                for (kx, &wx) in KERNEL_1D.iter().enumerate() {
                    let nx = x as isize + kx as isize - 1;
                    if nx < 0 || nx >= width as isize {
                        continue;
                    }
                    let v = variance[row + nx as usize];
                    if v.is_finite() {
                        let w = wx * wy;
                        sum += v.max(0.0) * w;
                        wsum += w;
                    }
                }
            }
            out[y * width + x] = if wsum > 0.0 { sum / wsum } else { 0.0 };
        }
    }
    out
}

#[inline]
fn luma(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_variance_pixels_stay_bit_exact() {
        let w = 32;
        let h = 24;
        let img: Vec<[f32; 3]> = (0..w * h)
            .map(|i| {
                let v = if ((i % w) + (i / w)) % 2 == 0 {
                    0.9
                } else {
                    0.1
                };
                [v, v * 0.5, 0.2]
            })
            .collect();
        let var = vec![0.0_f32; w * h];
        let out =
            atrous_variance_guided(&img, &var, w, h, 1.5, 4, &AtomicBool::new(false)).unwrap();
        assert_eq!(out, img);
    }

    #[test]
    fn noisy_step_edge_reduces_mse_while_preserving_edge_contrast_and_hdr() {
        let w = 64;
        let h = 32;
        let clean: Vec<[f32; 3]> = (0..w * h)
            .map(|i| {
                let x = i % w;
                if x < w / 2 {
                    [0.2, 0.2, 0.2]
                } else {
                    [2.4, 2.4, 2.4]
                }
            })
            .collect();
        let noisy: Vec<[f32; 3]> = clean
            .iter()
            .enumerate()
            .map(|(i, &c)| {
                let hash = ((i as u32)
                    .wrapping_mul(1_664_525)
                    .wrapping_add(1_013_904_223))
                    >> 16;
                let jitter = (f32::from((hash & 255) as u8) / 255.0 - 0.5) * 0.24;
                [c[0] + jitter, c[1] + jitter, c[2] + jitter]
            })
            .collect();
        let var = vec![0.01_f32; w * h];
        let denoised =
            atrous_variance_guided(&noisy, &var, w, h, 1.2, 4, &AtomicBool::new(false)).unwrap();

        let mse = |img: &[[f32; 3]]| -> f32 {
            img.iter()
                .zip(&clean)
                .map(|(a, b)| (a[0] - b[0]).powi(2))
                .sum::<f32>()
                / (w * h) as f32
        };
        assert!(
            mse(&denoised) < 0.35 * mse(&noisy),
            "mse noisy={} denoised={}",
            mse(&noisy),
            mse(&denoised)
        );
        // Step edge contrast across x = 31 -> 32 stays sharp and HDR (> 1.0) is intact.
        let left = denoised[16 * w + (w / 2 - 1)][0];
        let right = denoised[16 * w + (w / 2)][0];
        assert!(left < 0.35 && right > 2.2, "left={left}, right={right}");

        assert!(
            atrous_variance_guided(&noisy, &var, w, h, 1.0, 4, &AtomicBool::new(true)).is_none()
        );
    }
}
