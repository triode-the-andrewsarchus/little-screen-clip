use super::super::super::imaging::plots::{AQUA, Chart, GOLD};
use super::*;
use egui::{ComboBox, Slider};

pub(super) fn compatible(s: &Settings) -> Result<(), &'static str> {
    if s.relay.model != Model::Ideal {
        return Err(
            "Choose Ideal FFT for design. Apply a plate first to test it with finite lenses.",
        );
    }
    if s.rgb || s.jones_relay() || s.averaged() {
        return Err(
            "Design needs one coherent scalar field at one wavelength. Choose a coherent object and a single illumination angle.",
        );
    }
    Ok(())
}

impl Lab {
    pub(super) fn point_relay(&mut self, s: &mut Settings) {
        *s = Settings {
            active: true,
            input: Input::Point,
            width_mm: s.width_mm,
            samples: s.samples.min(512),
            padding: 1,
            relay: Relay {
                model: Model::Ideal,
                lenses: s.relay.lenses,
            },
            ..Default::default()
        };
        self.editor = Default::default();
        self.link = None;
        self.link_error = None;
        self.mask_input = Default::default();
        self.mask_import = Default::default();
        self.display = Default::default();
        self.design.changed();
    }

    pub(super) fn apply_design(&mut self, s: &mut Settings) {
        let Some(out) = self.design.result.take() else {
            return;
        };
        self.mask_import = Default::default();
        self.plate_history
            .install(s, &mut self.mask_input, out.codes);
        s.image_mask = ImageMask::PhaseCode;
        s.image_plate = Some(out.plate);
        s.mask.plate_after_paint = true;
        s.guide = None;
        self.plate_grab = None;
        self.display.focus = display::View::Output;
        self.display.layout = display::Layout::Compare;
        self.panel = Pane::Mask;
        self.design.cancel();
    }

    pub(in super::super) fn design_controls(
        &mut self,
        ui: &mut Ui,
        p: &mut Project,
        photo: &ImageInput,
        item: Option<&crate::ClipItem>,
        assets: &Assets,
        save: &mut ToolExport,
    ) {
        ui.strong("Design a phase plate");
        ui.weak("Choose the image you want to see on the detector. The plate can redirect light where the pupil is illuminated.");
        if ui.button("Set up point source").on_hover_text("Reset the 4f filters and replace the object with a coherent point. Keep lens powers and wavelength. Undo restores the layout.").clicked(){
            self.point_relay(&mut p.wave);
        }
        let ok = compatible(&p.wave);
        let current = ok.is_ok() && self.job.current(p, assets);
        let frame = self.job.result.as_ref().filter(|_| current);
        self.design.observe(frame);
        if let Err(e) = ok {
            ui.colored_label(ui.visuals().warn_fg_color, e);
        } else if let Some(e) = &self.job.error {
            ui.colored_label(ui.visuals().warn_fg_color, e);
        } else if let Some(field) = frame {
            let n = p.wave.samples * p.wave.padding;
            ui.label(format!(
                "{n}² · {:.1} nm · {:.2}×",
                field.central_nm, field.magnification
            ));
        } else {
            ui.weak("Waiting for the relay…");
        }
        self.design.settings(ui, photo, item);
        if let Some(output) = self.design.job.poll(ui.ctx()) {
            self.design.result = Some(output);
        }
        if p.wave.image_mask != ImageMask::Off {
            ui.weak("Applying replaces the image layer. The aperture and drawings stay in place.");
        }
        if let Some(out) = &self.design.result {
            out.summary(ui);
            let bytes = out.codes.full.clone();
            save.png_export(ui, "phase-codes.png", move |_| Ok((*bytes).clone()));
            save.export_status(ui, &["phase-codes.png"]);
        }
    }

    pub(in super::super) fn design_bar(&mut self, ui: &mut Ui, s: &mut Settings) {
        let compact = ui.available_width() < 640.;
        let frame = self.design.frame.upgrade();
        let mut apply = false;
        ui.horizontal_wrapped(|ui|{
            if self.design.requested(ui,s,frame.is_some()) && let Some(frame)=frame {
                self.design.compute(ui.ctx(),s,&frame);
                ui.ctx().request_repaint();
            }
            if let Some(out)=&self.design.result{
                apply=ui.button("Apply phase plate")
                    .on_hover_text("Place the plate after the existing drawing. Return to the 4f processor to inspect, move or save it.").clicked();
                let score=out.history[out.best];
                let [power,error]=[score.efficiency,score.amplitude_error].map(|x|100.*x);
                ui.weak(if compact{
                    format!("{power:.0}% in box · {error:.1}% error")
                }else{
                    format!("{power:.1}% power in box · {error:.1}% amplitude error")
                }).on_hover_text("Power inside the target region and relative amplitude error within it.");
            }
        });
        self.design.status(ui);
        if apply {
            self.apply_design(s);
        }
    }
}

impl Session {
    fn settings(&mut self, ui: &mut Ui, photo: &ImageInput, item: Option<&crate::ClipItem>) {
        ui.separator();
        let before = self.goal;
        let goal = &mut self.goal;
        ui.horizontal_wrapped(|ui| {
            for (mode, title) in [
                (Pattern::Ring, "Ring"),
                (Pattern::Array, "9 spots"),
                (Pattern::Photo, "Photo"),
                (Pattern::Paint, "Paint"),
            ] {
                ui.selectable_value(&mut goal.pattern, mode, title);
            }
        });
        let changed = match goal.pattern {
            Pattern::Photo => {
                if let Some(art) = &photo.art
                    && ui.button("Use shared photograph").clicked()
                {
                    self.target.install(art.clone());
                    self.changed();
                    return;
                }
                self.target.show(ui, item);
                ui.weak(
                    "Linear luminance sets the desired detector intensity. No phase is inferred.",
                );
                self.target.poll_loaded(ui)
            }
            Pattern::Paint => self.paint.controls(ui),
            _ => {
                ui.weak(
                    "Drag on the target to move it. Sizes are fractions of the detector width.",
                );
                ui.add(Slider::new(&mut goal.radius, 0.05..=0.40).text(
                    if goal.pattern == Pattern::Ring {
                        "Radius"
                    } else {
                        "Spacing"
                    },
                ));
                ui.add(
                    Slider::new(&mut goal.width, 0.003..=0.08)
                        .fixed_decimals(3)
                        .text("Width σ"),
                );
                if ui.small_button("Recenter target").clicked() {
                    goal.center = [0.; 2];
                }
                false
            }
        };
        self.goal.algorithm(ui);
        if self.goal != before || changed {
            self.changed();
        }
    }

    fn requested(&mut self, ui: &mut Ui, s: &Settings, settled: bool) -> bool {
        let automatic = s.samples * s.padding <= 512;
        let available = match self.goal.pattern {
            Pattern::Photo => self.target.art.is_some(),
            Pattern::Paint => !self.paint.canvas.strokes.is_empty(),
            _ => true,
        };
        let can_run = available && settled;
        let waiting = self.job.busy();
        let start = ui
            .add_enabled(can_run && !waiting, egui::Button::new("Calculate plate"))
            .clicked();
        ui.add_enabled(
            automatic,
            egui::Checkbox::new(&mut self.live, "Live after edits"),
        )
        .on_disabled_hover_text("Use up to 512 × 512 samples for automatic recalculation.");
        let ready =
            self.live && automatic && self.dirty && !waiting && !ui.input(|i| i.pointer.any_down());
        can_run && (start || ready)
    }

    fn status(&mut self, ui: &mut Ui) {
        if self.job.busy() {
            let (stage, step, count) = self.progress.read();
            ui.horizontal(|ui| {
                if ui.small_button("Cancel").clicked() {
                    self.cancel();
                }
                ui.add(
                    egui::ProgressBar::new(step as f32 / count.max(1) as f32)
                        .text(format!("{stage} · {step} / {count}")),
                );
            });
        }
        if let Some(e) = &self.job.error {
            ui.colored_label(ui.visuals().warn_fg_color, e);
        }
    }
}

impl Goal {
    fn algorithm(&mut self, ui: &mut Ui) {
        ui.checkbox(&mut self.loose,"Allow light outside the box")
            .on_hover_text("Mixed-region amplitude freedom. Send errors to an unconstrained border. Some power is lost from the target area.");
        if self.loose {
            ui.add(Slider::new(&mut self.inset, 0.05..=0.33).text("Border"));
        }
        ui.add(
            Slider::new(&mut self.options.iterations, 1..=256)
                .logarithmic(true)
                .text("Iterations"),
        );
        ui.collapsing("Phase levels and start", |ui| {
            let options = &mut self.options;
            ui.horizontal_wrapped(|ui| {
                ui.label("Device levels");
                ComboBox::from_id_salt("levels")
                    .selected_text(options.levels.to_string())
                    .show_ui(ui, |ui| {
                        for k in 1..=8 {
                            let levels = 1 << k;
                            ui.selectable_value(&mut options.levels, levels, levels.to_string());
                        }
                    });
            });
            let mut random = options.seed.is_some();
            if ui.checkbox(&mut random, "Random start").changed() {
                options.seed = random.then_some(1);
            }
            if let Some(seed) = &mut options.seed {
                ui.horizontal(|ui| {
                    ui.label("Seed");
                    ui.add(egui::DragValue::new(seed));
                    if ui.small_button("Next").clicked() {
                        *seed = seed.wrapping_add(1);
                    }
                });
            }
            if self.loose {
                ui.add(Slider::new(&mut options.mixing, 0.1..=0.95).text("Target weight"));
                ui.weak("Lower weights let the border take more power.");
            } else {
                ui.weak("Gerchberg–Saxton constrains the entire detector.");
            }
        });
    }
}

impl Painting {
    fn controls(&mut self, ui: &mut Ui) -> bool {
        let pen = &mut self.editor.pen;
        ui.add(
            Slider::new(&mut pen.radius_mm, 0.003..=0.09)
                .fixed_decimals(3)
                .text("Brush radius"),
        );
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut pen.ink, Ink::Amplitude, "Light");
            ui.selectable_value(&mut pen.ink, Ink::Restore, "Erase");
            let strokes = &mut self.canvas.strokes;
            if ui
                .add_enabled(!strokes.is_empty(), egui::Button::new("Undo stroke"))
                .clicked()
                && let Some(s) = strokes.pop()
            {
                self.redo.push(s);
                return true;
            }
            if ui
                .add_enabled(!self.redo.is_empty(), egui::Button::new("Redo"))
                .clicked()
                && let Some(s) = self.redo.pop()
            {
                strokes.push(s);
                return true;
            }
            if ui.small_button("Clear").clicked() {
                self.redo.extend(strokes.drain(..).rev());
                return true;
            }
            false
        })
        .inner
    }
}

impl Outcome {
    fn summary(&self, ui: &mut Ui) {
        ui.separator();
        let score = self.history[self.best];
        let n = self.output.side();
        ui.monospace(format!(
            "Best step {} · {:.1}% in target area",
            self.best,
            100. * score.efficiency
        ));
        ui.label(format!(
            "Errors · amplitude {:.2}% · intensity {:.2}%",
            100. * score.amplitude_error,
            100. * score.intensity_error
        ));
        ui.weak(format!(
            "Plate {:.3} µm/px · detector {:.3} µm/px",
            1000. * self.plate.span_mm / n as f64,
            1000. * self.output.pitch_mm()
        ));
        Chart {
            title: "Convergence",
            x: "step",
            range: [0., (self.history.len() - 1).max(1) as f64],
            cursor: Some(self.best as f64),
            lines: vec![
                (
                    GOLD,
                    "Amp. error",
                    self.history.iter().map(|s| s.amplitude_error).collect(),
                ),
                (
                    AQUA,
                    "Power",
                    self.history.iter().map(|s| s.efficiency).collect(),
                ),
            ],
        }
        .draw(ui, 136.);
        if self.peak_fraction > 0.25 {
            ui.colored_label(ui.visuals().warn_fg_color,format!("One pupil cell carries {:.0}% of the power. A phase plate cannot spread that cell alone. Try the point source.",100.*self.peak_fraction));
        }
        ui.weak("Errors compare shapes after matching power inside the box. PNG stores raw codes. Use Save mask in the 4f processor to keep physical scale.");
    }
}
