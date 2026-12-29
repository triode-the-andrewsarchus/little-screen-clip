//! Compact glyphs are rendered by the same painters as the editable objects.
use super::*;

pub(super) fn circuit(
    scene: &Scene,
    r: Rect,
    glyph: Circuit,
    bg: Color32,
    mut stroke: Stroke,
    style: Option<&CellStyle>,
) {
    let bounds = [r.left(), r.top(), r.width(), r.height()].map(f64::from);
    let drawing = style
        .unwrap_or(&CellStyle::default())
        .circuit(glyph, bounds);
    let point = |(x, y): (f64, f64)| pos2(x as f32, y as f32);
    let p = &scene.paint;
    stroke.color = clip_ui::ui_ext::trace_ink(scene.colors.recessed, stroke.color);
    if !drawing.body.is_empty() {
        let outline: Vec<_> = drawing.body.into_iter().map(point).collect();
        if glyph == Circuit::Or {
            // The input edge curves inward. A fan from the middle follows
            // that edge without filling the space between the input leads.
            let mut mesh = egui::Mesh::default();
            mesh.colored_vertex(r.center(), bg);
            for &pt in &outline {
                mesh.colored_vertex(pt, bg);
            }
            let count = outline.len() as u32;
            for i in 1..=count {
                mesh.add_triangle(0, i, 1 + i % count);
            }
            p.add(mesh);
            p.add(egui::Shape::closed_line(outline, stroke));
        } else {
            p.add(egui::Shape::convex_polygon(outline, bg, stroke));
        }
    }
    for line in drawing.strokes {
        p.add(egui::Shape::line(
            line.into_iter().map(point).collect(),
            stroke,
        ));
    }
}

pub(super) fn activity(p: &egui::Painter, r: Rect, k: Kind, bg: Color32, stroke: Stroke) {
    let ink = stroke.color;
    p.rect(r, r.height() * 0.14, bg, stroke, StrokeKind::Inside);
    let size = if r.height() < 28. {
        r.height() * 0.44
    } else {
        (r.height() * 0.30).min(18.)
    };
    let mark = Rect::from_min_size(r.min + Vec2::splat(size * 0.28), Vec2::splat(size));
    match k {
        Kind::Service => Icon::Settings.paint(p, mark, ink),
        Kind::Manual => Icon::Hand.paint(p, mark, ink),
        Kind::Rule => Icon::Spreadsheet.paint(p, mark, ink),
        Kind::Script => Icon::Text.paint(p, mark, ink),
        Kind::Send | Kind::Receive => mail(p, mark, ink, bg, k == Kind::Send),
        Kind::User => {
            let pen = Stroke::new(1.1, ink);
            p.circle_stroke(mark.center_top() + vec2(0., size * 0.24), size * 0.2, pen);
            p.rect_stroke(
                Rect::from_min_max(mark.left_center(), mark.right_bottom()),
                2.,
                pen,
                StrokeKind::Inside,
            );
        }
        _ => (),
    }
}

fn mail(p: &egui::Painter, rect: Rect, ink: Color32, paper: Color32, solid: bool) {
    let r = Rect::from_center_size(
        rect.center(),
        vec2(rect.width(), (rect.width() * 0.68).min(rect.height())),
    );
    let (inside, line) = if solid { (ink, paper) } else { (paper, ink) };
    p.rect(r, 1., inside, Stroke::new(1., ink), StrokeKind::Middle);
    p.add(egui::Shape::line(
        vec![
            r.left_top(),
            r.center() + vec2(0., r.height() * 0.1),
            r.right_top(),
        ],
        Stroke::new(1., line),
    ));
}

pub(super) fn event(scene: &Scene, r: Rect, k: Kind, bg: Color32, stroke: Stroke) {
    let p = &scene.paint;
    let ink = stroke.color;
    scene.body(r, k.symbol(), bg, stroke);
    if !k.ends() && !k.starts() {
        p.circle_stroke(r.center(), r.height() * 0.395, stroke);
    }
    let glyph = r.shrink(r.width() * 0.255);
    match k {
        Kind::MessageStart | Kind::MessageCatch | Kind::MessageThrow | Kind::MessageEnd => mail(
            p,
            glyph,
            ink,
            bg,
            matches!(k, Kind::MessageThrow | Kind::MessageEnd),
        ),
        Kind::SignalCatch | Kind::SignalThrow => {
            let color = if k == Kind::SignalThrow { ink } else { bg };
            p.add(egui::Shape::convex_polygon(
                vec![
                    glyph.center_top(),
                    glyph.right_bottom(),
                    glyph.left_bottom(),
                ],
                color,
                Stroke::new(1., ink),
            ));
        }
        Kind::Timer => Icon::Clock.paint(p, glyph.expand(1.), ink),
        _ => (),
    }
}

pub(super) fn gateway(scene: &Scene, r: Rect, k: Kind, bg: Color32, stroke: Stroke) {
    scene.body(r, k.symbol(), bg, stroke);
    let p = &scene.paint;
    let thick = Stroke::new(stroke.width * 1.65, stroke.color);
    match k {
        Kind::Inclusive => {
            p.circle_stroke(r.center(), r.width() * 0.22, thick);
        }
        Kind::EventBased => {
            for radius in [0.23, 0.29] {
                p.circle_stroke(r.center(), r.width() * radius, stroke);
            }
            let path = (0..5)
                .map(|i| {
                    r.center()
                        + Vec2::angled(
                            std::f32::consts::TAU * i as f32 / 5. - std::f32::consts::FRAC_PI_2,
                        ) * r.width()
                            * 0.18
                })
                .collect();
            p.add(egui::Shape::closed_line(path, stroke));
        }
        _ => {
            let d = if k == Kind::Decision {
                vec2(0.16, 0.16)
            } else {
                vec2(0.24, 0.)
            } * r.width();
            for v in [d, d.rot90()] {
                p.line_segment([r.center() + v, r.center() - v], thick);
            }
        }
    }
}

pub(super) fn process(p: &egui::Painter, r: Rect, k: Kind, bg: Color32, stroke: Stroke) {
    match k {
        Kind::Component => {
            let w = r.width() * 0.16;
            let body = Rect::from_min_max(r.min + vec2(w * 0.5, 0.), r.max);
            p.rect(body, 1., bg, stroke, StrokeKind::Inside);
            for h in [0.30, 0.70] {
                let port = Rect::from_center_size(
                    pos2(body.left(), r.top() + r.height() * h),
                    vec2(w, r.height() * 0.18),
                );
                p.rect(port, 0., bg, stroke, StrokeKind::Middle);
            }
        }
        Kind::Process => {
            p.rect(r, 0., bg, stroke, StrokeKind::Inside);
            for x in [r.left() + r.width() * 0.1, r.right() - r.width() * 0.1] {
                p.line_segment([pos2(x, r.top()), pos2(x, r.bottom())], stroke);
            }
        }
        Kind::Swimlane => {
            p.rect(r, 1., bg, stroke, StrokeKind::Inside);
            let y = r.top() + (r.height() * 0.32).min(32.);
            p.line_segment([pos2(r.left(), y), pos2(r.right(), y)], stroke);
        }
        Kind::Group => {
            let path = [r.min, r.right_top(), r.max, r.left_bottom(), r.min];
            p.extend(egui::Shape::dashed_line(&path, stroke, 5., 3.));
        }
        Kind::Envelope => mail(p, r, stroke.color, bg, false),
        _ => polygon(p, r, k, bg, stroke),
    }
}

fn polygon(p: &egui::Painter, r: Rect, k: Kind, bg: Color32, stroke: Stroke) {
    let at = |x: f32, y: f32| r.min + r.size() * vec2(x, y);
    let path = match k {
        Kind::Data => vec![at(0.18, 0.), r.right_top(), at(0.82, 1.), r.left_bottom()],
        Kind::Triangle => vec![r.left_top(), r.right_center(), r.left_bottom()],
        Kind::Step => vec![
            r.left_top(),
            at(0.76, 0.),
            r.right_center(),
            at(0.76, 1.),
            r.left_bottom(),
        ],
        Kind::ManualInput => vec![
            at(0., 0.22),
            r.right_top(),
            r.right_bottom(),
            r.left_bottom(),
        ],
        Kind::Trapezoid => vec![r.left_top(), r.right_top(), at(0.82, 1.), at(0.18, 1.)],
        Kind::Cube => vec![
            at(0., 0.17),
            at(0.15, 0.),
            r.right_top(),
            at(1., 0.83),
            at(0.85, 1.),
            r.left_bottom(),
        ],
        Kind::Delay => {
            let mut points = vec![r.left_top()];
            for i in 0..=20 {
                let angle = std::f32::consts::PI * (i as f32 / 20. - 0.5);
                points.push(at(0.72 + angle.cos() * 0.28, 0.5 + angle.sin() * 0.5));
            }
            points.push(r.left_bottom());
            points
        }
        Kind::Document => {
            let mut points = vec![r.left_top(), r.right_top()];
            for i in (0..=28).rev() {
                let x = i as f32 / 28.;
                points.push(at(x, 0.88 + 0.105 * (std::f32::consts::TAU * x).sin()));
            }
            points
        }
        Kind::Cloud => cloud(r),
        _ => return,
    };
    // The cloud and document rims turn inward. Fill successive sectors
    // without asking the compositor to tessellate them as convex polygons.
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(r.center(), bg);
    for pt in path.iter().chain(path.first()) {
        mesh.colored_vertex(*pt, bg);
    }
    for i in 1..=path.len() as u32 {
        mesh.add_triangle(0, i, i + 1);
    }
    p.add(egui::Shape::mesh(mesh));
    p.add(egui::Shape::closed_line(path, stroke));
    if k == Kind::Cube {
        let corner = at(0.85, 0.17);
        for end in [at(0., 0.17), r.right_top(), at(0.85, 1.)] {
            p.line_segment([corner, end], stroke);
        }
    }
}

/// Match the asymmetric contours of the draw.io cloud. Sampling the same six
/// cubic curves bounds the number of vertices for both tiles and the canvas.
fn cloud(r: Rect) -> Vec<Pos2> {
    let point = |x, y| r.min + r.size() * vec2(x, y);
    let mut begin = point(0.25, 0.25);
    let mut path = Vec::with_capacity(72);
    for [x1, y1, x2, y2, x3, y3] in [
        [0.05, 0.25, 0., 0.5, 0.16, 0.55],
        [0., 0.66, 0.18, 0.9, 0.31, 0.8],
        [0.4, 1., 0.7, 1., 0.8, 0.8],
        [1., 0.8, 1., 0.6, 0.875, 0.5],
        [1., 0.3, 0.8, 0.1, 0.625, 0.2],
        [0.5, 0.05, 0.3, 0.05, 0.25, 0.25],
    ] {
        let (a, b, c) = (point(x1, y1), point(x2, y2), point(x3, y3));
        let arc = egui::epaint::CubicBezierShape::from_points_stroke(
            [begin, a, b, c],
            false,
            Color32::TRANSPARENT,
            Stroke::NONE,
        );
        path.extend((0..12).map(|step| arc.sample(step as f32 / 12.)));
        begin = c;
    }
    path
}
