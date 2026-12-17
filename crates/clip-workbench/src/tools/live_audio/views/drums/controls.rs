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
pub(super) fn slider(
    ui: &mut Ui,
    label: &str,
    v: &mut f32,
    min: f32,
    max: f32,
    reset: f32,
    suffix: &str,
) {
    ui.horizontal(|ui| {
        ui.add_sized(
            [105., 24.],
            egui::Label::new(label).halign(egui::Align::LEFT),
        );
        ui.spacing_mut().slider_width = (ui.available_width() - 112.).clamp(50., 330.);
        let decimals = if suffix == "°" {
            1
        } else if label == "Bell Ø" {
            2
        } else if matches!(suffix, " Hz" | " dB" | "″") {
            1
        } else if matches!(suffix, "" | " mm" | " m" | " s") {
            2
        } else {
            0
        };
        value_slider(ui, "600.0 Hz", v, reset, |v| {
            // Rendering a loaded kit must not quantize a measured pitch or bell diameter.
            Slider::new(v, min..=max)
                .clamping(egui::SliderClamping::Edits)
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
        SNARE => "Wires",
        TIMP => "Bowl",
        TAIKO => "Wood",
        ROTO => "Frame",
        _ => "Hoop",
    };
    if id != KICK {
        pick(ui, name, &mut p.variant, &choices(id));
    }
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
        let selection = profiles::designs(id).iter().find(|d| {
            let mut candidate = *p;
            d.apply(&mut candidate);
            candidate == *p
        });
        ComboBox::from_id_salt("cymbal-designs")
            .width(ui.available_width())
            .selected_text(selection.map_or("Custom · load design…", |d| d.label))
            .show_ui(ui, |ui| {
                for recipe in profiles::designs(id) {
                    if ui
                        .button(format!("{}″   {}", recipe.diameter, recipe.label))
                        .clicked()
                    {
                        recipe.apply(p);
                        ui.close();
                    }
                }
            })
            .response
            .on_hover_text(
                "Replace plate geometry, alloy and mounting. Keep sticks and microphone settings.",
            );
        profiles::profile(ui, id, p);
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
        let old = p.variant;
        pick(ui, "Profile", &mut p.variant, &choices(id));
        if old != p.variant {
            let g = &mut p.plate;
            g.bell = [base.plate.bell, 0., 0.34, 0.16, 0.24][p.variant];
            g.hammer = [base.plate.hammer, 0.48, 0.16, 0.86, 0.22][p.variant];
            g.bow = [base.plate.bow, 0.12, 0.68, 0.34, 0.56][p.variant];
            g.grooves = [base.plate.grooves, 0.25, 0.49, 0.18, 0.91][p.variant];
        }
        pick(ui, "Holes", &mut p.holes, &HOLES);
        slider(ui, "Damping", &mut p.damping, 0., 1., base.damping, "");
    });
    if id == HAT {
        panel(ui, "Pedal & bottom cymbal", AQUA, |ui| {
            pick(
                ui,
                "Air release",
                &mut p.plate.seat,
                &["Plain edge", "Four vents", "Rippled edge"],
            );
            slider(
                ui,
                "Seat tilt",
                &mut p.plate.tilt_deg,
                0.,
                3.,
                base.plate.tilt_deg,
                "°",
            );
            ui.weak(format!(
                "≈ {:.1} mm across the rim at first contact",
                p.size * 25.4 * p.plate.tilt_deg.to_radians().tan()
            ));
            slider(
                ui,
                "Bottom / top",
                &mut p.plate.bottom_ratio,
                0.65,
                1.8,
                1.24,
                "",
            );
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
    panel(ui, "Shape & finish", AQUA, |ui| {
        let g = &mut p.plate;
        let b = base.plate;
        let mut bell = g.bell * p.size;
        slider(
            ui,
            "Bell Ø",
            &mut bell,
            0.,
            0.45 * p.size,
            b.bell * p.size,
            "″",
        );
        if (bell - g.bell * p.size).abs() > 1e-5 {
            g.bell = (bell / p.size).min(0.45);
        }
        for (label, value, max, default) in [
            ("Bow height", &mut g.bow, 1., b.bow),
            ("Taper", &mut g.taper, 0.75, b.taper),
            ("Turned lip", &mut g.lip, 0.4, b.lip),
            ("Hammering", &mut g.hammer, 1., b.hammer),
            ("Lathing", &mut g.grooves, 1., b.grooves),
            ("Clamp", &mut g.mount, 1., b.mount),
        ] {
            slider(ui, label, value, 0., max, default, "");
        }
    });
}
fn pedal(ui: &mut Ui, p: &mut Piece) {
    let base = Beater::default();
    panel(ui, "Kick pedal", GOLD, |ui| {
        pick(ui, "Beater", &mut p.variant, &choices(KICK));
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut p.buried, false, "Rebound")
                .on_hover_text("Let the beater leave the head so it can ring.");
            ui.selectable_value(&mut p.buried, true, "Bury beater")
                .on_hover_text("Hold the beater against the head after impact.");
        });
        slider(
            ui,
            "Weight",
            &mut p.beater.grams,
            35.,
            150.,
            base.grams,
            " g",
        );
        slider(
            ui,
            "Contact Ø",
            &mut p.beater.patch_mm,
            6.,
            55.,
            base.patch_mm,
            " mm",
        );
        ui.add_enabled_ui(p.buried, |ui| {
            slider(
                ui,
                "Foot pressure",
                &mut p.beater.pressure,
                0.,
                1.,
                base.pressure,
                "",
            );
        });
    });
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
    fn playing_controls(&mut self, ui: &mut Ui, id: usize) {
        let p = &mut self.kit.pieces[id];
        match id {
            KICK => return pedal(ui, p),
            TIMP | TAIKO => return,
            _ => {}
        }
        let mut apply = false;
        panel(ui, "Playing", BLUE, |ui| {
            pick(ui, "Stick", &mut p.stick, &STICKS);
            pick(ui, "Tip", &mut p.tip, &TIPS);
            apply = ui.button("Apply to kit").clicked();
        });
        if apply {
            let (stick, tip) = (p.stick, p.tip);
            for (i, piece) in self.kit.pieces.iter_mut().enumerate() {
                if !matches!(i, KICK | TIMP | TAIKO) {
                    piece.stick = stick;
                    piece.tip = tip;
                }
            }
        }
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
            let decay = if id == KICK { "free ring" } else { "ring" };
            ui.weak(format!("≈ {:.2} s {decay}", p.decay(id)))
                .on_hover_text("Estimated decay of the sustained mode by 60 dB before any extra damping from foot pressure.");
        });
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.page, 0, "Build");
            if !metal(id) {
                ui.selectable_value(&mut self.page, 1, "Tune");
            }
            if ui
                .selectable_value(&mut self.page, 2, "Microphones")
                .clicked()
            {
                self.motion.show_mics = true;
            }
        });
        ui.add_space(6.);
        if (2..=4).contains(&id) && self.page == 1 {
            self.toms(ui, reference);
        }
        if self.page == 0 {
            self.playing_controls(ui, id);
        }
        let p = &mut self.kit.pieces[id];
        match self.page {
            1 => {
                target(ui, p, id, reference);
                let mut tap = None;
                panel(ui, "Balance & measure", GOLD, |ui| {
                    tap = self.tuner.show(ui, id, p, setup);
                });
                if let Some(angle) = tap {
                    self.play.angle = angle;
                    self.play.radius = 1. - 2. / p.size;
                    self.strike();
                }
            }
            2 => self.mics(ui),
            _ if metal(id) => {
                let old = p.open;
                metal_controls(ui, id, p, &base);
                if id == HAT && old != p.open {
                    self.pedal_open = None;
                }
            }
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
        pickup::controls(ui, id, p, &default.pieces[id], &mut self.reject);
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
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Lugs");
            for n in [4, 6, 8, 10, 12] {
                if ui.selectable_value(&mut p.lugs, n, n.to_string()).changed() {
                    p.offsets = [[0; 12]; 2];
                }
            }
        });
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

#[test]
fn inspecting_an_instrument_never_retunes_it() {
    let ctx = egui::Context::default();
    let kit = Kit::default();
    for (id, original) in kit.pieces.iter().enumerate() {
        let mut piece = *original;
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
            if metal(id) {
                metal_controls(ui, id, &mut piece, original);
            } else {
                dimensions(ui, id, &mut piece, original);
                heads(ui, id, &mut piece, original);
                options(ui, id, &mut piece, original);
            }
        });
        assert!(piece == *original, "{} changed in Build", NAMES[id]);
    }
}
