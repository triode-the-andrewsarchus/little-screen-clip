//! Independent scalar or polarized emitters in a space-variant 4f relay.
//! Each probe is propagated coherently. Only irradiance and Stokes vectors
//! are averaged. An ideal shift-invariant instrument should normally use
//! exact convolution via [Relay::image] instead.
mod cache;
pub use cache::Probes;
mod detector;
mod probe;
use super::{C, Emitter, Field, Grid, Model, Modes, PolarMask, Relay, Stokes, validate};
use crate::{
    field::jones::{Jones, stokes},
    relay::photograph::Layout,
};
use detector::{Crop, Detector};
use probe::Pattern;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};

/// Each cycle uses one independent random screen with orthogonal codes
/// for close neighbors and co-located polarization eigenmodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sampling {
    pub cycle: usize,
    pub repeats: usize,
    pub seed: u32,
}

impl Default for Sampling {
    fn default() -> Self {
        Self {
            cycle: 8,
            repeats: 2,
            seed: 1,
        }
    }
}

impl Sampling {
    pub fn valid(self) -> bool {
        self.cycle.is_power_of_two()
            && (2..=256).contains(&self.cycle)
            && (2..=32).contains(&self.repeats)
            && self.cycle * self.repeats <= 1024
    }
    pub fn exposures(self) -> usize {
        self.cycle.saturating_mul(self.repeats)
    }
}

pub struct Estimate {
    pub detector: Vec<Stokes>,
    /// The estimated standard error of I, before any viewing analyzer.
    pub error: Vec<f64>,
    /// Empty for a cropped native print or detector-only frequency probe.
    pub spectrum: Vec<Stokes>,
    pub warnings: Vec<String>,
}

impl Estimate {
    /// Convert the settled detector to the same bounded pixel representation
    /// as a coherent native Jones render.
    pub fn into_output(self) -> Result<super::PolarizedOutput, String> {
        super::PolarizedOutput::from_sum(self.detector, self.warnings)
    }

    /// Scale only the light from independent pixels before adding a
    /// known angular contribution. Standard errors scale as intensity.
    pub fn scale(&mut self, weight: f64) {
        for state in self.detector.iter_mut().chain(&mut self.spectrum) {
            *state = state.map(|v| weight * v);
        }
        for v in &mut self.error {
            *v *= weight.abs();
        }
    }

    /// Relative L2 error estimate, with zero for an entirely dark plate.
    pub fn relative_error(&self) -> f64 {
        let power = self.detector.iter().map(|v| v[0].powi(2)).sum::<f64>();
        if power == 0. {
            return 0.;
        }
        (self.error.iter().map(|v| v * v).sum::<f64>() / power).sqrt()
    }
}

/// A fixed linear instrument. Supply a Jones pupil for polarized input.
/// The optional gate is a scalar multiplier *after* both pupil eigenaxes.
pub struct Ensemble<'a> {
    pub relay: Relay,
    pub mask: &'a Field,
    pub pupil: Option<PolarMask>,
    pub gate: Option<&'a Field>,
    pub sampling: Sampling,
    pub cancel: &'a AtomicBool,
}

#[derive(Clone)]
enum Wave {
    Scalar(Field),
    Pair(Jones),
}

impl Wave {
    fn illuminate(
        mut self,
        relay: &Relay,
        cancel: &AtomicBool,
        warnings: &mut Vec<String>,
    ) -> Result<Self, String> {
        match &mut self {
            Wave::Scalar(f) => relay.illuminate(f, cancel, warnings)?,
            Wave::Pair(pair) => {
                for c in pair.components_mut() {
                    relay.illuminate(c, cancel, warnings)?;
                }
            }
        }
        Ok(self)
    }

    fn state(&self, i: usize) -> Stokes {
        match self {
            Self::Scalar(f) => [f.data[i].norm_sqr(), 0., 0., 0.],
            Self::Pair(j) => stokes(j.components().map(|component| component.data[i])),
        }
    }

    fn record(&self, dst: &mut [Stokes], weight: f64) {
        for (i, state) in dst.iter_mut().enumerate() {
            for (v, x) in state.iter_mut().zip(self.state(i)) {
                *v += weight * x;
            }
        }
    }

    fn launch(
        pattern: Pattern,
        grid: Grid,
        vector: bool,
        source: &(impl Fn(usize) -> Stokes + Sync),
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        use crate::relay::photograph::blank;
        let mut a = blank(grid)?;
        let mut b = if vector { blank(grid)? } else { Vec::new() };
        let width = grid.side() * 8;
        let chunks = a.chunks_mut(width).zip(
            b.chunks_mut(width)
                .map(Some)
                .chain(std::iter::repeat_with(|| None)),
        );
        crate::try_tiles(chunks.enumerate(), |(tile, (left, mut right))| {
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".to_owned());
            }
            for (j, s) in left.iter_mut().enumerate() {
                let index = tile * width + j;
                let p = right.as_deref_mut().map(|v| &mut v[j]);
                pattern.fill(index, source(index), s, p)?;
            }
            Ok(())
        })?;
        let s = Field { grid, data: a };
        if vector {
            Ok(Self::Pair(Jones::new(s, Field { grid, data: b })?))
        } else {
            Ok(Self::Scalar(s))
        }
    }
}

impl Ensemble<'_> {
    pub fn preview(&self, light: &Emitter) -> Result<Estimate, String> {
        self.run(light.grid(), None, None, |i| light.states()[i], || {})
    }

    /// Add the deterministic angular modes with their existing power
    /// fractions. Phase steps replay the same random screens so the
    /// measured interference comes from the same input realizations.
    pub fn mixed(&self, probes: &Probes, modes: Modes<'_>) -> Result<Estimate, String> {
        modes.check(self.mask)?;
        probes.check(self)?;
        let light = probes.source();
        if light.grid() != modes.primary.object.grid() {
            return Err("The independent and angular source grids disagree.".into());
        }
        let mut estimate = self.run(
            light.grid(),
            None,
            Some(probes),
            |i| light.states()[i],
            || {},
        )?;
        if modes.launch.share == 0. {
            return Ok(estimate);
        }
        estimate.scale(1. - modes.launch.share);
        modes.visit(
            &self.relay,
            self.cancel,
            &mut estimate.warnings,
            |mut wave, weight, warnings| {
                super::modes::add(&mut estimate.spectrum, &wave, weight);
                self.relay.project_mode(
                    &mut wave,
                    self.mask,
                    self.pupil.unwrap_or_default(),
                    self.gate,
                    self.cancel,
                    warnings,
                )?;
                super::modes::add(&mut estimate.detector, &wave, weight);
                Ok(())
            },
        )?;
        if self.pupil.is_none() {
            // A scalar calculation never assigns the auxiliary Jones
            // axis of a computational mode to the measured pixels.
            for v in estimate.detector.iter_mut().chain(&mut estimate.spectrum) {
                v[1..].fill(0.);
            }
        }
        Ok(estimate)
    }

    /// Sample the native picture directly. The padded grid is never
    /// populated with duplicate copies of the photo or its Stokes map.
    pub fn photograph(
        &self,
        grid: Grid,
        layout: Layout,
        upright: bool,
        source: impl Fn(usize) -> Stokes + Sync,
        advance: impl FnMut(),
    ) -> Result<Estimate, String> {
        if layout.side() != grid.side() {
            return Err("Mismatched source and native grid.".into());
        }
        self.run(
            grid,
            Some(Crop { layout, upright }),
            None,
            |i| layout.source(i).map_or([0.; 4], &source),
            advance,
        )
    }

    fn validate(&self, grid: Grid) -> Result<(), String> {
        if !self.sampling.valid() || self.pupil.is_some_and(|p| !p.valid()) {
            return Err("Check the phase cycle, repeats and polarization pupil.".into());
        }
        let pupil = if self.relay.model == Model::Ideal {
            grid.focal(self.relay.lenses[0].focal(grid.nm()))?
        } else {
            grid
        };
        if self.mask.grid != pupil || self.gate.is_some_and(|g| g.grid != pupil) {
            return Err("The mask and probe must share the Fourier sampling grid.".into());
        }
        Ok(())
    }

    fn project(&self, wave: &mut Wave, warnings: &mut Vec<String>) -> Result<(), String> {
        match wave {
            Wave::Scalar(f) => {
                for (i, z) in f.data.iter_mut().enumerate() {
                    *z *= self.mask.data[i];
                    if let Some(gate) = self.gate {
                        *z *= gate.data[i];
                    }
                }
                self.relay.project(f, self.cancel, warnings)
            }
            Wave::Pair(pair) => self.relay.project_mode(
                pair,
                self.mask,
                self.pupil.unwrap_or_default(),
                self.gate,
                self.cancel,
                warnings,
            ),
        }
    }

    fn run(
        &self,
        grid: Grid,
        crop: Option<Crop>,
        probes: Option<&Probes>,
        source: impl Fn(usize) -> Stokes + Sync,
        mut advance: impl FnMut(),
    ) -> Result<Estimate, String> {
        self.validate(grid)?;
        let cfg = self.sampling;
        let mut warnings = self
            .pupil
            .and_then(|p| p.pattern.warning(self.mask.grid))
            .into_iter()
            .collect();
        let mut spectrum = if crop.is_none() && self.gate.is_none() {
            vec![[0.; 4]; grid.size()]
        } else {
            Vec::new()
        };
        let mut target = Detector::new(grid.size(), crop);
        let prefix = probes.map_or(&[][..], |p| p.prefix(&mut warnings));
        let vector = self.pupil.is_some();
        for index in 0..cfg.exposures() {
            if self.cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            let mut wave = if let Some(saved) = prefix.get(index) {
                saved.clone()
            } else {
                let pattern = cfg.pattern(grid, vector, index);
                Wave::launch(pattern, grid, vector, &source, self.cancel)?.illuminate(
                    &self.relay,
                    self.cancel,
                    &mut warnings,
                )?
            };
            wave.record(&mut spectrum, 1. / cfg.exposures() as f64);
            self.project(&mut wave, &mut warnings)?;
            target.add(&wave, cfg);
            advance();
            if (index + 1).is_multiple_of(cfg.cycle) {
                target.complete((index + 1) / cfg.cycle);
            }
        }
        warnings.sort();
        warnings.dedup();
        let (detector, error) = target.finish(cfg.repeats)?;
        Ok(Estimate {
            detector,
            error,
            spectrum,
            warnings,
        })
    }
}

#[cfg(test)]
mod tests;
