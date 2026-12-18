//! Detect phase steps before wrapping, using one rolling row for both axes.
/// Per-axis Nyquist check for an unwrapped scalar or diagonal Jones screen.
/// Feed samples in row-major order. An opaque sample breaks adjacency.
pub struct PhaseCheck {
    row: Vec<Option<[f64; 2]>>,
    next: usize,
    pub alias: bool,
}

impl PhaseCheck {
    pub fn new(side: usize) -> Self {
        Self {
            row: vec![None; side.max(1)],
            next: 0,
            alias: false,
        }
    }

    /// Supply phase in cycles for both eigenaxes, or None outside the pupil.
    pub fn track(&mut self, cycles: Option<[f64; 2]>) {
        if self.alias {
            return;
        }
        let j = self.next % self.row.len();
        if let Some([a, b]) = cycles {
            let jump = |[x, y]: [f64; 2]| (a - x).abs() > 0.5 || (b - y).abs() > 0.5;
            self.alias =
                self.row[j].is_some_and(jump) || j > 0 && self.row[j - 1].is_some_and(jump);
        }
        self.row[j] = cycles;
        self.next += 1;
    }
}

/// A physical thin lens used for both scalar and two-component waves.
/// Compute the transmission once per sample, before wrapping its phase.
pub(crate) struct ThinLens {
    grid: super::Grid,
    center: [f64; 2],
    radius: Option<f64>,
    factor: f64,
    sampling: PhaseCheck,
}

impl ThinLens {
    pub(crate) fn new(
        grid: super::Grid,
        focal: f64,
        center: [f64; 2],
        radius: Option<f64>,
    ) -> Result<Self, String> {
        if !focal.is_finite() || focal.abs() < 1e-9 {
            return Err("A lens needs nonzero focal length.".into());
        }
        if !center.iter().all(|x| x.is_finite())
            || radius.is_some_and(|r| !r.is_finite() || r <= 0.)
        {
            return Err("Use a finite lens center and positive clear radius.".into());
        }
        Ok(Self {
            grid,
            center,
            radius,
            factor: -0.5 / (grid.wavelength_mm() * focal),
            sampling: PhaseCheck::new(grid.side()),
        })
    }

    pub(crate) fn transmission(
        &mut self,
        x: f64,
        y: f64,
        opd_um: impl FnOnce(f64, f64) -> f64,
    ) -> crate::C {
        let x = x - self.center[0];
        let y = y - self.center[1];
        let a = self
            .radius
            .map_or(1., |r| crate::pupil::disk(x, y, r, self.grid.pitch_mm()));
        if a <= 0. {
            self.sampling.track(None);
            return crate::C::default();
        }
        let phase = self.factor * (x * x + y * y) + opd_um(x, y) * 1e3 / self.grid.nm();
        self.sampling.track(Some([phase; 2]));
        super::phasor(phase) * a
    }

    pub(crate) fn undersampled(&self) -> bool {
        self.sampling.alias
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn horizontal_and_vertical_phase_overruns_are_detected_without_crossing_rims() {
        for i in [1, 3] {
            let mut check = PhaseCheck::new(3);
            for j in 0..=i {
                check.track(if j == 0 {
                    Some([0.; 2])
                } else if j == i {
                    Some([0.51, 0.])
                } else {
                    None
                });
            }
            assert!(check.alias);
        }
        let mut check = PhaseCheck::new(3);
        for p in [Some([0.; 2]), None, Some([1.; 2]), Some([0.; 2])] {
            check.track(p);
        }
        assert!(!check.alias);
    }
}
