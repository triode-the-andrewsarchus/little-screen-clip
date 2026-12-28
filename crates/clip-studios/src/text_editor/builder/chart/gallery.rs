//! Small mark samples remain legible in either workbench palette.
use super::*;
use egui::Color32;

impl Sheet<'_> {
    pub(super) fn marks(&self, ui: &mut Ui, s: &str, colors: &WorkbenchColors) -> Option<String> {
        let current = self.mark();
        if current == "text" {
            ui.horizontal_wrapped(|ui| {
                ui.strong("Text labels");
                ui.small("Assign a field to Label and position it with X and Y");
            });
            return None;
        }
        if !self.gallery().contains(&current) {
            ui.label(format!("Custom mark · {}", short(current, 22)));
            return None;
        }
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            // Share the marks evenly across wrapped rows on narrower panes.
            let gap = ui.spacing().item_spacing.x;
            let capacity = ((ui.available_width() + gap) / (56. + gap)) as usize;
            let count = self.gallery().len();
            let rows = count.div_ceil(capacity.max(1));
            let columns = count.div_ceil(rows);
            let w = (ui.available_width() / columns as f32 - gap).clamp(56., 82.);
            for &kind in self.gallery() {
                let selected = current == kind;
                let response = mark_choice(ui, colors, selected, w, kind, kind);
                if response
                    .on_hover_text(format!("Draw this layer with {kind} marks"))
                    .clicked()
                    && !selected
                {
                    edit = self.mark_edit(s, kind);
                }
            }
        });
        edit
    }
}

pub(super) fn mark_choice(
    ui: &mut Ui,
    colors: &WorkbenchColors,
    selected: bool,
    w: f32,
    kind: &str,
    label: &str,
) -> egui::Response {
    let (r, response) = ui.allocate_exact_size(vec2(w, 58.), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), selected, label)
    });
    let hot = response.hovered() || response.has_focus();
    let bg = if hot { colors.hover } else { colors.recessed };
    let ink = if selected || hot {
        colors.accent
    } else {
        colors.text_secondary
    };
    let edge = if selected {
        Stroke::new(1.6, colors.accent)
    } else {
        Stroke::new(1., colors.border_subtle)
    };
    let paint = ui.painter_at(r);
    paint.rect(r, 6., bg, edge, StrokeKind::Inside);
    let sample = Rect::from_center_size(r.center() - vec2(0., 9.), vec2(34., 21.));
    paint_mark(&paint, sample, ink, kind);
    paint.text(
        r.center() + vec2(0., 15.),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(13.),
        colors.text_primary,
    );

    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub(in crate::text_editor::builder) fn paint_mark(
    paint: &egui::Painter,
    sample: Rect,
    ink: Color32,
    kind: &str,
) {
    if kind == "text" {
        paint.text(
            sample.center(),
            Align2::CENTER_CENTER,
            "Aa",
            FontId::proportional(21.),
            ink,
        );
        return;
    }
    let points = [0.33, 0.9, 0.56, 1.0].map(|a| sample.bottom() - sample.height() * a);
    let points: [_; 4] =
        std::array::from_fn(|i| pos2(sample.left() + i as f32 * sample.width() / 3., points[i]));
    if matches!(kind, "area" | "line") {
        for &[a, b] in points.array_windows::<2>() {
            if kind == "area" {
                let path = vec![a, b, pos2(b.x, sample.bottom()), pos2(a.x, sample.bottom())];
                paint.add(egui::Shape::convex_polygon(
                    path,
                    ink.gamma_multiply(0.52),
                    Stroke::NONE,
                ));
            }
            paint.line_segment([a, b], Stroke::new(2., ink));
        }
        return;
    }
    for pt in points {
        match kind {
            "bar" | "rect" => {
                paint.rect_filled(
                    Rect::from_min_max(pt - vec2(3.6, 0.), pos2(pt.x + 3.6, sample.bottom())),
                    1.,
                    ink,
                );
            }
            "rule" | "tick" => {
                let y = if kind == "rule" {
                    sample.bottom()
                } else {
                    pt.y + 6.
                };
                paint.line_segment([pt - vec2(0., 3.), pos2(pt.x, y)], Stroke::new(2., ink));
            }
            "point" => {
                paint.circle_stroke(pt, 3.2, Stroke::new(1.7, ink));
            }
            "square" => {
                paint.rect_filled(Rect::from_center_size(pt, Vec2::splat(7.)), 1., ink);
            }
            _ => {
                paint.circle_filled(pt, 3.6, ink);
            }
        }
    }
}
