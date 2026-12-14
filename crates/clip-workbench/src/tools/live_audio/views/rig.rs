//! The desk follows the signal from physical inputs through effects to recording
//! and monitoring. A single connected mic or return feeds both output channels.
use super::*;
use mixer::{fader, gain, meter};

impl State {
    pub(in crate::tools::live_audio) fn rig(&mut self, ui: &mut Ui) {
        let height = ui.available_height();
        let width = ui.available_width();
        let roomy = height > 770. && width > 1300.;
        let scope_height = (height
            * if self.setup.route.instrument() {
                0.16
            } else {
                0.33
            })
        .clamp(78., 340.);
        if roomy {
            ui.spacing_mut().item_spacing = vec2(12., 10.);
        } else if height < 800. && self.setup.route.instrument() {
            let spacing = ui.spacing_mut();
            spacing.interact_size.y = 26.;
            spacing.button_padding = vec2(7., 3.);
            spacing.item_spacing = vec2(7., 3.);
        }
        let instrument = self.setup.route.instrument();
        let cols = if self.setup.route == Route::Tone {
            2
        } else {
            3
        };
        if width >= 883. {
            ui.columns(cols, |cols| {
                if self.setup.route == Route::Mic {
                    self.microphones(&mut cols[0]);
                } else if instrument {
                    self.instrument(&mut cols[0]);
                    self.models(&mut cols[1]);
                }
                let master = if instrument { 2 } else { cols.len() - 2 };
                self.master(&mut cols[master], scope_height);
                self.monitor(&mut cols[cols.len() - 1]);
            });
        } else {
            if self.setup.route == Route::Mic {
                self.microphones(ui);
            } else if instrument {
                self.instrument(ui);
                self.models(ui);
            }
            self.master(ui, scope_height);
            self.monitor(ui);
        }
        ui.add_space(6.);
        ui.collapsing("Save routing in config.toml", |ui| self.config_section(ui));
    }

    fn microphones(&mut self, ui: &mut Ui) {
        panel(ui, "Microphone inputs", BLUE, |ui| {
            for channel in 0..2 {
                if channel > 0 {
                    ui.separator();
                }
                self.port(ui, channel);
                gain(
                    ui,
                    "Gain",
                    &mut self.signal.mic[channel],
                    &[self.meter.stages.mic[channel]],
                );
            }
            ui.separator();
            match (self.setup.assigned(0), self.setup.assigned(1)) {
                (true, true) => {
                    ui.strong("Stereo  ·  Mic 1 left, Mic 2 right");
                }
                (true, false) => {
                    ui.strong("Mono  ·  Mic 1 to both channels");
                }
                (false, true) => {
                    ui.strong("Mono  ·  Mic 2 to both channels");
                }
                _ => {
                    ui.weak("Choose either input for mono or both for stereo.");
                }
            }
            self.mic_matching(ui);
        });
    }

    pub(super) fn mic_matching(&mut self, ui: &mut Ui) {
        let stereo = self.setup.stereo_mics();
        ui.add_enabled(
            stereo,
            egui::Checkbox::new(&mut self.signal.matching, "Match mic levels"),
        )
        .on_hover_text(
            "Attenuates the louder microphone by up to 12 dB. Matching pauses below −60 dBFS.",
        )
        .on_disabled_hover_text("Assign both microphones for automatic matching.");
        if self.signal.matching && self.started && stereo && self.meter.seconds > 0. {
            let [l, r] = self.meter.trim.map(db);
            ui.monospace(format!("Trim   L {l:.1} dB    R {r:.1} dB"));
        }
    }

    fn instrument(&mut self, ui: &mut Ui) {
        let levels = self.meter.stages;
        panel(ui, "Input", BLUE, |ui| {
            self.port(ui, 2);
            gain(
                ui,
                "Gain",
                &mut self.signal.instrument,
                &[levels.instrument],
            );
        });
        panel(ui, "Hardware FX", GOLD, |ui| {
            self.hardware_switch(ui);
            self.port(ui, 7);
            meter(ui, &[levels.send], None);
            fader(ui, "Send gain", &mut self.signal.send, -60.0..=0., -12.);
            for channel in 0..2 {
                ui.separator();
                self.port(ui, 3 + channel);
                gain(
                    ui,
                    "Gain",
                    &mut self.signal.returns[channel],
                    &[levels.returns[channel]],
                );
            }
        });
    }

    pub(super) fn hardware_switch(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            let complete = self.setup.hardware_fx();
            let linked = self.setup.any_hardware_port();
            let enabled = if self.session.is_some() {
                complete
            } else {
                linked || self.signal.fx_bypass
            };
            let button = egui::Button::new("Bypass FX").selected(self.signal.fx_bypass);
            if ui
                .add_enabled(enabled, button)
                .on_hover_text("Mute the send and feed the dry instrument into the amp.")
                .on_disabled_hover_text("Assign a send and at least one return to use hardware FX.")
                .clicked()
            {
                self.signal.fx_bypass = !self.signal.fx_bypass;
            }
            if self.signal.fx_bypass || !linked {
                ui.weak("Direct input");
            } else if !complete {
                ui.colored_label(ui.visuals().warn_fg_color, "Incomplete loop");
            } else {
                let stereo = self.setup.assigned(3) && self.setup.assigned(4);
                ui.strong(if stereo {
                    "Stereo return"
                } else {
                    "Mono return"
                });
            }
        });
    }

    fn models(&mut self, ui: &mut Ui) {
        let levels = self.meter.stages;
        let editable = self.session.is_none();
        panel(ui, "Amp · NAM", GOLD, |ui| {
            model(
                ui,
                "amp",
                editable,
                &mut self.setup.amp,
                effects::AMPS,
                &mut self.signal.amp_bypass,
            );
            let active = self.setup.amp.index > 0 && !self.signal.amp_bypass;
            ui.add_enabled_ui(active, |ui| {
                gain(ui, "Input gain", &mut self.signal.amp_in, &levels.amp_in);
                ui.separator();
                ui.strong("Post-amp EQ").on_hover_text(
                    "Three bands split at 220 Hz and 2.2 kHz. The NAM capture itself is fixed.",
                );
                for (label, db) in ["Bass", "Mid", "Treble"]
                    .into_iter()
                    .zip(&mut self.signal.eq)
                {
                    fader(ui, label, db, -12.0..=12., 0.);
                }
                ui.separator();
                fader(ui, "Output", &mut self.signal.amp_out, -60.0..=24., 0.);
            });
            meter(ui, &levels.amp_out, None);
        });
        panel(ui, "Cabinet · IR", GOLD, |ui| {
            let previous = self.setup.cab.index;
            model(
                ui,
                "cab",
                editable,
                &mut self.setup.cab,
                effects::CABS,
                &mut self.signal.cab_bypass,
            );
            let trim = effects::cabinet_trim(self.setup.cab.index);
            if previous != self.setup.cab.index {
                self.signal.cab_out = trim;
            }
            let active = self.setup.cab.index > 0 && !self.signal.cab_bypass;
            ui.add_enabled_ui(active, |ui| {
                let mut mix = self.signal.cab_mix * 100.;
                ui.horizontal(|ui| {
                    let label = crate::tools::view::aligned(ui, 86., 20., egui::Label::new("Mix"));
                    ui.spacing_mut().slider_width = (ui.available_width() - 98.).max(42.);
                    let response = ui
                        .add(
                            egui::Slider::new(&mut mix, 0.0..=100.)
                                .integer()
                                .suffix("%"),
                        )
                        .labelled_by(label.id)
                        .on_hover_text("Blend the cabinet signal with the dry input. Double-click to reset to 100%.");
                    if response.enabled() && clip_ui::sliders::slider_double_clicked(ui, &response) {
                        self.signal.cab_mix = 1.;
                    } else if response.changed() {
                        self.signal.cab_mix = mix / 100.;
                    }
                });
                fader(ui, "Wet gain", &mut self.signal.cab_out, -60.0..=24., trim);
            });
            meter(ui, &levels.cab, None);
        });
        ui.collapsing("Formats & credits", |ui| {
            ui.label(
                "One NAM instance per channel. Use a mono or stereo WAV up to 2 seconds long. \
                 Match the sample rate of the PipeWire graph. Bundled presets use 48 kHz.",
            );
            ui.hyperlink_to(
                "Amp models by Sean Snaider · CC BY 4.0",
                concat!(
                    "https://github.com/SeanSnaider/BellyDSP/tree/",
                    "6100f85509d9cb4f4e352b0f6551c9857bd09c85/content",
                ),
            );
            ui.hyperlink_to(
                "IRs by Jester Dyne Productions · CC0",
                "https://www.jester-dyne-productions.com/",
            );
        });
    }

    fn master(&mut self, ui: &mut Ui, height: f32) {
        panel(ui, "Master", AQUA, |ui| {
            self.levels(ui);
            fader(ui, "Gain", &mut self.signal.master, -60.0..=24., 0.);
            waveform(ui, &self.meter.phase, height);
        });
        self.track(ui);
    }

    fn monitor(&mut self, ui: &mut Ui) {
        panel(ui, "Monitor outputs", AQUA, |ui| {
            self.port(ui, 5);
            self.port(ui, 6);
            meter(ui, &self.meter.stages.monitor, None);
            fader(ui, "Level", &mut self.signal.level, -60.0..=0., -24.);
            if !self.setup.monitors() {
                self.signal.monitor = false;
                ui.weak("Assign both outputs to listen.");
            } else if !self.signal.monitor {
                ui.weak("Muted  ·  Enable Monitor to listen.");
            }
        });
    }
}

fn model(
    ui: &mut Ui,
    id: &str,
    editable: bool,
    choice: &mut Choice,
    labels: &[&str],
    bypass: &mut bool,
) {
    ui.horizontal(|ui| {
        let width = (ui.available_width() - 95.).max(95.);
        ui.add_enabled_ui(editable, |ui| {
            egui::ComboBox::from_id_salt(id)
                .width(width)
                .truncate()
                .selected_text(labels[choice.index])
                .show_ui(ui, |ui| {
                    for (i, text) in labels.iter().enumerate() {
                        if ui.selectable_value(&mut choice.index, i, *text).changed() {
                            *bypass = false;
                        }
                    }
                })
                .response
                .accessible_name(format!("Choose {id}"))
                .on_disabled_hover_text("Stop the rig to load a different file");
        });
        if ui
            .add_enabled(
                choice.index > 0,
                egui::Button::new("Bypass").selected(*bypass),
            )
            .clicked()
        {
            *bypass = !*bypass;
        }
    });
    if choice.index == labels.len() - 1 {
        ui.add_enabled(
            editable,
            TextEdit::singleline(&mut choice.file)
                .hint_text("Absolute file path")
                .desired_width(f32::INFINITY),
        )
        .accessible_name(format!("Custom {id} file"));
    }
}
