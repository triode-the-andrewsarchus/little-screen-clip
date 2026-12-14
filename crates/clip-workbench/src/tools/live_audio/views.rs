mod flow;
mod mixer;
mod noise;
mod rig;
pub(super) mod tuner;
use super::*;
use crate::tools::view::{plot_bg, plot_grid, trace_color};
use egui::{Align2, FontId, Rect, Sense, Stroke, TextEdit, pos2, vec2};
use meter::{N, db};

const GOLD: Color32 = Color32::from_rgb(249, 183, 95);
const AQUA: Color32 = Color32::from_rgb(80, 210, 190);
const BLUE: Color32 = Color32::from_rgb(117, 182, 251);

/// The last component is often the only difference between two aliases,
/// especially for numbered inputs on multi-channel interfaces.
fn port_caption(alias: &str, hint: &str, width: f32) -> String {
    if alias.is_empty() {
        return hint.to_owned();
    }
    let (device, channel) = alias.rsplit_once(':').unwrap_or(("", alias));
    let max = ((width - 34.) / 8.5).max(5.) as usize;
    let count = channel.chars().count();
    if count > max {
        // Common PipeWire port prefixes carry less information than the
        // direction and channel number already visible in the strip.
        if let Some(tail) = ["capture_", "playback_", "monitor_"]
            .iter()
            .find_map(|prefix| channel.strip_prefix(prefix))
            .filter(|s| !s.is_empty() && s.chars().count() <= max)
        {
            return tail.to_owned();
        }
        let suffix = channel.chars().skip(count - max + 1).collect::<String>();
        format!("…{suffix}")
    } else if device.is_empty() || count + 4 + device.chars().count() > max {
        // A clipped device prefix repeats across the bank and obscures
        // the patch. The full alias is always available on hover.
        channel.to_owned()
    } else {
        format!("{channel}  ·  {device}")
    }
}

fn panel(ui: &mut Ui, title: &str, accent: Color32, body: impl FnOnce(&mut Ui)) {
    let compact = ui.spacing().interact_size.y <= 30.;
    egui::Frame::new()
        .fill(ui.visuals().faint_bg_color)
        .corner_radius(7)
        .inner_margin(if compact { 7 } else { 12 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (bar, _) = ui.allocate_exact_size(vec2(3., 17.), Sense::hover());
                ui.painter().rect_filled(bar, 1., trace_color(ui, accent));
                ui.label(
                    RichText::new(title)
                        .size(if compact { 17. } else { 19. })
                        .strong(),
                );
            });
            if !compact {
                ui.add_space(4.);
            }
            body(ui);
        });
}
fn graph(ui: &mut Ui, h: f32) -> (Rect, egui::Response) {
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    ui.painter().rect_filled(r, 6., plot_bg(ui));
    (r, response)
}
impl State {
    pub(super) fn port_controls(&mut self, ui: &mut Ui) {
        if ui
            .add_enabled(self.session.is_none(), egui::Button::new("Scan ports"))
            .clicked()
        {
            self.spawn(true);
        }
        ui.add_enabled_ui(self.session.is_none(), |ui| {
            egui::ComboBox::from_id_salt("hz")
                .width(121.)
                .selected_text(format!("{} Hz", self.setup.rate))
                .show_ui(ui, |ui| {
                    for hz in [44100, 48000, 88200, 96000] {
                        ui.selectable_value(&mut self.setup.rate, hz, format!("{hz} Hz"));
                    }
                })
                .response
                .on_hover_text("PipeWire graph sample rate");
        });
    }
    pub(super) fn routing(&mut self, ui: &mut Ui) {
        panel(ui, "PipeWire routing", BLUE, |ui| {
            if !self.started {
                ui.horizontal_wrapped(|ui| self.port_controls(ui));
            }
            for &(i, _) in self.setup.route.mapping() {
                self.port(ui, i);
            }
            if self.setup.route.instrument() {
                self.hardware_switch(ui);
            } else if self.setup.stereo_mics() && self.setup.route == Route::Mic {
                self.mic_matching(ui);
            }
            if self.setup.route != Route::Tone {
                ui.separator();
                ui.label("Stereo monitoring · optional");
            }
            self.port(ui, 5);
            self.port(ui, 6);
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
            let name = [
                "Mic 1",
                "Mic 2",
                "Instrument",
                "Return L",
                "Return R",
                "Monitor L",
                "Monitor R",
                "Send",
            ][i];
            let title = ui
                .allocate_ui_with_layout(
                    vec2(86., 20.),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_width(86.);
                        ui.strong(name).on_hover_text(LABELS[i])
                    },
                )
                .inner;
            self.port_slot(ui, i).labelled_by(title.id);
        });
    }
    fn port_slot(&mut self, ui: &mut Ui, i: usize) -> egui::Response {
        let ports = &self.ports[usize::from(i >= 5)];
        let slot = &mut self.setup.ports[i];
        let hint = [
            "Mic 1",
            "Mic 2",
            "Instrument",
            "Return L",
            "Return R",
            "Output L",
            "Output R",
            "Send",
        ][i];
        // Only the selector needs space for its arrow. A running channel
        // has the whole strip for its channel name.
        let extra = if self.session.is_some() {
            34.
        } else if ports.is_empty() {
            18.
        } else {
            0.
        };
        let short = port_caption(slot, hint, ui.available_width() + extra);
        if self.session.is_some() {
            ui.add_sized(
                [ui.available_width(), ui.spacing().interact_size.y],
                egui::Label::new(if slot.is_empty() {
                    "Unassigned"
                } else {
                    short.as_str()
                })
                .truncate()
                .halign(egui::Align::LEFT),
            )
            .on_hover_text(slot.as_str())
        } else if ports.is_empty() {
            // Show the channel suffix until editing. Many multi-channel
            // interfaces share a device name longer than the whole strip.
            let id = ui.make_persistent_id(("port", i));
            let mut caption = |ui: &Ui, text: &dyn egui::TextBuffer, _width: f32| {
                let display = if text.as_str().is_empty() || ui.memory(|m| m.has_focus(id)) {
                    text.as_str()
                } else {
                    &short
                };
                ui.painter().layout_no_wrap(
                    display.to_owned(),
                    egui::TextStyle::Body.resolve(ui.style()),
                    ui.visuals().text_color(),
                )
            };
            ui.add(
                TextEdit::singleline(slot)
                    .id(id)
                    .layouter(&mut caption)
                    .hint_text(hint)
                    .desired_width(f32::INFINITY),
            )
            .on_hover_text(slot.as_str())
        } else {
            egui::ComboBox::from_id_salt(i)
                .width(ui.available_width())
                .truncate()
                .selected_text(short)
                .show_ui(ui, |ui| {
                    ui.selectable_value(slot, String::new(), "Unassigned");
                    for name in ports {
                        ui.selectable_value(slot, name.clone(), name);
                    }
                })
                .response
                .on_hover_text(slot.as_str())
        }
    }
    fn track(&mut self, ui: &mut Ui) {
        if self.record_path.is_empty() && !ui.memory(|m| m.has_focus(ui.scope_id().with("take"))) {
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
        ui.add_enabled(
            self.recording.is_none(),
            TextEdit::singleline(&mut self.record_path)
                .hint_text("WAV destination")
                .id(ui.scope_id().with("take"))
                .desired_width(f32::INFINITY),
        )
        .on_hover_text(&self.record_path);
        ui.horizontal(|ui| {
            if let Some((path, start)) = &self.recording {
                if ui.button("Finish WAV").clicked() {
                    self.command(Command::Finish);
                }
                ui.colored_label(
                    trace_color(ui, Color32::LIGHT_RED),
                    format!("REC   {:.1} s", start.elapsed().as_secs_f32()),
                )
                .on_hover_text(path);
            } else {
                if ui
                    .add_enabled(
                        self.started && !self.record_path.trim().is_empty(),
                        egui::Button::new("Record WAV"),
                    )
                    .clicked()
                {
                    self.error.clear();
                    self.command(Command::Take(self.record_path.trim().into()));
                }
                if self.saved.is_empty() {
                    ui.weak("32-bit float")
                        .on_hover_text("Record the master before monitor gain.");
                } else {
                    let name = std::path::Path::new(&self.saved)
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or(&self.saved);
                    if ui
                        .add(
                            egui::Label::new(format!("Saved {name}"))
                                .truncate()
                                .sense(Sense::click()),
                        )
                        .on_hover_text(format!("{}\nClick to copy path", self.saved))
                        .clicked()
                    {
                        ui.ctx().copy_text(self.saved.clone());
                    }
                }
            }
        });
    }
    fn levels(&self, ui: &mut Ui) {
        mixer::meter(ui, &self.meter.peak, Some(&self.meter.rms));
    }
    pub(super) fn generator(&mut self, ui: &mut Ui) {
        if self.setup.route != Route::Tone {
            ui.label("Stop the current input to switch to the generator.");
            if self.session.is_none() && ui.button("Switch to generator").clicked() {
                self.select_source(Route::Tone);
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
        if s.wave == engine::NOISE {
            noise::controls(ui, &mut s.noise);
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().slider_width = (ui.available_width() * 0.45).clamp(170., 650.);
                ui.add(
                    egui::Slider::new(&mut s.start, 10.0..=20000.)
                        .logarithmic(true)
                        .suffix(" Hz"),
                );
                egui::ComboBox::from_id_salt("tone-frequency")
                    .selected_text("Reference tones")
                    .show_ui(ui, |ui| {
                        for hz in [20., 100., 440., 1000., 10000.] {
                            ui.selectable_value(&mut s.start, hz, format!("{hz} Hz"));
                        }
                    });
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
        if s.wave == engine::NOISE {
            tone.filter.set(s.noise.stage(), self.setup.rate);
        }
        let samples = (0..n)
            .map(|_| {
                [tone.next(
                    s.oscillator(),
                    s.start,
                    s.end,
                    s.seconds,
                    self.setup.rate as f32,
                ); 2]
            })
            .collect::<Vec<_>>();
        ui.add_space(6.);
        let h = (ui.available_height() - 296.).clamp(134., 430.);
        if s.wave == engine::NOISE {
            noise::preview(ui, &mut s.noise, self.setup.rate, &samples, h);
        } else {
            waveform(ui, &samples, h);
        }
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
    if phase.is_empty() {
        p.text(
            r.center(),
            Align2::CENTER_CENTER,
            "Waiting for audio",
            FontId::proportional(14.),
            ui.visuals().text_color(),
        );
        return;
    }
    p.hline(r.x_range(), r.center().y, Stroke::new(1., plot_grid(ui)));
    if let Some(pointer) = response.hover_pos() {
        let i = (((pointer.x - r.left()) / r.width()) * (phase.len() - 1) as f32).round() as usize;
        let [l, rgt] = phase[i.min(phase.len() - 1)];
        p.vline(pointer.x, r.y_range(), (1., ui.visuals().text_color()));
        response.on_hover_text(format!("Sample {i}    L {l:+.3}    R {rgt:+.3}"));
    }
    // The recorder and filter operate on floats. Keep over-range peaks
    // visible, and scale by powers of two to avoid pumping on small changes.
    let peak = phase.iter().flatten().fold(1f32, |m, v| m.max(v.abs()));
    let extent = peak.log2().ceil().exp2();
    let scale = r.height() * 0.46 / extent;
    if extent > 1. {
        for sign in [-1., 1.] {
            let y = r.center().y + sign * scale;
            p.hline(r.x_range(), y, (1., ui.visuals().warn_fg_color));
        }
        p.text(
            r.left_top() + vec2(6., 6.),
            Align2::LEFT_TOP,
            format!("±{extent:.0}   ·   Lines at 0 dBFS"),
            FontId::monospace(12.),
            ui.visuals().warn_fg_color,
        );
    }
    for (ch, color) in [BLUE, AQUA].map(|c| trace_color(ui, c)).iter().enumerate() {
        let pts = phase
            .iter()
            .enumerate()
            .map(|(i, pair)| {
                pos2(
                    r.left() + r.width() * i as f32 / (phase.len() - 1).max(1) as f32,
                    r.center().y - pair[ch] * scale,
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
            p.hline(chart.x_range(), py, Stroke::new(1., plot_grid(ui)));
            p.text(
                pos2(chart.left() - 7., py),
                Align2::RIGHT_CENTER,
                db,
                FontId::monospace(11.),
                ui.visuals().text_color(),
            );
        }
        for hz in [20, 50, 100, 200, 500, 1000, 2000, 5000, 10000, 20000] {
            let x = chart.left() + chart.width() * (hz as f32 / 20.).log10() / 3.;
            p.vline(x, chart.y_range(), Stroke::new(1., plot_grid(ui)));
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
                ui.visuals().text_color(),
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
                line(
                    &spectrum_row(&self.meter.hold, self.setup.rate),
                    trace_color(ui, GOLD),
                    1.,
                );
            }
            line(row, trace_color(ui, BLUE), 2.);
            if let Some(pt) = res.hover_pos().filter(|pt| chart.contains(*pt)) {
                let t = (pt.x - chart.left()) / chart.width();
                p.vline(
                    pt.x,
                    chart.y_range(),
                    Stroke::new(1., ui.visuals().text_color()),
                );
                let v = row[((t * WIDTH as f32) as usize).min(WIDTH - 1)];
                res.on_hover_text(format!("{:.1} Hz    {v:.1} dBFS", 20. * 1000_f32.powf(t)));
            }
        } else {
            p.text(
                chart.center(),
                Align2::CENTER_CENTER,
                "Waiting for audio",
                FontId::proportional(17.),
                ui.visuals().text_color(),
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
        let background = plot_bg(ui);
        let mut image = egui::ColorImage::filled([WIDTH, 120], background);
        for (i, row) in self.history.iter().rev().take(120).enumerate() {
            for (x, db) in row.iter().enumerate() {
                let [r, g, b, _] =
                    little_clip_core::audio::inferno_colormap((1. + db / 100.).clamp(0., 1.));
                // Blend the near-silent floor into the current plot surface.
                let opacity = egui::remap_clamp(*db, -100.0..=-78., 0.0..=1.);
                image[(x, 119 - i)] = background.lerp_to_gamma(Color32::from_rgb(r, g, b), opacity);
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
                ui.painter()
                    .vline(pt.x, area.y_range(), (1., ui.visuals().text_color()));
                ui.painter()
                    .hline(area.x_range(), pt.y, (1., ui.visuals().text_color()));
                hover.on_hover_text(format!("{:.1} Hz    {v:.1} dBFS", 20. * 1000_f32.powf(t)));
            }
        }
    }
    pub(super) fn stereo(&self, ui: &mut Ui) {
        if ui.available_height() < 575. {
            ui.spacing_mut().interact_size.y = 25.;
            ui.spacing_mut().item_spacing.y = 3.;
        }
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
            panel(&mut cols[0], "Stereo field", BLUE, |ui| {
                let (r, _) = graph(ui, (ui.available_height() - 19.).clamp(176., 440.));
                let p = ui.painter();
                let radius = r.height() * 0.43;
                p.circle_stroke(r.center(), radius, Stroke::new(1., plot_grid(ui)));
                for sign in [-1., 1.] {
                    let delta = vec2(radius * 0.707 * sign, radius * 0.707);
                    p.line_segment(
                        [r.center() - delta, r.center() + delta],
                        Stroke::new(1., plot_grid(ui)),
                    );
                    p.text(
                        r.center() - delta,
                        Align2::CENTER_BOTTOM,
                        if sign > 0. { "L" } else { "R" },
                        FontId::monospace(12.),
                        ui.visuals().text_color(),
                    );
                }
                let scale = radius / (2. * m.peak[0].max(m.peak[1]).max(0.001));
                let dot = trace_color(ui, AQUA).gamma_multiply(0.65);
                for &[l, rgt] in &m.phase {
                    let pt = r.center() + vec2(rgt - l, -l - rgt) * scale;
                    if r.contains(pt) {
                        p.circle_filled(pt, 1.1, dot);
                    }
                }
            });
            panel(&mut cols[1], "Channel balance", AQUA, |ui| {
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
            .vline(r.center().x, r.y_range(), Stroke::new(1., plot_grid(ui)));
        if m.seconds > 0. && m.rms.iter().all(|v| *v > 1e-6) {
            ui.painter().vline(
                x,
                r.y_range(),
                Stroke::new(
                    4.,
                    trace_color(ui, if m.correlation < 0. { GOLD } else { AQUA }),
                ),
            );
        }
        let (labels, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.), Sense::hover());
        for (anchor, align, text) in [
            (labels.left_center(), Align2::LEFT_CENTER, "−1 inverted"),
            (labels.center(), Align2::CENTER_CENTER, "0 uncorrelated"),
            (labels.right_center(), Align2::RIGHT_CENTER, "+1 aligned"),
        ] {
            ui.painter().text(
                anchor,
                align,
                text,
                FontId::proportional(13.),
                ui.visuals().text_color(),
            );
        }
    }
}
fn meter_text(v: f32, seconds: f32) -> String {
    if seconds > 0. && v.is_finite() && v > -120. {
        format!("{v:.1}")
    } else {
        "—".into()
    }
}

#[test]
fn narrow_port_captions_keep_the_channel_suffix() {
    let l = port_caption("Interface:capture_AUX48", "", 99.);
    let r = port_caption("Interface:capture_AUX49", "", 99.);
    assert_eq!((l.as_str(), r.as_str()), ("AUX48", "AUX49"));
    assert_eq!(port_caption("Device:Mic 2", "", 230.), "Mic 2  ·  Device");
    assert_eq!(
        port_caption("Studio interface:Return L", "", 158.),
        "Return L"
    );
    assert_eq!(port_caption("", "Return R", 110.), "Return R");
}
