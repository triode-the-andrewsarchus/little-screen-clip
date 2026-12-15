//! SIMD projection used by Dadaspec (see little-clip-core/LICENSE-dadaspec).
use fearless_simd::{Level, Simd, dispatch, prelude::*};
use fearless_simd_macros::simd;
use realfft::num_complex::Complex32;

pub const FFT: usize = 2048;
pub const MELS: usize = 30;

pub struct MelFilter {
    pub first: usize,
    pub weights: Vec<f32>,
}

pub fn window_samples(samples: &[f32], window: &[f32], output: &mut [f32]) {
    dispatch!(Level::new(), simd => window_simd(simd, samples, window, output));
}

pub fn mel_spectrum(
    spectrum: &[Complex32],
    filters: &[MelFilter],
    pending: &mut [f32; MELS],
    merge: usize,
) {
    dispatch!(Level::new(), simd => mel_simd(simd, spectrum, filters, pending, merge));
}

#[simd]
fn mel_simd<S: Simd>(
    simd: S,
    spectrum: &[Complex32],
    filters: &[MelFilter],
    pending: &mut [f32; MELS],
    merge: usize,
) {
    let mut powers = [0.0; FFT / 2 + 1];
    // Compute each bin's magnitude once, shared by neighboring mel triangles.
    for (power, bin) in powers.iter_mut().zip(spectrum) {
        *power = bin.norm_sqr();
    }
    let lanes = S::f32s::LEN;
    for (mel, filter) in filters.iter().enumerate() {
        let values = &powers[filter.first..filter.first + filter.weights.len()];
        let mut values = values.chunks_exact(lanes);
        let mut weights = filter.weights.chunks_exact(lanes);
        let mut sum = S::f32s::splat(simd, 0.0);
        for (values, weights) in values.by_ref().zip(weights.by_ref()) {
            sum += S::f32s::from_slice(simd, values) * S::f32s::from_slice(simd, weights);
        }
        let tail: f32 = values
            .remainder()
            .iter()
            .zip(weights.remainder())
            .map(|(value, weight)| value * weight)
            .sum();
        pending[mel] += (sum.reduce_sum() + tail) / merge as f32;
    }
}

#[simd]
fn window_simd<S: Simd>(simd: S, samples: &[f32], window: &[f32], output: &mut [f32]) {
    let lanes = S::f32s::LEN;
    let first = output.len() / lanes * lanes;
    let mut chunks = output.chunks_exact_mut(lanes);
    for ((out, samples), window) in chunks
        .by_ref()
        .zip(samples.chunks_exact(lanes))
        .zip(window.chunks_exact(lanes))
    {
        let values = S::f32s::from_slice(simd, samples);
        let finite = values.is_finite().select(values, S::f32s::splat(simd, 0.0));
        (finite * S::f32s::from_slice(simd, window)).store_slice(out);
    }
    for (index, out) in chunks.into_remainder().iter_mut().enumerate() {
        let value = samples[first + index];
        *out = if value.is_finite() {
            value * window[first + index]
        } else {
            0.0
        };
    }
}
