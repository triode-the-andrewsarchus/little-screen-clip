//! Static, linear-phase EQ. Synthesize the complete stereo transfer matrix
//! once, then convolve its four paths with uniform, overlapping FFT partitions.

use super::{Channel, filter::Design};
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex, num_complex::Complex64};
use std::{f64::consts::PI, sync::Arc};

const HOP: usize = 512;
const FFT: usize = 2 * HOP;
const BINS: usize = HOP + 1;
type Matrix = [[f64; 2]; 2];
type Spectrum = [Complex64; BINS];

// Each column is the response to one input channel. Apply the bands in
// sequence since L/R gains need not commute with mid/side gains.
pub(super) fn matrix(bands: &[(Design, Channel)], hz: f64, linear: bool) -> [[Complex64; 2]; 2] {
    let mut m = [[1., 0.], [0., 1.]].map(|row| row.map(Complex64::from));
    for (design, channel) in bands {
        let (re, im) = design.response(hz);
        let gain = if linear {
            Complex64::from(re.hypot(im))
        } else {
            Complex64::new(re, im)
        };
        if (gain - 1.).norm_sqr() < 1e-28 {
            continue;
        }
        match channel {
            Channel::Stereo => m = m.map(|row| row.map(|x| gain * x)),
            Channel::Left => m[0] = m[0].map(|x| gain * x),
            Channel::Right => m[1] = m[1].map(|x| gain * x),
            Channel::Mid | Channel::Side => {
                let sign = if *channel == Channel::Mid { 1. } else { -1. };
                let [left, right] = &mut m;
                for (l, r) in left.iter_mut().zip(right) {
                    let change = (gain - 1.) * 0.5 * (*l + sign * *r);
                    *l += change;
                    *r += sign * change;
                }
            }
        }
    }
    m
}

// All time-domain and frequency-domain work buffers are allocated at setup.
struct Workspace {
    forward: Arc<dyn RealToComplex<f64>>,
    inverse: Arc<dyn ComplexToReal<f64>>,
    scratch: Vec<Complex64>,
    time: Vec<f64>,
    sum: Vec<Complex64>,
}

impl Workspace {
    fn new(planner: &mut RealFftPlanner<f64>) -> Self {
        let forward = planner.plan_fft_forward(FFT);
        let inverse = planner.plan_fft_inverse(FFT);
        let size = forward.get_scratch_len().max(inverse.get_scratch_len());
        Self {
            forward,
            inverse,
            scratch: vec![Complex64::default(); size],
            time: vec![0.; FFT],
            sum: vec![Complex64::default(); BINS],
        }
    }

    fn partitions(&mut self, impulse: &[f64], taps: usize) -> Result<Vec<Spectrum>, String> {
        let mut spectra = vec![[Complex64::default(); BINS]; taps / HOP];
        let center = taps / 2;
        let scale = 1. / (impulse.len() * FFT) as f64;
        for (block, output) in spectra.iter_mut().enumerate() {
            for (i, sample) in self.time[..HOP].iter_mut().enumerate() {
                // Reflect one half of the zero-phase impulse for exact time
                // symmetry. The outer quarters taper to zero, so the last
                // zero of the odd-length kernel needs no extra partition.
                let distance = (block * HOP + i).abs_diff(center);
                let edge = (2. * distance as f64 / center as f64 - 1.).max(0.);
                let window = 0.5 + 0.5 * (PI * edge).cos();
                *sample = impulse[distance] * scale * window;
            }
            self.time[HOP..].fill(0.);
            self.forward
                .process_with_scratch(&mut self.time, output, &mut self.scratch)
                .map_err(|err| err.to_string())?;
        }
        Ok(spectra)
    }
}

struct Path {
    input: usize,
    kernel: Vec<Spectrum>,
}

impl Path {
    fn accumulate(&self, history: &[Spectrum], head: usize, sum: &mut [Complex64]) {
        // Starting at the newest input block, pair each successively older
        // spectrum with the next partition of the impulse.
        let (wrapped, first) = history.split_at(head);
        for (h, x) in self.kernel.iter().zip(first.iter().chain(wrapped)) {
            for ((out, &coefficient), &sample) in sum.iter_mut().zip(h).zip(x) {
                *out += coefficient * sample;
            }
        }
    }
}

/// A fixed stereo EQ bank, including convolution history for both inputs.
pub struct Linear {
    workspace: Workspace,
    paths: [Vec<Path>; 2],
    history: [Vec<Spectrum>; 2],
    head: usize,
    overlap: Vec<[f64; 2]>,
    buffer: Vec<[f32; 2]>,
    offset: usize,
    latency: usize,
}

impl Linear {
    pub fn new(bands: &[(Design, Channel)], rate: u32, taps: usize) -> Result<Self, String> {
        Self::new_with_cancel(bands, rate, taps, || false)
    }

    pub fn new_with_cancel(
        bands: &[(Design, Channel)],
        rate: u32,
        taps: usize,
        cancelled: impl Fn() -> bool,
    ) -> Result<Self, String> {
        if !matches!(taps, 2048 | 8192 | 32768)
            || !(1000..=768000).contains(&rate)
            || bands.len() > 32
        {
            return Err("Invalid linear-phase EQ size, rate or band count".into());
        }
        // Twice the impulse length keeps the periodic copies of the inverse
        // transform apart. Retain the middle half after shifting to the right.
        let mut grid = Vec::with_capacity(taps + 1);
        for bin in 0..=taps {
            if bin % 128 == 0 && cancelled() {
                return Err("Linear-phase EQ setup cancelled".into());
            }
            let hz = bin as f64 * f64::from(rate) / (2 * taps) as f64;
            let response = matrix(bands, hz, true).map(|row| row.map(|z| z.re));
            if response.iter().flatten().any(|v| !(*v as f32).is_finite()) {
                return Err("Linear-phase EQ response exceeds the audio range".into());
            }
            grid.push(response);
        }
        let mut planner = RealFftPlanner::new();
        let mut workspace = Workspace::new(&mut planner);
        let paths = make_paths(&grid, &mut planner, &mut workspace, &cancelled)?;
        Ok(Self {
            workspace,
            paths,
            history: std::array::from_fn(|_| vec![[Complex64::default(); BINS]; taps / HOP]),
            head: 0,
            overlap: vec![[0.; 2]; HOP],
            buffer: vec![[0.; 2]; HOP],
            offset: 0,
            latency: taps / 2 + HOP,
        })
    }

    /// Includes the causal shift of the symmetric FIR and one block of buffering.
    pub fn latency(&self) -> usize {
        self.latency
    }

    pub fn process(&mut self, mut frames: &mut [[f32; 2]]) {
        while !frames.is_empty() {
            let n = frames.len().min(HOP - self.offset);
            // Replace already emitted output with the next input block.
            self.buffer[self.offset..self.offset + n].swap_with_slice(&mut frames[..n]);
            self.offset += n;
            frames = &mut frames[n..];
            if self.offset == HOP {
                self.convolve();
                self.offset = 0;
            }
        }
    }

    fn convolve(&mut self) {
        let w = &mut self.workspace;
        for (channel, history) in self.history.iter_mut().enumerate() {
            for (sample, frame) in w.time.iter_mut().zip(&self.buffer) {
                let x = frame[channel];
                *sample = if x.is_finite() { f64::from(x) } else { 0. };
            }
            w.time[HOP..].fill(0.);
            let block = &mut history[self.head];
            w.forward
                .process_with_scratch(&mut w.time, block, &mut w.scratch)
                .expect("fixed forward FFT buffer sizes");
        }
        for (channel, paths) in self.paths.iter().enumerate() {
            w.sum.fill(Complex64::default());
            for path in paths {
                path.accumulate(&self.history[path.input], self.head, &mut w.sum);
            }
            w.inverse
                .process_with_scratch(&mut w.sum, &mut w.time, &mut w.scratch)
                .expect("fixed inverse FFT buffers and real DC and Nyquist bins");
            for i in 0..HOP {
                let output = (w.time[i] + self.overlap[i][channel]) as f32;
                self.buffer[i][channel] = if output.is_finite() { output } else { 0. };
                self.overlap[i][channel] = w.time[i + HOP];
            }
        }
        let count = self.history[0].len();
        self.head = (self.head + count - 1) % count;
    }
}

fn make_paths(
    grid: &[Matrix],
    planner: &mut RealFftPlanner<f64>,
    workspace: &mut Workspace,
    cancelled: &impl Fn() -> bool,
) -> Result<[Vec<Path>; 2], String> {
    let taps = grid.len() - 1;
    let inverse = planner.plan_fft_inverse(2 * taps);
    let mut impulse = inverse.make_output_vec();
    let mut spectrum = inverse.make_input_vec();
    let mut scratch = inverse.make_scratch_vec();
    let mut paths = [Vec::new(), Vec::new()];
    for (output, row) in paths.iter_mut().enumerate() {
        for input in 0..2 {
            if cancelled() {
                return Err("Linear-phase EQ setup cancelled".into());
            }
            if grid.iter().all(|matrix| matrix[output][input] == 0.) {
                continue;
            }
            for (bin, matrix) in spectrum.iter_mut().zip(grid) {
                *bin = Complex64::new(matrix[output][input], 0.);
            }
            inverse
                .process_with_scratch(&mut spectrum, &mut impulse, &mut scratch)
                .map_err(|err| err.to_string())?;
            row.push(Path {
                input,
                kernel: workspace.partitions(&impulse, taps)?,
            });
        }
    }
    Ok(paths)
}

#[cfg(test)]
mod tests;
