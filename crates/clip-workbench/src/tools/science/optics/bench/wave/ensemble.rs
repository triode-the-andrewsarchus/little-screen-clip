//! Independent-pixel propagation for relays with explicit lens gaps.
//! A seeded ensemble is replayed for the three phase-stepped frequency
//! measurements. Reusing the same realizations is essential for subtraction.
use super::{process::Incident, *};
use clip_optics::relay::polarized::{
    Emitter, PolarMask, Stokes,
    ensemble::{Ensemble, Estimate, Sampling},
};
use std::sync::atomic::AtomicBool;

impl Settings {
    pub(super) fn phase_sampling(&self) -> bool {
        self.mode == Mode::Relay && self.relay.model != Model::Ideal && self.coherence() < 1.
    }

    pub(super) fn ensemble_pupil(&self) -> Option<PolarMask> {
        (self.jones_relay() || self.input.independent() && !self.scalar_emitter())
            .then_some(self.polarized.pupil)
    }

    pub(super) fn ensemble<'a>(
        &self,
        mask: &'a Field,
        gate: Option<&'a Field>,
        cancel: &'a AtomicBool,
    ) -> Ensemble<'a> {
        Ensemble {
            relay: self.relay,
            mask,
            pupil: self.ensemble_pupil(),
            gate,
            sampling: self.probes,
            cancel,
        }
    }

    pub(super) fn relay_readings(&self, states: &[Stokes]) -> Vec<f64> {
        if self.input.independent() || self.jones_relay() {
            self.polarized.readings(states)
        } else {
            states.iter().map(|s| s[0]).collect()
        }
    }
}

impl Incident {
    pub(super) fn independent_pixels(&self, s: &Settings) -> Result<Arc<Emitter>, String> {
        if let Some(light) = &self.light {
            return Ok(light.clone());
        }
        if s.jones_relay() {
            return self.modes(s).object().map(Arc::new);
        }
        let f = &self.front.object;
        let samples = f
            .samples()
            .iter()
            .map(|z| [z.norm_sqr(), 0., 0., 0.])
            .collect();
        Emitter::new(f.grid(), samples).map(Arc::new)
    }
}

#[derive(Clone)]
pub(super) struct Uncertainty {
    pub probes: Sampling,
    pub relative: f64,
    pub sigma: Arc<[f32]>,
    peak: f64,
}

impl Uncertainty {
    pub fn new(image: &Estimate, probes: Sampling) -> Self {
        Self {
            probes,
            relative: image.relative_error(),
            peak: image.error.iter().copied().fold(0., f64::max),
            sigma: image.error.iter().map(|v| *v as f32).collect(),
        }
    }
    pub fn image(&self, g: Grid) -> RgbaImage {
        let n = g.side() as u32;
        RgbaImage::from_fn(n, n, |x, y| {
            let z = f64::from(self.sigma[(y * n + x) as usize]);
            let t = (z / self.peak.max(1e-30)).clamp(0., 1.).sqrt();
            image::Rgba([(255. * t) as u8, (215. * t * t) as u8, (62. * t) as u8, 255])
        })
    }
    pub fn readout(&self, ui: &mut Ui, i: usize, total: f64, legend: bool) {
        let error = self.sigma[i] as f64;
        if total > 1e-24 {
            ui.monospace(format!("SE(I) {error:.6} · {:.2}%", 100. * error / total));
        } else {
            ui.monospace(format!("SE(I) {error:.6} · dark"));
        }
        if legend {
            ui.weak(format!(
                "Estimated intensity error before the analyzer at the reference wavelength. Black is zero. Gold is the peak of {:.6}.",
                self.peak
            ));
            ui.weak("This estimates phase sampling noise. Grid errors and calibration errors are separate.");
        }
    }
    pub fn summary(&self, ui: &mut Ui) {
        ui.weak(format!(
            "{} probes · {:.1}% SE",
            self.probes.exposures(),
            100. * self.relative
        ))
            .on_hover_text("RMS standard error divided by RMS intensity at the reference wavelength before the viewing analyzer. Independent repeats measure phase sampling noise. Check grid convergence separately.");
    }
}

pub(super) fn controls(ui: &mut Ui, s: &mut Settings) {
    if !s.phase_sampling() {
        return;
    }
    ui.separator();
    ui.strong("Independent pixels · finite lenses");
    let p = &mut s.probes;
    ui.horizontal_wrapped(|ui| {
        for (name, n, r) in [("Fast", 8, 2), ("Balanced", 16, 4), ("Fine", 64, 4)] {
            if ui
                .selectable_label(p.cycle == n && p.repeats == r, name)
                .clicked()
            {
                p.cycle = n;
                p.repeats = r;
            }
        }
    });
    ui.collapsing("Phase sampling", |ui| {
        egui::ComboBox::from_label("Cycle length")
            .selected_text(p.cycle.to_string())
            .show_ui(ui, |ui| {
                for n in [2, 4, 8, 16, 32, 64, 128, 256] {
                    ui.selectable_value(&mut p.cycle, n, n.to_string());
                }
            });
        let cap = (1024 / p.cycle).min(32);
        p.repeats = p.repeats.min(cap);
        ui.add(egui::Slider::new(&mut p.repeats, 2..=cap).text("Repeats"));
        ui.horizontal_wrapped(|ui| {
            ui.label("Seed");
            ui.add(egui::DragValue::new(&mut p.seed));
            if ui.small_button("New phases").clicked() {
                p.seed = p.seed.wrapping_add(1);
            }
        });
        ui.weak("Longer cycles separate more neighbors. More independent repeats reduce uncertainty. Change the seed to check which features persist.");
    });
    ui.label(format!("{} probes per color", p.exposures()));
    ui.weak("The detector averages intensity over different source phases. Some grain is sampling noise. Ideal FFT uses exact convolution.");
}
