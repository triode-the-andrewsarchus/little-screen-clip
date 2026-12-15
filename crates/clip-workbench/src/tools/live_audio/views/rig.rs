//! Mixer groups follow the signal in processing order. Port selection and
//! bypass stay in the same group as the controls and measured output.
use super::*;
use mixer::Strip;
pub(super) const VIOLET: Color32 = Color32::from_rgb(199, 161, 248);
const PATCH: f32 = 113.;

#[derive(Clone, Copy)]
struct Bank {
    area: Rect,
    lanes: f32,
}
impl Bank {
    fn new(ui: &mut Ui, lanes: usize, height: f32) -> Self {
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        Self {
            area,
            lanes: lanes as f32,
        }
    }
    fn group(
        self,
        ui: &mut Ui,
        cols: std::ops::Range<usize>,
        name: &str,
        accent: Color32,
        body: impl FnOnce(&mut Ui),
    ) -> Self {
        let x = |i: usize| self.area.left() + self.area.width() * i as f32 / self.lanes;
        let area = Rect::from_min_max(
            pos2(x(cols.start) + 3., self.area.top()),
            pos2(x(cols.end) - 3., self.area.bottom()),
        );
        let ink = trace_color(ui, accent);
        let title = if name == "Cabinet · IR" && area.width() < 119. {
            "Cab · IR"
        } else {
            name
        };
        let bg = ui.visuals().faint_bg_color;
        let p = ui.painter();
        p.rect_filled(area, 6., bg);
        let head = Rect::from_min_size(area.min, vec2(area.width(), 29.));
        p.rect_filled(
            head,
            egui::CornerRadius {
                nw: 5,
                ne: 5,
                sw: 0,
                se: 0,
            },
            bg.lerp_to_gamma(ink, 0.13),
        );
        p.text(
            head.left_center() + vec2(9., 0.),
            Align2::LEFT_CENTER,
            title,
            FontId::proportional(16.),
            ink,
        );
        if (cols.end as f32) < self.lanes {
            let c = head.right_center() - vec2(12., 0.);
            p.line_segment([c - vec2(10., 0.), c], (1.8, ink));
            for s in [-1., 1.] {
                p.line_segment([c - vec2(5., s * 4.), c], (1.8, ink));
            }
        }
        let patch = Rect::from_min_max(
            area.min + vec2(6., 34.),
            pos2(area.right() - 6., area.top() + PATCH - 5.),
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(patch)
                .id_salt(("patch", name)),
            body,
        );
        let area = Rect::from_min_max(area.min + vec2(0., PATCH), area.max);
        ui.painter()
            .hline(area.x_range(), area.top(), (1., plot_grid(ui)));
        Self {
            area,
            lanes: cols.len() as f32,
        }
    }
    fn strips<'a>(self, ui: &mut Ui, accent: Color32, strips: impl IntoIterator<Item = Strip<'a>>) {
        let width = self.area.width() / self.lanes;
        for (i, strip) in strips.into_iter().enumerate() {
            let r = Rect::from_min_size(
                self.area.min + vec2(i as f32 * width, 4.),
                vec2(width, self.area.height() - 8.),
            );
            if i > 0 {
                ui.painter()
                    .vline(r.left(), r.y_range(), (1., plot_grid(ui)));
            }
            let layout = egui::Layout::top_down(egui::Align::Center);
            ui.scope_builder(
                egui::UiBuilder::new()
                    .id_salt(("strip", strip.name))
                    .layout(layout)
                    .max_rect(r),
                |ui| {
                    let ink = trace_color(ui, accent);
                    strip.show(ui, r.height() - 76., ink);
                },
            );
        }
    }
}

impl State {
    pub(in crate::tools::live_audio) fn rig(&mut self, ui: &mut Ui) {
        ui.spacing_mut().interact_size = vec2(30., 25.);
        ui.spacing_mut().button_padding = vec2(5., 2.);
        ui.spacing_mut().item_spacing = vec2(6., 3.);
        ui.style_mut()
            .text_styles
            .insert(egui::TextStyle::Button, FontId::proportional(15.));
        ui.style_mut()
            .text_styles
            .insert(egui::TextStyle::Body, FontId::proportional(15.));
        let available = ui.available_height();
        let footer = (available * 0.21).clamp(78., 400.);
        let height = (available - footer - 43.).max(337.);
        ui.scope(|ui| match self.setup.route {
            Route::Mic => {
                let bank = Bank::new(ui, 4, height);
                self.microphones(ui, bank);
                self.output(ui, bank, 2);
            }
            Route::Instrument => {
                if ui.available_width() >= 970. {
                    let bank = Bank::new(ui, 9, height);
                    self.instrument(ui, bank);
                    self.rack(ui, bank, 4);
                    self.output(ui, bank, 7);
                } else {
                    ui.scope(|ui| {
                        let input = Bank::new(ui, 4, 365.);
                        self.instrument(ui, input);
                    });
                    ui.add_space(5.);
                    let rack = Bank::new(ui, 5, 365.);
                    self.rack(ui, rack, 0);
                    self.output(ui, rack, 3);
                }
            }
            Route::Tone => {
                let bank = Bank::new(ui, 2, height);
                self.output(ui, bank, 0);
            }
        });
        self.custom_files(ui);
        ui.add_space(5.);
        self.footer(ui, footer);
        ui.horizontal_wrapped(|ui| {
            if self.setup.route.instrument() {
                dynamics::controls(ui, &mut self.signal.comp);
                ui.separator();
            }
            self.save_routing(ui);
            if self.setup.route.instrument() {
                credits(ui);
            }
        });
    }

    fn footer(&mut self, ui: &mut Ui, footer: f32) {
        if ui.available_width() < 850. {
            self.flow(ui, footer, false);
            ui.strong("Stereo recording  ·  Master");
            self.track(ui);
            return;
        }
        let wide = ui.available_width() >= 1470.;
        let last = if wide { 2 } else { 1 };
        ui.columns(last + 1, |col| {
            self.flow(&mut col[0], footer, wide);
            if wide {
                let scope = &mut col[1];
                let top = scope.cursor().top();
                scope.strong("Master waveform");
                waveform(
                    scope,
                    &self.meter.phase,
                    footer - (scope.cursor().top() - top),
                );
            }
            col[last].strong("Stereo recording  ·  Master");
            self.track(&mut col[last]);
        });
    }

    fn microphones(&mut self, ui: &mut Ui, bank: Bank) {
        let group = bank.group(ui, 0..2, "Microphones", BLUE, |ui| {
            self.patch_row(ui, [0, 1]);
            ui.horizontal_wrapped(|ui| {
                match (self.setup.assigned(0), self.setup.assigned(1)) {
                    (true, true) => ui.strong("Stereo  ·  1 L / 2 R"),
                    (true, false) => ui.strong("Mono  ·  Mic 1 to both channels"),
                    (false, true) => ui.strong("Mono  ·  Mic 2 to both channels"),
                    _ => ui.weak("One mic for mono, both for stereo"),
                };
                self.mic_matching(ui);
            });
        });
        let editable = self.can_adjust_mics();
        let [l, r] = &mut self.signal.mic;
        let levels = &self.meter.stages.mic;
        group.strips(
            ui,
            BLUE,
            [
                Strip {
                    active: editable && (!self.started || self.setup.assigned(0)),
                    ..Strip::new("Mic 1", l, &levels[..1])
                },
                Strip {
                    active: editable && (!self.started || self.setup.assigned(1)),
                    ..Strip::new("Mic 2", r, &levels[1..])
                },
            ],
        );
    }
    fn patch_row<const N: usize>(&mut self, ui: &mut Ui, ports: [usize; N]) {
        ui.columns(N, |cols| {
            for (i, col) in ports.into_iter().zip(cols) {
                self.port_slot(col, i).accessible_name(LABELS[i]);
            }
        });
    }

    fn instrument(&mut self, ui: &mut Ui, bank: Bank) {
        let input = bank.group(ui, 0..1, "Input", BLUE, |ui| {
            self.patch_row(ui, [2]);
            let to_loop = self.setup.hardware_fx() && !self.signal.fx_bypass;
            ui.weak(if to_loop { "DI → Send" } else { "Dry DI" })
                .on_hover_text("Mono input · tuner listens before all effects");
        });
        let linked = self.setup.hardware_fx() && !self.signal.fx_bypass;
        let ink = if linked {
            GOLD
        } else {
            ui.visuals().weak_text_color()
        };
        let hardware = bank.group(ui, 1..4, "Hardware FX", ink, |ui| {
            self.patch_row(ui, [7, 3, 4]);
            self.hardware_switch(ui);
        });
        let m = &self.meter.stages;
        let s = &mut self.signal;
        input.strips(
            ui,
            BLUE,
            [Strip::new(
                "Instrument in",
                &mut s.instrument,
                &[m.instrument],
            )],
        );
        let before = s.returns;
        let [l, r] = &mut s.returns;
        hardware.strips(
            ui,
            ink,
            [
                Strip {
                    max: 0.,
                    reset: -12.,
                    active: !self.started || self.setup.hardware_fx(),
                    ..Strip::new("Send", &mut s.send, &[m.send])
                },
                Strip {
                    active: !self.started || self.setup.hardware_fx() && self.setup.assigned(3),
                    ..Strip::new("Return L", l, &m.returns[..1])
                },
                Strip {
                    active: !self.started || self.setup.hardware_fx() && self.setup.assigned(4),
                    ..Strip::new("Return R", r, &m.returns[1..])
                },
            ],
        );
        if s.returns_linked
            && before != s.returns
            && self.setup.assigned(3) == self.setup.assigned(4)
        {
            // Move in dB, stopping both at the first limit so a stereo trim
            // survives relinking, numeric edits and end-of-travel dragging.
            let index = usize::from(s.returns[0] == before[0]);
            let delta = (s.returns[index] - before[index]).clamp(
                -60. - before[0].min(before[1]),
                24. - before[0].max(before[1]),
            );
            s.returns = before.map(|gain| (gain + delta).clamp(-60., 24.));
            ui.ctx().request_repaint();
        }
    }

    fn rack(&mut self, ui: &mut Ui, bank: Bank, start: usize) {
        let can_load = self.session.is_none();
        let idle = ui.visuals().weak_text_color();
        let amp_ink = if self.setup.amp.index > 0 && !self.signal.amp_bypass {
            VIOLET
        } else {
            idle
        };
        let cab_ink = if self.setup.cab.index > 0 && !self.signal.cab_bypass {
            VIOLET
        } else {
            idle
        };
        let amp = bank.group(ui, start..start + 2, "Amp · NAM", amp_ink, |ui| {
            ui.horizontal(|ui| {
                let width = ui.available_width() - 68.;
                model(
                    ui,
                    "amp",
                    width,
                    can_load,
                    &mut self.setup.amp,
                    effects::AMPS,
                    &mut self.signal.amp_bypass,
                );
                bypass(ui, self.setup.amp.index, &mut self.signal.amp_bypass);
            });
            ui.add_enabled_ui(self.setup.amp.index > 0 && !self.signal.amp_bypass, |ui| {
                ui.columns(3, |cols| {
                    for ((col, band), value) in cols
                        .iter_mut()
                        .zip(["Bass", "Mid", "Treble"])
                        .zip(&mut self.signal.eq)
                    {
                        parameter(col, band, value, -12.0..=12., 0., " dB");
                    }
                });
            });
        });
        let cab = bank.group(ui, start + 2..start + 3, "Cabinet · IR", cab_ink, |ui| {
            let previous = self.setup.cab.index;
            model(
                ui,
                "cab",
                ui.available_width(),
                can_load,
                &mut self.setup.cab,
                effects::CABS,
                &mut self.signal.cab_bypass,
            );
            if previous != self.setup.cab.index {
                self.signal.cab_out = effects::cabinet_trim(self.setup.cab.index);
            }
            ui.horizontal(|ui| {
                bypass(ui, self.setup.cab.index, &mut self.signal.cab_bypass);
                ui.add_enabled_ui(self.setup.cab.index > 0 && !self.signal.cab_bypass, |ui| {
                    let mut percent = self.signal.cab_mix * 100.;
                    parameter(ui, "Mix", &mut percent, 0.0..=100., 100., "%");
                    self.signal.cab_mix = percent / 100.;
                });
            });
        });
        let m = &self.meter.stages;
        let s = &mut self.signal;
        let active = self.setup.amp.index > 0 && !s.amp_bypass;
        amp.strips(
            ui,
            VIOLET,
            [
                Strip {
                    active,
                    ..Strip::new("Input gain", &mut s.amp_in, &m.amp_in)
                },
                Strip {
                    active,
                    ..Strip::new("Output", &mut s.amp_out, &m.amp_out)
                },
            ],
        );
        cab.strips(
            ui,
            VIOLET,
            [Strip {
                active: self.setup.cab.index > 0 && !s.cab_bypass,
                reset: effects::cabinet_trim(self.setup.cab.index),
                ..Strip::new("Wet gain", &mut s.cab_out, &m.cab)
            }],
        );
    }

    fn output(&mut self, ui: &mut Ui, bank: Bank, start: usize) {
        let output = bank.group(ui, start..start + 2, "Master → Monitor", AQUA, |ui| {
            ui.columns(2, |cols| {
                for (slot, col) in [5, 6].into_iter().zip(cols) {
                    col.horizontal(|ui| {
                        ui.strong(if slot == 5 { "L" } else { "R" });
                        self.port_slot(ui, slot).accessible_name(LABELS[slot]);
                    });
                }
            });
            let patched = self.setup.monitors();
            if !patched {
                self.signal.monitor = false;
            }
            ui.horizontal_wrapped(|ui| {
                let monitor = egui::Checkbox::new(&mut self.signal.monitor, "Monitor");
                ui.add_enabled(
                    patched && self.controls.feedback_hz.load(Relaxed) == 0,
                    monitor,
                )
                .on_hover_text("Listen without changing the WAV or pedal send.")
                .on_disabled_hover_text("Assign both monitor outputs to listen.");
                ui.weak(if self.signal.monitor {
                    "Stereo"
                } else if patched {
                    "Muted"
                } else {
                    "Unpatched"
                });
            });
        });
        output.strips(
            ui,
            AQUA,
            [
                Strip {
                    rms: Some(&self.meter.rms),
                    ..Strip::new("Master", &mut self.signal.master, &self.meter.peak)
                },
                Strip {
                    max: 0.,
                    reset: -24.,
                    active: !self.started || self.setup.monitors(),
                    ..Strip::new(
                        "Monitor out",
                        &mut self.signal.level,
                        &self.meter.stages.monitor,
                    )
                },
            ],
        );
    }

    fn custom_files(&mut self, ui: &mut Ui) {
        let can_load = self.session.is_none();
        for (label, choice, len) in [
            ("NAM", &mut self.setup.amp, effects::AMPS.len()),
            ("IR", &mut self.setup.cab, effects::CABS.len()),
        ] {
            if self.setup.route.instrument() && choice.index == len - 1 {
                ui.horizontal(|ui| {
                    ui.label(label);
                    ui.add_enabled(
                        can_load,
                        TextEdit::singleline(&mut choice.file)
                            .hint_text("Absolute file path")
                            .desired_width(f32::INFINITY),
                    )
                    .accessible_name(format!("Custom {label} file"));
                });
            }
        }
    }
    pub(super) fn mic_matching(&mut self, ui: &mut Ui) {
        let stereo = self.setup.stereo_mics();
        ui.add_enabled(
            stereo && self.can_adjust_mics(),
            egui::Checkbox::new(&mut self.signal.matching, "Auto trim"),
        )
        .on_hover_text(
            "Attenuates the louder microphone by up to 12 dB. Matching pauses below −60 dBFS.",
        )
        .on_disabled_hover_text("Assign both microphones for automatic matching.");
        self.listen_button(ui);
        if self.signal.matching && self.started && stereo && self.meter.seconds > 0. {
            let [l, r] = self.meter.trim.map(db);
            ui.monospace(format!("L {l:.1}  R {r:.1} dB"));
        }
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
            let paired = self.setup.assigned(3) == self.setup.assigned(4);
            ui.add_enabled_ui(paired, |ui| {
                ui.toggle_value(&mut self.signal.returns_linked, "Link L/R")
                    .on_hover_text("Move both return gains together, preserving their dB difference. Turn off to trim each side.")
                    .on_disabled_hover_text("Choose both return channels for stereo linking.");
            });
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
}
fn credits(ui: &mut Ui) {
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
        ui.hyperlink_to("Full rigs by RiffSmith · MIT","https://github.com/hartmamt/riffsmith/tree/228b801ccc8b518d0a1fb53a8e63355a2fbd153f/public/nam/models");
        ui.hyperlink_to("Pedals by Jason Z · GPLv3","https://github.com/pelennor2170/NAM_models/tree/944ca6718581c60cc5365586d2f378d740e181f3");
        ui.hyperlink_to("Guitar and bass IRs by Darwin’s Cat · CC BY 4.0","https://darwinscat.com/felitronics/ir");
        ui.label("Harbor, Copper and Divide use modeled bass circuits.");
        ui.hyperlink_to(
            "IRs by Jester Dyne Productions · CC0",
            "https://www.jester-dyne-productions.com/",
        );
    });
}

pub(super) fn model(
    ui: &mut Ui,
    id: &str,
    width: f32,
    editable: bool,
    choice: &mut Choice,
    labels: &[effects::Preset],
    bypass: &mut bool,
) {
    ui.add_enabled_ui(editable, |ui| {
        egui::ComboBox::from_id_salt(id)
            .width(width)
            .truncate()
            .height(495.)
            .selected_text(labels[choice.index].label)
            .show_ui(ui, |ui| {
                ui.set_width(420.);
                ui.spacing_mut().interact_size.y = 24.;
                ui.spacing_mut().button_padding.y = 2.;
                ui.spacing_mut().item_spacing.y = 2.;
                let mut select = |ui: &mut Ui, i: usize| {
                    if ui
                        .selectable_value(&mut choice.index, i, labels[i].label)
                        .changed()
                    {
                        *bypass = false;
                    }
                };
                ui.columns(2, |columns| {
                    select(&mut columns[0], 0);
                    select(&mut columns[1], labels.len() - 1);
                    for (i, preset) in labels.iter().enumerate().take(labels.len() - 1).skip(1) {
                        let col = &mut columns[usize::from(preset.group.starts_with("Bass"))];
                        if preset.group != labels[i - 1].group {
                            col.separator();
                            col.strong(preset.group);
                        }
                        select(col, i);
                    }
                });
            })
            .response
            .accessible_name(format!("Choose {id}"))
            .on_disabled_hover_text("Stop the rig to load a different file");
    });
}
fn bypass(ui: &mut Ui, index: usize, flag: &mut bool) {
    if ui
        .add_enabled(index > 0, egui::Button::new("Bypass").selected(*flag))
        .clicked()
    {
        *flag = !*flag;
    }
}
fn parameter(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    reset: f32,
    suffix: &str,
) {
    ui.vertical_centered(|ui| {
        ui.spacing_mut().item_spacing.y = 0.;
        let title = ui
            .add(egui::Label::new(RichText::new(label).size(12.)).sense(Sense::click()))
            .on_hover_text(format!("Double-click to reset {label}"));
        let response = ui
            .add(
                egui::DragValue::new(value)
                    .min_size(number_size(ui, "−88.8"))
                    .range(range.clone())
                    .speed(if suffix == "%" { 0.5 } else { 0.1 })
                    .max_decimals(usize::from(suffix != "%"))
                    .suffix(suffix),
            )
            .labelled_by(title.id)
            .on_hover_text("Drag to adjust · Click to type · Double-click the label to reset");
        if title.double_clicked() {
            *value = reset;
        }
        let rect = response.rect;
        let p = ui.painter();
        let y = rect.bottom() + 3.;
        let x = |value| egui::remap_clamp(value, range.clone(), rect.x_range());
        p.hline(rect.x_range(), y, (2., plot_grid(ui)));
        p.line_segment(
            [pos2(x(0.), y), pos2(x(*value), y)],
            (2., trace_color(ui, VIOLET)),
        );
        p.circle_filled(pos2(x(*value), y), 2., trace_color(ui, VIOLET));
    });
}
