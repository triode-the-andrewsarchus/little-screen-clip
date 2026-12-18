//! The unit of statistical independence is a whole cycle. Members of
//! one Walsh cycle are deliberately correlated and do not count as repeats.
use super::{Stokes, Wave};
use crate::relay::photograph::Layout;

#[derive(Clone, Copy)]
pub(super) struct Crop {
    pub layout: Layout,
    pub upright: bool,
}

pub(super) struct Detector {
    crop: Option<Crop>,
    pub states: Vec<Stokes>,
    cycle: Vec<f64>,
    moments: Vec<f64>,
}

impl Detector {
    pub fn new(size: usize, crop: Option<Crop>) -> Self {
        let n = crop.map_or(size, |view| view.layout.pixels());
        Self {
            crop,
            states: vec![[0.; 4]; n],
            cycle: vec![0.; n],
            moments: vec![0.; n],
        }
    }

    pub fn add(&mut self, wave: &Wave, weight: f64) {
        for (i, (target, group)) in self.states.iter_mut().zip(&mut self.cycle).enumerate() {
            let index = self.crop.map_or(i, |v| v.layout.detector(i, v.upright));
            let state = wave.state(index);
            *group += state[0] * weight;
            for (total, v) in target.iter_mut().zip(state) {
                *total += v * weight;
            }
        }
    }

    pub fn complete(&mut self) {
        for (sum, value) in self.moments.iter_mut().zip(&mut self.cycle) {
            *sum += *value * *value;
            *value = 0.;
        }
    }

    /// Members were weighted by 1/(cycle length × repeats). Reuse the
    /// second moment plane for the standard error of the intensity mean.
    pub fn finish(mut self, groups: usize) -> Result<(Vec<Stokes>, Vec<f64>), String> {
        let n = groups as f64;
        for (m, s) in self.moments.iter_mut().zip(&self.states) {
            if !s.iter().all(|x| x.is_finite()) || !m.is_finite() {
                return Err(
                    "Non-finite detector sample. Check the input brightness and grid.".into(),
                );
            }
            *m = ((n * *m - s[0] * s[0]).max(0.) / (n - 1.)).sqrt();
        }
        Ok((self.states, self.moments))
    }
}
