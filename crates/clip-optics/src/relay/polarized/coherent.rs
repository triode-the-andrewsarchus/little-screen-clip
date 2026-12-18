//! Coherent Jones relay. The scalar kernels transport both components on
//! the same grid. A complex 2×2 matrix acts at the *common* Fourier plane.
use super::*;
use crate::{
    field::jones::{Jones, stokes},
    illumination::Source,
    relay::Region,
};

pub struct JonesFrame {
    /// Still at the Fourier plane, immediately after the mask.
    pub filtered: Jones,
    /// Complex amplitudes at the detector before a viewing analyzer.
    pub out: Jones,
    /// Unpolarized point response of a frozen ideal pupil.
    pub response: Option<Response>,
    pub warnings: Vec<String>,
}

pub struct PolarizedOutput {
    pub states: Vec<[f32; 4]>,
    pub warnings: Vec<String>,
}

impl PolarMask {
    /// With unit eigenvector u, the pupil is b·Id + (a−b) u u†.
    /// This also works for circular and elliptical eigenstates.
    pub fn filter(
        self,
        light: &mut Jones,
        mask: &Field,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        if !self.valid() || light.grid() != mask.grid() {
            return Err("Check the eigenpolarizations and Fourier sampling.".into());
        }
        let g = light.grid();
        let plate = Plate::new(self, g.nm());
        let [s, p] = light.components_mut();
        let rows = s
            .data
            .chunks_mut(8192)
            .zip(p.data.chunks_mut(8192))
            .zip(mask.data.chunks(8192));
        crate::try_tiles(rows.enumerate(), |(block, ((s, p), h))| {
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".to_owned());
            }
            for (j, ((s, p), &a)) in s.iter_mut().zip(p).zip(h).enumerate() {
                [*s, *p] = plate.matrix(g.xy(block * 8192 + j), a).apply([*s, *p]);
            }
            Ok(())
        })
    }
}

impl Relay {
    fn project_pair(
        &self,
        field: &mut Jones,
        cancel: &AtomicBool,
        warnings: &mut Vec<String>,
    ) -> Result<(), String> {
        for component in field.components_mut() {
            self.project(component, cancel, warnings)?;
        }
        warnings.sort();
        warnings.dedup();
        Ok(())
    }

    /// Complete a relay from the two co-registered first-lens spectra.
    /// Both components must describe the same coherent illumination mode.
    /// For independent source points use [Self::image] instead.
    pub fn finish_jones(
        &self,
        spectrum: &Jones,
        mask: &Field,
        element: PolarMask,
        cancel: &AtomicBool,
    ) -> Result<JonesFrame, String> {
        let lens = self.lenses[1];
        let g = spectrum.grid();
        let f = lens.focal(g.nm());
        if !lens.valid() || f <= 0. {
            return Err("Check the second lens and focal length.".into());
        }
        let mut warnings = element.pattern.warning(g).into_iter().collect();
        let mut filtered = spectrum.clone();
        element.filter(&mut filtered, mask, cancel)?;
        let mut out = filtered.clone();
        self.project_pair(&mut out, cancel, &mut warnings)?;
        let response = if self.model != Model::Ideal {
            None
        } else if element.pattern.varies() {
            Some(
                Impulse::new(mask.clone(), element, out.grid(), |_| C::from(1.), cancel)?
                    .response(),
            )
        } else {
            let partner = element.pair(mask);
            let peak = unpolarized_peak(mask, &partner);
            let kernels = Kernels::transform(mask.clone(), partner, out.grid(), cancel)?;
            Some(kernels.response(peak))
        };
        Ok(JonesFrame {
            filtered,
            out,
            response,
            warnings,
        })
    }
}

impl Exposure<'_> {
    /// Full-resolution recording of a coherent transparency illuminated
    /// by a uniform polarization. Apply the tilt to the scalar object once.
    /// Form Stokes vectors *before* spatial resampling at a common detector.
    pub fn jones(
        &self,
        source: Source,
        input: Axis,
        element: PolarMask,
        patch: Option<Region>,
        sample: impl Fn(usize) -> C + Send + Sync,
    ) -> Result<PolarizedOutput, String> {
        self.check_source(source, 1., patch)?;
        let modes = source.modes()?;
        let [mode] = modes.as_slice() else {
            return Err("The Jones relay needs one coherent illumination direction.".into());
        };
        if !input.valid() || !element.valid() {
            return Err("Check the polarization of the source and pupil.".into());
        }
        let mut warnings = source.warnings(self.grid, self.extent_mm(), &modes);
        let mut first = self.layout.object(self.grid, self.cancel, sample)?;
        mode.illuminate(&mut first);
        let patch = self.propagate_object(&mut first, patch, &mut warnings)?;
        let mask = self
            .mask
            .raster(&first, patch.as_ref(), self.image_mask, self.cancel)?;
        drop(patch);
        warnings.extend(element.pattern.warning(mask.grid()));
        let mut field = Jones::polarized(first, input.angle_deg, input.ellipticity_deg);
        element.filter(&mut field, &mask, self.cancel)?;
        drop(mask);
        self.relay
            .project_pair(&mut field, self.cancel, &mut warnings)?;
        let [s, p] = field.components();
        let states = self.crop_states(field.grid(), |j| stokes([s.data[j], p.data[j]]))?;
        Ok(PolarizedOutput { states, warnings })
    }

    pub(super) fn crop_states(
        &self,
        grid: Grid,
        sample: impl Fn(usize) -> Stokes + Sync,
    ) -> Result<Vec<[f32; 4]>, String> {
        let ratio = self.ratio();
        let mut pixels = vec![[0f32; 4]; self.layout.pixels()];
        crate::try_tiles(pixels.chunks_mut(8192).enumerate(), |(block, row)| {
            if self.cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".to_owned());
            }
            for (k, v) in row.iter_mut().enumerate() {
                let i = self.layout.detector(block * 8192 + k, self.upright);
                let light = if (ratio - 1.).abs() < 1e-12 {
                    sample(i)
                } else {
                    std::array::from_fn(|c| grid.interpolate(i, ratio, |j| sample(j)[c]))
                };
                *v = light.map(|x| x as f32);
                if !v.iter().all(|x| x.is_finite()) {
                    return Err("Invalid detector polarization.".to_owned());
                }
            }
            Ok(())
        })?;
        Ok(pixels)
    }
}

#[cfg(test)]
mod tests;
