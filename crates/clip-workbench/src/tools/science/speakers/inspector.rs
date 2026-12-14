use super::{
    Cabinet,
    design::{MAX_PORTS, Project},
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
            Section::Driver => driver(ui, &mut self.project, u),
            Section::Drive => drive(ui, &mut self.project),
            Section::Project => self.transfer(ui),
        });
    }
    fn enclosure(&mut self, ui: &mut Ui) {
        let p = &mut self.project;
        let u = self.units;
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
        u.edit(ui, "Width", &mut p.width, 50.0..=10000., 1., "mm");
        u.edit(ui, "Height", &mut p.height, 50.0..=10000., 1., "mm");
        if p.fixed {
            u.edit(ui, "Depth", &mut p.depth, 5.0..=10000., 1., "mm");
        }
        u.edit(ui, "Panel thickness", &mut p.wall, 1.0..=150., 0.5, "mm");
        u.edit(ui, "Braces & other", &mut p.extra, 0.0..=500., 0.05, "L");
        if p.count > 1 {
            ui.horizontal(|ui| {
                ui.label("Woofer columns");
                if ui
                    .add(DragValue::new(&mut p.columns).range(1..=p.count))
                    .changed()
                {
                    p.clear_offsets();
                }
            });
        }
        if p.vented {
            vent(ui, p, u);
        }
    }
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

fn driver(ui: &mut Ui, p: &mut Project, u: Units) {
    let d = &mut p.driver;
    ui.strong("Per woofer · Thiele/Small");
    u.edit(ui, "Fs · resonance", &mut d.fs, 1.0..=500., 0.1, "Hz");
    u.edit(ui, "Vas · compliance", &mut d.vas, 0.001..=5000., 0.1, "L");
    u.edit(ui, "Qts · total", &mut d.qts, 0.02..=5., 0.005, "");
    u.edit(ui, "Qes · electrical", &mut d.qes, 0.02..=10., 0.005, "");
    u.edit(ui, "Sd · piston area", &mut d.sd, 1.0..=5000., 0.5, "cm²");
    u.edit(ui, "Xmax · one way", &mut d.xmax, 0.01..=120., 0.1, "mm");
    u.edit(ui, "Re · DC resistance", &mut d.re, 0.05..=100., 0.05, "Ω");
    u.edit(ui, "Le · inductance", &mut d.le, 0.0..=200., 0.01, "mH");
    ui.separator();
    ui.strong("Mounting");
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
    ui.weak("Enter the manufacturer's values for one driver. The box uses matching, in-phase woofers in a shared chamber.");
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
