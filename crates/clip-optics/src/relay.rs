//! An ideal or explicitly propagated two-lens relay.
//!
//! The input-to-mask field is independent of edits to the mask or second
//! lens. Keep it in a preview cache and call [Relay::finish] on each edit.
mod illumination;
pub use illumination::Spectra;
pub mod photograph;
pub mod polarized;
use crate::{
    C,
    field::{Field, Propagation, phasor},
    pupil::{Aberration, Response, disk},
};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Model {
    #[default]
    Ideal,
    Fresnel,
    Angular,
    BandLimited,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lens {
    pub focal_mm: f64,
    pub radius_mm: f64,
    pub center_mm: [f64; 2],
    pub offsets_mm: [f64; 2],
    pub aberration: Aberration,
    /// Fractional focal shift per 100 nm from 550 nm.
    pub dispersion: f64,
}

impl Default for Lens {
    fn default() -> Self {
        Self {
            focal_mm: 100.,
            radius_mm: 1.7,
            center_mm: [0.; 2],
            offsets_mm: [0.; 2],
            aberration: Aberration::default(),
            dispersion: 0.,
        }
    }
}

impl Lens {
    pub fn focal(self, nm: f64) -> f64 {
        self.focal_mm * (1. + self.dispersion * (nm - 550.) / 100.)
    }

    pub fn valid(&self) -> bool {
        (0.01..=10000.).contains(&self.focal_mm)
            && (0.001..=5000.).contains(&self.radius_mm)
            && self.center_mm.iter().all(|v| v.abs() <= 1e4)
            && self
                .offsets_mm
                .iter()
                .all(|v| v.abs() <= 1e4 && self.focal_mm + v > 0.)
            && self.dispersion.abs() <= 0.2
            && self.aberration.valid()
    }

    pub fn apply(&self, field: &mut Field) -> Result<(), String> {
        let g = field.grid();
        let f = self.focal(g.nm());
        if f <= 0. {
            return Err("The selected wavelength gives non-positive focal length.".into());
        }
        let r = self.radius_mm;
        let ab = self.aberration;
        let [cx, cy] = self.center_mm;
        let k = -0.5 / (f * g.wavelength_mm());
        field.multiply(|x, y| {
            let x = x - cx;
            let y = y - cy;
            let a = disk(x, y, r, g.pitch_mm());
            if a <= 0. {
                return C::default();
            }
            let cycles = k * (x * x + y * y) + ab.opd_um(x / r, y / r) * 1e3 / g.nm();
            phasor(cycles) * a
        });
        Ok(())
    }

    fn pass(
        &self,
        field: &mut Field,
        model: Model,
        cancel: &AtomicBool,
        notes: &mut Vec<String>,
    ) -> Result<(), String> {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let g = field.grid();
        let f = self.focal(g.nm());
        let propagation = match model {
            Model::Ideal => return field.focal_transform(f),
            Model::Angular => Propagation::Angular,
            Model::BandLimited => Propagation::BandLimited,
            Model::Fresnel => Propagation::Fresnel,
        };
        let distances = self.offsets_mm.map(|d| self.focal_mm + d);
        for z in distances {
            if let Some(warning) = g.sampling_warning(z, propagation) {
                notes.push(warning);
            }
        }
        if self.radius_mm * g.pitch_mm() > 0.5 * g.wavelength_mm() * f {
            notes.push("Lens phase undersampled at the rim. Decrease pitch or stop down.".into());
        }
        field.propagate(distances[0], propagation)?;
        if field.edge_fraction() > 0.02 {
            notes.push("Light reaches the FFT boundary at a lens. Increase padding.".into());
        }
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        self.apply(field)?;
        field.propagate(distances[1], propagation)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Relay {
    pub model: Model,
    pub lenses: [Lens; 2],
}

pub struct Front {
    pub object: Field,
    /// First mode for an angular source. Use Frame::rms_spectrum for its mean.
    pub spectrum: Field,
    pub angular: Option<Spectra>,
    pub warnings: Vec<String>,
}

pub struct Frame {
    pub mask: Field,
    /// Complex detector field for one mode, RMS magnitude for an ensemble.
    pub out: Field,
    pub rms_spectrum: Option<Field>,
    pub detected: Vec<f64>,
    pub response: Option<Response>,
    pub warnings: Vec<String>,
}

impl Relay {
    pub fn magnification(&self, nm: f64) -> f64 {
        -self.lenses[1].focal(nm) / self.lenses[0].focal(nm)
    }

    fn illuminate(
        &self,
        spectrum: &mut Field,
        cancel: &AtomicBool,
        warnings: &mut Vec<String>,
    ) -> Result<(), String> {
        if !self.lenses.iter().all(Lens::valid)
            || self
                .lenses
                .iter()
                .any(|l| l.focal(spectrum.grid.nm()) <= 0.)
        {
            return Err("Invalid lens or optical spacing at this wavelength.".into());
        }
        self.lenses[0].pass(spectrum, self.model, cancel, warnings)?;
        if spectrum.edge_fraction() > 0.02 {
            warnings.push(
                "Power near the Fourier boundary may alias. Use more samples across the object."
                    .into(),
            );
        }
        Ok(())
    }

    fn project(
        &self,
        out: &mut Field,
        cancel: &AtomicBool,
        warnings: &mut Vec<String>,
    ) -> Result<(), String> {
        self.lenses[1].pass(out, self.model, cancel, warnings)?;
        if self.model != Model::Ideal && out.edge_fraction() > 0.02 {
            warnings.push(
                "Detector edges contain light. Check wraparound by increasing padding.".into(),
            );
        }
        Ok(())
    }

    pub fn prepare(&self, object: Field, cancel: &AtomicBool) -> Result<Front, String> {
        let mut spectrum = object.clone();
        let mut warnings = Vec::new();
        self.illuminate(&mut spectrum, cancel, &mut warnings)?;
        Ok(Front {
            angular: None,
            object,
            spectrum,
            warnings,
        })
    }

    /// Applies the mask and propagates to the image plane. For an ideal relay,
    /// the mutual intensity is a mixture of illuminated modes and independent
    /// object samples. The latter use incoherent PSF convolution.
    pub fn finish(
        &self,
        front: &Front,
        mask: Field,
        coherent_fraction: f64,
        cancel: &AtomicBool,
    ) -> Result<Frame, String> {
        if mask.grid() != front.spectrum.grid() {
            return Err("Mask must coincide with the Fourier field.".into());
        }
        if !(0.0..=1.).contains(&coherent_fraction) {
            return Err("Invalid coherent fraction.".into());
        }
        let mixed = coherent_fraction < 1.;
        if mixed && self.model != Model::Ideal {
            return Err("Incoherent PSF convolution requires the ideal, shift-invariant relay. Use a coherent field for explicit lens propagation.".into());
        }
        let mut warnings = front.warnings.clone();
        let mut image = self.detect(front, &mask, cancel, &mut warnings)?;
        let lens = self.lenses[1];
        let response = if self.model == Model::Ideal {
            let response = Response::new(&mask, lens.focal(mask.grid().nm()))?;
            if mixed {
                image.mix(front, coherent_fraction, convolve(&front.object, &response));
            }
            Some(response)
        } else {
            None
        };
        warnings.sort();
        warnings.dedup();
        Ok(Frame {
            mask,
            rms_spectrum: image.rms_fields(front),
            out: image.out,
            detected: image.power,
            response,
            warnings,
        })
    }
}

fn convolve(object: &Field, response: &Response) -> Vec<f64> {
    let mut intensity = response.psf.clone();
    let g = object.grid();
    let scale = response.gain * (g.pitch_mm() / intensity.grid.pitch_mm()).powi(2);
    for (i, z) in intensity.data.iter_mut().enumerate() {
        *z = C::from(object.data[g.opposite(i)].norm_sqr() * scale);
    }
    intensity.filter(&response.otf);
    intensity.data.into_iter().map(|z| z.re.max(0.)).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Region {
    pub center_mm: [f64; 2],
    pub size_mm: [f64; 2],
}

impl Region {
    pub fn valid(&self) -> bool {
        self.center_mm.iter().all(|v| v.abs() <= 1000.)
            && self.size_mm.iter().all(|v| (1e-9..=2000.).contains(v))
    }

    /// Apodizes the selected object patch with a separable Hann window.
    pub fn window(self, object: &Field, remove_mean: bool) -> Field {
        let [cx, cy] = self.center_mm;
        let [w, h] = self.size_mm;
        let hann = |v: f64| {
            if v.abs() < 0.5 {
                0.5 + 0.5 * (std::f64::consts::TAU * v).cos()
            } else {
                0.
            }
        };
        let amplitude = |x: f64, y: f64| hann((x - cx) / w) * hann((y - cy) / h);
        let mut out = object.clone();
        let mut mean = C::default();
        if remove_mean {
            let mut sum = 0.;
            for (i, value) in object.data.iter().enumerate() {
                let [x, y] = object.grid.xy(i);
                let weight = amplitude(x, y);
                mean += value * weight;
                sum += weight;
            }
            mean /= sum.max(1e-20);
        }
        for (i, value) in out.data.iter_mut().enumerate() {
            let [x, y] = out.grid.xy(i);
            *value = (*value - mean) * amplitude(x, y);
        }
        out
    }

    /// Returns a spatial frequency above the main lobe of the selected
    /// window. A small three-point interpolation refines the peak location.
    pub fn dominant_frequency(self, object: &Field) -> Option<[f64; 2]> {
        let mut patch = self.window(object, true);
        patch.fft(false);
        let g = patch.grid;
        let n = g.side();
        let minimum = 2. / self.size_mm[0].min(self.size_mm[1]);
        let power = |i: usize| patch.data[i].norm_sqr();
        let best = (0..g.size())
            .filter(|&i| {
                let [x, y] = g.frequency(i);
                x.hypot(y) > minimum && (x > 0. || (x == 0. && y > 0.))
            })
            .max_by(|&a, &b| power(a).total_cmp(&power(b)))?;
        if power(best) < 1e-20 {
            return None;
        }
        let mut freq = g.frequency(best);
        for (k, stride) in [1, n].into_iter().enumerate() {
            let j = best / stride % n;
            if j == 0 || j + 1 == n {
                continue;
            }
            let [a, b, c] = [best - stride, best, best + stride].map(|i| power(i).max(1e-30).ln());
            let den = a - 2. * b + c;
            if den < -1e-10 {
                freq[k] += (0.5 * (a - c) / den).clamp(-0.5, 0.5) / g.span_mm();
            }
        }
        Some(freq)
    }
}

#[cfg(test)]
mod tests;
