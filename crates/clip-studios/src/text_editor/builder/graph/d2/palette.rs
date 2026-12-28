//! A single symbol picker for the creation toolbar and the selected shape.
//! Use the same pictograms as Ports. The canvas uses actual D2 artwork.
use super::*;
use clip_ui::buttons::{ButtonRole::Secondary, selection_button};
use egui::{Color32, Painter};

pub(in crate::text_editor::builder::graph) const CHOICES: &[(&str, &str)] = &[
    ("Box", "rectangle"),
    ("Decision", "diamond"),
    ("Storage", "cylinder"),
    ("Person", "person"),
    ("Group", "package"),
    ("Page", "page"),
    ("Step", "step"),
    ("Hexagon", "hexagon"),
    ("Table", "sql_table"),
    ("Class", "class"),
    ("Ellipse", "oval"),
    ("Input", "parallelogram"),
    ("Circle", "circle"),
    ("Queue", "queue"),
    ("Callout", "callout"),
    ("Report", "document"),
];

pub(super) fn label(shape: &str) -> &str {
    if shape.is_empty() {
        return "Box";
    }
    CHOICES.iter().find(|e| e.1 == shape).map_or(shape, |e| e.0)
}

pub(super) fn picker(
    ui: &mut Ui,
    p: &AppPalette,
    current: &str,
    permitted: impl Fn(&str) -> bool,
) -> Option<&'static str> {
    let button = ui
        .add(
            Secondary
                .button(format!("{}   ▾", short(label(current), 16)), p)
                .compact(),
        )
        .on_hover_text("Choose a D2 shape");
    let mut choice = None;
    egui::Popup::menu(&button).width(340.).show(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(4.);
        for row in CHOICES.chunks(4) {
            ui.horizontal(|ui| {
                for &(name, kind) in row {
                    let active = kind == current || current.is_empty() && kind == "rectangle";
                    let response = ui
                        .add_enabled_ui(permitted(kind), |ui| tile(ui, p, name, kind, active))
                        .inner
                        .on_disabled_hover_text(
                            "Changing this shape would reinterpret its children.",
                        );
                    if response.clicked() {
                        choice = Some(kind);
                        ui.close();
                    }
                }
            });
        }
    });
    choice
}

fn tile(ui: &mut Ui, p: &AppPalette, name: &str, kind: &str, active: bool) -> egui::Response {
    let response = ui.add_sized([80., 65.], selection_button(None, "", active, p));
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), active, name)
    });
    let r = response.rect;
    let ink = ui
        .style()
        .interact_selectable(&response, active)
        .fg_stroke
        .color;
    let glyph = Rect::from_center_size(r.center() - vec2(0., 9.), vec2(36., 24.));
    paint(ui.painter(), glyph, kind, ink);
    ui.painter().text(
        r.center_bottom() - vec2(0., 7.),
        Align2::CENTER_BOTTOM,
        name,
        FontId::proportional(13.),
        ink,
    );
    response
}

fn curves(p: &Painter, r: Rect, kind: &str, stroke: Stroke) {
    let at = |x, y| r.min + r.size() * vec2(x, y);
    let arc = |points| {
        p.add(egui::epaint::CubicBezierShape::from_points_stroke(
            points,
            false,
            Color32::TRANSPARENT,
            stroke,
        ));
    };
    match kind {
        "person" => {
            p.circle_stroke(at(0.5, 0.28), 6., stroke);
            arc([at(0.2, 1.), at(0.2, 0.36), at(0.8, 0.36), at(0.8, 1.)]);
            p.line_segment([at(0.2, 1.), at(0.8, 1.)], stroke);
        }
        "queue" => {
            for y in [0., 1.] {
                p.line_segment([at(0.15, y), at(0.85, y)], stroke);
            }
            for (x, edge) in [(0.15, -0.04), (0.85, 1.04), (0.85, 0.66)] {
                arc([at(x, 0.), at(edge, 0.), at(edge, 1.), at(x, 1.)]);
            }
        }
        "document" => {
            p.add(egui::Shape::line(
                vec![at(0., 0.84), r.left_top(), r.right_top(), at(1., 0.84)],
                stroke,
            ));
            arc([at(0., 0.84), at(0.35, 1.31), at(0.65, 0.37), at(1., 0.84)]);
        }
        _ => {
            p.circle_stroke(r.center(), r.height() * 0.5, stroke);
        }
    }
}

fn paint(p: &Painter, r: Rect, kind: &str, ink: Color32) {
    let fill = ink.gamma_multiply(0.09);
    let stroke = Stroke::new(1.3, ink);
    let points: &[(f32, f32)] = match kind {
        "callout" => &[
            (0., 0.),
            (1., 0.),
            (1., 0.7),
            (0.72, 0.7),
            (0.46, 1.),
            (0.46, 0.7),
            (0., 0.7),
        ],
        "step" => &[
            (0., 0.),
            (0.76, 0.),
            (1., 0.5),
            (0.76, 1.),
            (0., 1.),
            (0.24, 0.5),
        ],
        "parallelogram" => &[(0.2, 0.), (1., 0.), (0.8, 1.), (0., 1.)],
        "hexagon" => &[
            (0., 0.5),
            (0.2, 0.),
            (0.8, 0.),
            (1., 0.5),
            (0.8, 1.),
            (0.2, 1.),
        ],
        "package" => &[
            (0., 0.),
            (0.5, 0.),
            (0.5, 0.21),
            (1., 0.21),
            (1., 1.),
            (0., 1.),
        ],
        _ => &[],
    };
    if !points.is_empty() {
        let points = points
            .iter()
            .map(|&(x, y)| r.min + r.size() * vec2(x, y))
            .collect();
        p.add(egui::Shape::closed_line(points, stroke));
        return;
    }
    let symbol = match kind {
        "diamond" => Shape::Diamond,
        "cylinder" => Shape::Storage,
        "person" | "queue" | "circle" | "document" => return curves(p, r, kind, stroke),
        "page" => Shape::File,
        "oval" => Shape::Ellipse,
        _ => Shape::Box,
    };
    symbol.paint(p, r, fill, stroke, 0.5);
    if matches!(kind, "class" | "sql_table") {
        for y in [r.top() + 8., r.top() + 16.] {
            p.hline(r.x_range(), y, stroke);
        }
        if kind == "sql_table" {
            p.vline(r.left() + 10., r.top() + 8. ..=r.bottom(), stroke);
        }
    }
}
