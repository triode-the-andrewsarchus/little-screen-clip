//! Stereo energy analysis for spectral editing and the device response plot.
//! Keep independent channel energy so anti-phase material remains visible.
use crate::mix::Frame;
use realfft::{RealFftPlanner, RealToComplex, num_complex::Complex32};
use std::sync::Arc;

pub struct Analyzer {
    fft: Arc<dyn RealToComplex<f32>>,
    taper: Vec<f32>,
    data: Vec<f32>,
    bins: Vec<Complex32>,
    scratch: Vec<Complex32>,
    power: Vec<f32>,
}

/// Periodic Hann shared by the plot, spectral editing, denoiser and EQ key.
pub(crate) fn window_value(i: usize, window: usize) -> f32 {
    (std::f64::consts::PI * i as f64 / window as f64)
        .sin()
        .powi(2) as f32
}
/// Mean squared weight of a periodic Hann window.
pub(super) const WINDOW_POWER: f64 = 3. / 8.;

impl Analyzer {
    pub fn new(window: usize) -> Result<Self, String> {
        if !(64..=32768).contains(&window) || !window.is_power_of_two() {
            return Err("Invalid FFT length".into());
        }
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(window);
        let taper = (0..window)
            .map(|i| window_value(i, window) * (4. / window as f32))
            .collect();
        Ok(Self {
            data: fft.make_input_vec(),
            bins: fft.make_output_vec(),
            scratch: fft.make_scratch_vec(),
            fft,
            taper,
            power: vec![0.; window / 2 + 1],
        })
    }

    pub fn power(&mut self, frames: &[Frame]) -> Result<&[f32], String> {
        if frames.len() != self.data.len() {
            return Err("Spectrum input size changed".into());
        }
        self.power.fill(0.);
        for ch in 0..2 {
            for ((sample, src), &factor) in self.data.iter_mut().zip(frames).zip(&self.taper) {
                *sample = src[ch] * factor;
            }
            self.fft
                .process_with_scratch(&mut self.data, &mut self.bins, &mut self.scratch)
                .map_err(|e| e.to_string())?;
            for (bin, power) in self.bins.iter().zip(&mut self.power) {
                *power += 0.5 * bin.norm_sqr();
            }
        }
        self.power[0] *= 0.25;
        *self.power.last_mut().unwrap() *= 0.25;
        Ok(&self.power)
    }
}

/// Low to high, with an offset on logarithmic plots to include DC.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Scale {
    pub low: f32,
    pub high: f32,
    pub log: bool,
}

impl Scale {
    pub fn valid(self, rate: u32) -> bool {
        self.low >= 0. && self.high <= rate as f32 * 0.5 && self.high - self.low >= 1.
    }
    pub fn hz(self, t: f32) -> f32 {
        if self.log {
            (self.low + 32.) * ((self.high + 32.) / (self.low + 32.)).powf(t) - 32.
        } else {
            self.low + (self.high - self.low) * t
        }
    }
    pub fn fraction(self, hz: f32) -> f32 {
        if self.log {
            ((hz + 32.) / (self.low + 32.)).ln() / ((self.high + 32.) / (self.low + 32.)).ln()
        } else {
            (hz - self.low) / (self.high - self.low)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn opposite_polarities_show_the_true_peak_in_both_scales() {
        let frames: Vec<_> = (0..2048)
            .map(|i| {
                let s = (std::f32::consts::TAU * 32. * i as f32 / 2048.).sin() * 0.5;
                [s, -s]
            })
            .collect();
        let mut a = Analyzer::new(2048).unwrap();
        let power = a.power(&frames).unwrap();
        assert!((power[32] - 0.25).abs() < 1e-6);
        for log in [true, false] {
            let scale = Scale {
                low: 0.,
                high: 24000.,
                log,
            };
            for t in [0., 0.05, 0.5, 1.] {
                assert!((scale.fraction(scale.hz(t)) - t).abs() < 0.00001);
            }
        }
    }
}
