//! Unitary, centered FFT with bounded worker parallelism and reusable plans.
use crate::C;
use rayon::prelude::*;
use rustfft::{Fft, FftPlanner};
use std::sync::{Arc, Mutex, OnceLock};

pub(super) fn plan(n: usize, inverse: bool) -> Arc<dyn Fft<f64>> {
    static PLANNER: OnceLock<Mutex<FftPlanner<f64>>> = OnceLock::new();
    let mut planner = PLANNER
        .get_or_init(|| Mutex::new(FftPlanner::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if inverse {
        planner.plan_fft_inverse(n)
    } else {
        planner.plan_fft_forward(n)
    }
}

fn rows(data: &mut [C], fft: &dyn Fft<f64>, parallel: bool) {
    let scratch = || vec![C::default(); fft.get_inplace_scratch_len()];
    let process = |s: &mut Vec<C>, block: &mut [C]| {
        // The blocks start on even rows. Do the initial centering
        // alongside the row FFT while the same lines are in cache.
        for (y, row) in block.chunks_exact_mut(fft.len()).enumerate() {
            for z in row.iter_mut().skip(1 - y % 2).step_by(2) {
                *z = -*z;
            }
        }
        fft.process_with_scratch(block, s);
    };
    if parallel {
        data.par_chunks_mut(fft.len() * 16)
            .for_each_init(scratch, process);
    } else {
        process(&mut scratch(), data);
    }
}

// For a native photograph, split each row into non-overlapping runs.
// A worker owns the same run across all rows. Gather complete columns
// into contiguous scratch, transform, and return them to their original
// positions. Storage scales with the strip width, plus one slice per run.
fn columns(data: &mut [C], fft: &dyn Fft<f64>, parallel: bool) {
    const WIDTH: usize = 32;
    let n = fft.len();
    let mut strips: Vec<Vec<&mut [C]>> = (0..n.div_ceil(WIDTH))
        .map(|_| Vec::with_capacity(n))
        .collect();
    for row in data.chunks_exact_mut(n) {
        for (strip, run) in strips.iter_mut().zip(row.chunks_mut(WIDTH)) {
            strip.push(run);
        }
    }
    let scratch = || {
        (
            vec![C::default(); WIDTH * n],
            vec![C::default(); fft.get_inplace_scratch_len()],
        )
    };
    let apply = |(columns, work): &mut (Vec<C>, Vec<C>), strip| {
        transform_strip(fft, strip, columns, work);
    };
    if parallel {
        strips.into_par_iter().for_each_init(scratch, apply);
    } else {
        let mut tmp = scratch();
        for strip in strips {
            apply(&mut tmp, strip);
        }
    }
}

fn transform_strip(
    fft: &dyn Fft<f64>,
    mut strip: Vec<&mut [C]>,
    columns: &mut [C],
    work: &mut [C],
) {
    let n = fft.len();
    let width = strip[0].len();
    let tmp = &mut columns[..n * width];
    // Short groups avoid hammering a single cache set when the
    // matrix row stride is also a large power of two.
    for (group, cols) in tmp.chunks_mut(8 * n).enumerate() {
        for (j, run) in strip.iter().enumerate() {
            for (x, z) in run[group * 8..].iter().take(8).enumerate() {
                cols[x * n + j] = *z;
            }
        }
    }
    fft.process_with_scratch(tmp, work);
    let gain = 1. / n as f64;
    for (group, cols) in tmp.chunks(8 * n).enumerate() {
        for (j, run) in strip.iter_mut().enumerate() {
            let mut sign = if j % 2 == 0 { gain } else { -gain };
            for (x, z) in run[group * 8..].iter_mut().take(8).enumerate() {
                *z = cols[x * n + j] * sign;
                sign = -sign;
            }
        }
    }
}

pub(super) fn centered(data: &mut [C], n: usize, inverse: bool) {
    #[cfg(all(feature = "cuda-fft", target_os = "linux", target_arch = "x86_64"))]
    if super::accelerator::transform(data, n, inverse) {
        return;
    }
    let fft = plan(n, inverse);
    let mut execute = |parallel: bool| {
        // On an even square, the two centering phase factors have no
        // residual global phase. This is fftshift(FFT(ifftshift(u))).
        rows(data, &*fft, parallel);
        columns(data, &*fft, parallel);
    };
    if n >= 256
        && let Some(pool) = crate::workers()
    {
        pool.install(|| execute(true));
    } else {
        execute(false);
    }
}

/// Translate a finite field along its row axis. The extra zero rows keep
/// discarded light from wrapping around to the opposite detector edge.
pub(super) fn shift_rows(data: &mut [C], n: usize, rows: f64) {
    if rows.abs() >= n as f64 {
        data.fill(C::default());
    } else if (rows - rows.round()).abs() < 1e-8 {
        let offset = rows.abs().round() as usize * n;
        let end = data.len() - offset;
        if offset == 0 {
            return;
        }
        if rows > 0. {
            data.copy_within(..end, offset);
            data[..offset].fill(C::default());
        } else {
            data.copy_within(offset.., 0);
            data[end..].fill(C::default());
        }
    } else {
        shift_fraction(data, n, rows);
    }
}

fn shift_fraction(data: &mut [C], n: usize, rows: f64) {
    let m = 2 * n;
    let forward = plan(m, false);
    let inverse = plan(m, true);
    let mut col = vec![C::default(); m];
    let mut scratch = vec![
        C::default();
        forward
            .get_inplace_scratch_len()
            .max(inverse.get_inplace_scratch_len())
    ];
    let ramp = (0..m)
        .map(|k| {
            let bin = if k < n { k as f64 } else { k as f64 - m as f64 };
            super::phasor(-rows * bin / m as f64) / m as f64
        })
        .collect::<Vec<_>>();
    for x in 0..n {
        for (dst, src) in col.iter_mut().zip(data.chunks_exact(n)) {
            *dst = src[x];
        }
        col[n..].fill(C::default());
        forward.process_with_scratch(&mut col, &mut scratch);
        for (z, w) in col.iter_mut().zip(&ramp) {
            *z *= w;
        }
        inverse.process_with_scratch(&mut col, &mut scratch);
        for (row, z) in data.chunks_exact_mut(n).zip(&col) {
            row[x] = *z;
        }
    }
}
