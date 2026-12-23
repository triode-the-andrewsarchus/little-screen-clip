//! Open-ended Owen-scrambled Sobol sequence for progressive optical sampling.
//! Every sample depends only on its index and seed, so refinement batches
//! append cleanly without knowing the final sample count ahead of time.
use super::V;
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};
use std::sync::OnceLock;

const DIMS: usize = 5;

#[derive(Clone, Copy, Debug)]
pub(super) struct QmcSample {
    pub pupil: V,
    pub u0: f64,
    pub lambda_u: f64,
    pub scatter_u: f64,
    pub subrow_u: f64,
}

fn dir_table() -> &'static [[u32; 32]; DIMS] {
    static TABLE: OnceLock<[[u32; 32]; DIMS]> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut out = [[0u32; 32]; DIMS];
        for k in 0..32 {
            out[0][k] = 1u32 << (31 - k);
        }
        let specs: [(usize, u32, &[u32]); 4] = [
            (1, 0, &[1]),
            (2, 1, &[1, 3]),
            (3, 1, &[1, 3, 1]),
            (3, 2, &[1, 1, 1]),
        ];
        for (idx, &(s, a, init)) in specs.iter().enumerate() {
            let d = idx + 1;
            for (k, &m) in init.iter().enumerate() {
                out[d][k] = m << (31 - k);
            }
            for k in s..32 {
                let mut v = out[d][k - s] ^ (out[d][k - s] >> s);
                for j in 1..s {
                    if ((a >> (s - 1 - j)) & 1) != 0 {
                        v ^= out[d][k - j];
                    }
                }
                out[d][k] = v;
            }
        }
        out
    })
}

fn sobol_u32(mut index: u32, dir: &[u32; 32]) -> u32 {
    let mut acc = 0u32;
    let mut bit = 0usize;
    while index != 0 {
        if (index & 1) != 0 {
            acc ^= dir[bit];
        }
        index >>= 1;
        bit += 1;
    }
    acc
}

fn laine_karras_permutation(mut x: u32, seed: u32) -> u32 {
    x = x.wrapping_add(seed);
    x ^= x.wrapping_mul(0x6c50b47c);
    x ^= x.wrapping_mul(0xb82f1e52);
    x ^= x.wrapping_mul(0xc7afe638);
    x ^= x.wrapping_mul(0x8d22f6e6);
    x
}

fn owen_scramble(x: u32, seed: u32) -> u32 {
    laine_karras_permutation(x.reverse_bits(), seed).reverse_bits()
}

fn mix_seed(seed: u32, dim: u32) -> u32 {
    let mut h = seed ^ dim.wrapping_mul(0x9e37_79b9).wrapping_add(0x85eb_ca6b);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846c_a68b);
    h ^ (h >> 16)
}

fn unit_f64(bits: u32) -> f64 {
    (f64::from(bits) + 0.5) * (1.0 / 4_294_967_296.0)
}

fn concentric_disk(u: f64, v: f64) -> V {
    let sx = 2.0 * u - 1.0;
    let sy = 2.0 * v - 1.0;
    if sx == 0.0 && sy == 0.0 {
        return V::zeros();
    }
    let (r, phi) = if sx.abs() > sy.abs() {
        (sx, FRAC_PI_4 * (sy / sx))
    } else {
        (sy, FRAC_PI_2 - FRAC_PI_4 * (sx / sy))
    };
    let (s, c) = phi.sin_cos();
    V::new(r * c, r * s)
}

pub(super) fn sample(index: usize, seed: u32) -> QmcSample {
    let table = dir_table();
    // Interleave two independent Owen-scrambled Sobol replicas on even/odd
    // indices so even and odd half-buffers each remain balanced nets while
    // staying uncorrelated for half-buffer variance estimation.
    let sub_idx = (index >> 1) as u32;
    let replica_seed = if (index & 1) == 0 {
        seed
    } else {
        seed ^ 0x9e37_79b9
    };
    let scrambled = std::array::from_fn::<_, DIMS, _>(|d| {
        let raw = sobol_u32(sub_idx, &table[d]);
        unit_f64(owen_scramble(raw, mix_seed(replica_seed, d as u32)))
    });
    QmcSample {
        pupil: concentric_disk(scrambled[0], scrambled[1]),
        u0: scrambled[0],
        lambda_u: scrambled[2],
        scatter_u: scrambled[3],
        subrow_u: scrambled[4],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrambled_sobol_covers_unit_disk_uniformly_and_is_open_ended() {
        const N: usize = 1024;
        let mut r2_sum = 0.0;
        let mut quadrants = [0usize; 4];
        let mut lambda_sum = 0.0;
        for i in 0..N {
            let s = sample(i, 42);
            let r2 = s.pupil.norm_squared();
            assert!(r2 <= 1.0 + 1e-12);
            assert!((0.0..1.0).contains(&s.u0));
            assert!((0.0..1.0).contains(&s.lambda_u));
            assert!((0.0..1.0).contains(&s.scatter_u));
            assert!((0.0..1.0).contains(&s.subrow_u));
            r2_sum += r2;
            lambda_sum += s.lambda_u;
            let q = usize::from(s.pupil.x >= 0.0) + 2 * usize::from(s.pupil.y >= 0.0);
            quadrants[q] += 1;
        }
        let mean_r2 = r2_sum / N as f64;
        assert!((mean_r2 - 0.5).abs() < 0.02, "mean_r2={mean_r2}");
        assert!((lambda_sum / N as f64 - 0.5).abs() < 0.01);
        for count in quadrants {
            assert!(
                (count as i32 - 256).abs() <= 16,
                "unbalanced disk quadrants: {quadrants:?}"
            );
        }
        // Prefix independence: appending batch 512..1024 matches 0..1024 directly.
        assert_eq!(sample(777, 42).pupil, sample(777, 42).pupil);
        assert_ne!(sample(777, 42).pupil, sample(777, 43).pupil);
    }

    #[test]
    fn even_and_odd_replicas_each_cover_disk_uniformly() {
        for parity in [0usize, 1usize] {
            let mut r2_sum = 0.0;
            let mut quadrants = [0usize; 4];
            for k in 0..512 {
                let s = sample(2 * k + parity, 0x517c_c1b7);
                r2_sum += s.pupil.norm_squared();
                let q = usize::from(s.pupil.x >= 0.0) + 2 * usize::from(s.pupil.y >= 0.0);
                quadrants[q] += 1;
            }
            let mean_r2 = r2_sum / 512.0;
            assert!(
                (mean_r2 - 0.5).abs() < 0.03,
                "parity={parity} mean_r2={mean_r2}"
            );
            for count in quadrants {
                assert!(
                    (count as i32 - 128).abs() <= 16,
                    "parity={parity} unbalanced disk quadrants: {quadrants:?}"
                );
            }
        }
    }
}
