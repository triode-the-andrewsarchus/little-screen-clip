use super::*;
use clip_optics::polarimetry::{Analyzer, MAX_EXPOSURES};
use egui::{DragValue, Slider};

fn component(
    ui: &mut Ui,
    label: &str,
    value: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    speed: f64,
    suffix: &str,
) {
    ui.horizontal(|ui| {
        let name = ui.label(label);
        ui.add(
            DragValue::new(value)
                .range(range)
                .speed(speed)
                .max_decimals(6)
                .suffix(suffix),
        )
        .labelled_by(name.id);
    });
}

fn rgb(
    ui: &mut Ui,
    label: &str,
    values: &mut [f64; 3],
    range: std::ops::RangeInclusive<f64>,
    speed: f64,
) {
    ui.label(label);
    ui.horizontal_wrapped(|ui| {
        for (v, c) in values.iter_mut().zip(["R ", "G ", "B "]) {
            ui.add(
                DragValue::new(v)
                    .range(range.clone())
                    .prefix(c)
                    .speed(speed)
                    .max_decimals(5),
            );
        }
    });
}

fn calibration(ui: &mut Ui, m: &mut Analyzer, t: &mut align::Pose) {
    component(ui, "Analyzer", &mut m.angle, -360.0..=360., 0.25, "°");
    component(
        ui,
        "Relative exposure",
        &mut m.exposure,
        1e-6..=1e6,
        0.01,
        "×",
    );
    component(
        ui,
        "Pass transmission",
        &mut m.transmission,
        1e-6..=1.,
        0.001,
        "",
    );
    component(ui, "Blocked / pass", &mut m.leakage, 0.0..=1., 0.0001, "");
    rgb(ui, "Black level · linear", &mut m.black, -1.0..=1., 0.0001);
    rgb(
        ui,
        "Noise RMS multiplier",
        &mut m.noise_scale,
        0.001..=1000.,
        0.01,
    );
    ui.weak("Relative to Noise RMS below. A multiplier of 2 gives one quarter the weight for that channel.");
    ui.label("Retarder before analyzer");
    component(ui, "Fast axis", &mut m.axis, -360.0..=360., 0.1, "°");
    rgb(
        ui,
        "RGB retardance · degrees",
        &mut m.delay,
        -3600.0..=3600.,
        0.5,
    );
    ui.horizontal_wrapped(|ui| {
        if ui.small_button("No plate").clicked() {
            m.delay = [0.; 3];
        }
        if ui.small_button("Quarter wave").clicked() {
            m.delay = [90.; 3];
        }
    });
    ui.label("Additional alignment · original pixels");
    for k in 0..2 {
        component(
            ui,
            ["X shift", "Y shift"][k],
            &mut t.offset[k],
            -4096.0..=4096.,
            0.05,
            " px",
        );
    }
    component(ui, "Rotate", &mut t.angle, -15.0..=15., 0.01, "°");
    component(ui, "Scale", &mut t.scale, 0.8..=1.2, 0.0001, "×");
    if ui.small_button("Reset alignment").clicked() {
        *t = Default::default();
    }
}

impl Capture {
    pub(super) fn ready(&self) -> bool {
        self.shots.len() >= self.options.count
            && self.shots[..self.options.count].iter().all(Option::is_some)
    }

    fn acquisition(&mut self, ui: &mut Ui) {
        self.acquisition_header(ui);
        ui.horizontal_wrapped(|ui| {
            if ui.button("Linear · 4").clicked() {
                self.options = Options {
                    linear: self.options.linear,
                    ..Default::default()
                };
            }
            if ui.button("Full · 6").clicked() {
                self.options = Options {
                    linear: self.options.linear,
                    count: 6,
                    full_stokes: true,
                    ..Default::default()
                };
            }
        });
        ui.add(Slider::new(&mut self.options.count, 3..=MAX_EXPOSURES).text("Exposures"));
        ui.checkbox(&mut self.options.full_stokes, "Solve for circular V");
        self.shots
            .resize(self.shots.len().max(self.options.count), None);
        self.target = self.target.min(self.options.count - 1);
        if self.options.full_stokes {
            ui.weak("Include a calibrated retarder. Full · 6 adds a 45° quarter-wave plate for the last two frames, analyzed at 0° and 90°.");
        } else {
            ui.weak("Linear capture assumes V = 0. Keep exposure and focus fixed. Use at least three independent analyzer axes.");
        }
        if self.shots.iter().flatten().any(|s| s.is_example()) {
            ui.weak("Opening your own exposure starts a new set.");
        }
        if !clip_studios::ui_ext::is_zenity_available() {
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.path)
                        .hint_text("Photo, Stokes or capture path")
                        .desired_width(190.),
                );
                if ui.button("Load").clicked() {
                    self.drop_file(ui.ctx(), self.path.trim().into());
                }
            });
        }
        ui.weak(format!(
            "Drop into frame {}. Click a thumbnail to select a slot.",
            self.target + 1
        ));
        for i in 0..self.options.count {
            ui.push_id(i, |ui| {
                self.slot(ui, i);
                ui.collapsing(format!("Calibrate frame {}", i + 1), |ui| {
                    calibration(
                        ui,
                        &mut self.options.analyzer[i],
                        &mut self.options.manual[i],
                    );
                });
            });
        }
    }

    fn acquisition_header(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .button("Car window")
                .on_hover_text("Bundled OPID029 capture · Luo et al. · CC BY 4.0")
                .clicked()
            {
                self.start(ui.ctx(), Request::Demo);
            }
            if ui.button("Open Stokes map…").clicked() {
                let path = (!clip_studios::ui_ext::is_zenity_available())
                    .then(|| PathBuf::from(self.path.trim()));
                self.start(ui.ctx(), Request::Map(path));
            }
            if ui.button("Paste Stokes map").clicked() {
                self.start(ui.ctx(), Request::Clipboard);
            }
        });
    }

    fn processing(&mut self, ui: &mut Ui) {
        let defaults = Options::default();
        let o = &mut self.options;
        super::super::section(
            ui,
            "capture-input-proc",
            "Input & alignment",
            if o.align {
                "Subpixel align"
            } else {
                "Fixed grid"
            },
            o.align || o.linear,
            true,
            |ui| {
                ui.horizontal(|ui| {
                    ui.strong("Integer RGB");
                    ui.selectable_value(&mut o.linear, false, "sRGB");
                    ui.selectable_value(&mut o.linear, true, "Linear");
                });
                ui.weak("TIFF keeps 16-bit samples. RAW is developed to floating linear RGB. Floating input is always treated as linear.");
                ui.checkbox(&mut o.align, "Align subpixel translations");
                if o.align {
                    ui.checkbox(&mut o.rotate, "Refine rotation up to 3°");
                }
                let auto = o.pair_calibration();
                if !auto {
                    o.calibrate = false;
                }
                ui.add_enabled(
                    auto,
                    egui::Checkbox::new(&mut o.calibrate, "Match opposing exposures"),
                )
                .on_hover_text(
                    "Estimates relative gain for the standard linear four-shot sequence.",
                );
                ui.checkbox(&mut o.recover_clipped, "Refit without clipped readings")
                    .on_hover_text("Include shorter exposures at calibrated gains. Each color needs three independent analyzer readings, or four for full Stokes. Insufficient data keeps zero confidence.");
                ui.checkbox(&mut o.protect, "Suppress unreliable polarization")
                    .on_hover_text("Attenuate Q, U and V per channel when clipping, disagreement or noise lowers confidence.");
                ui.checkbox(&mut o.reverse, "Reverse analyzer and retarder angles");
            },
        );
        super::super::section(
            ui,
            "capture-sensor-model",
            "Sensor & scale",
            &format!("Clip {:.2} · Noise {:.4}", o.white, o.noise),
            (o.white - defaults.white).abs() > 1e-6 || (o.noise - defaults.noise).abs() > 1e-6,
            true,
            |ui| {
                super::super::reset_drag(ui, "Clip level", &mut o.white, defaults.white, |v| {
                    v.range(0.0001..=1e6).speed(0.005).max_decimals(6)
                });
                super::super::reset_drag(ui, "Noise RMS", &mut o.noise, defaults.noise, |v| {
                    v.range(0.0..=1.).speed(0.0001).max_decimals(6)
                });
                ui.weak("Standard deviation in registered linear readings after gain matching. Zero disables uncertainty estimates.");
                super::super::reset_drag(
                    ui,
                    "Source pitch",
                    &mut o.pitch_um,
                    defaults.pitch_um,
                    |v| {
                        v.range(0.0..=10000.)
                            .speed(0.1)
                            .suffix(" µm")
                            .max_decimals(4)
                    },
                );
                ui.weak("Pitch is per original pixel at the virtual source. Zero keeps the current bench size.");
                ui.weak("Confidence uses these recorded linear levels. Adjust them to the actual sensor and development.");
            },
        );
    }

    pub(super) fn controls(&mut self, ui: &mut Ui) {
        let before = self.options;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.tab, Tab::Exposures, "Exposures");
            ui.selectable_value(&mut self.tab, Tab::Processing, "Processing");
            ui.selectable_value(&mut self.tab, Tab::Virtual, "Virtual");
        });
        ui.separator();
        match self.tab {
            Tab::Exposures => self.acquisition(ui),
            Tab::Processing => self.processing(ui),
            Tab::Virtual => {
                self.acquisition_header(ui);
                ui.separator();
                self.virtual_capture(ui);
            }
        }
        if self.options != before {
            self.dirty = self.ready();
            self.auto_fit = self.dirty;
            if !self.ready()
                && self
                    .result
                    .as_ref()
                    .is_some_and(|r| r.map.registration.is_some())
            {
                self.result = None;
            }
        }
        if self.auto_fit
            && !ui.input(|i| i.pointer.any_down())
            && self.ready()
            && self.job.is_none()
        {
            self.start(ui.ctx(), Request::Process);
        }
        if self.ready() && self.job.is_none() {
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                if ui.button("Preview fit").clicked() {
                    self.start(ui.ctx(), Request::Process);
                }
                if ui.button("Fit original pixels").clicked() {
                    self.start(ui.ctx(), Request::Original);
                }
            });
        }
        self.registration_report(ui);
    }

    fn registration_report(&self, ui: &mut Ui) {
        let Some(r) = &self.result else {
            return;
        };
        let Some(reg) = &r.map.registration else {
            ui.weak("Imported maps do not include camera readings or confidence.");
            return;
        };
        if r.map.redundancy == 0 {
            ui.weak("Exact fit. Add more exposures to check consistency or detect motion from residuals.");
        }
        ui.label(format!(
            "All frames · condition {:.2} · {} redundant measurements",
            r.map.condition, r.map.redundancy
        ));
        if r.map.condition > 10. {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Poorly conditioned. Spread the analyzer and plate angles.",
            );
        }
        egui::Grid::new("registration").show(ui, |ui| {
            ui.weak("Frame");
            ui.weak("Shift · px");
            ui.weak("Angle");
            ui.weak("Gain");
            ui.end_row();
            for (k, t) in reg.poses.iter().enumerate() {
                ui.label(format!("{}", k + 1));
                ui.monospace(format!("{:+.2} {:+.2}", t.offset[0], t.offset[1]));
                ui.label(format!("{:+.2}°", t.angle));
                ui.label(format!("{:.3}×", reg.gain[k]));
                ui.end_row();
            }
        });
    }
}
