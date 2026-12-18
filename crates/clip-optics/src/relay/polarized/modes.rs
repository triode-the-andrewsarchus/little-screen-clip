//! Incoherent sums of *coherent* polarization modes of a spatially
//! extended source. See [angular integration in microlith](https://pmc.ncbi.nlm.nih.gov/articles/PMC4052850/).
//! A uniform Stokes state has orthogonal eigenvectors with fractions
//! (1 ± DoP)/2. Both Jones components of a given mode always interfere.
use super::*;
use crate::{
    field::jones::{Jones, stokes, vector},
    relay::Front,
};

/// The same polarization distribution applies at every source direction.
/// The remainder of the angular share consists of independent pixels
/// retaining the local polarization, for an isoplanatic relay only.
#[derive(Clone, Copy, Debug)]
pub struct Launch {
    pub axis: Axis,
    pub degree: f64,
    pub share: f64,
}

impl Default for Launch {
    fn default() -> Self {
        Self {
            axis: Axis::default(),
            degree: 1.,
            share: 1.,
        }
    }
}
impl Launch {
    pub(super) fn check(self) -> Result<(), String> {
        if !self.axis.valid()
            || !(0.0..=1.).contains(&self.degree)
            || !(0.0..=1.).contains(&self.share)
        {
            return Err("Check incident polarization and source power fractions.".into());
        }
        Ok(())
    }

    pub fn state(self) -> Stokes {
        let mut v = stokes(vector(self.axis.angle_deg, self.axis.ellipticity_deg));
        for x in &mut v[1..] {
            *x *= self.degree;
        }
        v
    }

    pub(super) fn axes(self) -> [(Axis, f64); 2] {
        let a = self.axis;
        let b = Axis {
            angle_deg: a.angle_deg - 90. * a.angle_deg.signum(),
            ellipticity_deg: -a.ellipticity_deg,
        };
        [(a, 0.5 * (1. + self.degree)), (b, 0.5 * (1. - self.degree))]
    }
}

/// A scalar object illuminated by a uniform polarized source, or two
/// components of an imported Jones field under the same tilt ensemble.
/// An imported pair already specifies its own local polarization.
#[derive(Clone, Copy)]
pub struct Modes<'a> {
    pub primary: &'a Front,
    pub partner: Option<&'a Front>,
    pub launch: Launch,
}

/// Stokes moments of the illumination and detection planes. No global
/// phase can be assigned to an ensemble.
pub struct Average {
    pub object: Emitter,
    pub spectrum: Vec<Stokes>,
    pub detector: Vec<Stokes>,
    pub output: Grid,
    pub response: Option<Response>,
    pub warnings: Vec<String>,
}

impl Modes<'_> {
    fn check(self, mask: &Field) -> Result<(), String> {
        self.launch.check()?;
        if self.primary.spectrum.grid != mask.grid {
            return Err("Pupil and incident spectra need the same sampling.".into());
        }
        if let Some(other) = self.partner {
            if self.launch.degree != 1. {
                return Err(
                    "An imported Jones pair already specifies the object polarization.".into(),
                );
            }
            if self.primary.directions() != other.directions()
                || self.primary.object.grid != other.object.grid
                || mask.grid != other.spectrum.grid
            {
                return Err(
                    "Both components must use the same grids and illumination directions.".into(),
                );
            }
        }
        Ok(())
    }

    pub fn object(self) -> Result<Emitter, String> {
        let f = &self.primary.object;
        let states = if let Some(p) = self.partner {
            f.data
                .iter()
                .zip(&p.object.data)
                .map(|(&s, &p)| stokes([s, p]))
                .collect()
        } else {
            let light = self.launch.state();
            f.data
                .iter()
                .map(|z| light.map(|v| v * z.norm_sqr()))
                .collect()
        };
        Emitter::new(f.grid, states)
    }

    fn visit(
        self,
        relay: &Relay,
        cancel: &AtomicBool,
        warnings: &mut Vec<String>,
        mut process: impl FnMut(Jones, f64, &mut Vec<String>) -> Result<(), String>,
    ) -> Result<(), String> {
        if self.launch.share == 0. {
            return Ok(());
        }
        for front in std::iter::once(self.primary).chain(self.partner) {
            warnings.extend(front.warnings.iter().cloned());
        }
        let directions = self.primary.directions();
        for i in 0..directions.len().max(1) {
            let w = directions.get(i).map_or(1., |m| m.weight) * self.launch.share;
            let a = self.primary.spectrum_at(i, relay, cancel, warnings)?;
            if let Some(p) = self.partner {
                let b = p.spectrum_at(i, relay, cancel, warnings)?;
                process(Jones::new(a, b)?, w, warnings)?;
            } else {
                illuminate(a, self.launch, w, |pair, weight| {
                    process(pair, weight, warnings)
                })?;
            }
        }
        Ok(())
    }
}

pub(super) fn illuminate(
    field: Field,
    launch: Launch,
    power: f64,
    mut project: impl FnMut(Jones, f64) -> Result<(), String>,
) -> Result<(), String> {
    let [(a, main), (b, second)] = launch.axes();
    if second > 0. {
        project(
            Jones::polarized(field.clone(), b.angle_deg, b.ellipticity_deg),
            power * second,
        )?;
    }
    project(
        Jones::polarized(field, a.angle_deg, a.ellipticity_deg),
        power * main,
    )
}

fn add(dst: &mut [Stokes], field: &Jones, weight: f64) {
    for (out, v) in dst.iter_mut().zip(field.samples()) {
        for (x, t) in out.iter_mut().zip(stokes(v)) {
            *x += weight * t;
        }
    }
}

/// Accumulate detector power while retaining the spectrum only for a
/// preview. Phase-stepping measurements need just the detector.
struct ExposureSum<'a> {
    relay: &'a Relay,
    mask: &'a Field,
    element: PolarMask,
    cancel: &'a AtomicBool,
    output: Grid,
    detector: Vec<Stokes>,
    warnings: Vec<String>,
}

impl<'a> ExposureSum<'a> {
    fn new(
        relay: &'a Relay,
        mask: &'a Field,
        element: PolarMask,
        cancel: &'a AtomicBool,
    ) -> Result<Self, String> {
        let lens = relay.lenses[1];
        let f = lens.focal(mask.grid.nm());
        if !element.valid() || !lens.valid() || f <= 0. {
            return Err("Check the polarization mask and second lens.".into());
        }
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let output = if relay.model == Model::Ideal {
            mask.grid.focal(f)?
        } else {
            mask.grid
        };
        Ok(Self {
            relay,
            mask,
            element,
            cancel,
            output,
            detector: vec![[0.; 4]; output.size()],
            warnings: element.pattern.warning(mask.grid).into_iter().collect(),
        })
    }

    fn independent(
        &mut self,
        object: &Emitter,
        weight: f64,
        gate: impl Fn(usize) -> C + Copy,
    ) -> Result<(), String> {
        if weight == 0. {
            return Ok(());
        }
        let states =
            self.relay
                .selected_image(object, self.mask, self.element, gate, self.cancel)?;
        for (out, v) in self.detector.iter_mut().zip(states) {
            *out = v.map(|x| weight * x);
        }
        Ok(())
    }

    fn angular(
        &mut self,
        modes: Modes<'_>,
        mut spectrum: Option<&mut [Stokes]>,
        gate: Option<&Field>,
    ) -> Result<(), String> {
        modes.visit(
            self.relay,
            self.cancel,
            &mut self.warnings,
            |mut field, weight, warnings| {
                if let Some(plane) = spectrum.as_deref_mut() {
                    add(plane, &field, weight);
                }
                self.element.filter(&mut field, self.mask, self.cancel)?;
                if let Some(window) = gate {
                    for c in field.components_mut() {
                        for (z, &w) in c.data.iter_mut().zip(&window.data) {
                            *z *= w;
                        }
                    }
                }
                self.relay.project_pair(&mut field, self.cancel, warnings)?;
                add(&mut self.detector, &field, weight);
                Ok(())
            },
        )
    }
}

impl Relay {
    /// Independently sum polarization eigenmodes and angular samples.
    /// The same physical pupil applies to every coherent illumination.
    pub fn average_jones(
        &self,
        modes: Modes<'_>,
        mask: &Field,
        element: PolarMask,
        cancel: &AtomicBool,
    ) -> Result<Average, String> {
        modes.check(mask)?;
        let mut sum = ExposureSum::new(self, mask, element, cancel)?;
        let object = modes.object()?;
        let w = 1. - modes.launch.share;
        sum.independent(&object, w, |_| C::from(1.))?;
        let initial = if w > 0. {
            let (_, mean) = object.spectrum(self.lenses[0].focal(mask.grid.nm()))?;
            mean.map(|x| w * x)
        } else {
            [0.; 4]
        };
        let mut spectrum = vec![initial; mask.grid.size()];
        sum.angular(modes, Some(&mut spectrum), None)?;
        let response = self.vector_response(mask, element, sum.output, cancel)?;
        Ok(Average {
            object,
            spectrum,
            detector: sum.detector,
            output: sum.output,
            response,
            warnings: sum.warnings,
        })
    }

    pub(in crate::relay) fn selected_modes(
        &self,
        modes: Modes<'_>,
        mask: &Field,
        element: PolarMask,
        gate: &Field,
        cancel: &AtomicBool,
    ) -> Result<Vec<Stokes>, String> {
        modes.check(mask)?;
        if gate.grid != mask.grid {
            return Err("Frequency window sampling differs from the pupil.".into());
        }
        let mut sum = ExposureSum::new(self, mask, element, cancel)?;
        let w = 1. - modes.launch.share;
        if w > 0. {
            sum.independent(&modes.object()?, w, |i| gate.data[i])?;
        }
        sum.angular(modes, None, Some(gate))?;
        Ok(sum.detector)
    }
}
#[cfg(test)]
mod tests;
