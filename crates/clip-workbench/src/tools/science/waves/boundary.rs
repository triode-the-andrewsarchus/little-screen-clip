use super::{accent, field, format_unit, value};
use egui::{Align2, Color32, FontId, Sense, Ui, Vec2, vec2};

pub(super) struct Boundary {
    n1: f64,
    n2: f64,
    angle: f64,
    source: f64,
    observer: f64,
}
impl Default for Boundary {
    fn default() -> Self {
        Self {
            n1: 1.,
            n2: 1.5168,
            angle: 45.,
            source: 35.,
            observer: 0.,
        }
    }
}
fn shift(a: f64, b: f64, light: bool) -> f64 {
    let k = (1. + b) / (1. - a);
    if light {
        (k * (1. + a) / (1. - b)).sqrt()
    } else {
        k
    }
}
fn transmit(n1: f64, n2: f64, a: f64) -> Option<(f64, f64, f64)> {
    let sin_theta = n1 / n2 * a.sin();
    if sin_theta > 1. + 8. * f64::EPSILON {
        return None;
    }
    let theta = sin_theta.min(1.).asin();
    let reflect = |x: f64, y: f64| ((x - y) / (x + y)).powi(2);
    Some((
        theta,
        reflect(n1 * a.cos(), n2 * theta.cos()),
        reflect(n1 * theta.cos(), n2 * a.cos()),
    ))
}
impl Boundary {
    pub fn doppler(&mut self, ui: &mut Ui, c: f64, f: f64, medium: usize) {
        if medium == 3 {
            ui.label("Choose vacuum for light, or a mechanical medium for sound.");
            return;
        }
        let light = medium == 2;
        let limit = 0.99 * c;
        self.source = self.source.clamp(-limit, limit);
        self.observer = self.observer.clamp(-limit, limit);
        ui.horizontal_wrapped(|ui| {
            field(
                ui,
                "Source",
                &mut self.source,
                -0.99 * c..=0.99 * c,
                "m/s",
                c * 0.001,
            );
            field(
                ui,
                "Observer",
                &mut self.observer,
                -0.99 * c..=0.99 * c,
                "m/s",
                c * 0.001,
            );
            ui.weak("Positive speeds point toward each other · drag either marker");
        });
        let a = self.source / c;
        let b = self.observer / c;
        let k = shift(a, b, light);
        ui.horizontal_wrapped(|ui| {
            value(ui, "Received", format_unit(f * k, "Hz"));
            value(ui, "Shift", format_unit(f * (k - 1.), "Hz"));
            value(ui, "Ratio", format!("{k:.6}×"));
            ui.weak(if light {
                "Relativistic · collinear"
            } else {
                "Relative to the medium · subsonic"
            });
        });
        let (r, response) = ui.allocate_exact_size(
            vec2(
                ui.available_width(),
                (ui.clip_rect().bottom() - ui.cursor().top() - 12.).max(230.),
            ),
            Sense::click_and_drag(),
        );
        let p = ui.painter_at(r);
        p.rect_filled(r, 6., crate::tools::view::plot_bg(ui));
        let x = r.left() + r.width() * 0.35;
        let y = r.center().y;
        let start = egui::pos2(x, y);
        let end = egui::pos2(r.right() - r.width() * 0.15, y);
        if r.width() > 0.
            && let Some(pos) = response.interact_pointer_pos()
        {
            let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or(pos);
            if origin.x < (x + end.x) / 2. {
                self.source = (((pos.x - x) / (r.width() * 0.14)) as f64).clamp(-0.99, 0.99) * c;
            } else {
                self.observer =
                    (((end.x - pos.x) / (r.width() * 0.14)) as f64).clamp(-0.99, 0.99) * c;
            }
        }
        let step = r.width() / 19.
            * if light {
                (1. - a * a).sqrt().recip() as f32
            } else {
                1.
            };
        for i in 1..=32 {
            let d = i as f32 * step;
            p.circle_stroke(
                start - Vec2::X * (d * a as f32),
                d,
                (1.5, accent(ui).gamma_multiply(0.5)),
            );
        }
        for (center, v, label, color) in [
            (start, a, "Source", accent(ui)),
            (end, -b, "Observer", ui.visuals().warn_fg_color),
        ] {
            p.arrow(center, Vec2::X * (v as f32 * r.width() * 0.14), (3., color));
            p.circle_filled(center, 8., color);
            p.text(
                center + vec2(0., 15.),
                Align2::CENTER_TOP,
                label,
                FontId::proportional(16.),
                ui.visuals().text_color(),
            );
        }
    }
    pub fn refraction(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            field(ui, "Incident index", &mut self.n1, 1.0..=6., "", 0.001);
            if ui.button("Swap").clicked() {
                std::mem::swap(&mut self.n1, &mut self.n2);
            }
            field(ui, "Exit index", &mut self.n2, 1.0..=6., "", 0.001);
            for (label, n) in [
                ("Air", 1.),
                ("Water", 1.333),
                ("Crown", 1.5168),
                ("Diamond", 2.417),
            ] {
                ui.selectable_value(&mut self.n2, n, label);
            }
        });
        let brewster = (self.n2 / self.n1).atan().to_degrees();
        let critical = (self.n2 / self.n1).asin().to_degrees();
        ui.horizontal_wrapped(|ui| {
            field(ui, "Incidence", &mut self.angle, 0.0..=89.99, "°", 0.1);
            if ui.button(format!("Brewster  {brewster:.2}°")).clicked() {
                self.angle = brewster;
            }
            if self.n1 > self.n2 && ui.button(format!("Critical  {critical:.2}°")).clicked() {
                self.angle = critical;
            }
        });
        let (r, response) = ui.allocate_exact_size(
            vec2(
                ui.available_width(),
                (ui.clip_rect().bottom() - ui.cursor().top() - 64.).max(250.),
            ),
            Sense::click_and_drag(),
        );
        let center = r.center();
        let len = r.height().min(r.width()) * 0.39;
        if let Some(point) = response.interact_pointer_pos() {
            let v = point - center;
            self.angle = (v.x.abs().atan2(v.y.abs()).to_degrees() as f64).min(89.99);
        }
        let p = ui.painter_at(r);
        p.rect_filled(r, 6., crate::tools::view::plot_bg(ui));
        p.rect_filled(r.with_min_y(center.y), 0., accent(ui).gamma_multiply(0.12));
        let ink = ui.visuals().text_color();
        p.vline(center.x, r.y_range(), (1., ink.gamma_multiply(0.4)));
        p.hline(r.x_range(), center.y, (1., ink));
        let t = self.angle.to_radians();
        let tr = transmit(self.n1, self.n2, t);
        let ratio = tr.map_or(1., |(_, s, p)| (s + p) * 0.5);
        let orange = crate::tools::view::trace_color(ui, Color32::from_rgb(234, 141, 60));
        let blue = accent(ui);
        let draw = |angle: f64, direction: Vec2, color: Color32, power: f64, incoming: bool| {
            let unit = |a: f64| vec2(a.sin() as f32, a.cos() as f32) * direction;
            let arc = (0..=40)
                .map(|i| center + unit(angle * i as f64 / 40.) * (len * 0.31))
                .collect();
            p.add(egui::Shape::line(arc, (1.6, color)));
            let end = unit(angle) * len;
            let stroke = (1.5 + power as f32 * 2., color);
            p.line_segment([center, center + end], stroke);
            let head = end.normalized() * if incoming { -1. } else { 1. };
            let tip = center + end * 0.72;
            for side in [-1., 1.] {
                p.line_segment([tip, tip - head * 13. + head.rot90() * side * 6.], stroke);
            }
        };
        draw(t, vec2(-1., -1.), blue, 1., true);
        if ratio > 1e-12 {
            draw(t, vec2(1., -1.), orange, ratio, false);
        }
        if let Some((a, _, _)) = tr {
            draw(a, vec2(1., 1.), blue, 1. - ratio, false);
        }
        for (pt, anchor, color, label) in [
            (
                r.min + vec2(12., 12.),
                Align2::LEFT_TOP,
                blue,
                format!("Incident  {:.2}°   ·   n = {:.4}", self.angle, self.n1),
            ),
            (
                r.right_top() + vec2(-12., 12.),
                Align2::RIGHT_TOP,
                orange,
                format!("Reflected  {:.2}%", 100. * ratio),
            ),
            (
                r.left_center() + vec2(12., 12.),
                Align2::LEFT_TOP,
                ink,
                tr.map_or("Total internal reflection".to_owned(), |(a, _, _)| {
                    format!("Refracted  {:.2}°   ·   n = {:.4}", a.to_degrees(), self.n2)
                }),
            ),
            (
                r.right_bottom() - vec2(12., 12.),
                Align2::RIGHT_BOTTOM,
                ink,
                "Drag to change incidence".to_owned(),
            ),
        ] {
            p.text(pt, anchor, label, FontId::proportional(15.), color);
        }
        let (_, s, p) = tr.unwrap_or((0., 1., 1.));
        ui.horizontal_wrapped(|ui| {
            for (name, v) in [
                ("s reflection", s),
                ("p reflection", p),
                ("Unpolarized transmission", 1. - ratio),
            ] {
                value(ui, name, format!("{:.2}%", 100. * v));
            }
        });
    }
}
#[test]
fn angle_and_doppler_limits() {
    assert!(transmit(1.5, 1., 0.9).is_none());
    assert!(transmit(1., 1.5, 1.5_f64.atan()).unwrap().2 < 1e-15);
    assert!((shift(0.5, 0., false) - 2.).abs() < 1e-6);
    assert!((shift(0.5, -0.5, true) - 1.).abs() < 1e-6);
}
