use super::*;

const NAMES: [&str; 3] = ["sRGB", "Display P3", "Adobe RGB"];

pub(super) fn show(
    ui: &mut Ui,
    p: &Profile,
    reference: &mut usize,
    height: f32,
    c: WorkbenchColors,
) {
    ui.horizontal_wrapped(|ui| {
        ui.label("Compare with");
        for (i, name) in NAMES.iter().enumerate() {
            ui.selectable_value(reference, i, *name);
        }
    });
    let rect = area(ui, height);
    graphs(ui, rect, p, *reference, c);
}

pub(super) fn graphs(ui: &Ui, rect: Rect, profile: &Profile, index: usize, c: WorkbenchColors) {
    if rect.width() < 44. || rect.height() < 24. {
        return;
    }
    let p = ui.painter_at(rect);
    let reference = profile.references[index];
    let mut left = rect;
    left.max.x = rect.center().x - 4.;
    let mut right = rect;
    right.min.x = rect.center().x + 4.;
    let label = |bounds: Rect, text: &str| {
        p.text(
            bounds.center_top(),
            Align2::CENTER_TOP,
            text,
            FontId::proportional(11.),
            c.text_secondary,
        );
        let bounds = Rect::from_min_max(bounds.min + vec2(0., 15.), bounds.max);
        let side = bounds.width().min(bounds.height());
        let r = Rect::from_center_size(bounds.center(), vec2(side, side));
        p.rect_filled(r, 2., c.recessed);
        for i in 1..5 {
            let d = side * i as f32 / 5.;
            p.vline(r.left() + d, r.y_range(), (0.7, c.border_subtle));
            p.hline(r.x_range(), r.top() + d, (0.7, c.border_subtle));
        }
        r
    };
    let gamut = label(left, "ICC xy · PCS");
    let curves = label(right, "Tone response");
    for (data, overlay) in [(reference, true), (&profile.source, false)] {
        triangle(&p, gamut, data, overlay, c);
        response(&p, curves, data, overlay, c);
    }
}

fn point(rect: Rect, x: f32, y: f32) -> egui::Pos2 {
    pos2(
        rect.left() + x * rect.width(),
        rect.bottom() - y * rect.height(),
    )
}

const COLORS: [Color32; 3] = [
    Color32::from_rgb(225, 80, 69),
    Color32::from_rgb(25, 170, 105),
    Color32::from_rgb(66, 138, 235),
];

fn triangle(p: &egui::Painter, rect: Rect, data: &ColorDiagram, overlay: bool, c: WorkbenchColors) {
    if let Some(tri) = data.primaries {
        let coords = tri.map(|[x, y]| point(rect, x / 0.85, y / 0.85));
        let p = p.with_clip_rect(rect);
        if overlay {
            p.add(egui::Shape::closed_line(
                coords.to_vec(),
                (1., c.text_muted),
            ));
        } else {
            p.add(egui::Shape::convex_polygon(
                coords.to_vec(),
                c.accent.gamma_multiply(0.18),
                (1.6, c.accent),
            ));
            for (v, color) in coords.into_iter().zip(COLORS) {
                p.circle_filled(v, 3., color);
            }
        }
    } else if !overlay {
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "No RGB matrix",
            FontId::proportional(11.),
            c.text_primary,
        );
    }
}
fn response(p: &egui::Painter, r: Rect, data: &ColorDiagram, overlay: bool, c: WorkbenchColors) {
    let painter = p.with_clip_rect(r);
    if !overlay && data.curves.iter().all(Option::is_none) {
        painter.text(
            r.center(),
            Align2::CENTER_CENTER,
            "No TRC data",
            FontId::proportional(11.),
            c.text_primary,
        );
    }
    for (i, curve) in data.curves.iter().enumerate() {
        let Some(curve) = curve else { continue };
        let points = curve
            .iter()
            .enumerate()
            .map(|(i, v)| point(r, i as f32 / 64., v.clamp(0., 1.)))
            .collect();
        let stroke = if overlay {
            (3., c.text_muted)
        } else {
            (1.4, COLORS.get(i).copied().unwrap_or(c.accent))
        };
        painter.add(egui::Shape::line(points, stroke));
        if overlay {
            break;
        }
    }
}
