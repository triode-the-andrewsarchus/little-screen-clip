pub(super) mod tuner;
use super::*;
use egui::{Align2, FontId, Rect, Sense, Stroke, TextEdit, pos2, vec2};
use meter::{N, db};

const GOLD: Color32 = Color32::from_rgb(249, 183, 95);
const AQUA: Color32 = Color32::from_rgb(80, 210, 190);
const BLUE: Color32 = Color32::from_rgb(117, 182, 251);
const BG: Color32 = Color32::from_rgb(19, 24, 32);
const GRID: Color32 = Color32::from_rgb(49, 59, 74);
const FG: Color32 = Color32::from_rgb(193, 208, 225);
const LABEL_WIDTH: f32 = 128.;

fn panel(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui)) {
    egui::Frame::group(ui.style())
        .inner_margin(10)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).size(19.).strong());
            ui.add_space(7.);
            body(ui);
        });
}
fn graph(ui: &mut Ui, h: f32) -> (Rect, egui::Response) {
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    ui.painter().rect_filled(r, 6., BG);
    (r, response)
}
fn label(ui: &mut Ui, name: &str) {
    ui.allocate_ui_with_layout(
        vec2(LABEL_WIDTH, 20.),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_width(LABEL_WIDTH);
            ui.label(name);
        },
    );
}
fn choice(ui: &mut Ui, title: &str, choice: &mut Choice, labels: &[&str]) {
    ui.horizontal(|ui| {
        label(ui, title);
        egui::ComboBox::from_id_salt(title)
            .width(ui.available_width())
            .selected_text(labels[choice.index])
            .show_ui(ui, |ui| {
                for (i, text) in labels.iter().enumerate() {
                    ui.selectable_value(&mut choice.index, i, *text);
                }
            });
    });
    if choice.index == labels.len() - 1 {
        ui.add(
            TextEdit::singleline(&mut choice.file)
                .hint_text("Absolute file path")
                .desired_width(f32::INFINITY),
        );
    }
}

impl State {
    pub(super) fn rig(&mut self, ui: &mut Ui) {
        ui.columns(2, |cols| {
            self.levels(&mut cols[0]);
            waveform(&mut cols[1], &self.meter.phase, 82.);
        });
        ui.add_space(8.);
        if ui.available_width() >= 830. {
            ui.columns(2, |cols| {
                self.routing(&mut cols[0]);
                self.track(&mut cols[1]);
            });
        } else {
            self.routing(ui);
            self.track(ui);
        }
    }
    pub(super) fn routing(&mut self, ui: &mut Ui) {
        panel(ui, "PipeWire routing", |ui| {
            if !self.started {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(self.session.is_none(), egui::Button::new("Scan ports"))
                        .clicked()
                    {
                        self.spawn(true);
                    }
                    ui.add_enabled_ui(self.session.is_none(), |ui| {
                        egui::ComboBox::new("hz", "Rate")
                            .selected_text(format!("{} Hz", self.setup.rate))
                            .show_ui(ui, |ui| {
                                for hz in [44100, 48000, 88200, 96000] {
                                    ui.selectable_value(
                                        &mut self.setup.rate,
                                        hz,
                                        format!("{hz} Hz"),
                                    );
                                }
                            });
                    });
                });
                ui.add_space(6.);
            }
            ui.add_enabled_ui(self.session.is_none() || self.started, |ui| {
                for &(i, _) in self.setup.route.mapping() {
                    self.port(ui, i);
                }
                if self.setup.route != Route::Tone {
                    ui.separator();
                    ui.label("Stereo monitoring · optional");
                }
                self.port(ui, 5);
                self.port(ui, 6);
            });
            if self.setup.route == Route::Pedals {
                ui.separator();
                ui.add(
                    egui::Slider::new(&mut self.signal.send, -60.0..=0.)
                        .text("Dry send")
                        .suffix(" dB"),
                );
                ui.label(if self.started {
                    "Dry send active. Monitor plays the return."
                } else {
                    "Start activates the dry send. Monitor plays the return."
                });
            }
            if self.setup.route == Route::Pair {
                ui.checkbox(&mut self.signal.matching,"Match mic levels automatically")
                    .on_hover_text("Attenuates the louder microphone by up to 12 dB. Matching pauses below −60 dBFS.");
                if self.signal.matching && self.started {
                    let [l, r] = self.meter.trim.map(db);
                    ui.monospace(format!("Trim     L {l:.1} dB     R {r:.1} dB"));
                }
            }
            ui.collapsing("Save routing in config.toml", |ui| self.config_section(ui));
        });
    }
    fn config_section(&self, ui: &mut Ui) {
        let mut data = self.config.clone();
        for (key, v) in LABELS.iter().zip(&self.setup.ports) {
            if v.is_empty() {
                data.remove(*key);
            } else {
                data.insert(key.to_string(), v.clone());
            }
        }
        for (key, c, labels) in [
            ("NAM", &self.setup.amp, effects::AMPS),
            ("IR", &self.setup.cab, effects::CABS),
        ] {
            data.remove(key);
            if c.index == labels.len() - 1 && !c.file.is_empty() {
                data.insert(key.into(), c.file.clone());
            }
        }
        let Ok(section) = toml::to_string(&data) else {
            ui.label("Cannot serialize these port aliases");
            return;
        };
        let s = format!("[workbench.live_audio]\n{section}");
        if ui.button("Copy config section").clicked() {
            ui.ctx().copy_text(s.clone());
        }
        ui.monospace(s);
    }
    fn port(&mut self, ui: &mut Ui, i: usize) {
        ui.horizontal(|ui| {
            label(
                ui,
                [
                    "Microphone 1",
                    "Microphone 2",
                    "Instrument",
                    "Return L",
                    "Return R",
                    "Monitor L",
                    "Monitor R",
                    "Pedal send",
                ][i],
            );
            let ports = &self.ports[usize::from(i >= 5)];
            let slot = &mut self.setup.ports[i];
            if self.started {
                ui.add(
                    egui::Label::new(if slot.is_empty() {
                        "Unassigned"
                    } else {
                        slot.as_str()
                    })
                    .truncate(),
                )
                .on_hover_text(slot.as_str());
            } else if ports.is_empty() {
                ui.add(
                    TextEdit::singleline(slot)
                        .hint_text("Scan or paste port alias")
                        .desired_width(f32::INFINITY),
                )
                .on_hover_text(slot.as_str());
            } else {
                let selected = if slot.is_empty() {
                    "Choose port…".to_owned()
                } else if let Some((device, channel)) = slot.rsplit_once(':') {
                    format!("{channel}  ·  {device}")
                } else {
                    slot.clone()
                };
                egui::ComboBox::from_id_salt(i)
                    .width(ui.available_width())
                    .truncate()
                    .selected_text(selected)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(slot, String::new(), "Unassigned");
                        for name in ports {
                            ui.selectable_value(slot, name.clone(), name);
                        }
                    })
                    .response
                    .on_hover_text(slot.as_str());
            }
        });
    }
    fn track(&mut self, ui: &mut Ui) {
        if self.setup.route.instrument() {
            panel(ui, "Stereo effects", |ui| {
                if self.started {
                    for (title, name) in [
                        ("Amp · NAM", effects::AMPS[self.setup.amp.index]),
                        ("Cabinet · IR", effects::CABS[self.setup.cab.index]),
                    ] {
                        ui.horizontal(|ui| {
                            label(ui, title);
                            ui.strong(name);
                        });
                    }
                } else {
                    ui.add_enabled_ui(self.session.is_none(), |ui| {
                        choice(ui, "Amp · NAM", &mut self.setup.amp, effects::AMPS);
                        choice(ui, "Cabinet · IR", &mut self.setup.cab, effects::CABS);
                    });
                }
                ui.collapsing("Formats & credits",|ui|{
                    ui.label("Two independent NAM instances at full width. Mono or stereo WAV up to 2 s. Match the graph sample rate. Bundled presets use 48 kHz.");
                    ui.hyperlink_to("Amp models by Sean Snaider · CC BY 4.0","https://github.com/SeanSnaider/BellyDSP/tree/6100f85509d9cb4f4e352b0f6551c9857bd09c85/content");
                    ui.hyperlink_to("IRs by Jester Dyne Productions · CC0","https://www.jester-dyne-productions.com/");
                });
            });
            ui.add_space(6.);
        }
        panel(ui, "Stereo recording", |ui| {
            if let Some((path, _)) = &self.recording {
                ui.monospace(path);
                return;
            }
            if self.record_path.is_empty()
                && !ui.memory(|m| m.has_focus(ui.scope_id().with("take")))
            {
                self.record_path = std::env::var_os("HOME")
                    .map(|home| {
                        std::path::PathBuf::from(home)
                            .join(format!(
                                "Music/Clip-{}.wav",
                                chrono::Local::now().format("%Y%m%d-%H%M%S")
                            ))
                            .display()
                            .to_string()
                    })
                    .unwrap_or_default();
            }
            ui.add(
                TextEdit::singleline(&mut self.record_path)
                    .hint_text("WAV destination")
                    .id(ui.scope_id().with("take"))
                    .desired_width(f32::INFINITY),
            );
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(self.started, egui::Button::new("Record WAV"))
                    .clicked()
                {
                    self.error.clear();
                    self.command(Command::Take(self.record_path.trim().into()));
                }
                ui.weak("32-bit float  ·  Before monitor gain");
            });
            if !self.saved.is_empty() {
                ui.label(format!("Saved {}", self.saved));
            }
        });
    }
    fn levels(&self, ui: &mut Ui) {
        let (r, response) = graph(ui, 82.);
        response.on_hover_text("Bars show RMS, markers show peak levels in dBFS");
        let p = ui.painter();
        let bar = Rect::from_min_max(r.min + vec2(31., 11.), r.max - vec2(92., 24.));
        let pos = |d: f32| bar.left() + ((d + 60.) / 60.).clamp(0., 1.) * bar.width();
        for i in 0..2 {
            let y = bar.top() + i as f32 * 25.;
            let peak = db(self.meter.peak[i]);
            let rms = db(self.meter.rms[i]);
            p.text(
                pos2(r.left() + 14., y + 9.),
                Align2::CENTER_CENTER,
                ["L", "R"][i],
                FontId::monospace(14.),
                FG,
            );
            let strip = |a, b| Rect::from_min_max(pos2(pos(a), y), pos2(pos(b), y + 18.));
            p.rect_filled(strip(-60., 0.), 3., GRID);
            p.rect_filled(strip(-60., rms), 3., if rms > -6. { GOLD } else { AQUA });
            if peak > -60. {
                p.vline(
                    pos(peak),
                    y..=y + 18.,
                    Stroke::new(2., if peak >= 0. { Color32::LIGHT_RED } else { FG }),
                );
            }
            let v = if peak > -120. {
                format!("{peak:.1} dBFS")
            } else {
                "— dBFS".into()
            };
            p.text(
                pos2(r.right() - 9., y + 9.),
                Align2::RIGHT_CENTER,
                v,
                FontId::monospace(13.),
                FG,
            );
        }
        for d in [-60, -48, -36, -24, -18, -12, -6, 0] {
            p.text(
                pos2(pos(d as f32), r.bottom() - 11.),
                Align2::CENTER_CENTER,
                d,
                FontId::monospace(11.),
                FG,
            );
        }
    }
    pub(super) fn generator(&mut self, ui: &mut Ui) {
        if self.setup.route != Route::Tone {
            ui.label("Stop the current input to switch to the generator.");
            if self.session.is_none() && ui.button("Switch to generator").clicked() {
                self.setup.route = Route::Tone;
            }
            return;
        }
        ui.horizontal_wrapped(|ui| {
            for (i, w) in engine::WAVES.iter().enumerate() {
                if ui.selectable_value(&mut self.signal.wave, i, *w).clicked() {
                    self.controls.restart.store(true, Relaxed);
                }
            }
        });
        ui.add_space(8.);
        let s = &mut self.signal;
        if s.wave <= 3 {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().slider_width = (ui.available_width() * 0.45).clamp(170., 650.);
                ui.add(
                    egui::Slider::new(&mut s.start, 10.0..=20000.)
                        .logarithmic(true)
                        .suffix(" Hz"),
                );
                for f in [20., 100., 440., 1000., 10000.] {
                    if ui.button(format!("{f}")).clicked() {
                        s.start = f;
                    }
                }
            });
        }
        if s.wave == 3 {
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::Slider::new(&mut s.end, 10.0..=20000.)
                        .logarithmic(true)
                        .text("End")
                        .suffix(" Hz"),
                );
                ui.add(egui::Slider::new(&mut s.seconds, 1.0..=60.).suffix(" s"));
                if ui.button("Restart sweep").clicked() {
                    self.controls.restart.store(true, Relaxed);
                }
            });
        }
        let n = match s.wave {
            0..=2 => (self.setup.rate as f32 * 4. / s.start)
                .round()
                .clamp(8., 8192.) as usize,
            _ => 1024,
        };
        let mut tone = engine::Tone::default();
        let samples = (0..n)
            .map(|_| {
                [tone.next(
                    s.wave as u32,
                    s.start,
                    s.end,
                    s.seconds,
                    self.setup.rate as f32,
                ); 2]
            })
            .collect::<Vec<_>>();
        ui.add_space(6.);
        waveform(
            ui,
            &samples,
            (ui.available_height() - 256.).clamp(112., 295.),
        );
        ui.label(format!(
            "Preview  ·  {:.2} ms at {} Hz  ·  {}",
            1000. * n as f32 / self.setup.rate as f32,
            self.setup.rate,
            if self.signal.monitor && self.started {
                "Monitoring"
            } else {
                "Enable Monitor to hear the signal"
            }
        ));
        ui.add_space(9.);
        self.routing(ui);
    }
}

fn waveform(ui: &mut Ui, phase: &[[f32; 2]], height: f32) {
    let (r, response) = graph(ui, height);
    let p = ui.painter();
    p.hline(r.x_range(), r.center().y, Stroke::new(1., GRID));
    if phase.is_empty() {
        p.text(
            r.center(),
            Align2::CENTER_CENTER,
            "Waiting for audio",
            FontId::proportional(14.),
            FG,
        );
        return;
    }
    if let Some(pointer) = response.hover_pos() {
        let i = (((pointer.x - r.left()) / r.width()) * (phase.len() - 1) as f32).round() as usize;
        let [l, rgt] = phase[i.min(phase.len() - 1)];
        p.vline(pointer.x, r.y_range(), (1., FG));
        response.on_hover_text(format!("Sample {i}    L {l:+.3}    R {rgt:+.3}"));
    }
    for (ch, color) in [BLUE, AQUA].iter().enumerate() {
        let pts = phase
            .iter()
            .enumerate()
            .map(|(i, pair)| {
                pos2(
                    r.left() + r.width() * i as f32 / (phase.len() - 1).max(1) as f32,
                    r.center().y - pair[ch].clamp(-1., 1.) * r.height() * 0.46,
                )
            })
            .collect();
        p.add(egui::Shape::line(pts, Stroke::new(1.5, *color)));
    }
}
const WIDTH: usize = 512;
pub(super) fn spectrum_row(bins: &[f32], rate: u32) -> Vec<f32> {
    let bin = |i: usize| {
        ((20. * 1000_f32.powf(i as f32 / WIDTH as f32)) * N as f32 / rate as f32).round() as usize
    };
    (0..WIDTH)
        .map(|i| {
            let start = bin(i).min(bins.len() - 1);
            let end = bin(i + 1).max(start + 1).min(bins.len());
            bins[start..end].iter().copied().fold(-120., f32::max)
        })
        .collect()
}
impl State {
    pub(super) fn spectrum(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Spectrum · dBFS");
            let mut hold = !self.hide_hold;
            if ui
                .checkbox(
                    &mut hold,
                    RichText::new("Peak hold").color(if ui.visuals().dark_mode {
                        GOLD
                    } else {
                        ui.visuals().text_color()
                    }),
                )
                .changed()
            {
                self.hide_hold = !hold;
            }
            if let Some((i, v)) = self
                .meter
                .bins
                .iter()
                .enumerate()
                .skip(2)
                .max_by(|a, b| a.1.total_cmp(b.1))
                && *v > -110.
            {
                ui.monospace(format!(
                    "{:.1} Hz    {v:.1} dBFS",
                    i as f32 * self.setup.rate as f32 / N as f32
                ));
            }
            ui.weak(format!(
                "Hann  ·  {N} samples  ·  {:.2} Hz/bin",
                self.setup.rate as f32 / N as f32
            ));
        });
        let (r, res) = graph(ui, ((ui.available_height() - 54.) * 0.59).clamp(178., 400.));
        let p = ui.painter();
        let chart = Rect::from_min_max(r.min + vec2(44., 15.), r.max - vec2(21., 27.));
        let y = |db: f32| chart.top() + (-db / 100.).clamp(0., 1.) * chart.height();
        for db in [-100, -80, -60, -40, -20, 0] {
            let py = y(db as f32);
            p.hline(chart.x_range(), py, Stroke::new(1., GRID));
            p.text(
                pos2(chart.left() - 7., py),
                Align2::RIGHT_CENTER,
                db,
                FontId::monospace(11.),
                FG,
            );
        }
        for hz in [20, 50, 100, 200, 500, 1000, 2000, 5000, 10000, 20000] {
            let x = chart.left() + chart.width() * (hz as f32 / 20.).log10() / 3.;
            p.vline(x, chart.y_range(), Stroke::new(1., GRID));
            let label = if hz >= 1000 {
                format!("{}k", hz / 1000)
            } else {
                hz.to_string()
            };
            p.text(
                pos2(x, chart.bottom() + 13.),
                Align2::CENTER_CENTER,
                label,
                FontId::monospace(12.),
                FG,
            );
        }
        if let Some(row) = self.history.back() {
            let line = |values: &[f32], color, width| {
                let points = values
                    .iter()
                    .enumerate()
                    .map(|(i, v)| {
                        pos2(
                            chart.left() + i as f32 * chart.width() / WIDTH as f32,
                            y(*v),
                        )
                    })
                    .collect();
                p.add(egui::Shape::line(points, Stroke::new(width, color)));
            };
            if !self.hide_hold && !self.meter.hold.is_empty() {
                line(&spectrum_row(&self.meter.hold, self.setup.rate), GOLD, 1.);
            }
            line(row, BLUE, 2.);
            if let Some(pt) = res.hover_pos().filter(|pt| chart.contains(*pt)) {
                let t = (pt.x - chart.left()) / chart.width();
                p.vline(pt.x, chart.y_range(), Stroke::new(1., FG));
                let v = row[((t * WIDTH as f32) as usize).min(WIDTH - 1)];
                res.on_hover_text(format!("{:.1} Hz    {v:.1} dBFS", 20. * 1000_f32.powf(t)));
            }
        } else {
            p.text(
                chart.center(),
                Align2::CENTER_CENTER,
                "Waiting for audio",
                FontId::proportional(17.),
                FG,
            );
        }
        ui.add_space(8.);
        ui.horizontal(|ui| {
            ui.strong("Spectrogram");
            ui.weak("20 Hz – 20 kHz   ·   Newest at bottom   ·   −100 to 0 dBFS");
        });
        self.spectrogram(ui);
    }
    fn spectrogram(&mut self, ui: &mut Ui) {
        let (r, hover) = graph(ui, (ui.available_height() - 8.).clamp(106., 340.));
        if self.history.is_empty() {
            return;
        }
        let area = Rect::from_min_max(r.min + vec2(44., 0.), r.max - vec2(21., 0.));
        let mut image = egui::ColorImage::filled([WIDTH, 120], BG);
        for (i, row) in self.history.iter().rev().take(120).enumerate() {
            for (x, db) in row.iter().enumerate() {
                let [r, g, b, _] =
                    little_clip_core::audio::inferno_colormap((1. + db / 100.).clamp(0., 1.));
                image[(x, 119 - i)] = Color32::from_rgb(r, g, b);
            }
        }
        let options = egui::TextureOptions::NEAREST;
        let texture = if let Some(tex) = &mut self.texture {
            tex.set(image, options);
            tex
        } else {
            self.texture
                .insert(ui.ctx().load_texture("live-spectrum", image, options))
        };
        ui.painter().image(
            texture.id(),
            area,
            Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
            Color32::WHITE,
        );
        if let Some(pt) = hover.hover_pos().filter(|p| area.contains(*p)) {
            let t = (pt.x - area.left()) / area.width();
            let row = ((area.bottom() - pt.y) / area.height() * 120.) as usize;
            if let Some(values) = self.history.iter().rev().nth(row) {
                let v = values[((t * WIDTH as f32) as usize).min(WIDTH - 1)];
                ui.painter().vline(pt.x, area.y_range(), (1., FG));
                ui.painter().hline(area.x_range(), pt.y, (1., FG));
                hover.on_hover_text(format!("{:.1} Hz    {v:.1} dBFS", 20. * 1000_f32.powf(t)));
            }
        }
    }
    pub(super) fn stereo(&self, ui: &mut Ui) {
        self.levels(ui);
        ui.add_space(8.);
        let m = &self.meter;
        let display = |v: f32| meter_text(v, m.seconds);
        ui.columns(4, |cols| {
            for (i, title) in ["Momentary", "Short term", "Integrated", "Range"]
                .iter()
                .enumerate()
            {
                let ui = &mut cols[i];
                ui.label(*title);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(display(m.loudness[i]))
                            .monospace()
                            .strong()
                            .size(26.),
                    );
                    ui.label(if i == 3 { "LU" } else { "LUFS" });
                });
            }
        });
        ui.add_space(8.);
        ui.columns(2, |cols| {
            panel(&mut cols[0], "Stereo field", |ui| {
                let (r, _) = graph(ui, (ui.available_height() - 19.).clamp(176., 440.));
                let p = ui.painter();
                let radius = r.height() * 0.43;
                p.circle_stroke(r.center(), radius, Stroke::new(1., GRID));
                for sign in [-1., 1.] {
                    let delta = vec2(radius * 0.707 * sign, radius * 0.707);
                    p.line_segment(
                        [r.center() - delta, r.center() + delta],
                        Stroke::new(1., GRID),
                    );
                    p.text(
                        r.center() - delta,
                        Align2::CENTER_BOTTOM,
                        if sign > 0. { "L" } else { "R" },
                        FontId::monospace(12.),
                        FG,
                    );
                }
                let scale = radius / (2. * m.peak[0].max(m.peak[1]).max(0.001));
                for &[l, rgt] in &m.phase {
                    let pt = r.center() + vec2(rgt - l, -l - rgt) * scale;
                    if r.contains(pt) {
                        p.circle_filled(pt, 1.1, AQUA.gamma_multiply(0.65));
                    }
                }
            });
            panel(&mut cols[1], "Channel balance", |ui| {
                self.balance(ui);
            });
        });
    }
    fn balance(&self, ui: &mut Ui) {
        let m = &self.meter;
        let display = |v: f32| meter_text(v, m.seconds);
        egui::Grid::new("live-meters")
            .spacing([22., 4.])
            .show(ui, |ui| {
                ui.weak("Level");
                ui.strong("Left");
                ui.strong("Right");
                ui.end_row();
                for (title, values) in [
                    ("RMS · dBFS", m.rms.map(db)),
                    ("Peak · dBFS", m.peak.map(db)),
                    ("True peak · dBTP", m.true_peak.map(db)),
                    (
                        "Crest · dB",
                        std::array::from_fn(|i| db(m.peak[i]) - db(m.rms[i])),
                    ),
                ] {
                    ui.label(title);
                    for v in values {
                        ui.monospace(display(v));
                    }
                    ui.end_row();
                }
            });
        ui.separator();
        ui.monospace(format!(
            "Mid {}   Side {} dBFS",
            display(db(m.mid)),
            display(db(m.side))
        ));
        ui.label(format!(
            "Phase correlation   {}",
            if m.seconds > 0. && m.rms.iter().all(|v| *v > 1e-6) {
                format!("{:+.2}", m.correlation)
            } else {
                "—".into()
            }
        ));
        let (r, _) = graph(ui, 21.);
        let x = r.center().x + m.correlation * r.width() * 0.49;
        ui.painter()
            .vline(r.center().x, r.y_range(), Stroke::new(1., GRID));
        if m.seconds > 0. && m.rms.iter().all(|v| *v > 1e-6) {
            ui.painter().vline(
                x,
                r.y_range(),
                Stroke::new(4., if m.correlation < 0. { GOLD } else { AQUA }),
            );
        }
        ui.label("−1 inverted    ·    0 independent    ·    +1 aligned");
    }
}
fn meter_text(v: f32, seconds: f32) -> String {
    if seconds > 0. && v.is_finite() && v > -120. {
        format!("{v:.1}")
    } else {
        "—".into()
    }
}
