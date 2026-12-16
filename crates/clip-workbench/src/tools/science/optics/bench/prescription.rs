use super::{
    Part, catalog,
    controls::reset_field,
    lens::{Face, Form, Prescription},
    value,
};
use egui::Ui;

pub(super) fn editor(ui: &mut Ui, p: &mut Part) {
    let mut custom = p.lens.is_some();
    ui.horizontal(|ui| {
        ui.selectable_value(&mut custom, false, "Symmetric");
        ui.selectable_value(&mut custom, true, "Edit surfaces");
    });
    if !custom {
        p.lens = None;
        return;
    }
    let mut lens = p.lens.unwrap_or_else(|| Prescription::from_part(p));
    ui.horizontal(|ui| {
        for (n, name) in [(1, "Singlet"), (2, "Doublet"), (3, "Triplet")] {
            if ui.selectable_label(lens.layers == n, name).clicked() {
                lens.set_layers(n);
            }
        }
    });
    let forms = [Form::Round, Form::VerticalPower, Form::HorizontalPower];
    let mut selected = lens.form as usize;
    egui::ComboBox::from_id_salt("cylinder")
        .width(ui.available_width())
        .show_index(ui, &mut selected, 3, |i| {
            [
                "Rotationally symmetric",
                "Cylindrical · vertical power",
                "Cylindrical · horizontal power",
            ][i]
        });
    lens.form = forms[selected];
    ui.menu_button("Set outer shape…", |ui| {
        for (label, a, b) in [
            ("Bi-convex", 1., -1.),
            ("Plano-convex", 1., 0.),
            ("Meniscus", 1., 2.),
            ("Bi-concave", -1., 1.),
        ] {
            if ui.button(label).clicked() {
                let radius = p.curv().abs().max(2. * p.half);
                lens.faces[0] = Face::spherical(a * radius);
                lens.faces[lens.layers] = Face::spherical(b * radius);
                ui.close();
            }
        }
    });
    ui.weak("Signed radius · 0 is flat · positive centers lie to the right");
    for i in 0..=lens.layers {
        ui.push_id(i, |ui| {
            let label = if i == 0 {
                "Front"
            } else if i == lens.layers {
                "Rear"
            } else {
                "Cement"
            };
            let def_r = if i == 0 {
                p.curv()
            } else if i == lens.layers {
                -p.curv()
            } else {
                0.
            };
            reset_field(
                ui,
                &format!("{}   {label}", i + 1),
                &mut lens.faces[i].radius,
                def_r,
                -50000.0..=50000.,
                "mm",
                0.25,
            );
            asphere(ui, &mut lens.faces[i]);
            if i == 0 {
                ui.weak("Glass 1");
                super::inspector::choose_glass(ui, p);
            } else if i < lens.layers {
                let mut join = lens.joins[i - 1] * p.thick;
                let def_join = p.thick * i as f64 / lens.layers as f64;
                reset_field(
                    ui,
                    "From front",
                    &mut join,
                    def_join,
                    0.01..=p.thick - 0.01,
                    "mm",
                    0.05,
                );
                if join != lens.joins[i - 1] * p.thick {
                    lens.joins[i - 1] = join / p.thick;
                }
                ui.weak(format!("Glass {}", i + 1));
                catalog::select(ui, &mut lens.glass[i - 1], false);
            }
        });
    }
    match lens.check(p) {
        Ok(mm) => value(ui, "Thinnest section", format!("{mm:.3} mm")),
        Err(msg) => {
            ui.colored_label(ui.visuals().warn_fg_color, msg);
        }
    }
    p.lens = Some(lens);
}
fn asphere(ui: &mut Ui, face: &mut Face) {
    let active = face.conic != 0. || face.departure != [0.; 3];
    egui::CollapsingHeader::new(if active {
        "Asphere · active"
    } else {
        "Asphere"
    })
    .id_salt("aspheric")
    .show(ui, |ui| {
        reset_field(
            ui,
            "Conic constant",
            &mut face.conic,
            0.,
            -100.0..=100.,
            "",
            0.01,
        );
        ui.weak("Sag contribution at the clear radius");
        for (v, order) in face.departure.iter_mut().zip([4, 6, 8]) {
            reset_field(
                ui,
                &format!("Order {order}"),
                v,
                0.,
                -5000.0..=5000.,
                "µm",
                0.1,
            );
        }
    });
}
