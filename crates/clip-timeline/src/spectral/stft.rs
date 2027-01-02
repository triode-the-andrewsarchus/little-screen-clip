use super::analysis::{WINDOW_POWER, window_value};
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex, num_complex::Complex32};
use std::sync::Arc;

type Frame = [f32; 2];
pub(super) type Spectra = [Vec<Complex32>; 2];
const OVERLAP: usize = 4;

/// Streaming stereo short-time Fourier transform with one window of latency.
///
/// Frames are aligned to a fixed hop grid at project frame zero. Each input
/// frame at position `p` has its output at `p + latency()`. Pre-roll a window
/// for the same state as continuous playback after a seek, and feed a window
/// of zeros after the last input frame to recover the delayed audio.
pub struct Stft {
    rate: u32,
    hop: usize,
    next_frame: Option<i64>,
    analysis: Vec<f32>,
    synthesis: Vec<f32>,
    input: Vec<Frame>,
    output: Vec<Frame>,
    forward: Arc<dyn RealToComplex<f32>>,
    inverse: Arc<dyn ComplexToReal<f32>>,
    time: Vec<f32>,
    spectrum: Spectra,
    scratch: Vec<Complex32>,
}

impl Stft {
    /// Construct a transform with a power-of-two window from 64 to 32,768 frames.
    pub fn new(rate: u32, window: usize) -> Result<Self, String> {
        if !(1_000..=768_000).contains(&rate) {
            return Err("Unsupported spectral processing sample rate".into());
        }
        if !(64..=32_768).contains(&window) || !window.is_power_of_two() {
            return Err("Spectral windows must be powers of two from 64 to 32768 frames".into());
        }
        // Four squared Hann windows at quarter-hop spacing sum to 3/2.
        let analysis: Vec<_> = (0..window).map(|i| window_value(i, window)).collect();
        let scale = (OVERLAP as f64 * WINDOW_POWER * window as f64).recip() as f32;
        let synthesis = analysis.iter().map(|v| v * scale).collect();
        let mut planner = RealFftPlanner::new();
        let forward = planner.plan_fft_forward(window);
        let inverse = planner.plan_fft_inverse(window);
        let scratch_len = forward.get_scratch_len().max(inverse.get_scratch_len());
        Ok(Self {
            rate,
            hop: window / OVERLAP,
            next_frame: None,
            analysis,
            synthesis,
            input: vec![[0.; 2]; window],
            output: vec![[0.; 2]; window],
            time: forward.make_input_vec(),
            spectrum: std::array::from_fn(|_| forward.make_output_vec()),
            scratch: vec![Complex32::default(); scratch_len],
            forward,
            inverse,
        })
    }

    pub(super) fn energy_after(&self, start: usize) -> f64 {
        self.analysis[start..]
            .iter()
            .map(|&v| f64::from(v).powi(2))
            .sum()
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    pub fn window(&self) -> usize {
        self.analysis.len()
    }

    pub fn hop(&self) -> usize {
        self.hop
    }

    pub fn latency(&self) -> usize {
        self.window()
    }

    pub fn reset(&mut self) {
        self.input.fill([0.; 2]);
        self.output.fill([0.; 2]);
        self.next_frame = None;
    }

    /// Process an arbitrary block in place using preallocated working buffers.
    ///
    /// The callback receives the absolute center frame and both positive-half
    /// spectra, including DC and Nyquist. Preserve finite coefficients. It
    /// runs once per hop, even when a hop crosses caller block boundaries.
    /// A discontinuous input position resets both sample rings to silence.
    pub fn process(
        &mut self,
        start: i64,
        block: &mut [[f32; 2]],
        mut spectrum: impl FnMut(i64, &mut [Complex32], &mut [Complex32]),
    ) -> Result<(), String> {
        self.process_with_output(
            start,
            block,
            |_| true,
            |center, bins, out| {
                let [l, r] = bins;
                spectrum(center, l, r);
                out.add(bins, 0..out.window(), |_| 1.)
            },
            |_, _, wet| wet,
        )
    }

    pub(super) fn process_with_output(
        &mut self,
        start: i64,
        block: &mut [Frame],
        window_needed: impl Fn(i64) -> bool,
        mut spectrum: impl FnMut(i64, &mut Spectra, &mut Synthesis<'_>) -> Result<(), String>,
        mut mix: impl FnMut(i64, Frame, Frame) -> Frame,
    ) -> Result<(), String> {
        if block.is_empty() {
            return Ok(());
        }
        let window = self.window();
        let len = i64::try_from(block.len()).map_err(|_| "Spectral block too long")?;
        let end = start
            .checked_add(len)
            .ok_or("Spectral block time overflow")?;
        if start.checked_sub(window as i64).is_none() {
            return Err("Spectral block time underflow".into());
        }
        if self.next_frame != Some(start) {
            self.reset();
        }
        let ring_mask = window - 1;
        let hop_mask = self.hop - 1;
        for (position, frame) in (start..end).zip(block) {
            let index = position as usize & ring_mask;
            let dry = std::mem::replace(&mut self.input[index], *frame);
            let wet = std::mem::take(&mut self.output[index]);
            *frame = mix(position - window as i64, dry, wet);
            if (index & hop_mask) == hop_mask {
                let center = position + 1 - (window / 2) as i64;
                if window_needed(center) {
                    let next = (index + 1) & ring_mask;
                    self.render_window(next, center, &mut spectrum)?;
                }
            }
        }
        self.next_frame = Some(end);
        Ok(())
    }

    fn render_window(
        &mut self,
        first: usize,
        center: i64,
        spectrum: &mut impl FnMut(i64, &mut Spectra, &mut Synthesis<'_>) -> Result<(), String>,
    ) -> Result<(), String> {
        let mask = self.window() - 1;
        for (channel, bins) in self.spectrum.iter_mut().enumerate() {
            for (i, (sample, scale)) in self.time.iter_mut().zip(&self.analysis).enumerate() {
                *sample = self.input[(first + i) & mask][channel] * scale;
            }
            self.forward
                .process_with_scratch(&mut self.time, bins, &mut self.scratch)
                .map_err(|_| "Spectral FFT failed")?;
        }
        let mut synthesis = Synthesis {
            first,
            output: &mut self.output,
            inverse: &*self.inverse,
            scale: &self.synthesis,
            time: &mut self.time,
            scratch: &mut self.scratch,
        };
        spectrum(center, &mut self.spectrum, &mut synthesis)
    }
}

/// Multiple time selections can share one analysis window. Inverse spectra
/// contribute only to the output samples for which that set of edits applies.
pub(super) struct Synthesis<'a> {
    first: usize,
    output: &'a mut [Frame],
    inverse: &'a dyn ComplexToReal<f32>,
    scale: &'a [f32],
    time: &'a mut [f32],
    scratch: &'a mut [Complex32],
}

impl Synthesis<'_> {
    pub fn window(&self) -> usize {
        self.time.len()
    }

    pub fn add(
        &mut self,
        bins: &mut Spectra,
        span: std::ops::Range<usize>,
        weight: impl Fn(usize) -> f32,
    ) -> Result<(), String> {
        let mask = self.window() - 1;
        for (channel, bins) in bins.iter_mut().enumerate() {
            bins[0].im = 0.;
            bins.last_mut().unwrap().im = 0.;
            self.inverse
                .process_with_scratch(bins, self.time, self.scratch)
                .map_err(|_| "Spectral inverse FFT failed")?;
            for i in span.clone() {
                self.output[(self.first + i) & mask][channel] +=
                    self.time[i] * self.scale[i] * weight(i);
            }
        }
        Ok(())
    }
}
