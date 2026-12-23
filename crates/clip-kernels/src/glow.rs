//! SIMD HDR ray capsule splatting, multi-scale Gaussian bloom, and filmic tone mapping.
use fearless_simd::{Level, Simd, dispatch, prelude::*};
use fearless_simd_macros::simd;

/// Single ray segment in bench world coordinates (`mm`), ready for GPU instancing or CPU SIMD splatting.
///
/// Convention: `width_px > 0.0` represents a continuous physical-irradiance source ray whose brightness scales
/// inversely with world-to-pixel zoom (`gain = scale_px`); `width_px < 0.0` represents a screen-space
/// `SingleRay` beam with fixed pixel radius `width_px.abs()` and zoom-invariant brightness.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlowSegment {
    pub a: [f32; 2],
    pub b: [f32; 2],
    pub rgb: [f32; 3],
    pub width_px: f32,
}

const _: () = assert!(std::mem::size_of::<GlowSegment>() == 32);

#[inline(always)]
fn smoothstep01(t: f32) -> f32 {
    let u = t.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

/// Evaluate `exp(-u)` accurately for `u >= 0.0` in SIMD registers using `exp(-u/16)^16`.
#[inline(always)]
fn simd_exp_neg<S: Simd>(simd: S, u: S::f32s) -> S::f32s {
    let zero = S::f32s::splat(simd, 0.0);
    let max_u = S::f32s::splat(simd, 18.0);
    let clamped = u.max(zero).min(max_u);
    let z = clamped * S::f32s::splat(simd, 1.0 / 16.0);
    let mut p = S::f32s::splat(simd, 1.0 / 720.0);
    p = p * z + S::f32s::splat(simd, -1.0 / 120.0);
    p = p * z + S::f32s::splat(simd, 1.0 / 24.0);
    p = p * z + S::f32s::splat(simd, -1.0 / 6.0);
    p = p * z + S::f32s::splat(simd, 0.5);
    p = p * z + S::f32s::splat(simd, -1.0);
    p = p * z + S::f32s::splat(simd, 1.0);
    p = p * p;
    p = p * p;
    p = p * p;
    p = p * p;
    let active = u.simd_lt(max_u);
    active.select(p, zero)
}

/// Splat linear HDR ray segments into `accum` (`width * height` RGB f32 pixels, top-down).
pub fn splat_segments_simd(
    accum: &mut [[f32; 3]],
    width: usize,
    height: usize,
    segments: &[GlowSegment],
    center: [f32; 2],
    scale_px: f32,
) {
    if width == 0
        || height == 0
        || accum.len() != width * height
        || segments.is_empty()
        || !scale_px.is_finite()
        || scale_px <= 0.0
    {
        return;
    }
    dispatch!(Level::new(), simd => {
        splat_segments_impl(simd, accum, width, height, segments, center, scale_px);
    });
}

#[simd]
fn splat_segments_impl<S: Simd>(
    simd: S,
    accum: &mut [[f32; 3]],
    width: usize,
    height: usize,
    segments: &[GlowSegment],
    center: [f32; 2],
    scale_px: f32,
) {
    let lanes = S::f32s::LEN;
    let half_w = 0.5 * width as f32;
    let half_h = 0.5 * height as f32;
    let offsets = S::f32s::from_fn(simd, |k| k as f32);
    let zero = S::f32s::splat(simd, 0.0);
    let one = S::f32s::splat(simd, 1.0);
    let two = S::f32s::splat(simd, 2.0);
    let three = S::f32s::splat(simd, 3.0);
    let half = S::f32s::splat(simd, 0.5);
    let norm_const = (2.0 / std::f32::consts::PI).sqrt();

    for seg in segments {
        let pax = half_w + (seg.a[0] - center[0]) * scale_px;
        let pay = half_h + (seg.a[1] - center[1]) * scale_px;
        let pbx = half_w + (seg.b[0] - center[0]) * scale_px;
        let pby = half_h + (seg.b[1] - center[1]) * scale_px;
        let dx = pbx - pax;
        let dy = pby - pay;
        let len_sq = dx * dx + dy * dy;
        if !len_sq.is_finite() || len_sq <= 1e-8 {
            continue;
        }
        let len = len_sq.sqrt();
        let dir_x = dx / len;
        let dir_y = dy / len;
        let radius = seg.width_px.abs().max(0.75);
        let pad = radius * 3.0 + 1.5;

        let x_min = (pax.min(pbx) - pad).floor().max(0.0) as isize;
        let x_max = (pax.max(pbx) + pad).ceil().min((width - 1) as f32) as isize;
        let y_min = (pay.min(pby) - pad).floor().max(0.0) as isize;
        let y_max = (pay.max(pby) + pad).ceil().min((height - 1) as f32) as isize;
        if x_min > x_max || y_min > y_max {
            continue;
        }

        let gain = if seg.width_px < 0.0 { 2.5 } else { scale_px };
        let scale = gain * norm_const / radius;
        let rgb = [seg.rgb[0] * scale, seg.rgb[1] * scale, seg.rgb[2] * scale];
        if rgb[0] <= 0.0 && rgb[1] <= 0.0 && rgb[2] <= 0.0 {
            continue;
        }

        let inv_r = 1.0 / radius;
        let neg_two_inv_r2 = S::f32s::splat(simd, 2.0 * inv_r * inv_r);
        let v_dir_x = S::f32s::splat(simd, dir_x);
        let v_dir_y = S::f32s::splat(simd, dir_y);
        let v_pax = S::f32s::splat(simd, pax);
        let v_len_plus = S::f32s::splat(simd, len + 0.5);

        for y in y_min as usize..=y_max as usize {
            let row = y * width;
            let rel_y = y as f32 + 0.5 - pay;
            let t_y = rel_y * dir_y;
            let d_y = rel_y * dir_x;
            let mut x = x_min as usize;
            let x_end = x_max as usize + 1;

            while x + lanes <= x_end {
                let px = S::f32s::splat(simd, x as f32 + 0.5) + offsets;
                let rel_x = px - v_pax;
                let t = rel_x * v_dir_x + S::f32s::splat(simd, t_y);
                let d = S::f32s::splat(simd, d_y) - rel_x * v_dir_y;

                let u0 = (t + half).max(zero).min(one);
                let s0 = u0 * u0 * (three - two * u0);
                let u1 = (v_len_plus - t).max(zero).min(one);
                let s1 = u1 * u1 * (three - two * u1);
                let w = s0 * s1 * simd_exp_neg(simd, d * d * neg_two_inv_r2);
                let ws = w.as_slice();
                for k in 0..lanes {
                    let wk = ws[k];
                    let dst = &mut accum[row + x + k];
                    dst[0] += rgb[0] * wk;
                    dst[1] += rgb[1] * wk;
                    dst[2] += rgb[2] * wk;
                }
                x += lanes;
            }

            while x < x_end {
                let rel_x = x as f32 + 0.5 - pax;
                let t = rel_x * dir_x + t_y;
                let d = d_y - rel_x * dir_y;
                let along = smoothstep01(t + 0.5) * smoothstep01(len + 0.5 - t);
                let u = 2.0 * (d * inv_r) * (d * inv_r);
                if u < 18.0 && along > 0.0 {
                    let wk = along * (-u).exp();
                    let dst = &mut accum[row + x];
                    dst[0] += rgb[0] * wk;
                    dst[1] += rgb[1] * wk;
                    dst[2] += rgb[2] * wk;
                }
                x += 1;
            }
        }
    }
}

#[inline(always)]
fn linear_to_srgb_u8(v: f32) -> u8 {
    let x = if !v.is_finite() {
        0.0
    } else {
        v.clamp(0.0, 1.0)
    };
    let srgb = if x <= 0.003_130_8 {
        x * 12.92
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    };
    (srgb * 255.0 + 0.5).clamp(0.0, 255.0) as u8
}

#[inline(always)]
pub fn tonemap_pixel(hdr: [f32; 3]) -> [u8; 4] {
    let r = hdr[0].max(0.0);
    let g = hdr[1].max(0.0);
    let b = hdr[2].max(0.0);
    let l = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    if !l.is_finite() || l <= 1e-7 {
        return [0, 0, 0, 0];
    }
    let mapped_l = l / (1.0 + l);
    let scale = mapped_l / l;
    let desat = ((l - 1.5) / (l + 3.5)).clamp(0.0, 0.75);
    let mix = |c: f32| {
        let s = c * scale;
        s + desat * (mapped_l - s)
    };
    [
        linear_to_srgb_u8(mix(r)),
        linear_to_srgb_u8(mix(g)),
        linear_to_srgb_u8(mix(b)),
        // Premultiplied alpha = 0 for additive compositing over the bench dark surface + glass.
        0,
    ]
}

fn downsample_half(
    src: &[[f32; 3]],
    src_w: usize,
    src_h: usize,
    scale: f32,
) -> (Vec<[f32; 3]>, usize, usize) {
    let dst_w = src_w.div_ceil(2).max(1);
    let dst_h = src_h.div_ceil(2).max(1);
    let mut dst = vec![[0.0_f32; 3]; dst_w * dst_h];
    for y in 0..dst_h {
        let sy0 = (2 * y).min(src_h - 1);
        let sy1 = (2 * y + 1).min(src_h - 1);
        for x in 0..dst_w {
            let sx0 = (2 * x).min(src_w - 1);
            let sx1 = (2 * x + 1).min(src_w - 1);
            let p00 = src[sy0 * src_w + sx0];
            let p10 = src[sy0 * src_w + sx1];
            let p01 = src[sy1 * src_w + sx0];
            let p11 = src[sy1 * src_w + sx1];
            let factor = 0.25 * scale;
            dst[y * dst_w + x] = [
                (p00[0] + p10[0] + p01[0] + p11[0]).max(0.0) * factor,
                (p00[1] + p10[1] + p01[1] + p11[1]).max(0.0) * factor,
                (p00[2] + p10[2] + p01[2] + p11[2]).max(0.0) * factor,
            ];
        }
    }
    (dst, dst_w, dst_h)
}

const BLUR_9_WEIGHTS: [f32; 5] = [0.227_027, 0.194_594_6, 0.121_621_6, 0.054_054, 0.016_216];

fn blur_separable_simd(buf: &mut [[f32; 3]], width: usize, height: usize) {
    if width == 0 || height == 0 {
        return;
    }
    dispatch!(Level::new(), simd => {
        blur_separable_impl(simd, buf, width, height);
    });
}

#[simd]
fn blur_separable_impl<S: Simd>(simd: S, buf: &mut [[f32; 3]], width: usize, height: usize) {
    let lanes = S::f32s::LEN;
    let count = width * height;
    let mut r = vec![0.0_f32; count];
    let mut g = vec![0.0_f32; count];
    let mut b = vec![0.0_f32; count];
    for (i, p) in buf.iter().enumerate() {
        r[i] = p[0];
        g[i] = p[1];
        b[i] = p[2];
    }
    let mut tmp_r = vec![0.0_f32; count];
    let mut tmp_g = vec![0.0_f32; count];
    let mut tmp_b = vec![0.0_f32; count];

    // Horizontal pass with clamped edges; vectorize interior [4 .. width - 4].
    for y in 0..height {
        let row = y * width;
        let interior_end = width.saturating_sub(4);
        let mut x = 4.min(width);
        while x + lanes <= interior_end {
            let mut acc_r = S::f32s::from_slice(simd, &r[row + x..row + x + lanes])
                * S::f32s::splat(simd, BLUR_9_WEIGHTS[0]);
            let mut acc_g = S::f32s::from_slice(simd, &g[row + x..row + x + lanes])
                * S::f32s::splat(simd, BLUR_9_WEIGHTS[0]);
            let mut acc_b = S::f32s::from_slice(simd, &b[row + x..row + x + lanes])
                * S::f32s::splat(simd, BLUR_9_WEIGHTS[0]);
            for (k, &wk) in BLUR_9_WEIGHTS.iter().enumerate().skip(1) {
                let vw = S::f32s::splat(simd, wk);
                let l_idx = row + x - k;
                let r_idx = row + x + k;
                acc_r += (S::f32s::from_slice(simd, &r[l_idx..l_idx + lanes])
                    + S::f32s::from_slice(simd, &r[r_idx..r_idx + lanes]))
                    * vw;
                acc_g += (S::f32s::from_slice(simd, &g[l_idx..l_idx + lanes])
                    + S::f32s::from_slice(simd, &g[r_idx..r_idx + lanes]))
                    * vw;
                acc_b += (S::f32s::from_slice(simd, &b[l_idx..l_idx + lanes])
                    + S::f32s::from_slice(simd, &b[r_idx..r_idx + lanes]))
                    * vw;
            }
            tmp_r[row + x..row + x + lanes].copy_from_slice(acc_r.as_slice());
            tmp_g[row + x..row + x + lanes].copy_from_slice(acc_g.as_slice());
            tmp_b[row + x..row + x + lanes].copy_from_slice(acc_b.as_slice());
            x += lanes;
        }
        for bx in (0..4.min(width)).chain(x..width) {
            let mut sr = r[row + bx] * BLUR_9_WEIGHTS[0];
            let mut sg = g[row + bx] * BLUR_9_WEIGHTS[0];
            let mut sb = b[row + bx] * BLUR_9_WEIGHTS[0];
            for (k, &wk) in BLUR_9_WEIGHTS.iter().enumerate().skip(1) {
                let xl = bx.saturating_sub(k);
                let xr = (bx + k).min(width - 1);
                sr += (r[row + xl] + r[row + xr]) * wk;
                sg += (g[row + xl] + g[row + xr]) * wk;
                sb += (b[row + xl] + b[row + xr]) * wk;
            }
            tmp_r[row + bx] = sr;
            tmp_g[row + bx] = sg;
            tmp_b[row + bx] = sb;
        }
    }

    // Vertical pass: each row chunk in SIMD across x.
    for y in 0..height {
        let out_row = y * width;
        let w0 = S::f32s::splat(simd, BLUR_9_WEIGHTS[0]);
        let mut x = 0;
        while x + lanes <= width {
            let mut acc_r =
                S::f32s::from_slice(simd, &tmp_r[out_row + x..out_row + x + lanes]) * w0;
            let mut acc_g =
                S::f32s::from_slice(simd, &tmp_g[out_row + x..out_row + x + lanes]) * w0;
            let mut acc_b =
                S::f32s::from_slice(simd, &tmp_b[out_row + x..out_row + x + lanes]) * w0;
            for (k, &wk) in BLUR_9_WEIGHTS.iter().enumerate().skip(1) {
                let vw = S::f32s::splat(simd, wk);
                let yu = y.saturating_sub(k) * width + x;
                let yd = (y + k).min(height - 1) * width + x;
                acc_r += (S::f32s::from_slice(simd, &tmp_r[yu..yu + lanes])
                    + S::f32s::from_slice(simd, &tmp_r[yd..yd + lanes]))
                    * vw;
                acc_g += (S::f32s::from_slice(simd, &tmp_g[yu..yu + lanes])
                    + S::f32s::from_slice(simd, &tmp_g[yd..yd + lanes]))
                    * vw;
                acc_b += (S::f32s::from_slice(simd, &tmp_b[yu..yu + lanes])
                    + S::f32s::from_slice(simd, &tmp_b[yd..yd + lanes]))
                    * vw;
            }
            let sr = acc_r.as_slice();
            let sg = acc_g.as_slice();
            let sb = acc_b.as_slice();
            for k in 0..lanes {
                buf[out_row + x + k] = [sr[k], sg[k], sb[k]];
            }
            x += lanes;
        }
        while x < width {
            let mut sr = tmp_r[out_row + x] * BLUR_9_WEIGHTS[0];
            let mut sg = tmp_g[out_row + x] * BLUR_9_WEIGHTS[0];
            let mut sb = tmp_b[out_row + x] * BLUR_9_WEIGHTS[0];
            for (k, &wk) in BLUR_9_WEIGHTS.iter().enumerate().skip(1) {
                let yu = y.saturating_sub(k) * width + x;
                let yd = (y + k).min(height - 1) * width + x;
                sr += (tmp_r[yu] + tmp_r[yd]) * wk;
                sg += (tmp_g[yu] + tmp_g[yd]) * wk;
                sb += (tmp_b[yu] + tmp_b[yd]) * wk;
            }
            buf[out_row + x] = [sr, sg, sb];
            x += 1;
        }
    }
}

#[inline(always)]
fn sample_bilinear(buf: &[[f32; 3]], w: usize, h: usize, u: f32, v: f32) -> [f32; 3] {
    let x = (u * w as f32 - 0.5).clamp(0.0, (w - 1) as f32);
    let y = (v * h as f32 - 0.5).clamp(0.0, (h - 1) as f32);
    let x0 = x.floor() as usize;
    let y0 = y.floor() as usize;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;
    let p00 = buf[y0 * w + x0];
    let p10 = buf[y0 * w + x1];
    let p01 = buf[y1 * w + x0];
    let p11 = buf[y1 * w + x1];
    let w00 = (1.0 - fx) * (1.0 - fy);
    let w10 = fx * (1.0 - fy);
    let w01 = (1.0 - fx) * fy;
    let w11 = fx * fy;
    [
        p00[0] * w00 + p10[0] * w10 + p01[0] * w01 + p11[0] * w11,
        p00[1] * w00 + p10[1] * w10 + p01[1] * w01 + p11[1] * w11,
        p00[2] * w00 + p10[2] * w10 + p01[2] * w01 + p11[2] * w11,
    ]
}

/// Add two-level SIMD Gaussian bloom and write additive sRGB `[r, g, b, 0]` bytes.
pub fn tonemap_with_bloom_simd(
    accum: &[[f32; 3]],
    width: usize,
    height: usize,
    exposure: f32,
    bloom_strength: f32,
    out_rgba: &mut [u8],
) {
    let count = width.saturating_mul(height);
    if width == 0 || height == 0 || accum.len() != count || out_rgba.len() != count * 4 {
        return;
    }
    let exposure = if exposure.is_finite() {
        exposure.max(0.0)
    } else {
        1.0
    };
    let bloom = if bloom_strength.is_finite() {
        bloom_strength.max(0.0)
    } else {
        0.0
    };

    if bloom <= 0.0 {
        for (src, dst) in accum.iter().zip(out_rgba.as_chunks_mut::<4>().0) {
            *dst = tonemap_pixel([src[0] * exposure, src[1] * exposure, src[2] * exposure]);
        }
        return;
    }

    let (mut half, hw, hh) = downsample_half(accum, width, height, exposure);
    blur_separable_simd(&mut half, hw, hh);
    let (mut quarter, qw, qh) = downsample_half(&half, hw, hh, 1.0);
    blur_separable_simd(&mut quarter, qw, qh);

    let inv_w = 1.0 / width as f32;
    let inv_h = 1.0 / height as f32;
    for y in 0..height {
        let v = (y as f32 + 0.5) * inv_h;
        for x in 0..width {
            let idx = y * width + x;
            let u = (x as f32 + 0.5) * inv_w;
            let b1 = sample_bilinear(&half, hw, hh, u, v);
            let b2 = sample_bilinear(&quarter, qw, qh, u, v);
            let base = accum[idx];
            let hdr = [
                base[0] * exposure + bloom * (0.60 * b1[0] + 0.40 * b2[0]),
                base[1] * exposure + bloom * (0.60 * b1[1] + 0.40 * b2[1]),
                base[2] * exposure + bloom * (0.60 * b1[2] + 0.40 * b2[2]),
            ];
            let mapped = tonemap_pixel(hdr);
            out_rgba[idx * 4..idx * 4 + 4].copy_from_slice(&mapped);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bent_ray_join_stays_uniform_without_vertex_spike() {
        let w = 120usize;
        let h = 120usize;
        // Both collinear joins and ~25 deg refracted joins must show neither a crack nor a 2x vertex dot.
        for end_y in [0.0_f32, 14.0_f32] {
            let mut accum = vec![[0.0_f32; 3]; w * h];
            let segs = [
                GlowSegment {
                    a: [-30.0, 0.5],
                    b: [0.0, 0.5],
                    rgb: [1.0, 0.5, 0.25],
                    width_px: -2.0,
                },
                GlowSegment {
                    a: [0.0, 0.5],
                    b: [30.0, 0.5 + end_y],
                    rgb: [1.0, 0.5, 0.25],
                    width_px: -2.0,
                },
            ];
            splat_segments_simd(&mut accum, w, h, &segs, [0.0, 0.0], 1.0);
            let interior = accum[60 * w + 45][0];
            let joint_peak = (58..=62)
                .flat_map(|y| (58..=62).map(move |x| (x, y)))
                .map(|(x, y)| accum[y * w + x][0])
                .fold(0.0_f32, f32::max);
            assert!(interior > 0.2, "expected lit interior, got {interior}");
            assert!(
                joint_peak <= interior * 1.15 && joint_peak >= interior * 0.90,
                "end_y={end_y} joint artifact: joint={joint_peak} vs interior={interior}"
            );
        }
    }

    #[test]
    fn tonemap_preserves_spectral_hue_adds_bloom_and_handles_extreme_caustics() {
        let w = 48usize;
        let h = 48usize;
        let mut accum = vec![[0.0_f32; 3]; w * h];
        let mut out = vec![0_u8; w * h * 4];
        tonemap_with_bloom_simd(&accum, w, h, 1.0, 0.3, &mut out);
        assert!(out.iter().all(|&b| b == 0), "dark field must stay zero");

        accum[24 * w + 24] = [100_000.0, 5_000.0, 0.0];
        tonemap_with_bloom_simd(&accum, w, h, 1.0, 0.35, &mut out);
        let center = &out[(24 * w + 24) * 4..(24 * w + 24) * 4 + 4];
        let ring = &out[(24 * w + 27) * 4..(24 * w + 27) * 4 + 4];
        assert_eq!(center[3], 0);
        assert!(center[0] >= center[1] && center[1] > center[2]);
        assert!(ring[0] > 0, "expected bloom halo around bright caustic");

        // Moderate red signal preserves dominant red hue cleanly.
        let mut mod_accum = vec![[0.0_f32; 3]; w * h];
        mod_accum[24 * w + 24] = [0.8, 0.08, 0.0];
        tonemap_with_bloom_simd(&mod_accum, w, h, 1.0, 0.25, &mut out);
        let c = &out[(24 * w + 24) * 4..(24 * w + 24) * 4 + 4];
        assert!(c[0] > c[1] * 2 && c[2] < 10, "unexpected hue shift: {c:?}");
    }
}
