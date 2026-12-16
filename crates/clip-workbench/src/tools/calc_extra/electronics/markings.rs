//! Recognizable package silhouettes keep ambiguous markings tied to a part type.
use super::{Electronics, Ui, decode, field, room, view};
use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, StrokeKind, vec2};

fn package(ui: &Ui, rect: Rect, label: &str, code: &str) {
    let p = ui.painter_at(rect);
    let center = rect.center();
    let lead = Stroke::new(3., Color32::GRAY);
    let mut size = vec2(104., rect.height().min(57.));
    let (body, ink) = match label {
        "Capacitor" => {
            for off in [-29., 29.] {
                p.vline(center.x + off, center.y..=rect.bottom(), lead);
            }
            size.y *= 0.78;
            (Color32::from_rgb(243, 174, 54), Color32::BLACK)
        }
        "Inductor" => {
            p.hline(rect.x_range(), center.y, lead);
            (Color32::from_gray(100), Color32::WHITE)
        }
        _ => {
            let casing = Rect::from_center_size(center, size + vec2(27., 0.));
            p.rect_filled(casing, 4., Color32::from_gray(176));
            (Color32::from_gray(48), Color32::WHITE)
        }
    };
    let part = Rect::from_center_size(center, size);
    p.rect_filled(part, if label == "Inductor" { 18. } else { 4. }, body);
    if label == "Inductor" {
        p.rect_stroke(
            part.shrink(4.),
            16.,
            Stroke::new(2., Color32::from_gray(125)),
            StrokeKind::Inside,
        );
    }
    let points = (120. / code.chars().count().max(1) as f32).clamp(10., 23.);
    ui.painter_at(part).text(
        center,
        Align2::CENTER_CENTER,
        code,
        FontId::monospace(points),
        ink,
    );
}

fn decoded(ui: &mut Ui, code: &str, height: f32) {
    let matches = decode(code);
    if matches.is_empty() {
        ui.weak("Enter a printed value, SMD marking or EIA-96 code.");
        return;
    }
    for (label, value) in matches {
        let (r, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
        let p = ui.painter_at(r);
        p.rect_filled(
            r,
            6.,
            if response.hovered() {
                ui.visuals().widgets.hovered.bg_fill
            } else {
                view::plot_bg(ui)
            },
        );
        let left = r.left_center();
        package(
            ui,
            Rect::from_center_size(left + vec2(93., 0.), vec2(146., height - 10.)),
            label,
            code,
        );
        p.text(
            left + vec2(190., -5.),
            Align2::LEFT_BOTTOM,
            label,
            FontId::proportional(16.),
            ui.visuals().text_color(),
        );
        let text = ((r.width() - 201.) / (value.chars().count() as f32 * 0.64)).clamp(12., 22.);
        p.text(
            left + vec2(190., 0.),
            Align2::LEFT_TOP,
            &value,
            FontId::monospace(text),
            ui.visuals().hyperlink_color,
        );
        if response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(format!("Copy {value}"))
            .clicked()
        {
            ui.ctx().copy_text(value);
        }
    }
}

fn explanation(ui: &mut Ui, code: &str) {
    let (short, _) = super::tolerance(code);
    if (3..=4).contains(&short.len()) && short.bytes().all(|n| n.is_ascii_digit()) {
        let (digits, exponent) = short.split_at(short.len() - 1);
        ui.horizontal_wrapped(|ui| {
            ui.monospace(format!("{digits} × 10^{exponent}"));
            ui.weak("Significant digits × multiplier");
        });
        ui.weak("Read the result in Ω, pF or µH according to the part.");
    } else if super::eia96(&code.to_ascii_uppercase()).is_some() {
        ui.weak(
            "EIA-96 uses a two-digit index and a multiplier letter. See Reference for the table.",
        );
    } else {
        ui.weak(
            "Letters can replace a decimal point. For example, 4R7 on a resistor represents 4.7 Ω.",
        );
    }
}
impl Electronics {
    pub(super) fn markings(&mut self, ui: &mut Ui) {
        let h = room(ui);
        let columns = if ui.available_width() < 980. { 1 } else { 2 };
        ui.columns(columns, |cols| {
            let ui = &mut cols[0];
            field(ui, "Printed code", &mut self.code);
            ui.weak("SMD, EIA-96, decimal markers and tolerance suffixes");
            let code = self.code.trim();
            decoded(ui, code, ((h - 180.) / 3.).clamp(76., 152.));
            ui.separator();
            explanation(ui, code);
            ui.weak("Confirm the package type and marking against its datasheet.");
            self.bands.show(&mut cols[columns - 1]);
        });
    }
}
