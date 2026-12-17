//! Cached analysis plans owned by the metering thread.
use super::db;
use little_clip_core::engineering::analysis::SpectrumWindow;
use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use std::{collections::VecDeque, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transform {
    pub size: usize,
    pub window: SpectrumWindow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Analysis {
    pub live: Transform,
    pub waterfall: Transform,
}

impl Default for Analysis {
    fn default() -> Self {
        let hann = |size| Transform {
            size,
            window: SpectrumWindow::Hann,
        };
        Self {
            live: hann(4096),
            waterfall: hann(16384),
        }
    }
}

pub(in crate::tools::live_audio) struct Plan {
    pub settings: Transform,
    fft: Arc<dyn Fft<f32>>,
    weights: Vec<f32>,
    buffer: Vec<Complex32>,
    scratch: Vec<Complex32>,
    energy: Vec<f32>,
}

impl Plan {
    pub fn new(settings: Transform) -> Self {
        let n = settings.size;
        let fft = FftPlanner::new().plan_fft_forward(n);
        let mut weights: Vec<_> = (0..n).map(|i| settings.window.weight(i, n)).collect();
        let gain = 2. / weights.iter().sum::<f64>();
        let weights = weights.drain(..).map(|w| (w * gain) as f32).collect();
        Self {
            settings,
            weights,
            buffer: vec![Complex32::default(); n],
            scratch: vec![Complex32::default(); fft.get_inplace_scratch_len()],
            energy: vec![0.; n / 2],
            fft,
        }
    }

    // A short transform can fit several times inside a meter report. Overlap
    // by at least 50% and retain brief peaks anywhere in the reporting period.
    pub fn measure(&mut self, history: &VecDeque<[f32; 2]>, frames: usize) -> Vec<f32> {
        let n = self.settings.size;
        if history.len() < n {
            return vec![];
        }
        let mut peak = vec![0f32; n / 2];
        for age in (0..frames).step_by(n / 2) {
            // On startup the hop grid can run past sample zero. Anchor
            // the earliest complete window there instead of skipping it.
            let start = (history.len() - n).saturating_sub(age);
            self.energy.fill(0.);
            // Combine channel power so opposite-polarity material stays visible.
            for ch in 0..2 {
                for ((dst, w), pair) in self
                    .buffer
                    .iter_mut()
                    .zip(&self.weights)
                    .zip(history.range(start..start + n))
                {
                    *dst = Complex32::new(w * pair[ch], 0.);
                }
                self.fft
                    .process_with_scratch(&mut self.buffer, &mut self.scratch);
                for (e, bin) in self.energy.iter_mut().zip(&self.buffer) {
                    *e += 0.5 * bin.norm_sqr();
                }
            }
            for (p, e) in peak.iter_mut().zip(&self.energy) {
                *p = p.max(*e);
            }
            if start == 0 {
                break;
            }
        }
        peak[0] *= 0.25;
        for p in &mut peak {
            *p = db(p.sqrt());
        }
        peak
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use little_clip_core::engineering::analysis::MAX_ANALYSIS_SAMPLES;
    #[test]
    fn short_windows_capture_transients_before_the_last_fft() {
        let mut plan = Plan::new(Transform {
            size: 1024,
            window: SpectrumWindow::Hann,
        });
        let mut frames = VecDeque::from(vec![[0.; 2]; 4000]);
        frames[512] = [1., -1.];
        assert!((plan.measure(&frames, 4000)[10] - db(4. / 1024.)).abs() < 0.01);
        assert_eq!(plan.measure(&frames, 512)[10], -120.);
    }

    #[test]
    fn longest_window_needs_a_full_record_and_preserves_dc_gain() {
        let mut plan = Plan::new(Transform {
            size: MAX_ANALYSIS_SAMPLES,
            window: SpectrumWindow::BlackmanHarris,
        });
        let mut frames = VecDeque::from(vec![[0.5; 2]; MAX_ANALYSIS_SAMPLES - 1]);
        assert!(plan.measure(&frames, 2000).is_empty());
        frames.push_back([0.5; 2]);
        assert!((plan.measure(&frames, 2000)[0] + 6.0206).abs() < 0.01);
    }
}
