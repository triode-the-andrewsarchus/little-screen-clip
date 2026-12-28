//! The swatch is a calibrated, virtual pair of crossed analyzers. It does
//! not place extra filters in the scene.
use super::{Ui, reset_field};
use clip_optics::photoelastic::{Load, Plate};
use egui::{Color32, ColorImage, Rect, Sense, TextureHandle, TextureOptions, Vec2};
use std::f64::consts::PI;

pub(super) fn controls(ui: &mut Ui, p: &mut Plate, angle: &mut f64, half: f64) {
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut p.load, Load::Hole, "Hole");
        ui.selectable_value(&mut p.load, Load::Bending, "Bending");
        ui.selectable_value(&mut p.load, Load::Uniform, "Tension");
        if ui
            .selectable_label(matches!(p.load, Load::Tensor { .. }), "Tensor")
            .clicked()
            && !matches!(p.load, Load::Tensor { .. })
        {
            p.load = Load::Tensor {
                transverse_mpa: 0.,
                shear_mpa: 2.,
            };
        }
    });
    let defaults = Plate::default();
    let label = match p.load {
        Load::Hole => "Remote stress",
        Load::Bending => "Edge stress",
        Load::Uniform => "Applied stress",
        Load::Tensor { .. } => "σ xx",
    };
    reset_field(
        ui,
        label,
        &mut p.stress_mpa,
        defaults.stress_mpa,
        -500.0..=500.,
        " MPa",
        0.01,
    );
    match &mut p.load {
        Load::Hole => {
            let mut radius = p.hole_radius * half;
            reset_field(
                ui,
                "Hole radius",
                &mut radius,
                defaults.hole_radius * half,
                0.02 * half..=0.8 * half,
                " mm",
                half * 0.001,
            );
            p.hole_radius = (radius / half).clamp(0.02, 0.8);
            ui.weak("Kirsch model for a small hole in a much larger sheet. The clear hole has no retardance.");
        }
        Load::Tensor {
            transverse_mpa,
            shear_mpa,
        } => {
            reset_field(ui, "σ yy", transverse_mpa, 0., -500.0..=500., " MPa", 0.01);
            reset_field(ui, "τ xy", shear_mpa, 2., -500.0..=500., " MPa", 0.01);
        }
        _ => {}
    }
    reset_field(
        ui,
        "Thickness",
        &mut p.thickness_mm,
        defaults.thickness_mm,
        0.01..=50.,
        " mm",
        0.01,
    );
    reset_field(
        ui,
        "Stress-optic C",
        &mut p.coefficient,
        defaults.coefficient,
        -200.0..=200.,
        " TPa⁻¹",
        0.1,
    );
    ui.weak("Δn = C (σ₁ − σ₂). Thin screen at normal incidence with zero mean phase. C is constant with wavelength.");
    ui.horizontal_wrapped(|ui| {
        ui.strong("Crossed analyzers · 0° / 90°");
        ui.weak(format!("Load {:.1}°", *angle));
        if ((*angle).abs() > 1e-3
            || (p.load == Load::Hole && (p.hole_radius - defaults.hole_radius).abs() > 1e-4))
            && ui.small_button("Reset").clicked()
        {
            *angle = 0.;
            if p.load == Load::Hole {
                p.hole_radius = defaults.hole_radius;
            }
        }
    });
    preview(ui, p, angle, half);
}

#[derive(Clone)]
struct Preview {
    key: (Plate, f64),
    texture: TextureHandle,
}

fn swatch(plate: Plate, angle: f64) -> ColorImage {
    const N: usize = 144;
    let mut image = ColorImage::filled([N, N], Color32::BLACK);
    let coord = |i: usize| (2. * i as f64 + 1.) / N as f64 - 1.;
    for (i, pixel) in image.pixels_mut().iter_mut().enumerate() {
        let s = plate.at([coord(i % N), coord(i / N)], angle);
        let a = (2. * s.axis_deg.to_radians()).sin().powi(2);
        let [r, g, b] = [650., 550., 460.].map(|nm| {
            let response = a * (PI * s.difference_nm / nm).sin().powi(2);
            egui::ecolor::gamma_u8_from_linear_f32(response as f32)
        });
        *pixel = Color32::from_rgb(r, g, b);
    }
    image
}

fn preview(ui: &mut Ui, p: &mut Plate, angle: &mut f64, half: f64) {
    let side = ui.available_width().clamp(40., 220.);
    let (rect, r) = ui
        .vertical_centered(|ui| ui.allocate_exact_size(Vec2::splat(side), Sense::click_and_drag()))
        .inner;
    let id = r.id;
    let center = rect.center();
    let radius = side * 0.5;
    let pointer = r
        .interact_pointer_pos()
        .or_else(|| r.hover_pos())
        .map(|pos| (pos - center) / radius);
    if r.double_clicked() {
        *angle = 0.;
        p.hole_radius = Plate::default().hole_radius;
    } else if let Some(v) = pointer.filter(|_| r.clicked() || r.dragged()) {
        if ui.input(|i| i.modifiers.shift) && p.load == Load::Hole {
            p.hole_radius = (v.length() as f64).clamp(0.02, 0.8);
        } else if v.length() > 0.02 {
            *angle = (-(v.y as f64)).atan2(v.x as f64).to_degrees();
        }
    }
    let key = (*p, *angle);
    let texture = if let Some(cache) = ui
        .data(|d| d.get_temp::<Preview>(id))
        .filter(|v| v.key == key)
    {
        cache.texture
    } else {
        let texture =
            ui.ctx()
                .load_texture("photoelastic", swatch(*p, *angle), TextureOptions::LINEAR);
        ui.data_mut(|d| {
            d.insert_temp(
                id,
                Preview {
                    key,
                    texture: texture.clone(),
                },
            )
        });
        texture
    };
    let paint = ui.painter();
    paint.image(
        texture.id(),
        rect,
        Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
        Color32::WHITE,
    );
    if p.load == Load::Hole {
        paint.circle_stroke(
            center,
            radius * p.hole_radius as f32,
            (1., Color32::from_white_alpha(130)),
        );
    }
    let tip = center + Vec2::angled(-angle.to_radians() as f32) * radius * 0.91;
    paint.circle(tip, 4., Color32::WHITE, (1., Color32::BLACK));
    if let Some(v) = pointer {
        let s = p.at([v.x as f64, v.y as f64], *angle);
        let point = center + v * radius;
        let direction = Vec2::angled(-s.axis_deg.to_radians() as f32) * 9.;
        let line = [point - direction, point + direction];
        let paint = paint.with_clip_rect(rect);
        paint.line_segment(line, (3., Color32::BLACK));
        paint.line_segment(line, (1., Color32::WHITE));
        r.on_hover_text(format!("x {:+.2}, y {:+.2} mm\nσ₁ − σ₂ = {:.3} MPa · axis {:.2}°\nDelay {:+.2} nm · {:.3} waves at 550 nm",
            half*v.x as f64,half*v.y as f64,s.difference_mpa,s.axis_deg.rem_euclid(180.),s.difference_nm,s.difference_nm/550.));
    }
    ui.weak(if p.load == Load::Hole {
        "Drag: angle · Shift+drag: hole · Double-click: reset"
    } else {
        "Drag: rotate load · Double-click: reset"
    });
}
