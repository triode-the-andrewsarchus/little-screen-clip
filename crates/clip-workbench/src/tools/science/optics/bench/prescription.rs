use super::{
    Part, catalog,
    controls::reset_field,
    lens::{Face, Form, Prescription},
    value,
};
use crate::tools::view;
use egui::Ui;

pub(super) fn min_finite_radius(half: f64) -> f64 {
    (half + 1.0).max(5.0)
}

pub(super) fn clamp_finite_radius(r: f64, prev: f64, half: f64) -> f64 {
    let min_r = min_finite_radius(half);
    if r.abs() < min_r {
        let sign = if prev != 0. {
            prev.signum()
        } else if r < 0. {
            -1.
        } else {
            1.
        };
        min_r * sign
    } else {
        r.clamp(-50000., 50000.)
    }
}

pub(super) fn toggle_flat(face: &mut Face, half: f64, saved: &mut f64, flat: bool) {
    let min_r = min_finite_radius(half);
    if flat {
        if face.radius != 0. {
            *saved = face.radius;
            face.radius = 0.;
        }
    } else if face.radius == 0. {
        face.radius = if saved.abs() >= min_r {
            *saved
        } else {
            ((half + 1.0) * 3.0).max(50.0)
        };
    }
}

pub(super) fn flip_radius(face: &mut Face) {
    if face.radius != 0. {
        face.radius = -face.radius;
    }
}

pub(super) fn editor(ui: &mut Ui, p: &mut Part, nm: f64) {
    let save_id = ui.make_persistent_id("saved_prescription");
    let mut custom = p.lens.is_some();
    let prev_custom = custom;
    ui.horizontal(|ui| {
        ui.selectable_value(&mut custom, false, "Symmetric");
        ui.selectable_value(&mut custom, true, "Edit surfaces");
    });
    if !custom {
        if prev_custom && let Some(prev) = p.lens {
            ui.data_mut(|d| d.insert_temp(save_id, prev));
        }
        p.lens = None;
        return;
    }
    let mut lens = p.lens.unwrap_or_else(|| {
        ui.data(|d| d.get_temp::<Prescription>(save_id))
            .unwrap_or_else(|| Prescription::from_part(p))
    });
    ui.horizontal(|ui| {
        for (n, name) in [(1, "Singlet"), (2, "Doublet"), (3, "Triplet")] {
            if ui.selectable_label(lens.layers == n, name).clicked() {
                lens.set_layers(n);
            }
        }
    });
    let forms = [
        Form::Round,
        Form::VerticalPower,
        Form::HorizontalPower,
        Form::Anamorphic,
    ];
    let prev_form = lens.form;
    let mut selected = lens.form as usize;
    let label = ui.weak("Surface symmetry");
    egui::ComboBox::from_id_salt("cylinder")
        .width(ui.available_width())
        .show_index(ui, &mut selected, 4, |i| {
            [
                "Rotationally symmetric",
                "Cylindrical · vertical power",
                "Cylindrical · horizontal power",
                "Anamorphic · biconic (Ry, Rx)",
            ][i]
        })
        .labelled_by(label.id);
    lens.form = forms[selected];
    if lens.form == Form::Anamorphic && prev_form != Form::Anamorphic {
        for face in &mut lens.faces {
            if face.radius_x == 0. && face.radius != 0. {
                face.radius_x = face.radius;
                face.conic_x = face.conic;
            }
        }
    }
    ui.menu_button("Set outer shape…", |ui| {
        for (label, a, b) in [
            ("Bi-convex", 1., -1.),
            ("Plano-convex", 1., 0.),
            ("Meniscus", 1., 2.),
            ("Bi-concave", -1., 1.),
        ] {
            if ui
                .button(label)
                .on_hover_text(
                    "Sets spherical outer faces (replaces existing outer asphere/anamorphic shape)",
                )
                .clicked()
            {
                let radius = p.curv().abs().max(2. * p.half);
                lens.faces[0] = Face::spherical(a * radius);
                lens.faces[lens.layers] = Face::spherical(b * radius);
                ui.close();
            }
        }
    });
    ui.weak("Signed radius · positive centers lie to the right");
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
            let reset_r = if def_r == 0. {
                ((p.half + 1.0) * 3.0).max(50.0)
            } else {
                def_r
            };
            let flat_id = ui.make_persistent_id("saved_radius");
            let mut saved_r = ui.data(|d| d.get_temp::<f64>(flat_id)).unwrap_or(def_r);
            let mut flat = lens.faces[i].radius == 0.;
            egui::Frame::new()
                .fill(view::plot_bg(ui).gamma_multiply(0.45))
                .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
                .corner_radius(5.)
                .inner_margin(egui::Margin::symmetric(6, 5))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.strong(format!("{}   {label}", i + 1));
                        if ui.checkbox(&mut flat, "Flat (∞)").changed() {
                            toggle_flat(&mut lens.faces[i], p.half, &mut saved_r, flat);
                        }
                        if ui
                            .add_enabled(!flat, egui::Button::new("±"))
                            .on_hover_text("Flip curvature sign")
                            .clicked()
                        {
                            flip_radius(&mut lens.faces[i]);
                        }
                    });
                    if flat {
                        ui.weak("Radius: ∞ (flat)");
                    } else {
                        let prev_r = lens.faces[i].radius;
                        reset_field(
                            ui,
                            "Radius",
                            &mut lens.faces[i].radius,
                            reset_r,
                            -50000.0..=50000.,
                            "mm",
                            0.25,
                        );
                        if lens.faces[i].radius != prev_r {
                            lens.faces[i].radius =
                                clamp_finite_radius(lens.faces[i].radius, prev_r, p.half);
                        }
                        if lens.faces[i].radius != 0. {
                            saved_r = lens.faces[i].radius;
                        }
                    }
                    ui.data_mut(|d| d.insert_temp(flat_id, saved_r));
                    if lens.form == Form::Anamorphic {
                        let mut rx_face = Face {
                            radius: lens.faces[i].radius_x,
                            conic: lens.faces[i].conic_x,
                            ..Face::default()
                        };
                        let flat_x_id = ui.make_persistent_id("saved_radius_x");
                        let mut saved_rx =
                            ui.data(|d| d.get_temp::<f64>(flat_x_id)).unwrap_or(def_r);
                        let mut flat_x = rx_face.radius == 0.;
                        ui.horizontal(|ui| {
                            ui.weak("Horizontal (X)");
                            if ui.checkbox(&mut flat_x, "Flat X (∞)").changed() {
                                toggle_flat(&mut rx_face, p.half, &mut saved_rx, flat_x);
                            }
                            if ui
                                .add_enabled(!flat_x, egui::Button::new("±"))
                                .on_hover_text("Flip horizontal curvature sign")
                                .clicked()
                            {
                                flip_radius(&mut rx_face);
                            }
                        });
                        if flat_x {
                            ui.weak("Radius X: ∞ (flat)");
                        } else {
                            let prev_rx = rx_face.radius;
                            reset_field(
                                ui,
                                "Radius X",
                                &mut rx_face.radius,
                                reset_r,
                                -50000.0..=50000.,
                                "mm",
                                0.25,
                            );
                            if rx_face.radius != prev_rx {
                                rx_face.radius =
                                    clamp_finite_radius(rx_face.radius, prev_rx, p.half);
                            }
                            if rx_face.radius != 0. {
                                saved_rx = rx_face.radius;
                            }
                        }
                        ui.data_mut(|d| d.insert_temp(flat_x_id, saved_rx));
                        reset_field(
                            ui,
                            "Conic X",
                            &mut rx_face.conic,
                            0.,
                            -100.0..=100.,
                            "",
                            0.01,
                        );
                        lens.faces[i].radius_x = rx_face.radius;
                        lens.faces[i].conic_x = rx_face.conic;
                    }
                    asphere(ui, &mut lens.faces[i]);
                    if i == 0 {
                        super::inspector::choose_glass(ui, p, nm);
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
                        use super::material::{Medium, constants};
                        constants(ui, Medium::Dielectric, &mut p.spectra.bulk[i], nm);
                        if p.spectra.bulk[i].is_none() {
                            catalog::select(
                                ui,
                                &mut lens.glass[i - 1],
                                false,
                                &format!("Glass {}", i + 1),
                            );
                        }
                    }
                });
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
        if active
            && ui
                .button("Reset asphere")
                .on_hover_text("Restore spherical profile (conic = 0, departure = 0)")
                .clicked()
        {
            face.conic = 0.;
            face.departure = [0.; 3];
        }
        reset_field(
            ui,
            "Conic constant",
            &mut face.conic,
            0.,
            -100.0..=100.,
            "",
            0.01,
        );
        ui.weak("k = 0 sphere · −1 parabola · <−1 hyperbola");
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::science::optics::bench::Kind;

    #[test]
    fn flat_toggle_sign_flip_and_clamping_keep_prescription_valid() {
        let mut p = Part::new(Kind::Thick, 120.);
        p.half = 12.;
        p.thick = 14.;
        let mut lens = Prescription::from_part(&p);
        assert!(lens.check(&p).is_ok());

        let mut saved = 0.;
        toggle_flat(&mut lens.faces[1], p.half, &mut saved, true);
        assert_eq!(lens.faces[1].radius, 0.);
        assert!(lens.check(&p).is_ok(), "plano-convex check should succeed");

        toggle_flat(&mut lens.faces[1], p.half, &mut saved, false);
        assert!(lens.faces[1].radius.abs() >= min_finite_radius(p.half));
        assert!(lens.check(&p).is_ok(), "restoring curved face stays valid");

        let before = lens.faces[0].radius;
        flip_radius(&mut lens.faces[0]);
        assert_eq!(lens.faces[0].radius, -before);

        let clamped = clamp_finite_radius(1.5, 40., p.half);
        assert_eq!(clamped, min_finite_radius(p.half));
        let clamped_neg = clamp_finite_radius(-1.5, -40., p.half);
        assert_eq!(clamped_neg, -min_finite_radius(p.half));
        lens.faces[0].radius = before;
        lens.faces[1].radius = -clamp_finite_radius(45., 45., p.half);
        assert!(lens.check(&p).is_ok());
    }
}
