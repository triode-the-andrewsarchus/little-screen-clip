//! Diffraction and sampling at infinity focus, incoherent monochromatic light.
use super::bench::{reset_field, section};
use super::{Optics, accent, value, view};
use egui::{Align2, Color32, FontId, Rect, Sense, Shape, Ui, pos2, vec2};
use std::f64::consts::PI;

#[derive(Clone, Copy)]
struct Sampling {
    pitch: f64,
    wavelength: f64,
}
impl Sampling {
    fn diameter(self, n: f64) -> f64 {
        2.44 * self.wavelength * n
    }
    fn nyquist(self) -> f64 {
        500. / self.pitch
    }
    fn cutoff(self, n: f64) -> f64 {
        1000. / (self.wavelength * n)
    }
    fn contrast(self, n: f64) -> f64 {
        let q = (self.nyquist() / self.cutoff(n)).min(1.);
        circular_contrast(q)
    }
}
pub(super) fn circular_contrast(q: f64) -> f64 {
    let q = q.clamp(0., 1.);
    (2. / PI) * (q.acos() - q * (1. - q * q).sqrt())
}
// Series for 2 J1(x) / x. Only draw the central disk and first few rings.
fn airy(x: f64) -> f64 {
    let mut term = 1.;
    let mut sum = term;
    for k in 1..=42 {
        term *= -x * x / (4. * k as f64 * (k + 1) as f64);
        sum += term;
        if term.abs() < 1e-15 {
            break;
        }
    }
    sum * sum
}
impl Optics {
    pub(super) fn diffraction(&mut self, ui: &mut Ui, height: f32) {
        let left_w = (ui.available_width() * 0.34).clamp(330., 420.);
        crate::tools::layout::split(ui, height, left_w, |left, right| {
            left.spacing_mut().item_spacing.y = 6.;
            let dirty = (self.focal - 50.).abs() > 1e-6
                || (self.aperture - 2.8).abs() > 1e-6
                || (self.wavelength - 550.).abs() > 1e-6
                || (self.sensor - 36.).abs() > 1e-6
                || (self.height - 24.).abs() > 1e-6
                || (self.pitch - 4.).abs() > 1e-6;
            let summary = format!(
                "{:.0} mm · f/{:.1} · {:.2} µm",
                self.focal, self.aperture, self.pitch
            );
            section(
                left,
                "optics-diff-camera",
                "Camera & sensor",
                &summary,
                dirty,
                true,
                |ui| {
                    ui.horizontal_wrapped(|ui| {
                        self.sensor_presets(ui);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Reset").clicked() {
                                self.focal = 50.;
                                self.aperture = 2.8;
                                self.wavelength = 550.;
                                self.sensor = 36.;
                                self.height = 24.;
                                self.pitch = 4.;
                            }
                        });
                    });
                    ui.separator();
                    reset_field(
                        ui,
                        "Focal length",
                        &mut self.focal,
                        50.,
                        1.0..=2000.,
                        "mm",
                        0.5,
                    );
                    reset_field(
                        ui,
                        "Aperture (f/)",
                        &mut self.aperture,
                        2.8,
                        0.5..=128.,
                        "",
                        0.1,
                    );
                    reset_field(
                        ui,
                        "Wavelength",
                        &mut self.wavelength,
                        550.,
                        380.0..=780.,
                        "nm",
                        1.,
                    );
                    reset_field(
                        ui,
                        "Sensor width",
                        &mut self.sensor,
                        36.,
                        0.1..=400.,
                        "mm",
                        0.1,
                    );
                    reset_field(
                        ui,
                        "Sensor height",
                        &mut self.height,
                        24.,
                        0.1..=400.,
                        "mm",
                        0.1,
                    );
                    reset_field(
                        ui,
                        "Pixel pitch",
                        &mut self.pitch,
                        4.,
                        0.5..=50.,
                        "µm",
                        0.05,
                    );
                },
            );
            self.equivalence(left);
            let model = Sampling {
                pitch: self.pitch,
                wavelength: self.wavelength / 1000.,
            };
            let n = self.aperture;
            right.horizontal_wrapped(|ui| {
                value(
                    ui,
                    "Airy diameter",
                    format!(
                        "{:.2} µm · {:.2} px",
                        model.diameter(n),
                        model.diameter(n) / self.pitch
                    ),
                );
                ui.separator();
                value(
                    ui,
                    "Nyquist contrast",
                    format!("{:.1}%", 100. * model.contrast(n)),
                );
            });
            let sampling_info = |ui: &mut Ui, stride: usize| {
                ui.strong("Sensor sampling");
                value(ui, "Nyquist", format!("{:.1} lp/mm", model.nyquist()));
                value(
                    ui,
                    "Optical cutoff",
                    format!("{:.1} lp/mm", model.cutoff(n)),
                );
                value(
                    ui,
                    "Two-pixel disk",
                    format!("f/{:.2}", self.pitch * 2. / model.diameter(1.)),
                );
                if stride == 1 {
                    ui.weak("Each square is one pixel.");
                } else {
                    ui.weak(format!("Each square spans {stride} × {stride} pixels."));
                }
                ui.weak("First dark ring in cyan. Display gamma lifts faint rings.");
            };
            let wide = right.available_width() >= 560.;
            let spot_budget = if wide {
                ((height - 96.) * 0.48)
                    .min(right.available_width() * 0.46)
                    .clamp(150., 360.)
            } else {
                ((height - 160.) * 0.36)
                    .min(right.available_width() - 20.)
                    .clamp(140., 280.)
            };
            if wide {
                right.horizontal(|ui| {
                    let stride = model.spot(ui, spot_budget, n);
                    ui.vertical(|ui| sampling_info(ui, stride));
                });
            } else {
                let stride = model.spot(right, spot_budget, n);
                sampling_info(right, stride);
            }
            right.add_space(4.);
            right.strong("Contrast at sensor Nyquist · drag to stop down");
            let chart_h = if wide {
                (height - spot_budget - 115.).clamp(160., 340.)
            } else {
                (height - spot_budget - 230.).clamp(150., 280.)
            };
            model.chart(right, chart_h, &mut self.aperture);
        });
    }
    fn equivalence(&self, ui: &mut Ui) {
        let diagonal = self.sensor.hypot(self.height);
        let crop = 36_f64.hypot(24.) / diagonal;
        section(
            ui,
            "optics-diff-equiv",
            "Full-frame equivalence",
            &format!("{crop:.2}× crop"),
            false,
            true,
            |ui| {
                value(
                    ui,
                    "Sensor pixels",
                    format!("{:.1} MP", self.sensor * self.height / self.pitch.powi(2)),
                );
                value(
                    ui,
                    "Diagonal FoV",
                    format!(
                        "{:.2}°",
                        2. * (diagonal / (2. * self.focal)).atan().to_degrees()
                    ),
                );
                value(ui, "Crop factor", format!("{crop:.3}×"));
                ui.separator();
                ui.strong("Equivalent on 36 × 24 mm");
                value(ui, "Field of view", format!("{:.2} mm", self.focal * crop));
                value(
                    ui,
                    "Depth of field",
                    format!("f/{:.2}", self.aperture * crop),
                );
                ui.weak("Same position and diagonal framing, at ordinary shooting distances. Exposure still follows the actual f-number.");
            },
        );
    }
}
impl Sampling {
    fn spot(self, ui: &mut Ui, side: f32, n: f64) -> usize {
        let (r, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
        let p = ui.painter_at(r);
        p.rect_filled(r, 5., Color32::from_gray(14));
        let center = r.center();
        // At slow apertures cap the extent of the grid instead of drawing
        // hundreds of subpixel sensor lines.
        let width = (self.diameter(n) / self.pitch * 1.65).ceil() as usize;
        let stride = width.div_ceil(35);
        let cells = (width.div_ceil(stride) | 1).max(7);
        let pixel = side / (cells * stride) as f32;
        let scale = (self.wavelength * n / (PI * self.pitch)) as f32 * pixel;
        let limit = (16. * scale).min(side * 0.72);
        for i in (1..=240).rev() {
            let radius = limit * i as f32 / 240.;
            let intensity = airy(((radius - limit / 480.) / scale) as f64);
            let gray = (14. + 241. * intensity.powf(0.37)).round() as u8;
            p.circle_filled(center, radius, Color32::from_gray(gray));
        }
        let stroke = (1., Color32::from_white_alpha(65));
        for i in 1..cells {
            let xy = r.min + egui::Vec2::splat((i * stride) as f32 * pixel);
            p.vline(xy.x, r.y_range(), stroke);
            p.hline(r.x_range(), xy.y, stroke);
        }
        p.circle_stroke(
            center,
            3.831706 * scale,
            (1.4, Color32::from_rgb(72, 212, 247)),
        );
        stride
    }
    fn chart(self, ui: &mut Ui, h: f32, n: &mut f64) {
        let (r, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click_and_drag());
        let p = ui.painter_at(r);
        p.rect_filled(r, 5., view::plot_bg(ui));
        let axes = Rect::from_min_max(r.min + vec2(49., 17.), r.max - vec2(29., 27.));
        let ink = ui.visuals().text_color();
        let color = accent(ui);
        let point = |f: f64| {
            pos2(
                axes.left() + axes.width() * (f.log2() as f32 + 1.) / 8.,
                axes.bottom() - axes.height() * self.contrast(f) as f32,
            )
        };
        if (response.clicked() || response.dragged())
            && let Some(at) = response.interact_pointer_pos()
        {
            let t = ((at.x - axes.left()) / axes.width()).clamp(0., 1.);
            *n = (2_f64.powf(8. * t as f64 - 1.) * 10.).round() / 10.;
        }
        for i in 0..=4 {
            let y = axes.bottom() - axes.height() * i as f32 / 4.;
            p.hline(axes.x_range(), y, (1., view::plot_grid(ui)));
            p.text(
                pos2(axes.left() - 5., y),
                Align2::RIGHT_CENTER,
                format!("{}%", i * 25),
                FontId::monospace(11.),
                ink,
            );
        }
        for i in -1..=7 {
            let f = 2_f64.powi(i);
            p.text(
                pos2(point(f).x, axes.bottom() + 5.),
                Align2::CENTER_TOP,
                format!("f/{f}"),
                FontId::monospace(11.),
                ink,
            );
        }
        let curve = (0..=256)
            .map(|i| point(2_f64.powf(i as f64 / 32. - 1.)))
            .collect();
        p.add(Shape::line(curve, (2., color)));
        let here = point(*n);
        p.vline(here.x, axes.y_range(), (1., ink));
        p.circle_filled(here, 4., ink);
        if response.hovered()
            && let Some(pos) = response.hover_pos()
            && axes.contains(pos)
        {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            let t = ((pos.x - axes.left()) / axes.width()).clamp(0., 1.);
            let hf = (2_f64.powf(8. * t as f64 - 1.) * 10.).round() / 10.;
            let hp = point(hf);
            p.vline(hp.x, axes.y_range(), (1., color.gamma_multiply(0.45)));
            p.circle_stroke(hp, 4.5, (1.5, color));
            p.text(
                pos2((hp.x + 8.).min(axes.right() - 78.), axes.top() + 6.),
                Align2::LEFT_TOP,
                format!("f/{hf:.1} · {:.1}%", 100. * self.contrast(hf)),
                FontId::monospace(11.),
                ink,
            );
        } else if response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        response.on_hover_text("Ideal circular aperture, incoherent light. Lens aberrations, focus errors, sensor filters and pixel integration can reduce real contrast.");
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn airy_zeros_sampling_and_cutoff() {
        let s = Sampling {
            pitch: 4.,
            wavelength: 0.55,
        };
        assert_eq!(s.nyquist(), 125.);
        assert!((s.diameter(8.) - 10.736).abs() < 1e-9);
        assert_eq!(s.contrast(16.), 0.);
        assert!((s.contrast(4. / 0.55) - 0.391).abs() < 0.001);
        assert_eq!(airy(0.), 1.);
        for zero in [3.831706, 7.015587, 10.173468] {
            assert!(airy(zero) < 1e-10);
        }
    }
}
