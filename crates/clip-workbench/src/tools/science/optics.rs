//! Thin-lens photography and an interactive radial distortion chart.
use super::{accent, choices, field, ratio, value};
use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};

pub(super) struct Optics {
    focal: f64,
    aperture: f64,
    distance: f64,
    sensor: f64,
    height: f64,
    coc: f64,
    wavelength: f64,
    diagram: usize,
    radial: f64,
    second: f64,
    ca: f64,
    center: Vec2,
    original: bool,
    dispersion: f64,
}

impl Default for Optics {
    fn default() -> Self {
        Self {
            focal: 50.,
            aperture: 2.8,
            distance: 3.,
            sensor: 36.,
            height: 24.,
            coc: 0.03,
            wavelength: 550.,
            diagram: 0,
            radial: -0.19,
            second: 0.035,
            ca: 0.016,
            center: Vec2::ZERO,
            original: true,
            dispersion: 0.012,
        }
    }
}

struct Focus {
    image: f64,
    hyperfocal: f64,
    near: f64,
    far: f64,
    magnification: f64,
}

fn focus(f: f64, n: f64, c: f64, d: f64) -> Focus {
    let h = f * f / (n * c);
    let image = f * d / (d - f);
    Focus {
        image,
        hyperfocal: h + f,
        near: h * d / (h + d - f),
        far: if d >= h + f {
            f64::INFINITY
        } else {
            h * d / (h - d + f)
        },
        magnification: image / d,
    }
}

fn distance(mm: f64) -> String {
    if mm.is_infinite() {
        return "∞".to_string();
    }
    if mm < 1000. {
        format!("{mm:.2} mm")
    } else {
        format!("{:.3} m", mm / 1000.)
    }
}

const CHANNELS: [(Color32, f32); 3] = [
    (Color32::from_rgb(234, 81, 81), 1.),
    (Color32::from_rgb(63, 185, 111), 0.),
    (Color32::from_rgb(63, 156, 245), -1.),
];

impl Optics {
    pub(super) fn show(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            choices(
                ui,
                &mut self.diagram,
                &["Distortion grid", "Chromatic focus"],
            );
            ui.separator();
            for (name, w, h, c) in [
                ("Full frame", 36., 24., 0.03),
                ("APS-C", 23.6, 15.7, 0.02),
                ("Micro 4/3", 17.3, 13., 0.015),
            ] {
                if ui
                    .selectable_label(self.sensor == w && self.height == h, name)
                    .clicked()
                {
                    self.sensor = w;
                    self.height = h;
                    self.coc = c;
                }
            }
            if ui.button("Reset").clicked() {
                *self = Self::default();
            }
        });
        ui.separator();
        ui.columns(2, |cols| {
            self.lens(&mut cols[0]);
            if self.diagram == 0 {
                self.distortion(&mut cols[1]);
            } else {
                self.chromatic(&mut cols[1]);
            }
        });
    }

    fn lens(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 4.;
        ui.columns(2, |cols| {
            let [lens, sensor] = cols else { return };
            lens.strong("Lens");
            field(
                lens,
                "Focal length",
                &mut self.focal,
                1.0..=2000.,
                "mm",
                0.5,
            );
            field(lens, "Aperture", &mut self.aperture, 0.5..=128., "", 0.1);
            field(
                lens,
                "Subject distance",
                &mut self.distance,
                0.001..=1e6,
                "m",
                0.05,
            );
            field(
                lens,
                "Wavelength",
                &mut self.wavelength,
                380.0..=780.,
                "nm",
                1.,
            );
            sensor.strong("Sensor");
            field(sensor, "Width", &mut self.sensor, 0.1..=400., "mm", 0.1);
            field(sensor, "Height", &mut self.height, 0.1..=400., "mm", 0.1);
            field(
                sensor,
                "Circle of confusion",
                &mut self.coc,
                0.0001..=1.,
                "mm",
                0.001,
            );
        });
        ui.separator();
        let f = self.focal;
        let d = self.distance * 1000.;
        let angle = |size: f64| 2. * (size / (2. * f)).atan().to_degrees();
        value(
            ui,
            "Angle of view",
            format!("{:.2}° × {:.2}°", angle(self.sensor), angle(self.height)),
        );
        value(
            ui,
            "Full-frame equivalent",
            format!(
                "{:.2} mm",
                f * 36_f64.hypot(24.) / self.sensor.hypot(self.height)
            ),
        );
        value(ui, "Entrance pupil", distance(f / self.aperture));
        let airy = 2.44 * self.aperture * self.wavelength * 0.001;
        value(
            ui,
            "Airy disk at infinity",
            format!("{airy:.2} µm diameter"),
        );
        if d <= f {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Move the subject beyond the focal length for a real image.",
            );
            return;
        }
        let s = focus(f, self.aperture, self.coc, d);
        ui.separator();
        value(
            ui,
            "Depth of field",
            format!("{} – {}", distance(s.near), distance(s.far)),
        );
        value(ui, "Hyperfocal distance", distance(s.hyperfocal));
        value(ui, "Image distance", distance(s.image));
        value(ui, "Magnification", format!("{:.5}×", s.magnification));
        value(
            ui,
            "Frame at subject",
            format!(
                "{} × {}",
                distance(self.sensor / s.magnification),
                distance(self.height / s.magnification)
            ),
        );
        ui.weak("Thin lens · nominal angles at infinity · geometric depth of field");
    }

    fn distortion(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for (label, k1, k2) in [
                ("Straight", 0., 0.),
                ("Barrel", -0.22, 0.03),
                ("Pincushion", 0.16, 0.),
                ("Mustache", -0.18, 0.21),
            ] {
                if ui
                    .selectable_label(self.radial == k1 && self.second == k2, label)
                    .clicked()
                {
                    self.radial = k1;
                    self.second = k2;
                }
            }
            ui.checkbox(&mut self.original, "Reference");
        });
        let size = vec2(
            ui.available_width(),
            (ui.clip_rect().height() - 310.).clamp(170., 480.),
        );
        let (bounds, r) = ui.allocate_exact_size(size, Sense::click_and_drag());
        if let Some(pos) = r.interact_pointer_pos() {
            self.center =
                ((pos - bounds.center()) / size).clamp(Vec2::splat(-0.38), Vec2::splat(0.38));
        }
        if r.double_clicked() {
            self.center = Vec2::ZERO;
        }
        r.on_hover_text("Drag the optical center. Double-click to recenter.");
        self.grid(ui, bounds);
        ui.spacing_mut().slider_width = (ui.available_width() * 0.46).min(280.);
        ratio(ui, "Radial k₁", &mut self.radial, -0.45..=0.45);
        ratio(ui, "Radial k₂", &mut self.second, -0.25..=0.25);
        ratio(ui, "Lateral color", &mut self.ca, -0.06..=0.06);
        let k1 = self.radial - self.ca.abs();
        let k2 = self.second;
        let min = if k2 > 0. {
            (-3. * k1 / (10. * k2)).clamp(0., 1.)
        } else {
            1.
        };
        if 1. + 3. * k1 * min + 5. * k2 * min * min <= 0. {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Grid folds at this setting. The radial map is no longer one-to-one.",
            );
        }
        ui.weak("Drag the center to shift distortion. Lateral color separates red and blue near the edges.");
        ui.monospace("r′ = r (1 + k₁ r² + k₂ r⁴)");
    }

    fn grid(&self, ui: &Ui, bounds: Rect) {
        let p = ui.painter_at(bounds);
        p.rect_filled(bounds, 5., Color32::from_rgb(20, 24, 31));
        let center = bounds.center() + bounds.size() * self.center;
        let frame = bounds.shrink(16.);
        let corners = [frame.min, frame.max, frame.left_bottom(), frame.right_top()];
        let radius = corners
            .iter()
            .map(|c| c.distance(center))
            .fold(1., f32::max);
        for vertical in [true, false] {
            let count = if vertical { 14 } else { 8 };
            for step in 0..=count {
                let t = step as f32 / count as f32;
                let grid_point =
                    |u| frame.min + frame.size() * if vertical { vec2(t, u) } else { vec2(u, t) };
                if self.original {
                    p.line_segment(
                        [grid_point(0.), grid_point(1.)],
                        (1., Color32::from_gray(59)),
                    );
                }
                for (color, channel) in CHANNELS {
                    let k1 = self.radial as f32 + channel * self.ca as f32;
                    let line = (0..=60)
                        .map(|i| {
                            let v = grid_point(i as f32 / 60.) - center;
                            let r2 = v.length_sq() / (radius * radius);
                            center + v * (1. + r2 * (k1 + self.second as f32 * r2))
                        })
                        .collect();
                    let ink = if self.ca == 0. { Color32::WHITE } else { color };
                    p.add(egui::Shape::line(line, Stroke::new(1.5, ink)));
                    if self.ca == 0. {
                        break;
                    }
                }
            }
        }
        p.circle_filled(center, 4., Color32::WHITE);
        p.circle_stroke(center, 7., (1., Color32::WHITE));
    }

    fn chromatic(&mut self, ui: &mut Ui) {
        ui.strong("Longitudinal chromatic aberration");
        let f = self.focal;
        let d = self.distance * 1000.;
        if d <= f * (1. + self.dispersion) {
            ui.label("Move the subject past every focal plane.");
            return;
        }
        let v = |x: f64| d * x / (d - x);
        let plane = v(f);
        let pupil = f / self.aperture;
        let (rect, _) = ui.allocate_exact_size(
            vec2(
                ui.available_width(),
                (ui.clip_rect().height() - 335.).clamp(170., 460.),
            ),
            Sense::hover(),
        );
        let p = ui.painter_at(rect);
        let cy = rect.center().y;
        let x =
            |z: f64| rect.left() + 20. + (rect.width() - 40.) * ((z / plane - 0.86) / 0.28) as f32;
        p.rect_filled(rect, 5., Color32::from_rgb(20, 24, 31));
        p.hline(rect.x_range(), cy, (1., Color32::GRAY));
        p.vline(x(plane), rect.y_range(), (1., Color32::LIGHT_GRAY));
        p.text(
            pos2(x(plane), rect.top() + 8.),
            Align2::CENTER_TOP,
            "Sensor",
            FontId::proportional(13.),
            Color32::WHITE,
        );
        for (color, index) in CHANNELS {
            let focal = f * (1. + self.dispersion * f64::from(index));
            let at = v(focal);
            for s in [-1., 1.] {
                let ray = |z| {
                    pos2(
                        x(z),
                        cy + s * (pupil / 2. * (1. - z / at) / f * 1600.) as f32,
                    )
                };
                p.line_segment([ray(plane * 0.86), ray(plane * 1.14)], (2., color));
            }
            p.circle_filled(pos2(x(at), cy), 4., color);
        }
        ratio(ui, "Focal shift ±", &mut self.dispersion, 0.0..=0.05);
        for (name, index) in [("Red", 1.), ("Green", 0.), ("Blue", -1.)] {
            let at = v(f * (1. + index * self.dispersion));
            let blur = pupil * (1. - plane / at).abs();
            value(
                ui,
                name,
                format!("{at:.3} mm focus · {:.2} µm blur diameter", blur * 1000.),
            );
        }
        ui.colored_label(
            accent(ui),
            "Stop down the lens to reduce the defocus circles.",
        );
        ui.weak("Illustrative dispersion model. Different wavelengths come to focus at different distances. The green image is in focus at the sensor. Vertical scale is exaggerated.");
    }
}

#[test]
fn fifty_millimeter_thin_lens() {
    let s = focus(50., 2.8, 0.03, 3000.);
    assert!((s.hyperfocal - 29811.904762).abs() < 0.001);
    assert!((s.image - 50.847458).abs() < 0.001);
    assert!((s.near - 2729.45).abs() < 0.1);
    assert!(focus(50., 2.8, 0.03, s.hyperfocal).far.is_infinite());
}
