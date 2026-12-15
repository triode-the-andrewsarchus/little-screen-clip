use super::{
    Cabinet,
    design::{Brace, Driver, MAX_PORTS, Project, Shape},
    units::Units,
    view,
};
use egui::{Align2, Color32, DragValue, FontId, Sense, Ui, pos2, vec2};

#[derive(Default, PartialEq, Clone, Copy)]
pub(super) enum Section {
    #[default]
    Box,
    Driver,
    Drive,
    Project,
}

impl Cabinet {
    pub fn inspector(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for (tab, title) in [
                (Section::Box, "Box"),
                (Section::Driver, "Drivers"),
                (Section::Drive, "Signal"),
                (Section::Project, "Project"),
            ] {
                ui.selectable_value(&mut self.section, tab, title);
            }
        });
        ui.separator();
        ui.spacing_mut().item_spacing.y = 4.;
        ui.spacing_mut().interact_size.y = 28.;
        let u = self.units;
        ui.push_id(self.section as usize, |ui| match self.section {
            Section::Box => self.enclosure(ui),
            Section::Driver => driver(ui, &mut self.project, u, !self.keep_box),
            Section::Drive => drive(ui, &mut self.project),
            Section::Project => self.transfer(ui),
        });
    }
    fn enclosure(&mut self, ui: &mut Ui) {
        let p = &mut self.project;
        let u = self.units;
        geometry_options(ui, p, !self.keep_box);
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            for (fixed, title, hint) in [
                (
                    false,
                    "Target volume",
                    "Calculate depth and port length from net volume and tuning",
                ),
                (
                    true,
                    "Fixed size",
                    "Measure an existing box or specify all three outside dimensions",
                ),
            ] {
                if ui
                    .selectable_label(fixed == p.fixed, title)
                    .on_hover_text(hint)
                    .clicked()
                {
                    self.switch_error = p.set_fixed(fixed).err();
                }
            }
        });
        if let Some(message) = self.switch_error {
            ui.colored_label(ui.visuals().warn_fg_color, message);
        }
        if !p.fixed {
            u.edit(ui, "Net volume", &mut p.net, 0.1..=5000., 0.1, "L");
            if p.vented {
                u.edit(ui, "Fb · tuning", &mut p.fb, 5.0..=300., 0.1, "Hz");
            } else {
                sealed_target(ui, p, u);
            }
            ui.push_id("depth_help", |ui| depth_help(ui, p, u));
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.strong("Outside dimensions");
            if ui
                .button("Fit baffle")
                .on_hover_text("Size the front for the current layout and center all openings")
                .clicked()
            {
                p.fit();
            }
        });
        let min_width = if p.shape == Shape::Hexagon {
            // The height of a regular hexagon is sqrt(3) / 2 of its width.
            // Round up to the next editable micron.
            (100_000.0 / 3.0_f64.sqrt()).ceil() / 1000.
        } else {
            50.
        };
        let max_width = if p.opposed && p.shape == Shape::Hexagon {
            8660.
        } else {
            10000.
        };
        u.edit(ui, "Width", &mut p.width, min_width..=max_width, 1., "mm");
        if p.shape == Shape::Hexagon {
            p.width = p.width.max(min_width);
            p.height = p.hex_height();
            ui.horizontal(|ui| {
                let width = (ui.available_width() - 125.).clamp(108., 220.);
                view::aligned(
                    ui,
                    width,
                    ui.spacing().interact_size.y,
                    egui::Label::new("Height · auto"),
                );
                ui.monospace(u.length(p.height))
                    .on_hover_text("A regular hexagon derives its height from its width.");
            });
        } else {
            u.edit(ui, "Height", &mut p.height, 50.0..=10000., 1., "mm");
        }
        if p.fixed {
            u.edit(ui, "Depth", &mut p.depth, 5.0..=10000., 1., "mm");
            ui.push_id("depth_help", |ui| depth_help(ui, p, u));
        }
        u.edit(ui, "Panel thickness", &mut p.wall, 1.0..=150., 0.5, "mm");
        stock(ui, p, u);
        ui.separator();
        ui.strong("Bracing");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            for (brace, name, hint) in [
                (Brace::None, "None", "No modeled brace"),
                (
                    Brace::Window,
                    "Window",
                    "Centered window opening at 76% of each inside span",
                ),
                (
                    Brace::Cross,
                    "Cross",
                    "Shelf plus a vertical rib spanning 16% of the inside width",
                ),
                (
                    Brace::Shelf,
                    "Shelf",
                    "Horizontal band spanning 16% of the inside height",
                ),
            ] {
                ui.selectable_value(&mut p.brace, brace, name)
                    .on_hover_text(hint);
            }
        });
        u.edit(ui, "Other solids", &mut p.extra, 0.0..=500., 0.05, "L");
        ui.weak("Extra volume displaced beyond the modeled brace.");
        if p.vented {
            vent(ui, p, u);
        }
    }
}

fn depth_help(ui: &mut Ui, p: &mut Project, u: Units) {
    use super::Geometry;
    let mut blocked = false;
    if let Ok(size) = p.size() {
        let g = Geometry::new(p, size);
        if g.faults(p).is_empty() {
            return;
        }
        if g.folded() {
            ui.weak("Check bend clearance in Interior → Duct.");
            return;
        }
        let gap = g.rear_gap(false);
        blocked = gap <= 0.;
        if blocked {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!(
                    "Port needs {} · {} available",
                    u.length(g.length),
                    u.length((g.length + gap).max(0.))
                ),
            );
        }
    }
    let Some(next) = Geometry::fit_depth(p) else {
        if blocked {
            ui.weak("Move the vent or reduce port area. Check tuning after editing.");
        }
        return;
    };
    let (label, hint) = if p.fixed {
        (
            format!("Set depth to {}", u.length(next.depth)),
            "Keep the port length. Volume and tuning will change.",
        )
    } else {
        (
            format!("Set net volume to {}", u.volume(next.net)),
            "Keep the tuning. Recalculate cabinet depth and port length.",
        )
    };
    if ui.button(label).on_hover_text(hint).clicked() {
        *p = next;
    }
}

fn geometry_options(ui: &mut Ui, p: &mut Project, scale: bool) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.;
        let width = (ui.available_width() - 12.) / 4.;
        for (shape, label, description) in [
            (Shape::Rectangle, "Box", "Rectangular enclosure"),
            (
                Shape::Wedge,
                "Wedge",
                "Back slopes 1:3 over the full height",
            ),
            (
                Shape::Wedge2,
                "Half",
                "Only the upper half of the back slopes, at 2:3",
            ),
            (Shape::Hexagon, "Hex", "Regular hexagonal baffle"),
        ] {
            let selected = p.shape == shape;
            let button = egui::Button::selectable(
                selected,
                egui::RichText::new(format!("\n{label}")).size(14.),
            );
            let response = ui
                .add_sized([width, 50.], button)
                .on_hover_text(description);
            let ink = if selected {
                ui.visuals().selection.stroke.color
            } else {
                ui.visuals().text_color()
            };
            let center = response.rect.center_top() + vec2(0., 14.);
            let points = profile(shape)
                .iter()
                .map(|[x, y]| center + vec2(*x, *y))
                .collect();
            ui.painter()
                .add(egui::Shape::closed_line(points, (1.5, ink)));
            if response.clicked() && !selected {
                p.set_shape(shape);
                if scale && !p.fixed {
                    p.fit();
                }
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        if ui
            .checkbox(&mut p.opposed, "Opposed pairs")
            .on_hover_text("Left and right woofers move outward together. Vents stay on the front.")
            .changed()
        {
            p.set_count(p.count, scale && !p.fixed);
            if (p.fixed || !scale) && p.shape == Shape::Hexagon {
                std::mem::swap(&mut p.width, &mut p.height);
            }
        }
        let n = p.face_count();
        if n > 1 {
            ui.label("Columns");
            if ui
                .add(DragValue::new(&mut p.columns).range(1..=n))
                .accessible_name("Woofer columns per face")
                .changed()
            {
                p.clear_offsets();
            }
        }
    });
}

/// Side profiles for the two slopes. The hexagon is seen from the front.
fn profile(shape: Shape) -> &'static [[f32; 2]] {
    match shape {
        Shape::Rectangle => &[[-12., -8.], [12., -8.], [12., 8.], [-12., 8.]],
        Shape::Wedge => &[[-12., -8.], [6.67, -8.], [12., 8.], [-12., 8.]],
        Shape::Wedge2 => &[[-12., -8.], [6.67, -8.], [12., 0.], [12., 8.], [-12., 8.]],
        Shape::Hexagon => &[
            [-10., 0.],
            [-5., -8.66],
            [5., -8.66],
            [10., 0.],
            [5., 8.66],
            [-5., 8.66],
        ],
    }
}
fn stock(ui: &mut Ui, p: &mut Project, u: Units) {
    let panels: &[(&str, f64)] = match u {
        Units::Metric => &[
            ("9", 9.),
            ("12", 12.),
            ("15", 15.),
            ("18", 18.),
            ("19", 19.),
            ("21", 21.),
            ("25", 25.),
        ],
        Units::Imperial => &[
            ("3/8", 0.375),
            ("1/2", 0.5),
            ("5/8", 0.625),
            ("3/4", 0.75),
            ("1", 1.),
        ],
    };
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 3.;
        ui.spacing_mut().button_padding.x = 5.;
        let width = (ui.available_width() + 3.) / panels.len() as f32 - 3.;
        for &(label, value) in panels {
            let mm = value * u.factor("mm").0;
            if ui
                .add_sized(
                    [width, 28.],
                    egui::Button::selectable((p.wall - mm).abs() < 1e-6, label),
                )
                .on_hover_text(format!("Panel stock  ·  {}", u.length(mm)))
                .clicked()
            {
                p.wall = mm;
            }
        }
    });
}

fn sealed_target(ui: &mut Ui, p: &mut Project, u: Units) {
    let volume = p.sealed_volume(std::f64::consts::FRAC_1_SQRT_2);
    let button = egui::Button::new("Set Qtc to 0.707");
    if ui
        .add_enabled(volume.is_some(), button)
        .on_disabled_hover_text(
            "The driver and series resistance cannot meet this target in the volume range.",
        )
        .on_hover_text("Flat sealed alignment in the ideal low-frequency model")
        .clicked()
        && let Some(net) = volume
    {
        p.net = net;
    }
    if let Some(v) = volume {
        ui.weak(format!("At this alignment   {}", u.volume(v)));
    }
}
fn vent(ui: &mut Ui, p: &mut Project, u: Units) {
    let v = &mut p.vent;
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        ui.strong("Ports");
        ui.add(DragValue::new(&mut v.count).range(1..=MAX_PORTS))
            .accessible_name("Number of ports");
        ui.selectable_value(&mut v.slot, false, "Round");
        ui.selectable_value(&mut v.slot, true, "Slot");
    });
    if v.slot {
        u.edit(ui, "Inner width", &mut v.width, 5.0..=3000., 0.5, "mm");
        u.edit(ui, "Inner height", &mut v.height, 2.0..=1500., 0.5, "mm");
    } else {
        u.edit(
            ui,
            "Inside diameter",
            &mut v.diameter,
            5.0..=1000.,
            0.5,
            "mm",
        );
        u.edit(ui, "Tube wall", &mut v.tube_wall, 0.0..=50., 0.1, "mm");
    }
    if p.fixed {
        u.edit(ui, "Port length", &mut p.length, 1.0..=10000., 0.5, "mm");
    }
    u.edit(ui, "Ql · leakage", &mut v.ql, 1.0..=100., 0.1, "");
    u.edit(ui, "End correction", &mut v.factor, 0.0..=2., 0.005, "× D");
    ui.weak(if v.slot{
        "Straight, separate ducts using panel stock. Tuning uses an equal-area round port approximation."
    }else{
        "Length includes the front panel. The default correction assumes one flanged end."
    });
}

// Rounded planning estimates, in mm, cm² and litres per woofer. Basket
// intrusion is an approximate solid volume, not acoustic displacement Vd.
// A nominal diameter alone cannot determine electrical or suspension data.
#[derive(Clone, Copy)]
struct Nominal(&'static str, f64, f64, f64, f64, f64);
const SIZES: [Nominal; 10] = [
    Nominal("3", 80., 69., 32., 43., 0.10),
    Nominal("4", 106., 93., 55., 56., 0.17),
    Nominal("5¼", 145., 120., 92., 68., 0.35),
    Nominal("6½", 170., 145., 132., 85., 0.65),
    Nominal("8", 212., 185., 215., 108., 1.2),
    Nominal("10", 262., 232., 330., 137., 2.5),
    Nominal("12", 315., 282., 530., 155., 3.3),
    Nominal("15", 387., 355., 855., 175., 4.8),
    Nominal("18", 457., 421., 1160., 207., 6.6),
    Nominal("21", 547., 504., 1640., 264., 10.5),
];
impl Nominal {
    fn apply(self, d: &mut Driver) {
        let Self(_, rim, cutout, sd, depth, displacement) = self;
        d.rim = rim;
        d.cutout = cutout;
        d.sd = sd;
        d.depth = depth;
        d.displacement = displacement;
    }
}
fn size_options(ui: &mut Ui, p: &mut Project, u: Units, scale: bool) {
    ui.strong("Nominal woofer size · inches");
    let fit = scale && !p.fixed;
    for row in SIZES.chunks(5) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            let width = (ui.available_width() - 16.) / 5.;
            for &size in row {
                let mut preset = p.driver;
                size.apply(&mut preset);
                let button = egui::Button::selectable(preset == p.driver, size.0);
                let info = format!(
                    "Frame · cutout · depth\n{}\n{}",
                    u.dimensions(&[preset.rim, preset.cutout, preset.depth]),
                    if fit {
                        "Refits the baffle"
                    } else {
                        "Keeps box dimensions"
                    }
                );
                if ui
                    .add_sized([width, 28.], button)
                    .on_hover_text(info)
                    .clicked()
                {
                    p.driver = preset;
                    if fit {
                        p.fit();
                    }
                }
            }
        });
    }
    ui.weak("Estimates mounting and Sd only. Check the actual driver before cutting.");
}

fn driver(ui: &mut Ui, p: &mut Project, u: Units, scale: bool) {
    size_options(ui, p, u, scale);
    let d = &mut p.driver;
    ui.separator();
    ui.strong("Mounting · one woofer");
    u.edit(ui, "Frame diameter", &mut d.rim, 5.0..=2000., 1., "mm");
    u.edit(ui, "Cutout diameter", &mut d.cutout, 3.0..=2000., 1., "mm");
    u.edit(ui, "Mounting depth", &mut d.depth, 1.0..=3000., 1., "mm");
    u.edit(
        ui,
        "Displacement",
        &mut d.displacement,
        0.0..=500.,
        0.05,
        "L",
    );
    u.edit(ui, "Sd · piston area", &mut d.sd, 1.0..=5000., 0.5, "cm²");
    ui.separator();
    ui.strong("Driver data · unchanged by size");
    ui.weak("Use Thiele/Small data for one woofer.");
    u.edit(ui, "Fs · resonance", &mut d.fs, 1.0..=500., 0.1, "Hz");
    u.edit(ui, "Vas · compliance", &mut d.vas, 0.001..=5000., 0.1, "L");
    u.edit(ui, "Qts · total", &mut d.qts, 0.02..=5., 0.005, "");
    u.edit(ui, "Qes · electrical", &mut d.qes, 0.02..=10., 0.005, "");
    u.edit(ui, "Xmax · one way", &mut d.xmax, 0.01..=120., 0.1, "mm");
    u.edit(ui, "Re · DC resistance", &mut d.re, 0.05..=100., 0.05, "Ω");
    u.edit(ui, "Le · inductance", &mut d.le, 0.0..=200., 0.01, "mH");
    ui.weak("Matching, in-phase woofers share one chamber.");
}
#[test]
fn nominal_sizes_keep_independent_driver_parameters() {
    let mut d = Driver {
        fs: 42.,
        vas: 120.,
        qes: 0.61,
        qts: 0.42,
        xmax: 8.,
        le: 2.,
        re: 3.3,
        ..Driver::default()
    };
    for size in SIZES {
        size.apply(&mut d);
        assert_eq!(
            [d.fs, d.vas, d.qes, d.qts, d.xmax, d.le, d.re],
            [42., 120., 0.61, 0.42, 8., 2., 3.3]
        );
        assert!(d.rim > d.cutout && d.depth > 0. && d.displacement > 0.);
        assert!(d.sd * 100. < std::f64::consts::PI * (d.cutout * 0.5).powi(2));
    }
}

pub fn wiring_control(ui: &mut Ui, p: &mut Project) {
    let description = |n| {
        if n == 1 {
            "Parallel".to_string()
        } else if n == p.count {
            "Series".into()
        } else {
            format!("{} series × {} parallel", n, p.count / n)
        }
    };
    egui::ComboBox::from_id_salt("wiring")
        .width(110.)
        .selected_text(description(p.series))
        .show_ui(ui, |ui| {
            for n in (1..=p.count).filter(|n| p.count.is_multiple_of(*n)) {
                ui.selectable_value(&mut p.series, n, description(n));
            }
        });
}

fn drive(ui: &mut Ui, p: &mut Project) {
    let u = Units::Metric;
    let re = p.ratio() * p.driver.re;
    let n = p.count as f64;
    let a = &mut p.amp;
    ui.strong("Amplifier");
    u.edit(ui, "Total input", &mut a.power, 0.01..=100000., 0.5, "W");
    u.edit(
        ui,
        "Series resistance",
        &mut a.resistance,
        0.0..=100.,
        0.01,
        "Ω",
    );
    ui.weak(format!(
        "{:.2} V RMS · {:.2} W per woofer",
        (re * a.power).sqrt(),
        a.power / n
    ))
    .on_hover_text(
        "Source voltage is √(input × array DC resistance). Actual power varies with frequency.",
    );
    ui.separator();
    ui.checkbox(&mut a.high_pass, "Subsonic high-pass filter");
    ui.add_enabled_ui(a.high_pass, |ui| {
        u.edit(ui, "−3 dB cutoff", &mut a.cutoff, 1.0..=300., 0.1, "Hz");
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut a.fourth_order, false, "12 dB/oct");
            ui.selectable_value(&mut a.fourth_order, true, "24 dB/oct");
            ui.weak("Butterworth");
        });
    });
    ui.separator();
    ui.strong(format!("Wiring · {re:.2} Ω DC"));
    diagram(ui, p);
    if p.count > 1 {
        ui.label(format!(
            "{} parallel {} of {} in series",
            p.parallel(),
            if p.parallel() == 1 {
                "branch"
            } else {
                "branches"
            },
            p.series
        ));
    }
    ui.weak("Check the impedance curve against your amplifier specification. DC resistance differs from the nominal rating.");
}

fn diagram(ui: &mut Ui, p: &Project) {
    let rows = p.parallel();
    let (r, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), 54. + 34. * rows as f32),
        Sense::hover(),
    );
    let painter = ui.painter_at(r);
    painter.rect_filled(r, 6., view::plot_bg(ui));
    let r = r.shrink2(vec2(25., 10.));
    let ink = ui.visuals().text_color();
    let plus = view::trace_color(ui, Color32::from_rgb(251, 139, 98));
    let wire = view::trace_color(ui, Color32::from_rgb(92, 191, 206));
    let y = |i| r.top() + 18. + i as f32 * 34.;
    for (x, sign, tint) in [(r.left(), "+", plus), (r.right(), "−", wire)] {
        painter.text(
            pos2(x, r.top()),
            Align2::CENTER_CENTER,
            sign,
            FontId::proportional(17.),
            tint,
        );
        painter.vline(x, r.top() + 10.0..=y(rows - 1), (2., tint));
    }
    let step = r.width() / p.series as f32;
    let radius = (step * 0.38).min(13.);
    for branch in 0..rows {
        let y = y(branch);
        painter.hline(r.x_range(), y, (1.5, ink));
        for i in 0..p.series {
            let c = pos2(r.left() + (0.5 + i as f32) * step, y);
            painter.circle(c, radius, view::plot_bg(ui), (1.5, ink));
            painter.circle_filled(c - vec2(radius, 0.), 2.8, plus);
            painter.circle_filled(c + vec2(radius, 0.), 2.8, wire);
            painter.text(
                c,
                Align2::CENTER_CENTER,
                branch * p.series + i + 1,
                FontId::monospace(12.),
                ink,
            );
        }
    }
}
