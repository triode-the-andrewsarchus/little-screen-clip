use super::*;

#[derive(Clone, Copy, PartialEq, Default)]
enum Sequence {
    Linear,
    Full,
    #[default]
    Bracket,
    Custom,
}

#[derive(Clone, Copy)]
pub(in super::super) struct Settings {
    sequence: Sequence,
    gain: f64,
    noise: f64,
    seed: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            sequence: Sequence::Bracket,
            gain: 1.,
            noise: 0.002,
            seed: 1,
        }
    }
}

impl Settings {
    pub(super) fn options(self, current: Options) -> Options {
        let mut o = if self.sequence == Sequence::Custom {
            current
        } else {
            let mut o = Options {
                count: if self.sequence == Sequence::Linear {
                    4
                } else if self.sequence == Sequence::Full {
                    6
                } else {
                    12
                },
                full_stokes: self.sequence != Sequence::Linear,
                recover_clipped: self.sequence == Sequence::Bracket,
                protect: false,
                noise: self.noise,
                white: 1.,
                ..Default::default()
            };
            for a in &mut o.analyzer[..6] {
                a.black = [0.02; 3];
                a.exposure = self.gain;
            }
            if self.sequence == Sequence::Bracket {
                o.analyzer.copy_within(..6, 6);
                for a in &mut o.analyzer[6..] {
                    a.exposure *= 0.25;
                }
            }
            o
        };
        o.linear = true;
        o.align = false;
        o.manual = Default::default();
        o.calibrate = false;
        o
    }

    fn instrument(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for (seq, label) in [
                (Sequence::Linear, "Linear 4"),
                (Sequence::Full, "Full 6"),
                (Sequence::Bracket, "Bracket 12"),
                (Sequence::Custom, "Current calibration"),
            ] {
                ui.selectable_value(&mut self.sequence, seq, label);
            }
        });
        if self.sequence == Sequence::Custom {
            ui.weak("Uses current analyzer rows, clip level and noise. Frames share a grid. Automatic gains and alignment are off.");
        } else {
            if self.sequence == Sequence::Bracket {
                ui.weak("Six full-Stokes frames plus six at ¼ exposure. Compare Warnings with Recovered RGB.");
            }
            ui.add(
                egui::Slider::new(&mut self.gain, 0.03125..=16.)
                    .logarithmic(true)
                    .text("Exposure")
                    .suffix("×"),
            );
            ui.add(
                egui::Slider::new(&mut self.noise, 0.0..=0.02)
                    .fixed_decimals(4)
                    .text("Noise RMS"),
            );
            ui.weak("Independent Gaussian noise · black 0.02 · clip 1.0.");
        }
        ui.horizontal(|ui| {
            super::super::super::reset_drag(ui, "Noise seed", &mut self.seed, 1, |v| v);
            if ui.small_button("Next").clicked() {
                self.seed = self.seed.wrapping_add(1);
            }
        });
    }
}

impl Capture {
    pub(in super::super) fn virtual_capture(&mut self, ui: &mut Ui) {
        ui.strong("Virtual capture");
        ui.weak(
            "Simulate a stack from a known Stokes image. Replaces the open stack. Save any work first.",
        );
        self.trial.instrument(ui);
        let options = self.trial.options(self.options);
        let mut request = None;
        ui.horizontal_wrapped(|ui| {
            if ui.button("Shoot chart").clicked() {
                request = Some(None);
            }
            let active = self.source().and_then(|s| s.map);
            if ui
                .add_enabled(active.is_some(), egui::Button::new("Shoot bench source"))
                .on_hover_text("Use the Stokes photo source before any bench components.")
                .on_disabled_hover_text("Apply a Stokes map to the photo source first.")
                .clicked()
            {
                request = Some(active.cloned());
            }
            let map = self.result.as_ref().filter(|_| !self.dirty);
            if ui
                .add_enabled(map.is_some(), egui::Button::new("Shoot open map"))
                .on_hover_text(
                    "Use the current reconstructed or imported Stokes map, before the virtual analyzer.",
                )
                .clicked()
            {
                request = Some(map.map(|m| m.map.clone()));
            }
        });
        ui.weak("Chart wheel · +V center, linear halfway, −V rim. Steps · unpolarized, +Q, +U, +V. Brightness increases downward.");
        ui.weak("Maps use up to 960 × 640 samples. Click a pixel to compare with its input. Saved frames omit the reference.");
        if let Some(target) = request {
            self.start(
                ui.ctx(),
                Request::Trial(Box::new(Trial {
                    target,
                    options,
                    seed: self.trial.seed,
                })),
            );
        }
    }
}
