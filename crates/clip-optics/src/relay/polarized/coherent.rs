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

impl PolarizedOutput {
    pub(super) fn from_sum(sum: Vec<Stokes>, mut warnings: Vec<String>) -> Result<Self, String> {
        warnings.sort();
        warnings.dedup();
        let states = sum.into_iter().map(compact).collect::<Result<_, _>>()?;
        Ok(PolarizedOutput { states, warnings })
    }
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
    pub(super) fn project_pair(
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

    /// Propagate one polarization mode for either a preview or a native
    /// exposure. A frequency probe acts on both axes after the pupil.
    pub(super) fn project_mode(
        &self,
        field: &mut Jones,
        mask: &Field,
        element: PolarMask,
        gate: Option<&Field>,
        cancel: &AtomicBool,
        warnings: &mut Vec<String>,
    ) -> Result<(), String> {
        element.filter(field, mask, cancel)?;
        if let Some(window) = gate {
            for c in field.components_mut() {
                for (z, &w) in c.data.iter_mut().zip(&window.data) {
                    *z *= w;
                }
            }
        }
        self.project_pair(field, cancel, warnings)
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
        let response = self.vector_response(mask, element, out.grid(), cancel)?;
        Ok(JonesFrame {
            filtered,
            out,
            response,
            warnings,
        })
    }

    pub(super) fn vector_response(
        &self,
        mask: &Field,
        element: PolarMask,
        output: Grid,
        cancel: &AtomicBool,
    ) -> Result<Option<Response>, String> {
        let response = if self.model != Model::Ideal {
            None
        } else if element.pattern.varies() {
            Some(Impulse::new(mask.clone(), element, output, |_| C::from(1.), cancel)?.response())
        } else {
            let partner = element.pair(mask);
            let peak = unpolarized_peak(mask, &partner);
            let kernels = Kernels::transform(mask.clone(), partner, output, cancel)?;
            Some(kernels.response(peak))
        };
        Ok(response)
    }
}

impl Exposure<'_> {
    /// Full-resolution photography with a fully polarized source.
    pub fn jones(
        &self,
        source: Source,
        input: Axis,
        element: PolarMask,
        patch: Option<Region>,
        sample: impl Fn(usize) -> C + Send + Sync,
    ) -> Result<PolarizedOutput, String> {
        self.jones_modes(
            source,
            Launch {
                axis: input,
                ..Default::default()
            },
            element,
            patch,
            sample,
            || {},
        )
    }

    /// Integrate each direction at the physical detector in double
    /// precision. Orthogonal polarizations share the first lens and mask.
    pub fn jones_modes(
        &self,
        source: Source,
        launch: Launch,
        element: PolarMask,
        patch: Option<Region>,
        sample: impl Fn(usize) -> C + Send + Sync,
        mut advance: impl FnMut(),
    ) -> Result<PolarizedOutput, String> {
        let plan = self.plan(source, launch, element, patch)?;
        let mut warnings = source.warnings(self.grid, self.extent_mm(), &plan.directions);
        warnings.extend(element.pattern.warning(self.pupil()?));
        let mut mask = None;
        let mut sum = vec![[0.; 4]; self.layout.pixels()];
        for mode in plan.directions {
            let mut first = self.layout.object(self.grid, self.cancel, &sample)?;
            mode.illuminate(&mut first);
            let pupil = self.first_lens(&mut first, &mut mask, patch, &mut warnings)?;
            modes::illuminate(first, launch, mode.weight, |mut field, weight| {
                self.relay.project_mode(
                    &mut field,
                    pupil,
                    element,
                    None,
                    self.cancel,
                    &mut warnings,
                )?;
                self.integrate_pair(&mut sum, &field, weight)
            })?;
            advance();
        }
        drop(mask);
        if plan.independent > 0. {
            self.include_independent(&mut sum, launch, element, sample)?;
            advance();
        }
        PolarizedOutput::from_sum(sum, warnings)
    }

    /// The entrance field varies with illumination. A fixed pupil is
    /// common to every direction and both eigenstates. Adaptive masks
    /// reach this point only for a single incident field.
    fn first_lens<'m>(
        &self,
        object: &mut Field,
        mask: &'m mut Option<Field>,
        patch: Option<Region>,
        warnings: &mut Vec<String>,
    ) -> Result<&'m Field, String> {
        let reference = self.propagate_object(object, patch, warnings)?;
        match mask {
            Some(pupil) => Ok(pupil),
            None => Ok(mask.insert(self.mask.raster(
                object,
                reference.as_ref(),
                self.image_mask,
                self.cancel,
            )?)),
        }
    }

    fn plan(
        &self,
        source: Source,
        launch: Launch,
        element: PolarMask,
        patch: Option<Region>,
    ) -> Result<crate::illumination::Mixture, String> {
        launch.check()?;
        self.check_source(source, launch.share, patch)?;
        if !element.valid() {
            return Err("Check the polarization of the pupil.".into());
        }
        if launch.degree < 1. && self.mask.preset.adaptive() {
            return Err("A partially polarized source needs a fixed mask.".into());
        }
        source.mixture(launch.share)
    }

    fn include_independent(
        &self,
        sum: &mut [Stokes],
        launch: Launch,
        element: PolarMask,
        sample: impl Fn(usize) -> C + Send + Sync,
    ) -> Result<(), String> {
        let unit = launch.state();
        let states = self.stokes(element, |i| {
            let v = sample(i).norm_sqr();
            unit.map(|x| x * v)
        })?;
        for (dst, v) in sum.iter_mut().zip(states) {
            for (x, y) in dst.iter_mut().zip(v) {
                *x += (1. - launch.share) * f64::from(y);
            }
        }
        Ok(())
    }

    fn integrate_pair(&self, sum: &mut [Stokes], field: &Jones, w: f64) -> Result<(), String> {
        let [s, p] = field.components();
        self.visit_crop(
            sum,
            field.grid(),
            |j| stokes([s.data[j], p.data[j]]),
            |dst, v| {
                for (x, y) in dst.iter_mut().zip(v) {
                    *x += w * y;
                }
                Ok(())
            },
        )
    }

    pub(super) fn crop_states(
        &self,
        grid: Grid,
        sample: impl Fn(usize) -> Stokes + Sync,
    ) -> Result<Vec<[f32; 4]>, String> {
        let mut pixels = vec![[0f32; 4]; self.layout.pixels()];
        self.visit_crop(&mut pixels, grid, sample, |v, light| {
            *v = compact(light)?;
            Ok(())
        })?;
        Ok(pixels)
    }

    fn visit_crop<T: Send>(
        &self,
        pixels: &mut [T],
        grid: Grid,
        sample: impl Fn(usize) -> Stokes + Sync,
        record: impl Fn(&mut T, Stokes) -> Result<(), String> + Sync,
    ) -> Result<(), String> {
        let ratio = self.ratio();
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
                record(v, light)?;
            }
            Ok(())
        })
    }
}

fn compact(light: Stokes) -> Result<[f32; 4], String> {
    let v = light.map(|x| x as f32);
    if !v.iter().all(|x| x.is_finite()) {
        return Err("Invalid detector polarization.".to_owned());
    }
    Ok(v)
}

#[cfg(test)]
mod tests;
