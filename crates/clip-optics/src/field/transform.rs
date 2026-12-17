//! Unitary, centered FFT with bounded worker parallelism and reusable plans.
use crate::C;
use rayon::prelude::*;
use rustfft::{Fft, FftPlanner};
use std::sync::{Arc, Mutex, OnceLock};

fn plan(n: usize, inverse: bool) -> Arc<dyn Fft<f64>> {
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

fn workers() -> Option<&'static rayon::ThreadPool> {
    static POOL: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();
    POOL.get_or_init(|| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(std::thread::available_parallelism().map_or(1, |n| n.get().min(4)))
            .thread_name(|i| format!("optics-fft-{i}"))
            .build()
            .ok()
    })
    .as_ref()
}

fn rows(data: &mut [C], fft: &dyn Fft<f64>, parallel: bool) {
    let scratch = || vec![C::default(); fft.get_inplace_scratch_len()];
    if parallel {
        data.par_chunks_mut(fft.len() * 16)
            .for_each_init(scratch, |s, block| fft.process_with_scratch(block, s));
    } else {
        fft.process_with_scratch(data, &mut scratch());
    }
}

// Each block reads and writes short contiguous runs. Writing to an
// independent destination lets workers own complete output rows.
fn transpose(src: &[C], dest: &mut [C], n: usize, parallel: bool) {
    let block = |y: usize, chunk: &mut [C]| {
        for (x, row) in src.chunks_exact(n).enumerate() {
            for (k, value) in row[y..y + chunk.len() / n].iter().enumerate() {
                chunk[k * n + x] = *value;
            }
        }
    };
    if parallel {
        dest.par_chunks_mut(n * 16)
            .enumerate()
            .for_each(|(i, d)| block(i * 16, d));
    } else {
        for (i, d) in dest.chunks_mut(n * 16).enumerate() {
            block(i * 16, d);
        }
    }
}

fn checkerboard(data: &mut [C], n: usize) {
    for (y, row) in data.chunks_exact_mut(n).enumerate() {
        for z in row.iter_mut().skip(1 - y % 2).step_by(2) {
            *z = -*z;
        }
    }
}

pub(super) fn centered(data: &mut [C], n: usize, inverse: bool) {
    let fft = plan(n, inverse);
    let mut tmp = vec![C::default(); data.len()];
    let mut execute = |parallel: bool| {
        // On an even square, the two centering phase factors have no
        // residual global phase. This is fftshift(FFT(ifftshift(u))).
        checkerboard(data, n);
        rows(data, &*fft, parallel);
        transpose(data, &mut tmp, n, parallel);
        rows(&mut tmp, &*fft, parallel);
        transpose(&tmp, data, n, parallel);
        checkerboard(data, n);
        let gain = 1. / n as f64;
        for z in data.iter_mut() {
            *z *= gain;
        }
    };
    if n >= 256
        && let Some(pool) = workers()
    {
        pool.install(|| execute(true));
    } else {
        execute(false);
    }
}
