use super::*;
use egui::{ComboBox, Slider};

fn hardware_panel(ui: &mut Ui, id: usize, title: &str, ink: Color32, body: impl FnOnce(&mut Ui)) {
    let key = egui::Id::unique(("drums-part", kind(id)));
    let rect = ui.scope(|ui| panel(ui, title, ink, body)).response.rect;
    let now = ui.input(|i| i.time);
    if let Some((start, scroll)) = ui.data(|data| data.get_temp::<(f64, bool)>(key))
        && now - start < 1.8
    {
        if scroll {
            ui.scroll_to_rect(rect, Some(egui::Align::Center));
            ui.data_mut(|data| data.insert_temp(key, (start, false)));
        }
        let color =
            trace_color(ui, GOLD).gamma_multiply(((1.8 + start - now) * 1.5).min(1.) as f32);
        ui.painter()
            .rect_stroke(rect, 7., (2., color), egui::StrokeKind::Inside);
        ui.ctx().request_repaint_after(Duration::from_millis(50));
    }
}
impl Drums {
    pub(super) fn inspect_hardware(&mut self, ui: &Ui, id: usize) {
        self.select(id);
        self.page = 0;
        self.tuner.stop();
        let now = ui.input(|i| i.time);
        ui.data_mut(|data| {
            data.insert_temp(
                egui::Id::unique(("drums-part", self.kit.role(id))),
                (now, true),
            )
        });
        ui.ctx().request_repaint();
    }
}
fn pick(ui: &mut Ui, label: &str, v: &mut usize, names: &[&str]) {
    ui.horizontal(|ui| {
        ui.add_sized(
            [105., 24.],
            egui::Label::new(label).halign(egui::Align::LEFT),
        );
        ComboBox::from_id_salt(label)
            .width(ui.available_width().min(242.))
            .height(360.)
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
    guided(ui, label, v, min..=max, reset, suffix, None);
}
pub(super) fn guided(
    ui: &mut Ui,
    label: &str,
    v: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    reset: f32,
    suffix: &str,
    bands: impl Into<Option<[f32; 3]>>,
) -> egui::Response {
    let bands = bands.into();
    let min = *range.start();
    let max = *range.end();
    ui.horizontal(|ui| {
        let caption = ui.add_sized(
            [105., 24.],
            egui::Label::new(label).halign(egui::Align::LEFT),
        );
        ui.spacing_mut().slider_width = (ui.available_width() - 112.).clamp(50., 330.);
        let decimals = if suffix == "°" {
            1
        } else if matches!(label, "Bell Ø" | "Strip width") {
            2
        } else if matches!(suffix, " cm" | " Hz" | " g" | " dB" | "″") {
            1
        } else if matches!(suffix, "" | " mm" | " m" | " s") {
            2
        } else {
            0
        };
        let mut draw = |ui: &mut Ui| {
            value_slider(ui, "600.0 Hz", v, reset, |v| {
                // Rendering a loaded kit must not quantize a measured pitch or bell diameter.
                let slider = Slider::new(v, min..=max)
                    .clamping(egui::SliderClamping::Edits)
                    .suffix(suffix)
                    .fixed_decimals(decimals);
                if bands.is_some() {
                    slider
                        .handle_shape(egui::style::HandleShape::Circle)
                        .trailing_fill(false)
                } else {
                    slider
                }
            })
        };
        if let Some(ticks) = bands {
            tension::Guide::rail(ui, [min, max], ticks, draw)
        } else {
            draw(ui)
        }
        .labelled_by(caption.id)
    })
    .inner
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
            if id == TAIKO {
                // Offer increasing mass, independent of the saved slot order.
                let slots = [4, 3, 1, 0, 2];
                let mut index = slots
                    .iter()
                    .position(|&slot| slot == p.heads[side])
                    .unwrap_or(3);
                let names = slots.map(|slot| format!("Hide · {} kg/m²", HIDES[slot]));
                pick(ui, name, &mut index, &names.each_ref().map(String::as_str));
                p.heads[side] = slots[index];
            } else {
                pick(ui, name, &mut p.heads[side], &HEADS);
            }
            tension::target(ui, p, base, id, side);
        });
    }
}
// Typical build envelopes, not manufacturing constraints. Diameter is
// inches. A new diameter also changes the suggested shell aspect ratio.
const DIAMETERS: [[f32; 2]; ROTO + 1] = [
    [18., 24.],
    [12., 15.],
    [8., 12.],
    [10., 14.],
    [14., 18.],
    [13., 15.],
    [16., 20.],
    [20., 24.],
    [8., 12.],
    [14., 20.],
    [20., 30.],
    [12., 28.],
    [6., 16.],
];
fn diameter(ui: &mut Ui, id: usize, p: &mut Piece, base: &Piece) {
    let [lo, hi] = DIAMETERS[kind(id)];
    guided(
        ui,
        "Diameter",
        &mut p.size,
        6.0..=30.,
        base.size,
        "″",
        [lo, hi, 30.],
    )
    .on_hover_text(format!(
        "Common sizes for {} · {lo}–{hi}″. Amber is unusual but possible.",
        NAMES[id]
    ));
}
pub(super) fn overhead_setups(ui: &mut Ui, k: &mut Kit) {
    ui.horizontal_wrapped(|ui| {
        for (name, pattern, spacing, angle) in StereoBar::SETUPS {
            let active = k.placement.overhead_stands.is_none()
                && k.bar.pattern == pattern
                && k.spread == spacing
                && k.bar.angle == angle;
            if ui
                .selectable_label(active, name)
                .on_hover_text(format!("{spacing} cm spacing · {angle}° between axes"))
                .clicked()
            {
                k.placement.overhead_stands = None;
                k.bar.pattern = pattern;
                k.spread = spacing;
                k.bar.angle = angle;
            }
        }
    });
    ui.horizontal(|ui| {
        pickup::polar(ui, &mut k.bar.pattern, AQUA);
    });
}
pub(super) fn overheads(ui: &mut Ui, k: &mut Kit, id: usize) {
    overhead_setups(ui, k);
    slider(ui, "Reflections", &mut k.reflections, 0., 1., 0.65, "");
    if space::mount(ui, k, placement::Pair::Overheads) {
        space::pair_positions(ui, k, id, placement::Pair::Overheads);
        pickup::bar_view(ui, k, id);
        return;
    }
    overhead_bar(ui, k, id);
    pickup::bar_view(ui, k, id);
}
pub(super) fn overhead_bar(ui: &mut Ui, k: &mut Kit, id: usize) {
    if k.bar.pattern != Polar::Omni {
        slider(ui, "Pair angle", &mut k.bar.angle, 0., 180., 90., "°");
    }
    let clearance = k.space.ceiling * 100. - 1.;
    let mut height = k.overhead_height() * 100.;
    if guided(
        ui,
        "Above floor",
        &mut height,
        125.0..=335.,
        205.,
        " cm",
        [150., (clearance - 15.).min(260.), clearance],
    )
    .on_hover_text("Height of the stereo bar above the floor. Capsules stop at the ceiling.")
    .changed()
    {
        k.set_overhead_height(height * 0.01);
    }
    if height > clearance {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            format!("At ceiling · lower to {clearance:.0} cm or raise the ceiling"),
        );
    }
    slider(ui, "Spacing", &mut k.spread, 0., 240., 90., " cm");
    slider(ui, "Left / right", &mut k.bar.offset, -90., 90., 0., " cm");
    ui.horizontal_wrapped(|ui| {
        ui.label("Center on");
        if ui.button("Kit").clicked() {
            k.bar.offset = 0.;
            k.placement.bar_y = 0.;
        }
        for target in k
            .bank(percussion(id))
            .filter(|&slot| matches!(slot, SNARE | KICK) || slot == id)
        {
            if ui
                .button(k.label(target))
                .on_hover_text("Move the pair to equalize both distances to this instrument")
                .clicked()
            {
                k.balance_overheads(target);
            }
        }
    });
    if placement::Geometry::new(k)
        .overhead
        .iter()
        .any(|c| c.limit.is_some())
        && height <= clearance
    {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            "At wall · reduce spacing or offset",
        );
    }
}
fn dimensions(ui: &mut Ui, id: usize, p: &mut Piece, b: &Piece) {
    let old = p.size;
    diameter(ui, id, p, b);
    if id != ROTO {
        let (lo, hi) = match kind(id) {
            SNARE => (0.24, 0.60),
            TIMP => (0.45, 0.74),
            TAIKO => (0.7, 1.5),
            _ => (0.5, 1.05),
        };
        guided(ui,"Depth",&mut p.depth,1.0..=24.,b.depth,"″",[lo*p.size,hi*p.size,32.]).on_hover_text("Green covers common proportions for this diameter. Amber allows shallower or deeper builds.");
    }
    if !percussion(id) {
        pick(ui, "Shell", &mut p.material, &SHELLS);
    }
    let name = match kind(id) {
        SNARE => "Wires",
        TIMP => "Bowl",
        TAIKO => "Wood",
        ROTO => "Frame",
        _ => "Hoop",
    };
    if kind(id) != KICK {
        pick(ui, name, &mut p.variant, &choices(id));
    }
    if id == TIMP {
        pick(ui, "Mallet", &mut p.mallet, &MALLETS);
    } else if id == TAIKO {
        pick(
            ui,
            "Bachi",
            &mut p.mallet,
            &["Medium", "Light · soft", "Heavy", "Heavy · hard"],
        );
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

pub(super) fn stock(ui: &mut Ui, id: usize, p: &mut Piece, base: &Piece) {
    diameter(ui, id, p, base);
    let stock = base.thickness * (p.size / base.size).sqrt();
    guided(ui,"Thickness",&mut p.thickness,0.4..=3.,base.thickness," mm",[stock*0.65,stock*1.5,3.])
        .on_hover_text("Green is the design range around the stock plate, scaled for diameter. Very thin or heavy plates are experimental.");
    pick(ui, "Alloy", &mut p.material, &ALLOYS);
}
fn fitted_plate(ui: &mut Ui, id: usize, p: &mut Piece, base: &Piece) {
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
}
pub(super) fn seat(ui: &mut Ui, p: &mut Piece, base: &Piece) {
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
    let mut pressure = 100. * p.foot_pressure;
    let load = guided(
        ui,
        "Foot pressure",
        &mut pressure,
        0.0..=100.,
        100. * base.foot_pressure,
        " %",
        None,
    );
    if load.changed() {
        p.foot_pressure = pressure * 0.01;
    }
    load.on_hover_text("At zero opening, rest the cymbals together for a longer ring or press firmly for a shorter tick. Pressure fades out by 10% opening.");
}
pub(super) fn contour(ui: &mut Ui, p: &mut Piece, base: &Piece) {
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
        ("Clamp", &mut g.mount, 1., b.mount),
    ] {
        slider(ui, label, value, 0., max, default, "");
    }
}
fn metal_controls(ui: &mut Ui, id: usize, p: &mut Piece, base: &Piece, custom: bool) {
    panel(ui, "Cymbal", GOLD, |ui| {
        if !custom {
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
        }
        profiles::profile(ui, id, p, false);
        stock(ui, id, p, base);
        if !custom {
            fitted_plate(ui, id, p, base);
        }
        slider(ui, "Damping", &mut p.damping, 0., 1., base.damping, "");
    });
    if id == HAT {
        hardware_panel(ui, HAT, "Pedal & bottom cymbal", AQUA, |ui| {
            if !custom {
                pick(
                    ui,
                    "Air release",
                    &mut p.plate.seat,
                    &["Plain edge", "Four vents", "Rippled edge"],
                );
            }
            seat(ui, p, base);
            ui.horizontal_wrapped(|ui| {
                for (name, v) in [
                    ("Closed", 0.),
                    ("Sizzle", 0.1),
                    ("Loose", 0.4),
                    ("Open", 1.),
                ] {
                    ui.selectable_value(&mut p.open, v, name);
                }
            });
            ui.label(
                "Hold Shift to press the pedal, then release for a splash. MIDI CC4 also works.",
            );
        });
    }
    panel(
        ui,
        if custom {
            "Profile & mount"
        } else {
            "Shape & finish"
        },
        AQUA,
        |ui| {
            contour(ui, p, base);
            if !custom {
                slider(
                    ui,
                    "Hammering",
                    &mut p.plate.hammer,
                    0.,
                    1.,
                    base.plate.hammer,
                    "",
                );
                slider(
                    ui,
                    "Lathing",
                    &mut p.plate.grooves,
                    0.,
                    1.,
                    base.plate.grooves,
                    "",
                );
            }
        },
    );
}
fn pedal(ui: &mut Ui, p: &mut Piece) {
    let base = Beater::default();
    hardware_panel(ui, KICK, "Kick pedal", GOLD, |ui| {
        pick(ui, "Beater", &mut p.variant, &choices(KICK));
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut p.buried, false, "Rebound")
                .on_hover_text("Let the beater leave the head so it can ring.");
            ui.selectable_value(&mut p.buried, true, "Bury beater")
                .on_hover_text("Hold the beater against the head after impact.");
        });
        guided(
            ui,
            "Weight",
            &mut p.beater.grams,
            35.0..=150.,
            base.grams,
            " g",
            [71.,113.,160.],
        ).on_hover_text("The green band spans 71–113 g in a survey of commercial beaters. Lighter and heavier designs are possible.");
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
pub(super) fn strainer(ui: &mut Ui, p: &mut Piece) {
    let mut engaged = p.wires_engaged();
    if ui
        .checkbox(&mut engaged, "Snare wires")
        .on_hover_text("Flip the throw-off to release or re-engage the same set of wires.")
        .changed()
    {
        p.released = !engaged;
        // Older saved kits recorded zero strands when switched off.
        if p.wires == 0 {
            p.wires = 20;
        }
    }
}

fn wire_controls(ui: &mut Ui, p: &mut Piece, base: &Piece) {
    ui.horizontal_wrapped(|ui| {
        ui.label("Strands");
        for v in [12, 16, 20, 24, 30, 42] {
            if ui
                .selectable_value(&mut p.wires, v, v.to_string())
                .clicked()
            {
                p.released = false;
            }
        }
    });
    let knee = p.wire_knee();
    ui.add_enabled_ui(p.wires_engaged(), |ui| {
        guided(ui, "Center gap", &mut p.wire_gap, 0.0..=25., base.wire_gap, " mm", None)
            .on_hover_text("Spread the wires into two groups. Zero keeps one continuous row.");
        guided(
            ui, "Wire tension", &mut p.wire_tension, 0.0..=1., base.wire_tension, "",
            [0.22, knee, knee + (1. - knee) * 0.60],
        )
        .on_hover_text(
            "More strands or a looser head can cause earlier choking. Red indicates strong damping.",
        );
        if !p.wires_engaged() {
            ui.weak("Wires released");
            return;
        }
        let (state, ink) = if p.wire_tension < 0.22 {
            ("Loose · longer buzz", GOLD)
        } else if p.wire_choke() > 0.36 {
            ("Choked · less sustain", Color32::LIGHT_RED)
        } else if p.wire_tension > knee {
            ("Tight · reduced sensitivity", GOLD)
        } else {
            ("Responsive", AQUA)
        };
        ui.colored_label(trace_color(ui, ink), format!("{state}   ·   ≈ 0.22–{knee:.2}"));
    });
}

fn options(ui: &mut Ui, id: usize, p: &mut Piece, base: &Piece) {
    if kind(id) == KICK {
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
        wire_controls(ui, p, base);
    }
    slider(
        ui,
        if kind(id) == KICK {
            "Muffling"
        } else {
            "Damping"
        },
        &mut p.damping,
        0.,
        1.,
        base.damping,
        "",
    );
    if kind(id) == KICK {
        pillow(ui, &mut p.liner);
        felt_strip(ui, &mut p.felt, p.size);
    }
    dampers(ui, &mut p.gels);
}

fn faces(ui: &mut Ui, label: &str, hint: &str, mut active: [bool; 2]) -> [bool; 2] {
    ui.horizontal_wrapped(|ui| {
        ui.add_sized(
            [105., 24.],
            egui::Label::new(label).halign(egui::Align::LEFT),
        )
        .on_hover_text(hint);
        for (name, pair) in [
            ("Out", [false, false]),
            ("Batter", [true, false]),
            ("Front", [false, true]),
            ("Both", [true, true]),
        ] {
            ui.selectable_value(&mut active, pair, name);
        }
    });
    active
}

fn felt_strip(ui: &mut Ui, felt: &mut Felt, size: f32) {
    felt.heads = faces(
        ui,
        "Felt strip",
        "Stretch felt across the inside of the head to soften the ring.",
        felt.heads,
    );
    if !felt.active() {
        return;
    }
    ui.horizontal(|ui| {
        let (rect, response) = ui.allocate_exact_size(vec2(88., 88.), Sense::click_and_drag());
        let c = rect.center();
        let r = rect.width() * 0.48;
        if let Some(at) = response.interact_pointer_pos() {
            felt.offset = (100. * (at.x - c.x).abs() / r).min(90.).round();
        }
        response.on_hover_text("Drag toward the middle to damp more of the low note.");
        let painter = ui.painter();
        painter.circle(
            c,
            r,
            ui.visuals().extreme_bg_color,
            (1., ui.visuals().weak_text_color()),
        );
        let span = felt.width / size;
        let x = felt.offset * 0.01;
        let mut strip = Vec::new();
        for sign in [-1., 1.] {
            for j in -12..=12 {
                let dx = (x - span)
                    + (1. - sign * j as f32 / 12.) * 0.5 * ((x + span).min(1.) - (x - span));
                strip.push(c + vec2(dx, sign * (1. - dx * dx).sqrt()) * r);
            }
        }
        painter.add(egui::Shape::convex_polygon(
            strip,
            trace_color(ui, GOLD),
            egui::Stroke::NONE,
        ));
        ui.vertical(|ui| {
            let reset = Felt::default();
            slider(
                ui,
                "Strip width",
                &mut felt.width,
                0.5,
                4.,
                reset.width,
                "″",
            );
            slider(
                ui,
                "From center",
                &mut felt.offset,
                0.,
                90.,
                reset.offset,
                "%",
            );
            ui.weak(format!("{:.1}″ from center", size * 0.005 * felt.offset));
        });
    });
}

fn pillow(ui: &mut Ui, liner: &mut [f32; 2]) {
    let active = faces(
        ui,
        "Pillow",
        "Choose which heads the filling touches. Pressure controls how strongly it damps each one.",
        liner.map(|r| r > 0.),
    );
    for (amount, enabled) in liner.iter_mut().zip(active) {
        if !enabled {
            *amount = 0.;
        } else if *amount == 0. {
            *amount = 2.;
        }
    }
    for (label, amount) in ["Batter contact", "Front contact"].into_iter().zip(liner) {
        if *amount > 0. {
            let mut value = *amount * 12.5;
            if guided(ui, label, &mut value, 1.0..=100., 25., "%", [1., 50., 80.])
                .on_hover_text(
                    "Relative pressure on the head. Higher settings can choke its sustain.",
                )
                .changed()
            {
                *amount = value / 12.5;
            }
        }
    }
}

fn dampers(ui: &mut Ui, pads: &mut [Gel; 2]) {
    ui.horizontal_wrapped(|ui| {
        ui.label("Gel dampers");
        for (i, pad) in pads.iter_mut().enumerate() {
            let active = pad.grams > 0.;
            let label = if active {
                format!("Remove {}", i + 1)
            } else {
                format!("+ Gel {}", i + 1)
            };
            if ui
                .button(label)
                .on_hover_text("Each pad adds local mass and absorbs motion under its footprint.")
                .clicked()
            {
                *pad = if active {
                    Gel::default()
                } else {
                    Gel {
                        xy: [if i == 0 { -0.54 } else { 0.54 }, -0.6],
                        grams: 3.,
                    }
                };
            }
        }
    });
    if pads.iter().any(|pad| pad.grams > 0.) {
        for (i, pad) in pads.iter_mut().enumerate().filter(|(_, g)| g.grams > 0.) {
            slider(
                ui,
                &format!("Gel {} mass", i + 1),
                &mut pad.grams,
                0.5,
                10.,
                3.,
                " g",
            );
        }
        ui.weak("Drag numbered pads on the mesh to move them.");
    }
}

impl Drums {
    fn toms(&mut self, ui: &mut Ui, reference: f32) {
        panel(ui, "Tom intervals", BLUE, |ui| {
            let mut order: Vec<_> = self
                .kit
                .bank(false)
                .filter(|&i| tom(self.kit.role(i)))
                .collect();
            order.reverse();
            ui.horizontal_wrapped(|ui| {
                ui.label("From lowest tom");
                for (name, steps) in [("Thirds", 4.), ("Fourths", 5.), ("Fifths", 7.)] {
                    if ui
                        .button(name)
                        .on_hover_text("Retune the other toms, keeping their head ratios")
                        .clicked()
                    {
                        let Some(&low) = order.first() else {
                            continue;
                        };
                        let base = self.kit.pieces[low].pitch(low);
                        for (step, &i) in order.iter().enumerate().skip(1) {
                            let hz = base * 2f32.powf(steps * step as f32 / 12.);
                            self.kit.pieces[i].transpose(i, hz);
                        }
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                for i in order {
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
        match p.role(id) {
            KICK => return pedal(ui, p),
            TIMP | TAIKO => return,
            _ => {}
        }
        let mut apply = false;
        let mut audition = false;
        panel(ui, "Playing", BLUE, |ui| {
            pick(ui, "Stick", &mut p.stick, &STICKS);
            if p.brush_span().is_some() {
                ui.label("Tap to strike · Drag across the surface to sweep");
                ui.weak("Velocity sets brush pressure during a sweep.");
            } else {
                pick(ui, "Contact", &mut p.tip, &TIPS);
            }
            apply = ui.button("Apply stick to kit").clicked();
            if id == SNARE && p.brush_span().is_none() {
                ui.separator();
                let normal = Piece::standard_rim_tip();
                let tip = guided(ui, "Rimshot tip", &mut p.rim_tip, 0.0..=90., normal, "%", None)
                    .on_hover_text("Distance from the center. Move toward the rim for a thinner, higher ping. Release to play.");
                audition = tip.drag_stopped() || tip.clicked();
                ui.horizontal_wrapped(|ui| {
                    for (label, radius) in [("Deep", 6.), ("Classic", normal), ("Ping", 86.)] {
                        if ui.selectable_label(p.rim_tip == radius, label).clicked() {
                            p.rim_tip = radius;
                            audition = true;
                        }
                    }
                    ui.weak(format!(
                        "{:.1} cm inside rim",
                        p.size * 1.27 * (1. - p.rim_tip * 0.01)
                    ));
                });
            }
        });
        if apply {
            let (stick, tip) = (p.stick, p.tip);
            for (i, piece) in self.kit.pieces.iter_mut().enumerate() {
                if !matches!(piece.role(i), KICK | TIMP | TAIKO) && self.kit.present & (1 << i) != 0
                {
                    piece.stick = stick;
                    piece.tip = tip;
                }
            }
        }
        if audition {
            self.play.stroke = Stroke::Rimshot;
            self.trigger(self.play.repeat());
        }
    }
    fn piece_summary(&self, ui: &mut Ui, id: usize, reference: f32) {
        ui.horizontal_wrapped(|ui| {
            ui.heading(self.kit.label(id));
            let role=self.kit.role(id);
            let p = self.kit.pieces[id];
            if !metal(role) {
                let hz = p.pitch(id);
                ui.label(
                    RichText::new(format!("≈ {}  ·  {hz:.1} Hz", note(hz, reference)))
                        .color(trace_color(ui, AQUA)),
                )
                .on_hover_text(
                    "Estimated whole-drum pitch. Measure the actual instrument in Tune.",
                );
            } else {
                ui.weak(format!("{:.1}″ · {}", p.size, ALLOYS[p.material]));
            }
            if let Some(last) = self.analysis.last_decay(id) {
                ui.weak(format!("Last hit  −40 dB  {last}"))
                    .on_hover_text("Direct mics, relative to the strongest 10 ms block. ≥ means the sound was still above the threshold. Compare hits in Focus → Decay.");
            } else if !metal(role) {
                let label = if p.felt.active() || p.liner != [0.; 2] { "before muffling inserts" } else if role==KICK { "quiet free ring" } else { "free ring" };
                ui.weak(format!("≈ {:.2} s {label}", p.decay(id)))
                    .on_hover_text("Estimated time for the sustained mode to fall 60 dB. Hard strikes, foot pressure and gel pads can shorten it.");
            }
        });
    }

    pub fn inspector(&mut self, ui: &mut Ui, setup: &Setup, reference: f32) {
        let id = self.play.selected;
        let role = self.kit.role(id);
        let build = self.kit.pieces[id].build;
        let can_tune = build.is_none() && !metal(role);
        if !can_tune && self.page == 1 {
            self.page = 0;
        }
        if let Some(b) = build {
            ui.heading(b.family.name());
        } else {
            self.piece_summary(ui, id, reference);
        }
        self.extra_pad(ui, id);
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.page, 0, "Build");
            if can_tune {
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
        match self.page {
            1 => {
                if tom(role) && self.page == 1 {
                    self.toms(ui, reference);
                }
                let p = &mut self.kit.pieces[id];

                target(ui, p, role, reference);
                let mut tap = None;
                panel(ui, "Balance & measure", GOLD, |ui| {
                    tap = self.tuner.show(ui, role, p, setup);
                });
                if let Some(angle) = tap {
                    self.play.angle[id] = angle;
                    self.play.radius[id] = 1. - 2. / p.size;
                    self.strike();
                }
            }
            2 => self.mics(ui),
            _ => self.build_controls(ui, id, role),
        }
    }
    fn build_controls(&mut self, ui: &mut Ui, id: usize, role: usize) {
        if let Some(b) = self.kit.pieces[id].build {
            roster::editor(ui, &mut self.kit.pieces[id], b);
            return;
        }
        if metal(role) {
            self.design_link(ui, id);
        }
        self.playing_controls(ui, id);
        let base = Kit::default().pieces[role];
        let p = &mut self.kit.pieces[id];
        match role {
            HAT..=CHINA => {
                let old = p.open;
                metal_controls(
                    ui,
                    role,
                    p,
                    &base,
                    self.library.designs.get(&id).is_some_and(|d| d.enabled),
                );
                if id == HAT && old != p.open {
                    self.pedal_open = None;
                }
            }
            _ => {
                panel(ui, "Construction", GOLD, |ui| {
                    dimensions(ui, role, p, &base)
                });
                panel(ui, "Heads & tension", AQUA, |ui| heads(ui, role, p, &base));
                if role == SNARE {
                    hardware_panel(ui, id, "Response", BLUE, |ui| options(ui, role, p, &base));
                } else {
                    panel(ui, "Response", BLUE, |ui| options(ui, role, p, &base));
                }
            }
        }
    }
    fn mics(&mut self, ui: &mut Ui) {
        let id = self.play.selected;
        let k = &mut self.kit;
        let geometry = placement::Geometry::new(k);
        let names: [_; N] = std::array::from_fn(|i| k.label(i));
        let p = &mut k.pieces[id];
        let default = Kit::default();
        if self.play.bypass_mics {
            ui.colored_label(
                trace_color(ui, GOLD),
                "Raw instruments · Select a mic to listen through it",
            );
        }
        ui.horizontal_wrapped(|ui| {
            let [front, rear] = p.mic_names(id);
            for (i, label) in ["Mix", front, rear, "Overhead", "Room"].iter().enumerate() {
                if ui
                    .selectable_label(!self.play.bypass_mics && self.play.solo == i, *label)
                    .clicked()
                {
                    self.play.bypass_mics = false;
                    self.play.solo = i;
                }
            }
        });
        pickup::controls(
            ui,
            id,
            p,
            &default.pieces[p.role(id)],
            &geometry,
            (k.present, &names),
            &mut self.reject,
        );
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
            overheads(ui, k, id);
            slider(ui, "Room", &mut k.room, 0., 1., default.room, "");
            slider(ui, "Mic bleed", &mut k.bleed, 0., 1., default.bleed, "");
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut k.mono, "Check mono");
                ui.checkbox(&mut k.align, "Align first arrival");
            });
        });
    }
}

fn target(ui: &mut Ui, p: &mut Piece, id: usize, reference: f32) {
    panel(ui, "Target note", AQUA, |ui| {
        pitch_control(ui, p, id, reference);
        if tom(id) && p.two_heads(id) {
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

pub(super) fn pitch_control(ui: &mut Ui, p: &mut Piece, id: usize, reference: f32) {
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
                metal_controls(ui, id, &mut piece, original, false);
            } else {
                dimensions(ui, id, &mut piece, original);
                heads(ui, id, &mut piece, original);
                options(ui, id, &mut piece, original);
            }
        });
        assert!(piece == *original, "{} changed in Build", NAMES[id]);
    }
}
