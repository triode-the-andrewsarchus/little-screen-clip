//! Split a pupil into a marked region G and the complement 1−G.
//!
//! The two fields at the detector have a 2×2 mutual intensity matrix.
//! Its off-diagonal element is essential. A fine texture often comes
//! almost entirely from interference with the undiffracted order.
//! For one coherent input, linearity only requires one extra propagation.
//! For arbitrary mixtures recover the matrix with phase-stepped exposures.
use super::{
    C, Field, Front, Relay,
    polarized::{Axis, Emitter, Modes, PolarMask, Stokes},
};
use crate::field::{
    Grid,
    jones::{Jones, vector},
};
use std::sync::atomic::{AtomicBool, Ordering};

/// One detector position after any viewing analyzer.
#[derive(Clone, Copy, Debug, Default)]
pub struct Contribution {
    pub selected: f64,
    pub remainder: f64,
    /// Ensemble average of E_selected · conj(E_remainder).
    pub mutual: C,
}

impl Contribution {
    fn pair(inside: [C; 2], combined: [C; 2]) -> Self {
        let mut result = Self::default();
        for (a, total) in inside.into_iter().zip(combined) {
            let b = total - a;
            result.selected += a.norm_sqr();
            result.remainder += b.norm_sqr();
            result.mutual += a * b.conj();
        }
        result
    }

    fn stepped(selected: f64, remainder: f64, total: f64, quarter: f64) -> Self {
        let sum = selected + remainder;
        let mut mutual = C::new(total - sum, sum - quarter) * 0.5;
        // Remove roundoff outside the positive semidefinite cone, especially
        // when an empty window gives zero on one of the two arms.
        let limit = selected.sqrt() * remainder.sqrt();
        let length = mutual.norm();
        if length > limit {
            mutual *= limit / length;
        }
        Self {
            selected,
            remainder,
            mutual,
        }
    }

    /// Signed contribution due to interference with the rest of the pupil.
    pub fn interference(self, weight: C) -> f64 {
        2. * (weight * self.mutual).re
    }

    /// Irradiance after multiplying the selected field by a complex weight.
    pub fn intensity(self, weight: C) -> f64 {
        (self.selected * weight.norm_sqr() + self.remainder + self.interference(weight)).max(0.)
    }

    /// Fringe visibility for a phase sweep of the selected region.
    pub fn visibility(self) -> Option<f64> {
        let sum = self.selected + self.remainder;
        (sum > 0.).then(|| (2. * self.mutual.norm() / sum).min(1.))
    }
}

pub struct Selection<'a> {
    relay: &'a Relay,
    gate: &'a Field,
    cancel: &'a AtomicBool,
    pub warnings: Vec<String>,
}

impl<'a> Selection<'a> {
    /// Real-amplitude weights can describe an arbitrary soft-edged region.
    /// G is sampled on the physical plane *after* the existing mask.
    pub fn new(relay: &'a Relay, gate: &'a Field, cancel: &'a AtomicBool) -> Result<Self, String> {
        if !relay.lenses.iter().all(|l| l.valid())
            || gate
                .data
                .iter()
                .any(|z| z.im != 0. || !(0.0..=1.).contains(&z.re))
        {
            return Err(
                "Check the relay and choose real selection weights from zero to one.".into(),
            );
        }
        Ok(Self {
            relay,
            gate,
            cancel,
            warnings: Vec::new(),
        })
    }

    fn check(&self, pupil: Grid) -> Result<(), String> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        if pupil != self.gate.grid() {
            return Err("Selection and Fourier sampling must match.".into());
        }
        Ok(())
    }

    fn project(&mut self, f: &mut Field, output: Grid) -> Result<(), String> {
        self.check(f.grid)?;
        for (z, g) in f.data.iter_mut().zip(&self.gate.data) {
            *z *= g.re;
        }
        self.relay.project(f, self.cancel, &mut self.warnings)?;
        if f.grid != output {
            return Err("Selected and full detector sampling differ.".into());
        }
        Ok(())
    }

    /// Supply the filtered spectrum and the already propagated detector,
    /// both at one wavelength and before display exposure adjustments.
    pub fn coherent(
        &mut self,
        filtered: &Field,
        detector: &Field,
    ) -> Result<Vec<Contribution>, String> {
        let mut selected = filtered.clone();
        self.project(&mut selected, detector.grid)?;
        let scalar = |z| [z, C::default()];
        Ok(selected
            .data
            .into_iter()
            .zip(&detector.data)
            .map(|(s, &t)| Contribution::pair(scalar(s), scalar(t)))
            .collect())
    }

    /// The analyzer acts on each path before forming any quadratic products.
    pub fn jones(
        &mut self,
        filtered: &Jones,
        detector: &Jones,
        analyzer: Option<Axis>,
    ) -> Result<Vec<Contribution>, String> {
        let mut selected = filtered.clone();
        for f in selected.components_mut() {
            self.project(f, detector.grid())?;
        }
        self.warnings.sort();
        self.warnings.dedup();
        let axis = analyzer.map(|a| vector(a.angle_deg, a.ellipticity_deg));
        let reduce = |[s, p]: [C; 2]| match axis {
            Some([a, b]) => [s * a.conj() + p * b.conj(), C::default()],
            None => [s, p],
        };
        Ok(selected
            .samples()
            .zip(detector.samples())
            .map(|(s, t)| Contribution::pair(reduce(s), reduce(t)))
            .collect())
    }
}

#[derive(Clone, Copy)]
enum Exposure {
    Selected,
    Rest,
    Quarter,
}

impl Exposure {
    fn at(self, g: f64) -> C {
        match self {
            Self::Selected => C::from(g),
            Self::Rest => C::from(1. - g),
            Self::Quarter => C::new(1. - g, g),
        }
    }
}

/// Recover the real and imaginary mutual terms from total power, isolated
/// powers and one measurement with a +π/2 shift on the selected light.
fn phase_steps(
    total: &[f64],
    mut expose: impl FnMut(Exposure) -> Result<Vec<f64>, String>,
) -> Result<Vec<Contribution>, String> {
    let selected = expose(Exposure::Selected)?;
    let rest = expose(Exposure::Rest)?;
    let quarter = expose(Exposure::Quarter)?;
    if [selected.len(), rest.len(), quarter.len()]
        .iter()
        .any(|&n| n != total.len())
    {
        return Err("All phase steps need the same detector samples.".into());
    }
    Ok((0..total.len())
        .map(|i| Contribution::stepped(selected[i], rest[i], total[i], quarter[i]))
        .collect())
}

impl Selection<'_> {
    /// Average over independent directions and, when present, the spatially
    /// incoherent source. Only measured intensities enter the reconstruction.
    pub fn mixed(
        &mut self,
        front: &Front,
        mask: &Field,
        share: f64,
        total: &[f64],
    ) -> Result<Vec<Contribution>, String> {
        self.check(mask.grid)?;
        let data = phase_steps(total, |step| {
            self.check(mask.grid)?;
            let mut m = mask.clone();
            for (z, g) in m.data.iter_mut().zip(&self.gate.data) {
                *z *= step.at(g.re);
            }
            let result = self.relay.finish(front, m, share, self.cancel)?;
            self.warnings.extend(result.warnings);
            Ok(result.detected)
        })?;
        self.warnings.sort();
        self.warnings.dedup();
        Ok(data)
    }

    /// One point's two pupil regions can interfere even though distinct
    /// points of the Stokes photograph are mutually independent.
    pub fn emitter(
        &self,
        source: &Emitter,
        mask: &Field,
        element: PolarMask,
        analyzer: Option<Axis>,
        total: &[f64],
    ) -> Result<Vec<Contribution>, String> {
        self.polarized_steps(mask, analyzer, total, |step| {
            self.relay.selected_image(
                source,
                mask,
                element,
                |i| step.at(self.gate.data[i].re),
                self.cancel,
            )
        })
    }

    /// Step a common gate after the polarization mask, including the
    /// reference axis, then combine independent directions at the detector.
    pub fn modes(
        &self,
        source: Modes<'_>,
        mask: &Field,
        element: PolarMask,
        analyzer: Option<Axis>,
        total: &[f64],
    ) -> Result<Vec<Contribution>, String> {
        self.polarized_steps(mask, analyzer, total, |step| {
            let mut g = self.gate.clone();
            for v in &mut g.data {
                *v = step.at(v.re);
            }
            self.relay
                .selected_modes(source, mask, element, &g, self.cancel)
        })
    }

    fn polarized_steps(
        &self,
        mask: &Field,
        analyzer: Option<Axis>,
        total: &[f64],
        mut record: impl FnMut(Exposure) -> Result<Vec<Stokes>, String>,
    ) -> Result<Vec<Contribution>, String> {
        let basis = analyzer.map(Axis::basis);
        phase_steps(total, |step| {
            self.check(mask.grid)?;
            let readout = record(step)?;
            Ok(readout
                .into_iter()
                .map(|v| basis.map_or(v[0], |b| b.analyze(v)))
                .collect())
        })
    }
}

#[cfg(test)]
mod tests;
