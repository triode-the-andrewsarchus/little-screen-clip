use super::*;
use canvas::Shape;

fn bevel(r: Rect, dirs: &[String]) -> Vec<Pos2> {
    let includes = |x: &str| dirs.iter().any(|v| v == x);
    let dx = vec2(r.width().min(r.height()) * 0.28, 0.);
    let dy = vec2(0., dx.x * 0.64);
    let left = includes("left") || includes("x");
    let right = includes("right") || includes("x") || dirs.is_empty();
    let top = includes("up") || includes("y");
    let bottom = includes("down") || includes("y");
    let mut inside = r;
    if left {
        inside.min.x += dx.x
    }
    if right {
        inside.max.x -= dx.x
    }
    if top {
        inside.min.y += dy.y
    }
    if bottom {
        inside.max.y -= dy.y
    }
    let mut edge = vec![inside.left_top()];
    if top {
        edge.push(r.center_top())
    }
    edge.push(inside.right_top());
    if right {
        edge.push(r.right_center())
    }
    edge.push(inside.right_bottom());
    if bottom {
        edge.push(r.center_bottom())
    }
    edge.push(inside.left_bottom());
    if left {
        edge.push(r.left_center())
    }
    edge
}

fn points(kind: &str, r: Rect, dirs: &[String]) -> Vec<Pos2> {
    let delta = vec2(r.height().min(r.width()) * 0.24, 0.);
    let [a, b, c, d] = [
        r.left_top(),
        r.right_top(),
        r.right_bottom(),
        r.left_bottom(),
    ];
    match kind {
        "block_arrow" => bevel(r, dirs),
        "hexagon" => vec![
            a + delta,
            b - delta,
            r.right_center(),
            c - delta,
            d + delta,
            r.left_center(),
        ],
        "lean_right" => vec![a + delta, b, c - delta, d],
        "lean_left" => vec![a, b - delta, c, d + delta],
        "trapezoid" => vec![a + delta, b - delta, c, d],
        "inv_trapezoid" => vec![a, b, c - delta, d + delta],
        _ => vec![a, b, c, d],
    }
}

pub(in super::super) fn draw(
    paint: &egui::Painter,
    r: Rect,
    kind: &str,
    dirs: &[String],
    fill: Color32,
    stroke: Stroke,
    k: f32,
) {
    match kind {
        "circle" | "doublecircle" => {
            Shape::Ellipse.paint(paint, r, fill, stroke, k);
            if kind == "doublecircle" {
                Shape::Ellipse.paint(paint, r.shrink(5. * k), fill, stroke, k)
            }
        }
        "stadium" => Shape::Round.paint(paint, r, fill, stroke, k),
        "diamond" => Shape::Diamond.paint(paint, r, fill, stroke, k),
        "cylinder" => Shape::Storage.paint(paint, r, fill, stroke, k),
        "round" => {
            paint.rect(r, 15. * k, fill, stroke, StrokeKind::Inside);
        }
        "subroutine" => {
            Shape::Box.paint(paint, r, fill, stroke, k);
            for x in [r.left() + k * 9., r.right() - k * 9.] {
                paint.line_segment([pos2(x, r.top()), pos2(x, r.bottom())], stroke);
            }
        }
        "rect_left_inv_arrow" => {
            let notch = r.left_center() + vec2(r.height() * 0.23, 0.);
            let points = vec![
                r.left_top(),
                r.right_top(),
                r.right_bottom(),
                r.left_bottom(),
                notch,
            ];
            paint.add(egui::Shape::convex_polygon(
                vec![r.left_top(), r.right_top(), notch],
                fill,
                Stroke::NONE,
            ));
            paint.add(egui::Shape::convex_polygon(
                vec![notch, r.right_top(), r.right_bottom(), r.left_bottom()],
                fill,
                Stroke::NONE,
            ));
            paint.add(egui::Shape::closed_line(points, stroke));
        }
        "na" | "square" => Shape::Box.paint(paint, r, fill, stroke, k),
        _ => {
            paint.add(egui::Shape::convex_polygon(
                points(kind, r, dirs),
                fill,
                stroke,
            ));
        }
    }
}
