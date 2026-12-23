//! Side controls. Labelled dimensions stay in millimetres while the
//! journal keeps all hole locations proportional to the plate diameter.
use super::*;
use mw::{Cutter, Hammer, Layout, Pattern, Shape};
use std::ops::RangeInclusive;

impl Editor {
    pub(super) fn stock(
        &mut self,
        ui: &mut Ui,
        d: &mut Design,
        face: &mut Face,
        p: &mut Piece,
        builder: &construction::Builder,
    ) {
        let role = p.role(self.slot);
        let base = Kit::default().pieces[role];
        egui::ScrollArea::vertical()
            .id_salt("physical-stock")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let surface_sum = if d.enabled { "Simulated" } else { "Calibrated" };
                build::section(
                    ui,
                    ("craft-surface", self.slot, self.bottom),
                    "Surface",
                    surface_sum,
                    GOLD,
                    true,
                    |ui| {
                        if self.bottom {
                            self.lower_link(ui, d, face);
                        }
                        self.templates(ui, d, face);
                        self.sound_choice(ui, d, builder);
                    },
                );
                let stock_sum = format!("{:.1}″ · {:.2} mm", p.size, p.thickness);
                build::section(
                    ui,
                    ("craft-stock", self.slot),
                    "Stock & Damping",
                    &stock_sum,
                    AQUA,
                    true,
                    |ui| {
                        build::stock(ui, role, p, &base);
                        build::slider(ui, "Damping", &mut p.damping, 0., 1., base.damping, "");
                    },
                );
                let prof_sum = if face.flat {
                    "Flat disc".to_string()
                } else {
                    format!("Bell {:.0}% · Bow {:.2}", p.plate.bell * 100., p.plate.bow)
                };
                build::section(
                    ui,
                    ("craft-profile", self.slot, self.bottom),
                    "Profile & Mount",
                    &prof_sum,
                    GOLD,
                    true,
                    |ui| {
                        ui.checkbox(&mut face.flat, "Flat disc")
                            .on_hover_text("Removes the bell, bow and flange from this face.");
                        if !face.flat {
                            let mut preview = *p;
                            if self.bottom {
                                preview.thickness *= p.plate.bottom_ratio;
                            }
                            profiles::profile(ui, role, &mut preview, self.bottom);
                            p.plate = preview.plate;
                            build::contour(ui, p, &base);
                        } else {
                            build::slider(
                                ui,
                                "Taper",
                                &mut p.plate.taper,
                                0.,
                                0.75,
                                base.plate.taper,
                                "",
                            );
                            build::slider(
                                ui,
                                "Clamp",
                                &mut p.plate.mount,
                                0.,
                                1.,
                                base.plate.mount,
                                "",
                            );
                        }
                    },
                );
                let rim_sum = if face.outline.sides == 0 && face.outline.waves == 0 {
                    "Round".to_string()
                } else {
                    format!(
                        "{}{}",
                        if face.outline.sides > 0 {
                            format!("{} sides", face.outline.sides)
                        } else {
                            "Round".into()
                        },
                        if face.outline.waves > 0 {
                            format!(" · {} waves", face.outline.waves)
                        } else {
                            String::new()
                        }
                    )
                };
                build::section(
                    ui,
                    ("craft-rim", self.slot, self.bottom),
                    "Rim",
                    &rim_sum,
                    AQUA,
                    face.outline.sides > 0 || face.outline.waves > 0,
                    |ui| edge(ui, &mut face.outline),
                );
                if role == HAT {
                    build::section(
                        ui,
                        "craft-hat-pedal",
                        "Pedal & Clutch",
                        &format!("Open {:.0}%", p.open * 100.),
                        BLUE,
                        false,
                        |ui| build::seat(ui, p, &base),
                    );
                }
            });
    }

    fn lower_link(&mut self, ui: &mut Ui, d: &mut Design, face: &mut Face) {
        let mut link = d.bottom.is_none();
        if ui
            .checkbox(&mut link, "Match top surface")
            .on_hover_text(
                "Editing the bottom makes it independent. Matching again replaces its surface.",
            )
            .changed()
        {
            if link {
                *face = d.top.clone();
                d.bottom = None;
            } else {
                d.bottom = Some(face.clone());
            }
            d.enabled = true;
            self.clear_selection();
        }
    }
    fn templates(&mut self, ui: &mut Ui, d: &mut Design, face: &mut Face) {
        if let Some(template) = self.gallery.choose(ui, face) {
            if self.slot == HAT && matches!(template, mw::Template::Vent | mw::Template::Wave) {
                self.switch(HAT, true);
            }
            *face = template.face();
            d.enabled = true;
            self.clear_selection();
            if !face.patterns.is_empty() {
                self.focus = Selection::Layer(0);
                self.choose(Tool::Move);
            } else {
                self.page = Page::Finish;
                self.tool = Tool::Strike;
            }
        }
    }
    fn sound_choice(&self, ui: &mut Ui, d: &mut Design, builder: &construction::Builder) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Sound");
            ui.selectable_value(&mut d.enabled, false, "Calibrated")
                .on_hover_text("Compare the original kit sound. Your design stays available.");
            ui.selectable_value(&mut d.enabled, true, "Simulated")
                .on_hover_text("Solve the modes of this surface and use them in every view.");
        });
        if !d.enabled {
            ui.weak("Shape edits turn on the shell simulation.");
        } else {
            builder.status(ui, self.slot);
        }
    }

    pub(super) fn tools(
        &mut self,
        ui: &mut Ui,
        sheet: &Sheet,
        face: &mut Face,
        solution: Option<&Solution>,
    ) {
        ui.horizontal_wrapped(|ui| {
            for (tab, label) in [
                (Page::Holes, "Cutouts"),
                (Page::Finish, "Finish"),
                (Page::Modes, "Modes"),
            ] {
                if ui.selectable_value(&mut self.page, tab, label).clicked() {
                    if !matches!(self.tool, Tool::Strike | Tool::Erase) {
                        self.tool = match tab {
                            Page::Holes => Tool::Move,
                            Page::Finish => Tool::Hammer,
                            Page::Modes => Tool::Strike,
                        };
                    }
                    self.surface.cancel();
                }
            }
        });
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt(("design-detail", self.page as usize))
            .auto_shrink([false, false])
            .show(ui, |ui| match self.page {
                Page::Holes => self.cutouts(ui, sheet, face),
                Page::Finish => self.finish(ui, sheet, face),
                Page::Modes => self.modes.controls(ui, solution, self.bottom),
            });
    }

    fn cutouts(&mut self, ui: &mut Ui, sheet: &Sheet, face: &mut Face) {
        panel(ui, "Patterns", GOLD, |ui| {
            self.layers(ui, face, sheet);
            ui.horizontal_wrapped(|ui| {
                ui.add_enabled_ui(face.patterns.len() < mw::MAX_PATTERNS, |ui| {
                    for (kind, name) in [
                        (Layout::Ring, "+ Ring"),
                        (Layout::Spiral, "+ Spiral"),
                        (Layout::Rosette, "+ Rosette"),
                    ] {
                        if ui.button(name).clicked() {
                            self.add_layer(face, sheet, kind);
                        }
                    }
                });
            });
            if sheet.rejected > 0 {
                ui.colored_label(ui.visuals().warn_fg_color,format!("{} skipped · reduce width or adjust spacing",sheet.rejected))
                    .on_hover_text("Openings must fit with a 0.65 mm web, 1.3 mm at the hub and rim, and leave 48% of the face intact.");
            }
        });
        let diameter = 2. * sheet.radius_mm;
        match self.focus {
            Selection::Layer(i) if i < face.patterns.len() => {
                panel(ui, "Pattern", AQUA, |ui| {
                    array(ui, &mut face.patterns[i], diameter);
                    ui.separator();
                    ui.horizontal_wrapped(|ui|{
                        if ui.button("Remove pattern").clicked(){
                            face.patterns.remove(i);
                            self.clear_selection();
                        } else if !face.patterns[i].omitted.is_empty() && ui.button("Restore omissions").on_hover_text("Restore original holes removed or moved from this pattern. Hand edits stay in place.").clicked(){
                            face.patterns[i].omitted.clear();
                        }
                    });
                });
            }
            Selection::Single(origin)
                if let Some(i) = sheet.cuts.iter().position(|p| p.origin == origin) =>
            {
                self.individual(ui, sheet, face, i);
            }
            _ => {
                panel(ui, "Single cut", AQUA, |ui| {
                    geometry(ui, &mut self.cutter, diameter);
                    if ui
                        .selectable_label(self.tool == Tool::Punch, "Place on cymbal")
                        .clicked()
                    {
                        self.choose(Tool::Punch);
                    }
                    ui.weak("Move a hole to edit it independently. Delete removes the selection.");
                });
            }
        }
    }

    fn individual(&mut self, ui: &mut Ui, sheet: &Sheet, face: &mut Face, i: usize) {
        let selected = &sheet.cuts[i];
        panel(ui, "Selected cut", AQUA, |ui| {
            let mut cut = selected.cut;
            geometry(ui, &mut cut.tool, 2. * sheet.radius_mm);
            for (label, coord) in ["X", "Y"].into_iter().zip(&mut cut.center) {
                distance(ui, label, coord, -1.0..=1., sheet.radius_mm);
            }
            if cut != selected.cut {
                self.place(ui, sheet, face, Some(i), cut);
            }
            ui.horizontal_wrapped(|ui| {
                if ui.button("More like this").clicked() {
                    self.cutter = cut.tool;
                    self.choose(Tool::Punch);
                }
                if ui.button("Remove").clicked() {
                    face.remove(selected.origin);
                    self.clear_selection();
                }
                if let Origin::Array(layer, _) = selected.origin
                    && ui.button("Edit pattern").clicked()
                {
                    self.focus = Selection::Layer(layer);
                }
            });
        });
    }

    fn finish(&mut self, ui: &mut Ui, sheet: &Sheet, face: &mut Face) {
        let hammer_sum = format!(
            "{:.0} mm · {:.0} / 100cm²",
            face.hammer.diameter_mm, face.hammer.density
        );
        build::section(
            ui,
            ("craft-hammer", self.slot, self.bottom),
            "Hammer",
            &hammer_sum,
            GOLD,
            true,
            |ui| {
                hammer(ui, &mut face.hammer, sheet.radius_mm);
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .selectable_label(self.tool == Tool::Hammer, "Paint dents")
                        .clicked()
                    {
                        self.choose(Tool::Hammer);
                    }
                    if ui
                        .add_enabled(
                            !face.painted.is_empty(),
                            egui::Button::new(format!("Clear painted ({})", face.painted.len())),
                        )
                        .clicked()
                    {
                        face.painted.clear();
                    }
                });
                ui.checkbox(&mut self.show_dents, "Highlight impressions")
                    .on_hover_text("Faint outlines also appear while painting and erasing.");
                ui.weak("Erase lifts painted dents. Density controls generated marks.");
            },
        );
        let lathe_sum = format!(
            "In {:.0}% · Out {:.0}%",
            face.lathe.inner * 100.,
            face.lathe.outer * 100.
        );
        build::section(
            ui,
            ("craft-lathe", self.slot, self.bottom),
            "Lathing",
            &lathe_sum,
            AQUA,
            true,
            |ui| {
                let l = &mut face.lathe;
                percent(ui, "Inside", &mut l.inner, 1., 0.);
                distance(ui, "Transition", &mut l.boundary, 0.0..=1., sheet.radius_mm);
                percent(ui, "Outside", &mut l.outer, 1., 0.);
                ui.weak("0% is raw metal. 100% is fully turned.");
            },
        );
    }
}

fn edge(ui: &mut Ui, g: &mut mw::Outline) {
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut g.sides, 0, "Round");
        if ui.selectable_label(g.sides != 0, "Polygon").clicked() && g.sides == 0 {
            g.sides = 8;
        }
        if g.sides > 0 {
            ui.add(
                egui::DragValue::new(&mut g.sides)
                    .range(5..=16)
                    .suffix(" sides"),
            );
        }
    });
    ui.horizontal_wrapped(|ui| {
        let mut on = g.waves != 0;
        if ui.checkbox(&mut on, "Wavy edge").changed() {
            g.waves = if on { 24 } else { 0 };
            if on && g.lift_mm == 0. {
                g.lift_mm = 0.85;
            }
        }
        if on {
            ui.add(
                egui::DragValue::new(&mut g.waves)
                    .range(1..=48)
                    .suffix(" waves"),
            );
        }
    });
    if g.waves != 0 {
        build::slider(ui, "Amplitude", &mut g.lift_mm, 0., 4., 0.85, " mm");
    }
}

fn scaled(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    range: RangeInclusive<f32>,
    scale: f32,
    reset: f32,
    suffix: &str,
) {
    let mut number = *value * scale;
    let limits = *range.start() * scale..=*range.end() * scale;
    if build::guided(ui, label, &mut number, limits, reset * scale, suffix, None).changed() {
        *value = (number / scale).clamp(*range.start(), *range.end());
    }
}
fn distance(ui: &mut Ui, label: &str, value: &mut f32, range: RangeInclusive<f32>, scale: f32) {
    let reset = match label {
        "Radius" => 0.72,
        "Reach" => 0.11,
        "Transition" => 0.63,
        "Diameter" | "Width" => 0.065,
        "Length" => 0.16,
        "Inner limit" => 0.28,
        "Outer limit" => 0.96,
        _ => 0.,
    };
    scaled(ui, label, value, range, scale, reset, " mm");
}
fn percent(ui: &mut Ui, label: &str, value: &mut f32, max: f32, reset: f32) {
    scaled(ui, label, value, 0.0..=max, 100., reset, "%");
}
fn rotation(ui: &mut Ui, label: &str, value: &mut f32) {
    // A detached radial cut can start beyond one full turn.
    let mut angle =
        (*value + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
    let before = angle;
    scaled(
        ui,
        label,
        &mut angle,
        -std::f32::consts::PI..=std::f32::consts::PI,
        180. / std::f32::consts::PI,
        0.,
        "°",
    );
    if before != angle {
        *value = angle;
    }
}

fn geometry(ui: &mut Ui, t: &mut Cutter, d: f32) {
    ui.horizontal_wrapped(|ui| {
        for (kind, name) in [
            (Shape::Circle, "Circle"),
            (Shape::Ellipse, "Ellipse"),
            (Shape::Capsule, "Capsule"),
            (Shape::Slot, "Slot"),
        ] {
            if ui.selectable_value(&mut t.shape, kind, name).changed() && t.length <= t.width {
                t.length = (t.width * 2.4).min(0.55);
            }
        }
    });
    let width = t.width;
    let round = t.shape == Shape::Circle;
    distance(
        ui,
        if round { "Diameter" } else { "Width" },
        &mut t.width,
        0.001..=0.4,
        d,
    );
    if !round {
        if t.width != width {
            t.length = t.width.max(t.length);
        }
        distance(ui, "Length", &mut t.length, t.width..=0.55, d);
        rotation(ui, "Angle", &mut t.angle);
    }
}

fn seed(ui: &mut Ui, value: &mut u32) {
    ui.horizontal(|ui| {
        ui.label("Seed");
        ui.add(egui::DragValue::new(value));
        if ui.button("Reseed").clicked() {
            *value = value.wrapping_mul(1664525).wrapping_add(1013904223);
        }
    });
}

fn array(ui: &mut Ui, layer: &mut Pattern, d: f32) {
    ui.horizontal_wrapped(|ui| {
        ui.label("Holes");
        ui.add(egui::DragValue::new(&mut layer.count).range(1..=384));
        ui.separator();
        ui.selectable_value(&mut layer.layout, Layout::Ring, "Ring");
        ui.selectable_value(&mut layer.layout, Layout::Spiral, "Spiral");
        ui.selectable_value(&mut layer.layout, Layout::Rosette, "Rosette");
    });
    distance(ui, "Radius", &mut layer.radius, 0.0..=1., d * 0.5);
    rotation(ui, "Offset", &mut layer.offset);
    if layer.layout != Layout::Ring {
        distance(ui, "Reach", &mut layer.reach, 0.0..=0.5, d * 0.5);
    }
    match layer.layout {
        Layout::Ring => {}
        Layout::Spiral => build::slider(ui, "Turns", &mut layer.turns, -10., 10., 2., ""),
        Layout::Rosette => {
            ui.horizontal(|ui| {
                ui.label("Clusters");
                ui.add(egui::DragValue::new(&mut layer.clusters).range(1..=64));
            });
        }
    }
    ui.separator();
    geometry(ui, &mut layer.tool, d);
    if layer.tool.shape != Shape::Circle {
        ui.checkbox(&mut layer.radial, "Rotate with pattern");
    }
    ui.separator();
    distance(ui, "Radial drift", &mut layer.wander, 0.0..=0.5, d * 0.5);
    percent(ui, "Angle jitter", &mut layer.jitter, 1., 0.);
    percent(ui, "Size spread", &mut layer.variation, 0.75, 0.);
    seed(ui, &mut layer.seed);
}

fn hammer(ui: &mut Ui, h: &mut Hammer, r: f32) {
    build::guided(
        ui,
        "Tip",
        &mut h.diameter_mm,
        2.0..=48.,
        12.,
        " mm",
        [5., 27., 48.],
    );
    build::guided(
        ui,
        "Depth",
        &mut h.depth_mm,
        0.0..=0.8,
        0.12,
        " mm",
        [0., 0.3, 0.62],
    );
    build::guided(ui,"Stress",&mut h.stress_mpa,0.0..=200.,32.," MPa",[0.,80.,164.])
        .on_hover_text("Estimated compressive stress at each centre, balanced by tension outside. An approximation to cold working, not a stress measurement.");
    ui.separator();
    ui.strong("Distribution");
    build::guided(
        ui,
        "Per 100 cm²",
        &mut h.density,
        0.0..=120.,
        22.,
        "",
        [0., 70., 120.],
    );
    percent(ui, "Regularity", &mut h.regularity, 1., 0.45);
    percent(ui, "Clustering", &mut h.clustering, 1., 0.);
    distance(ui, "Inner limit", &mut h.inner, 0.0..=h.outer, r);
    distance(ui, "Outer limit", &mut h.outer, h.inner..=1., r);
    build::slider(ui, "Rim bias", &mut h.bias, -1., 1., 0., "");
    seed(ui, &mut h.seed);
}
