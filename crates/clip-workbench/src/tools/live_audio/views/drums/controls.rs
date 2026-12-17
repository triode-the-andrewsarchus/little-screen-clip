use super::*;
use egui::{ComboBox, Slider};

fn pick(ui: &mut Ui, label: &str, v: &mut usize, names: &[&str]) {
    ui.horizontal(|ui| {
        ui.add_sized(
            [105., 24.],
            egui::Label::new(label).halign(egui::Align::LEFT),
        );
        ComboBox::from_id_salt(label)
            .width(ui.available_width().min(220.))
            .selected_text(names[*v])
            .show_ui(ui, |ui| {
                for (k, name) in names.iter().enumerate() {
                    ui.selectable_value(v, k, *name);
                }
            });
    });
}
fn slider(ui: &mut Ui, label: &str, v: &mut f32, min: f32, max: f32, reset: f32, suffix: &str) {
    ui.horizontal(|ui| {
        ui.add_sized(
            [105., 24.],
            egui::Label::new(label).halign(egui::Align::LEFT),
        );
        ui.spacing_mut().slider_width = (ui.available_width() - 112.).clamp(50., 330.);
        let decimals = if suffix == " Hz" || suffix == "″" {
            1
        } else if suffix.is_empty() || suffix == " mm" {
            2
        } else {
            0
        };
        value_slider(ui, "600.0 Hz", v, reset, |v| {
            Slider::new(v, min..=max)
                .suffix(suffix)
                .fixed_decimals(decimals)
        });
    });
}
fn heads(ui: &mut Ui, id: usize, p: &mut Piece, base: &Piece) {
    let both = p.two_heads(id);
    for side in 0..if both { 2 } else { 1 } {
        let name = if !both {
            "Head"
        } else if side == 0 {
            "Batter"
        } else {
            "Resonant"
        };
        ui.push_id(side, |ui| {
            if id != TAIKO {
                pick(ui, name, &mut p.heads[side], &HEADS);
            }
            slider(
                ui,
                if id < TIMP || both {
                    "Lug target"
                } else {
                    "Pitch"
                },
                &mut p.edge[side],
                35.,
                600.,
                base.edge[side],
                " Hz",
            );
            if id < TIMP {
                ui.weak(format!(
                    "≈ {:.0} N/m  ·  ideal membrane tension",
                    p.tension(side)
                ));
            }
        });
    }
    if id == SNARE && p.edge[1] > 400. {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            "High for a thin snare-side head. Try 400 Hz or less.",
        );
    }
}
fn dimensions(ui: &mut Ui, id: usize, p: &mut Piece, b: &Piece) {
    let old = p.size;
    slider(ui, "Diameter", &mut p.size, 6., 30., b.size, "″");
    if id != ROTO {
        slider(ui, "Depth", &mut p.depth, 1., 24., b.depth, "″");
    }
    if id < TIMP {
        pick(ui, "Shell", &mut p.material, &SHELLS);
    }
    let name = match id {
        KICK => "Beater",
        SNARE => "Wires",
        TIMP => "Bowl",
        TAIKO => "Wood",
        ROTO => "Frame",
        _ => "Hoop",
    };
    pick(ui, name, &mut p.variant, &choices(id));
    if id == TIMP {
        pick(ui, "Mallet", &mut p.mallet, &MALLETS);
    }
    if id != ROTO {
        let volume = if id == TIMP {
            p.volume() * 2. / 3.
        } else {
            p.volume()
        };
        ui.weak(format!(
            "≈ {volume:.1} L  ·  internal volume before hardware"
        ));
    }
    if old != p.size {
        for v in &mut p.edge {
            *v = (*v * old / p.size).clamp(35., 600.);
        }
    }
}
fn metal_controls(ui: &mut Ui, id: usize, p: &mut Piece, base: &Piece) {
    panel(ui, "Cymbal", GOLD, |ui| {
        slider(ui, "Diameter", &mut p.size, 6., 30., base.size, "″");
        slider(
            ui,
            "Thickness",
            &mut p.thickness,
            0.4,
            3.,
            base.thickness,
            " mm",
        );
        pick(ui, "Alloy", &mut p.material, &ALLOYS);
        pick(ui, "Profile", &mut p.variant, &choices(id));
        pick(ui, "Holes", &mut p.holes, &HOLES);
        slider(ui, "Damping", &mut p.damping, 0., 1., base.damping, "");
    });
    if id == HAT {
        panel(ui, "Pedal", AQUA, |ui| {
            slider(ui, "Open", &mut p.open, 0., 1., base.open, "");
            ui.horizontal_wrapped(|ui| {
                for (name, v) in [("Tight", 0.), ("Closed", 0.1), ("Loose", 0.4), ("Open", 1.)] {
                    ui.selectable_value(&mut p.open, v, name);
                }
            });
            ui.label(
                "Hold Shift to press the pedal, then release for a splash. MIDI CC4 also works.",
            );
        });
    }
}
fn options(ui: &mut Ui, id: usize, p: &mut Piece, base: &Piece) {
    if id == KICK {
        ui.horizontal_wrapped(|ui| {
            if ui.selectable_label(p.port == 0., "Sealed").clicked() {
                p.port = 0.;
            }
            if ui.selectable_label(p.port > 0., "Ported").clicked() && p.port == 0. {
                p.port = 5.;
            }
        });
        ui.checkbox(&mut p.buried, "Bury beater after the strike")
            .on_hover_text(
                "Hold the beater against the head for a shorter kick. Release for more sustain.",
            );
        if p.port > 0. {
            slider(
                ui,
                "Port Ø",
                &mut p.port,
                1.,
                (p.size * 0.44).min(10.),
                5_f32.min(p.size * 0.44),
                "″",
            );
        }
    }
    if id == SNARE {
        ui.horizontal_wrapped(|ui| {
            ui.label("Strands");
            for v in [0, 12, 16, 20, 24, 30, 42] {
                ui.selectable_value(
                    &mut p.wires,
                    v,
                    if v == 0 { "Off".into() } else { v.to_string() },
                );
            }
        });
        slider(
            ui,
            "Wire tension",
            &mut p.wire_tension,
            0.,
            1.,
            base.wire_tension,
            "",
        );
    }
    slider(
        ui,
        if id == KICK { "Muffling" } else { "Damping" },
        &mut p.damping,
        0.,
        1.,
        base.damping,
        "",
    );
}

impl Drums {
    fn toms(&mut self, ui: &mut Ui, reference: f32) {
        panel(ui, "Tom intervals", BLUE, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("From floor tom");
                for (name, steps) in [("Thirds", 4.), ("Fourths", 5.), ("Fifths", 7.)] {
                    if ui
                        .button(name)
                        .on_hover_text("Retune both rack toms, keeping the current head ratios")
                        .clicked()
                    {
                        let base = self.kit.pieces[4].pitch(4);
                        for i in [2, 3] {
                            let hz = base * 2f32.powf(steps * (4 - i) as f32 / 12.);
                            self.kit.pieces[i].transpose(i, hz);
                        }
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                for i in [4, 3, 2] {
                    let hz = self.kit.pieces[i].pitch(i);
                    if ui
                        .selectable_label(
                            self.play.selected == i,
                            format!("{}   {:.1} Hz", note(hz, reference), hz),
                        )
                        .clicked()
                    {
                        self.trigger(Action::Hit(i, 0.25, self.play.strength));
                    }
                }
            });
        });
    }
    pub fn inspector(&mut self, ui: &mut Ui, setup: &Setup, reference: f32) {
        let id = self.play.selected;
        let base = Kit::default().pieces[id];
        ui.horizontal_wrapped(|ui| {
            ui.heading(NAMES[id]);
            let p = self.kit.pieces[id];
            let hz = p.pitch(id);
            if !metal(id) {
                ui.label(
                    RichText::new(format!("≈ {}  ·  {hz:.1} Hz", note(hz, reference)))
                        .color(trace_color(ui, AQUA)),
                )
                .on_hover_text(
                    "Estimated whole-drum pitch. Measure the actual instrument in Tune.",
                );
            }
            ui.weak(format!("≈ {:.2} s ring", p.decay(id)))
                .on_hover_text("Estimated decay of the sustained mode by 60 dB.");
        });
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.page, 0, "Build");
            if !metal(id) {
                ui.selectable_value(&mut self.page, 1, "Tune");
            }
            ui.selectable_value(&mut self.page, 2, "Microphones");
        });
        ui.add_space(6.);
        if (2..=4).contains(&id) && self.page == 1 {
            self.toms(ui, reference);
        }
        let p = &mut self.kit.pieces[id];
        match self.page {
            1 => {
                target(ui, p, id, reference);
                panel(ui, "Check your drum", GOLD, |ui| {
                    self.tuner.show(ui, id, p, setup)
                });
            }
            2 => self.mics(ui),
            _ if metal(id) => metal_controls(ui, id, p, &base),
            _ => {
                panel(ui, "Construction", GOLD, |ui| dimensions(ui, id, p, &base));
                panel(ui, "Heads & tension", AQUA, |ui| heads(ui, id, p, &base));
                panel(ui, "Response", BLUE, |ui| options(ui, id, p, &base));
            }
        }
    }
    fn mics(&mut self, ui: &mut Ui) {
        let id = self.play.selected;
        let k = &mut self.kit;
        let p = &mut k.pieces[id];
        let default = Kit::default();
        ui.horizontal_wrapped(|ui| {
            for (i, label) in ["Mix", "Close", "Under", "Overhead", "Room"]
                .iter()
                .enumerate()
            {
                ui.selectable_value(&mut self.play.solo, i, *label);
            }
        });
        panel(ui, "Close mic", AQUA, |ui| {
            ui.weak("Drag the capsule to set distance and position.");
            let (rect, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), 130.), Sense::click_and_drag());
            let at = |x: f32, y: f32| {
                pos2(
                    rect.left() + 12. + x * (rect.width() - 24.),
                    rect.bottom() - 16. - y.sqrt() * 94.,
                )
            };
            let pa = ui.painter_at(rect);
            for height in [10., 40., 100.] {
                let pt = at(0., height / 100.);
                pa.hline(at(0., 0.).x..=at(1., 0.).x, pt.y, (1., plot_grid(ui)));
                pa.text(
                    pt,
                    Align2::LEFT_BOTTOM,
                    format!("{height} cm"),
                    FontId::monospace(11.),
                    ui.visuals().weak_text_color(),
                );
            }
            pa.line_segment(
                [at(0., 0.), at(1., 0.)],
                (4., ui.visuals().weak_text_color()),
            );
            if let Some(pointer) = response.interact_pointer_pos() {
                p.radial = ((pointer.x - at(0., 0.).x) / (rect.width() - 24.)).clamp(0., 1.);
                p.close = (((at(0., 0.).y - pointer.y) / 94.).clamp(0., 1.).powi(2) * 100.).max(2.);
            }
            let c = at(p.radial, p.close / 100.);
            let axis = egui::Vec2::angled((p.angle + 90.).to_radians());
            let end = c + axis * ((at(0., 0.).y - c.y) / axis.y.max(0.001)).min(300.);
            pa.line_segment([c, end], (1., trace_color(ui, GOLD)));
            pa.line_segment([c, c - axis * 23.], (8., trace_color(ui, AQUA)));
            pa.circle_filled(c, 6., trace_color(ui, GOLD));
            pa.text(
                at(0., 0.) + vec2(0., 3.),
                Align2::LEFT_TOP,
                "Center",
                FontId::proportional(12.),
                ui.visuals().text_color(),
            );
            pa.text(
                at(1., 0.) + vec2(0., 3.),
                Align2::RIGHT_TOP,
                "Rim",
                FontId::proportional(12.),
                ui.visuals().text_color(),
            );
            slider(
                ui,
                "Distance",
                &mut p.close,
                2.,
                100.,
                default.pieces[id].close,
                " cm",
            );
            slider(ui, "Angle", &mut p.angle, 0., 90., 38., "°");
            slider(
                ui,
                "Level",
                &mut p.level,
                0.,
                1.,
                default.pieces[id].level,
                "",
            );
            slider(
                ui,
                "Under mic",
                &mut p.bottom,
                0.,
                1.,
                default.pieces[id].bottom,
                "",
            );
            ui.checkbox(&mut p.invert, "Reverse under-mic polarity");
        });
        panel(ui, "Whole kit", GOLD, |ui| {
            slider(
                ui,
                "Overheads",
                &mut k.overhead,
                0.,
                1.,
                default.overhead,
                "",
            );
            slider(ui, "Height", &mut k.height, 40., 250., 120., " cm");
            slider(ui, "Spacing", &mut k.spread, 0., 240., 90., " cm");
            slider(ui, "Room", &mut k.room, 0., 1., default.room, "");
            slider(ui, "Mic bleed", &mut k.bleed, 0., 1., default.bleed, "");
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut k.mono, "Check mono");
                ui.checkbox(&mut k.align, "Align first arrival");
            });
            let [a, b] = sound::distances(id, k);
            ui.weak(format!(
                "Overhead paths   L {a:.0} cm   R {b:.0} cm   Δ {:.2} ms",
                (a - b).abs() / 34.3
            ));
        });
    }
}

fn target(ui: &mut Ui, p: &mut Piece, id: usize, reference: f32) {
    panel(ui, "Target note", AQUA, |ui| {
        pitch_control(ui, p, id, reference);
        if (2..=4).contains(&id) && p.two_heads(id) {
            ui.horizontal_wrapped(|ui| {
                for (k, n) in ["Even", "Reso higher", "Short", "Batter higher"]
                    .iter()
                    .enumerate()
                {
                    let mut example = *p;
                    example.tune(id, 100., k);
                    let matched =
                        (p.edge[0] / p.edge[1] - example.edge[0] / example.edge[1]).abs() < 0.01;
                    if ui.selectable_label(matched, *n).clicked() {
                        p.tune(id, p.pitch(id), k);
                    }
                }
            });
        }
        if p.two_heads(id) {
            ui.label(format!(
                "Batter {:.1} Hz    ·    Resonant {:.1} Hz",
                p.edge[0], p.edge[1]
            ));
            ui.horizontal_wrapped(|ui| {
                ui.label("Lugs");
                for n in [4, 6, 8, 10, 12] {
                    ui.selectable_value(&mut p.lugs, n, n.to_string());
                }
            });
        }
    });
}

fn pitch_control(ui: &mut Ui, p: &mut Piece, id: usize, reference: f32) {
    ui.horizontal_wrapped(|ui| {
        let mut hz = p.pitch(id);
        let lower = ui.button("−").clicked();
        let edited = ui
            .add(
                egui::DragValue::new(&mut hz)
                    .range(20.0..=600.)
                    .fixed_decimals(1)
                    .speed(0.3)
                    .suffix(" Hz"),
            )
            .changed();
        let raise = ui.button("+").clicked();
        if lower || raise {
            let step = (12. * (hz / reference).log2()).round() + if lower { -1. } else { 1. };
            p.transpose(id, reference * 2f32.powf(step / 12.));
        } else if edited {
            p.transpose(id, hz);
        }
        ui.label(note(p.pitch(id), reference));
        ui.weak("± one semitone");
    });
}
