//! Angular integration of the irradiance from independently illuminated
//! objects. Coordinates in the graph are transverse direction cosines.
use super::super::super::imaging::plots::{AQUA, GOLD};
use super::*;
use clip_optics::illumination::{Mode as Direction, Profile, Source};
use egui::{Color32, Sense, Vec2, pos2, vec2};

fn profile(ui: &mut Ui, source: &mut Source) {
    let label = ui.strong("Illumination");
    let choices = [
        (Profile::Point, "Point · coherent"),
        (Profile::Pair, "Two independent points"),
        (Profile::Disk, "Uniform disk"),
        (Profile::Annulus, "Annular source"),
        (Profile::Gaussian, "Gaussian source"),
    ];
    let title = choices
        .iter()
        .find(|(v, _)| *v == source.profile)
        .unwrap()
        .1;
    ComboBox::from_id_salt("illumination-profile")
        .selected_text(title)
        .width(ui.available_width().min(252.))
        .show_ui(ui, |ui| {
            for (p, label) in choices {
                ui.selectable_value(&mut source.profile, p, label);
            }
        })
        .response
        .labelled_by(label.id);
}

fn distribution(ui: &mut Ui, source: &mut Source, modes: &[Direction]) {
    let size = ui.available_width().clamp(60., 188.);
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click_and_drag());
    let p = ui.painter_at(rect);
    let extent = modes
        .iter()
        .flat_map(|m| m.direction.map(f64::abs))
        .fold(0.001_f64, f64::max)
        * 1000.;
    // Stay at one scale while dragging through the center.
    let span = 2_f64.powf((extent * 1.1).log2().ceil());
    let scale = 0.5 * size / span as f32;
    let origin = rect.center();
    p.rect_filled(rect, 4., Color32::from_rgb(18, 25, 34));
    for v in [Vec2::X, Vec2::Y] {
        let axis = v * size * 0.5;
        p.line_segment([origin - axis, origin + axis], (1., Color32::from_gray(72)));
    }
    let peak = modes[0].weight;
    for m in modes {
        let [x, y] = m.direction.map(|a| (a * 1000.) as f32 * scale);
        p.circle_filled(
            origin + vec2(x, y),
            1.25 + 3.5 * (m.weight / peak).sqrt() as f32,
            AQUA,
        );
    }
    let [x, y] = source.center.map(|v| v as f32 * scale);
    let center = origin + vec2(x, y);
    p.circle_stroke(center, 6., (1.4, GOLD));
    if source.extended() {
        p.circle_stroke(
            center,
            source.radius as f32 * scale,
            (1., GOLD.gamma_multiply(0.6)),
        );
    }
    if response.double_clicked() {
        source.center = [0.; 2];
    } else if response.dragged() {
        let delta = response.drag_delta() / scale;
        for (v, d) in source.center.iter_mut().zip([delta.x, delta.y]) {
            *v = (*v + f64::from(d)).clamp(-500., 500.);
        }
    }
    ui.weak(format!(
        "±{span} × 10⁻³ NA · drag to tilt · double-click to center"
    ));
}

fn extent(ui: &mut Ui, source: &mut Source) {
    let name = match source.profile {
        Profile::Pair => "Half separation",
        Profile::Gaussian => "Std. deviation",
        Profile::Point => return,
        _ => "Outer radius",
    };
    number(ui, name, &mut source.radius, 0.0..=500., "", 0.01);
    if source.profile == Profile::Pair {
        number(
            ui,
            "Azimuth",
            &mut source.azimuth_deg,
            -180.0..=180.,
            "°",
            0.5,
        );
        return;
    }
    if source.profile == Profile::Annulus {
        ui.add(Slider::new(&mut source.inner, 0.0..=1.).text("Inner fraction"));
    }
    ui.add(Slider::new(&mut source.order, 1..=7).text("Angular order"));
    ui.weak("Increase order until the image stabilizes. Each direction adds one propagation per wavelength.");
}

fn visibility(ui: &mut Ui, modes: &[Direction], width_mm: f64, nm: f64) {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 58.), Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 4., ui.visuals().extreme_bg_color);
    let coherence = |d: f64, k: usize| {
        modes
            .iter()
            .map(|m| {
                C::from_polar(
                    m.weight,
                    std::f64::consts::TAU * d * m.spatial_frequency(nm)[k],
                )
            })
            .sum::<C>()
            .norm()
    };
    for (k, color) in [(0, AQUA), (1, GOLD)] {
        let points = (0..=100)
            .map(|j| {
                let t = f64::from(j) / 100.;
                pos2(
                    rect.left() + rect.width() * t as f32,
                    rect.bottom() - 2. - (rect.height() - 4.) * coherence(t * width_mm, k) as f32,
                )
            })
            .collect();
        p.add(egui::Shape::line(points, (1.4, color)));
    }
    let t = response
        .hover_pos()
        .map_or(0.5, |pos| (pos.x - rect.left()) / rect.width());
    let d = f64::from(t) * width_mm;
    p.vline(
        rect.left() + t * rect.width(),
        rect.y_range(),
        (1., Color32::GRAY),
    );
    ui.horizontal_wrapped(|ui| {
        ui.label(format!("|γ| at {d:.3} mm"));
        ui.colored_label(AQUA, format!("X {:.3}", coherence(d, 0)));
        ui.colored_label(GOLD, format!("Y {:.3}", coherence(d, 1)));
    });
    ui.weak(format!("Angular source alone · separation 0–{width_mm:.3} mm at {nm:.1} nm. Hover to read equal-slit visibility."));
}

pub(super) fn controls(ui: &mut Ui, s: &mut Settings, nm: f64) {
    ui.separator();
    let reference = s.reference_nm(nm);
    let pair = s.jones_relay();
    let source = &mut s.illumination;
    if !pair {
        profile(ui, source);
    }
    if !pair && source.profile != Profile::Point {
        ui.weak(
            "Each direction illuminates the same object. The detector sums weighted intensities.",
        );
    }
    ui.collapsing("Aim source · 10⁻³ NA", |ui| {
        if let Ok(modes) = source.modes() {
            distribution(ui, source, &modes);
        }
        for (v, label) in source.center.iter_mut().zip(["Tilt X", "Tilt Y"]) {
            number(ui, label, v, -500.0..=500., "", 0.01);
        }
    });
    if pair {
        return;
    }
    extent(ui, source);
    if source.extended() {
        match source.modes() {
            Ok(modes) => {
                ui.label(format!("{} independent directions · 10⁻³ NA", modes.len()));
                ui.collapsing("Spatial coherence", |ui| {
                    visibility(ui, &modes, s.width_mm, reference)
                });
            }
            Err(message) => {
                ui.colored_label(ui.visuals().warn_fg_color, message);
            }
        }
    }
    ui.add(Slider::new(&mut s.coherent, 0.0..=1.).text("Source share"));
    if s.coherent < 1. {
        ui.weak("The remaining power comes from independent pixels. Use an ideal relay with a fixed mask.");
    }
}
