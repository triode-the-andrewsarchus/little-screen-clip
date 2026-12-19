//! Coherent modes of the source and the mask-independent propagation cache.
//! Keep the first spectrum and as many subsequent ones as fit the budget.
//! Recompute uncached modes on demand for a faithful intensity integral.
use super::{C, Field, Front, Relay};
use crate::illumination::{Mode, Source};
use std::sync::atomic::{AtomicBool, Ordering};

pub struct Spectra {
    modes: Vec<Mode>,
    cached: Vec<Field>,
}

impl Spectra {
    pub fn cached_count(&self) -> usize {
        1 + self.cached.len()
    }
    pub fn count(&self) -> usize {
        self.modes.len()
    }
}

impl Front {
    pub(super) fn directions(&self) -> &[Mode] {
        self.angular.as_ref().map_or(&[], |a| &a.modes)
    }

    /// A single direction is already folded into the object. For an
    /// extended source reuse the cached prefix, regenerating only misses.
    pub(super) fn spectrum_at(
        &self,
        i: usize,
        relay: &Relay,
        cancel: &AtomicBool,
        warnings: &mut Vec<String>,
    ) -> Result<Field, String> {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        if i == 0 {
            return Ok(self.spectrum.clone());
        }
        let a = self.angular.as_ref().ok_or("No angular source.")?;
        if let Some(f) = a.cached.get(i - 1) {
            return Ok(f.clone());
        }
        let mode = a.modes.get(i).ok_or("Missing illumination direction.")?;
        let mut f = self.object.clone();
        mode.illuminate(&mut f);
        relay.illuminate(&mut f, cancel, warnings)?;
        Ok(f)
    }
}

impl Relay {
    /// Integrate a thin transmission object under angular illumination.
    /// `extent_mm` is the illuminated width before zero padding. A zero
    /// cache budget still keeps one spectrum for inspecting the pupil grid.
    pub fn prepare_lit(
        &self,
        mut object: Field,
        source: Source,
        extent_mm: f64,
        cache_bytes: usize,
        cancel: &AtomicBool,
    ) -> Result<Front, String> {
        let g = object.grid;
        let modes = source.modes()?;
        let mut warnings = source.warnings(g, extent_mm, &modes);
        if modes.len() == 1 {
            modes[0].illuminate(&mut object);
            let mut front = self.prepare(object, cancel)?;
            front.warnings.extend(warnings);
            return Ok(front);
        }
        let budget = cache_bytes.min(128 * 1024 * 1024) / (g.size() * std::mem::size_of::<C>());
        let mut prepare = |m: Mode| -> Result<Field, String> {
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            let mut f = object.clone();
            m.illuminate(&mut f);
            self.illuminate(&mut f, cancel, &mut warnings)?;
            Ok(f)
        };
        let spectrum = prepare(modes[0])?;
        let cached = modes
            .iter()
            .copied()
            .take(budget)
            .skip(1)
            .map(prepare)
            .collect::<Result<_, _>>()?;
        warnings.sort();
        warnings.dedup();
        Ok(Front {
            object,
            spectrum,
            warnings,
            angular: Some(Spectra { modes, cached }),
        })
    }

    fn masked(
        &self,
        mut field: Field,
        mask: &Field,
        cancel: &AtomicBool,
        warnings: &mut Vec<String>,
    ) -> Result<Field, String> {
        for (z, &t) in field.data.iter_mut().zip(&mask.data) {
            *z *= t;
        }
        self.project(&mut field, cancel, warnings)?;
        Ok(field)
    }

    pub(super) fn detect(
        &self,
        front: &Front,
        mask: &Field,
        cancel: &AtomicBool,
        warnings: &mut Vec<String>,
    ) -> Result<Detection, String> {
        let first = self.masked(front.spectrum.clone(), mask, cancel, warnings)?;
        let mut result = Detection {
            power: first.data.iter().map(|z| z.norm_sqr()).collect(),
            fourier: None,
            out: first,
        };
        let Some(source) = &front.angular else {
            return Ok(result);
        };
        let weight = source.modes[0].weight;
        let mut power: Vec<_> = front
            .spectrum
            .data
            .iter()
            .map(|z| weight * z.norm_sqr())
            .collect();
        for v in &mut result.power {
            *v *= weight;
        }
        for (i, mode) in source.modes.iter().enumerate().skip(1) {
            let spectrum = front.spectrum_at(i, self, cancel, warnings)?;
            accumulate(&mut power, &spectrum, mode.weight);
            let detector = self.masked(spectrum, mask, cancel, warnings)?;
            accumulate(&mut result.power, &detector, mode.weight);
        }
        result.fourier = Some(power);
        Ok(result)
    }
}

fn accumulate(power: &mut [f64], field: &Field, weight: f64) {
    for (v, z) in power.iter_mut().zip(&field.data) {
        *v += weight * z.norm_sqr();
    }
}

pub(super) struct Detection {
    pub out: Field,
    pub power: Vec<f64>,
    fourier: Option<Vec<f64>>,
}

impl Detection {
    /// Independent object pixels give a constant mean intensity across
    /// the ideal Fourier plane, even for a nonuniform source.
    pub fn mix(&mut self, front: &Front, share: f64, incoherent: Vec<f64>) {
        let mean = front.object.power() / (front.spectrum.grid.span_mm().powi(2));
        let power = self
            .fourier
            .get_or_insert_with(|| front.spectrum.data.iter().map(|z| z.norm_sqr()).collect());
        for (a, b) in self.power.iter_mut().zip(incoherent) {
            *a = share * *a + (1. - share) * b;
        }
        for p in power {
            *p = share * *p + (1. - share) * mean;
        }
    }

    /// Only RMS amplitude is defined for an ensemble. The workbench
    /// explicitly hides phase probes and complex exports for those planes.
    pub fn rms_fields(&mut self, front: &Front) -> Option<Field> {
        let power = self.fourier.take()?;
        for (z, p) in self.out.data.iter_mut().zip(&self.power) {
            *z = C::from(p.sqrt());
        }
        Some(Field {
            grid: front.spectrum.grid,
            data: power.into_iter().map(|p| C::from(p.sqrt())).collect(),
        })
    }
}
