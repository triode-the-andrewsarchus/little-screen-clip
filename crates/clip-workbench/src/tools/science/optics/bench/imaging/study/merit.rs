//! User-defined field probes for the design and tolerance studies.
//! Optimize a weighted average. Tolerance yields use the worst probe.
use super::{
    super::{
        super::V,
        probe::{Conditions, MAX_PROBES, Plan, Probe},
        train::{Train, wavefront::Sampler},
    },
    Project,
};
use egui::{Slider, Ui};
use std::sync::atomic::AtomicBool;

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Objective {
    #[default]
    Spot,
    Wavefront,
    Contrast,
}

impl Objective {
    pub fn label(self) -> &'static str {
        match self {
            Self::Spot => "Worst RMS · µm",
            Self::Wavefront => "RMS WFE · nm",
            Self::Contrast => "MTF · %",
        }
    }
    pub fn unit(self) -> &'static str {
        match self {
            Self::Spot => "µm",
            Self::Wavefront => "nm",
            Self::Contrast => "%",
        }
    }
    pub fn default_limit(self) -> f64 {
        match self {
            Self::Spot => 100.,
            Self::Wavefront => 40.,
            Self::Contrast => 50.,
        }
    }
    pub fn max_limit(self) -> f64 {
        match self {
            Self::Spot => 50000.,
            Self::Wavefront => 1000000.,
            Self::Contrast => 100.,
        }
    }
    pub fn loss(self, value: f64) -> f64 {
        if self == Self::Contrast {
            100. - value
        } else {
            value
        }
    }
    pub fn accepted(self, samples: &[f64], limit: f64) -> usize {
        if self == Self::Contrast {
            samples.len() - samples.partition_point(|v| *v < limit)
        } else {
            samples.partition_point(|v| *v <= limit)
        }
    }
}

#[derive(Clone, PartialEq)]
pub(super) struct Merit {
    pub kind: Objective,
    probes: Vec<Probe>,
    pub grid: usize,
    linked: bool,
}
impl Default for Merit {
    fn default() -> Self {
        Self {
            kind: Objective::Spot,
            probes: vec![Probe::default()],
            grid: 64,
            linked: true,
        }
    }
}

impl From<Plan> for Merit {
    fn from(plan: Plan) -> Self {
        Self {
            kind: if plan.contrast {
                Objective::Contrast
            } else {
                Objective::Wavefront
            },
            linked: plan
                .probes
                .windows(2)
                .all(|pair| pair[0].conditions == pair[1].conditions),
            probes: plan.probes,
            grid: plan.grid,
        }
    }
}

#[derive(Default, Copy, Clone)]
pub(super) struct Reading {
    pub mean: f64,
    pub worst: f64,
    pub values: [Option<f64>; MAX_PROBES],
}

impl Merit {
    fn conditions(&self, probe: &Probe) -> Conditions {
        if self.linked {
            self.probes[0].conditions
        } else {
            probe.conditions
        }
    }

    pub fn measure(&self, t: &Train, side: usize, cancel: &AtomicBool) -> Result<Reading, String> {
        if self.kind == Objective::Spot {
            return Ok(Reading::default());
        }
        let sampler = Sampler::new(t)?;
        let mut sum = 0.;
        let mut norm = 0.;
        let mut worst = 0.;
        let mut values = [None; MAX_PROBES];
        for (i, probe) in self.probes.iter().enumerate() {
            let settings = self.conditions(probe);
            let p = sampler
                .sample(probe.field * t.source.half, settings.nm, side, cancel)
                .map_err(|e| format!("Probe {} · {e}", i + 1))?;
            let stats = p.statistics(settings.z_mm);
            let v = if self.kind == Objective::Wavefront {
                stats.rms_um * 1000.
            } else {
                if stats.aliased() {
                    return Err(format!(
                        "Probe {} · phase is undersampled at {side}². Refocus, increase the grid or minimize RMS wavefront error first.",
                        i + 1
                    ));
                }
                let (sin, cos) = probe.angle.to_radians().sin_cos();
                let pixel = settings.pixel.width(t.settings.camera.pitch);
                let response = p.response(settings.z_mm, false)?;
                let z = response
                    .transfer(probe.frequency * cos, probe.frequency * sin, pixel)
                    .unwrap_or_default();
                100. * z.norm().min(1.)
            };
            if i == 0 || self.kind.loss(v) > self.kind.loss(worst) {
                worst = v;
            }
            values[i] = Some(v);
            sum += probe.weight * v;
            norm += probe.weight;
        }
        Ok(Reading {
            mean: sum / norm,
            worst,
            values,
        })
    }
}

impl Merit {
    pub fn controls(&mut self, ui: &mut Ui, p: &Project, tolerance: bool) {
        ui.strong("Objective");
        ui.horizontal_wrapped(|ui| {
            for (kind, name) in [
                (Objective::Spot, "Spot radius"),
                (Objective::Wavefront, "RMS WFE"),
                (Objective::Contrast, "MTF"),
            ] {
                ui.selectable_value(&mut self.kind, kind, name);
            }
        });
        if self.kind == Objective::Spot {
            return;
        }
        if self.probes.len() > 1 {
            ui.checkbox(&mut self.linked, "Share wavelength, offset and pixel")
                .on_hover_text("Use the first probe’s conditions for every field. Unlink to restore the other settings.");
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Grid");
            for side in [32, 64, 128, 256, 512] {
                ui.selectable_value(&mut self.grid, side, format!("{side}²"));
            }
        });
        let pitch = p.imaging.camera.pitch;
        let contrast = self.kind == Objective::Contrast;
        if self.linked {
            self.probes[0].conditions.controls(ui, contrast, pitch);
        }
        if contrast
            && self
                .probes
                .iter()
                .any(|p| self.conditions(p).pixel.aliased(p.frequency, pitch))
        {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Above axial Nyquist. This measures transfer before sampling.",
            );
        }
        ui.weak("Object X and Y in units of half the source height. 0° measures the horizontal frequency axis.");
        self.probe_controls(ui, tolerance, pitch);
        ui.weak(if tolerance {
            "Worst probe in each trial. Invalid or undersampled MTF counts as failure."
        } else {
            "Weighted mean of probes, checked at double the grid density. Direct scalar path only."
        });
    }
    fn probe_controls(&mut self, ui: &mut Ui, tolerance: bool, pitch: f64) {
        let mut delete = None;
        let many = self.probes.len() > 1;
        for (i, probe) in self.probes.iter_mut().enumerate() {
            ui.push_id(i, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(format!("{}", i + 1));
                    for k in 0..2 {
                        super::reset_drag(ui, ["X", "Y"][k], &mut probe.field[k], 0., |v| {
                            v.speed(0.01)
                                .range(-5.0..=5.)
                                .clamp_existing_to_range(false)
                                .max_decimals(4)
                        });
                    }
                    if many && ui.small_button("Remove").clicked() {
                        delete = Some(i);
                    }
                });
                if !self.linked {
                    probe
                        .conditions
                        .controls(ui, self.kind == Objective::Contrast, pitch);
                }
                if self.kind == Objective::Contrast {
                    ui.horizontal_wrapped(|ui| {
                        super::reset_drag(ui, "lp/mm", &mut probe.frequency, 50., |v| {
                            v.range(0.0..=1e6).speed(0.5)
                        });
                        super::reset_drag(ui, "Axis", &mut probe.angle, 0., |v| {
                            v.range(-180.0..=180.).suffix("°")
                        });
                    });
                }
                if many && !tolerance {
                    ui.add(
                        Slider::new(&mut probe.weight, 0.01..=10.)
                            .text("Weight")
                            .logarithmic(true),
                    );
                }
            });
        }
        if let Some(i) = delete {
            self.probes.remove(i);
        }
        if self.probes.len() < MAX_PROBES && ui.small_button("Add field probe").clicked() {
            self.probes.push(Probe {
                field: V::new(0., 0.5),
                ..self.probes.last().copied().unwrap_or_default()
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Options, Variable, search};
    use super::*;
    use std::sync::atomic::{AtomicU64, AtomicUsize};

    fn run(
        shift: f64,
        extent: f64,
        kind: Objective,
        tolerance: bool,
    ) -> Result<search::Report, String> {
        let mut p = Project::default();
        p.scene[2].pos.x += shift;
        let mut var = Variable::list(&p, false)
            .into_iter()
            .find(|v| v.enabled)
            .unwrap();
        var.extent = extent;
        let o = Options {
            tolerance,
            trials: 12,
            iterations: 11,
            // The defocused camera has a different plate scale. Target
            // the analytical 1:1 conjugate for this joint optimization.
            scale: Some(1.),
            merit: Merit {
                kind,
                probes: vec![
                    Probe::default(),
                    Probe {
                        field: V::new(0.35, 0.6),
                        angle: 90.,
                        frequency: 80.,
                        weight: 0.4,
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
            ..Default::default()
        };
        search::run(
            &p,
            &[var],
            &o,
            &false.into(),
            &AtomicUsize::new(0),
            &AtomicU64::new(f64::INFINITY.to_bits()),
        )
    }

    fn airy_mtf(f: f64, z: f64, nm: f64) -> f64 {
        // Autocorrelate a continuous circular pupil at separation 2s,
        // integrating the defocus phasor along each chord of the overlap.
        let na = 29. / 140.;

        let s = f * (nm * 1e-6) / (2. * na);
        let dx = (1. - s) / 4096.;
        (0..4096)
            .map(|i| {
                let x = (i as f64 + 0.5) * dx;
                let chord = (1. - (x + s).powi(2)).sqrt();
                dx * chord * (std::f64::consts::TAU * z * na * f * x).cos()
            })
            .sum::<f64>()
            * 400.
            / std::f64::consts::PI
    }

    #[test]
    fn study_preserves_relative_focus_wavelength_and_pixel_fill_per_field() {
        use super::super::super::{Page, probe::Pixel};
        let red = Probe {
            field: V::new(0.3, -0.2),
            conditions: Conditions {
                nm: 656.3,
                z_mm: 0.004,
                pixel: Pixel::Fixed {
                    pitch_mm: 0.008,
                    fill: 0.25,
                },
            },
            frequency: 125.,
            weight: 2.,
            angle: 90.,
        };
        let blue = Probe {
            field: V::new(-0.6, 0.4),
            conditions: Conditions {
                nm: 486.1,
                z_mm: 0.,
                pixel: Pixel::Optical,
            },
            frequency: 125.,
            ..Probe::default()
        };
        let mut plan = Merit::from(Plan {
            probes: vec![red, blue],
            grid: 128,
            page: Page::Optimize,
            contrast: true,
        });
        let p = Project::default();
        let train = Train::build(&p.scene, &p.imaging).unwrap();
        assert!(!plan.linked);
        let reading = plan.measure(&train, plan.grid, &false.into()).unwrap();
        let expected_red = airy_mtf(125., 0.004, 656.3) * std::f64::consts::FRAC_2_PI;
        let expected_blue = airy_mtf(125., 0., 486.1);
        for (observed, expected) in [
            (reading.values[0].unwrap(), expected_red),
            (reading.values[1].unwrap(), expected_blue),
            (reading.mean, (2. * expected_red + expected_blue) / 3.),
            (reading.worst, expected_red),
        ] {
            assert!(
                (observed - expected).abs() < 0.5,
                "{observed} vs {expected}"
            );
        }
        plan.linked = true;
        let shared = plan.measure(&train, plan.grid, &false.into()).unwrap();
        assert!((shared.mean - expected_red).abs() < 0.5);
        plan.linked = false;
        plan.kind = Objective::Wavefront;
        let wfe = plan.measure(&train, plan.grid, &false.into()).unwrap();
        let theory = 0.004_f64 * (29_f64 / 140.).powi(2) * 1e6 / (2. * 12_f64.sqrt());
        assert!((wfe.worst - theory).abs() < 0.25);
        assert!(wfe.values[1].unwrap() < 1e-6);
    }
    #[test]
    fn optimize_plate_for_two_mtf_probes_and_check_at_double_density() {
        let r = run(0.008, 0.016, Objective::Contrast, false).unwrap();
        let mtf = |f, z| airy_mtf(f, z, 550.);
        for (observed, z) in [(r.before.probes.mean, 0.008), (r.after.probes.mean, 0.)] {
            let expected = (mtf(50., z) + 0.4 * mtf(80., z)) / 1.4;
            assert!(
                (observed - expected).abs() < 0.5,
                "measured {observed}, predicted {expected}"
            );
        }
        assert!(
            (r.project.scene[2].pos.x - 300.).abs() < 1e-6,
            "{}",
            r.project.scene[2].pos.x
        );
        assert!(r.after.probes.worst <= r.after.probes.mean);
        assert!(r.samples.windows(2).all(|a| a[0] >= a[1]));
    }
    #[test]
    fn unwrapped_wavefront_objective_can_recover_from_many_waves_of_defocus() {
        assert!(
            run(2., 4., Objective::Contrast, false)
                .err()
                .unwrap()
                .contains("undersampled")
        );
        let r = run(2., 4., Objective::Wavefront, false).unwrap();
        assert!(r.before.probes.mean > 1000.);
        assert!(r.after.probes.mean < 1e-6);
        assert!(
            (r.project.scene[2].pos.x - 300.).abs() < 1e-6,
            "{}",
            r.project.scene[2].pos.x
        );
    }
    #[test]
    fn tolerance_rank_and_yield_reverse_direction_for_mtf() {
        let kind = Objective::Contrast;
        let r = run(0., 0.01, kind, true).unwrap();
        assert_eq!(r.invalid, 0);
        assert_eq!(r.samples[0], r.after.probes.worst);
        assert_eq!(kind.accepted(&r.samples, r.samples[4]), 8);
        assert_eq!(Objective::Wavefront.accepted(&r.samples, r.samples[4]), 5);
        assert!(r.sensitivity[0].1 > 0.);
    }
}
