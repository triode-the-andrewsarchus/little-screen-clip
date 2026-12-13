//! Casette's sampled turning points and horizontal snap radius, with
//! local refinement so the readout does not depend on the sample spacing.
use super::scale::Axes;
use egui::{Color32, FontId, Pos2, Ui, vec2};
use egui_plot::{PlotPoint, PlotResponse, PlotTransform};

const RADIUS: f32 = 18.;
#[derive(Debug, Clone, Copy)]
pub(super) struct Target {
    x: f64,
    y: f64,
    label: &'static str,
}
impl Target {
    fn screen(self, t: &PlotTransform, axes: Axes) -> Option<Pos2> {
        Some(t.position_from_point(&PlotPoint::new(self.x, axes.y.project(self.y)?)))
    }
}

pub(super) fn collect(points: &[[f64; 2]], f: impl Fn(f64) -> Option<f64>, out: &mut Vec<Target>) {
    for triple in points.array_windows::<3>() {
        if let Some(target) = turning_point(*triple, &f) {
            out.push(target);
        }
    }
    for &[left, right] in points.array_windows::<2>() {
        if let Some(x) = crossing(left, right, &f)
            && out.last().is_none_or(|p| p.x != x)
        {
            out.push(Target {
                x,
                y: 0.,
                label: "Zero",
            });
        }
    }
}

fn turning_point(
    [[left, a], [x, b], [right, c]]: [[f64; 2]; 3],
    f: &impl Fn(f64) -> Option<f64>,
) -> Option<Target> {
    let label = if b > a && b >= c {
        "Max"
    } else if b < a && b <= c {
        "Min"
    } else {
        return None;
    };
    // Vertex of the parabola through three uniformly spaced samples.
    let vertex = x + (right - left) * 0.25 * (a - c) / (a - 2. * b + c);
    let refined = f(vertex).filter(|&y| if label == "Max" { y >= b } else { y <= b });
    let (x, y) = refined.map_or((x, b), |y| (vertex, y));
    Some(Target { x, y, label })
}

fn crossing([x, y]: [f64; 2], [u, v]: [f64; 2], f: &impl Fn(f64) -> Option<f64>) -> Option<f64> {
    // Compare with the neighboring sample so a tiny, nonzero constant
    // doesn't produce markers everywhere. This also catches sin(π).
    if y.abs() < v.abs() * 1e-12 || (y == 0. && v != 0.) {
        return Some(x);
    }
    if v.abs() < y.abs() * 1e-12 || (v == 0. && y != 0.) {
        return Some(u);
    }
    if y.signum() == v.signum() {
        return None;
    }
    bisect(x, u, y, v, f)
}

// Require a much smaller residual, since a sign change can also be a pole.
pub(super) fn bisect(
    mut lo: f64,
    mut hi: f64,
    a: f64,
    b: f64,
    f: &impl Fn(f64) -> Option<f64>,
) -> Option<f64> {
    for _ in 0..36 {
        let x = lo.midpoint(hi);
        let y = f(x)?;
        if y == 0. {
            return Some(x);
        }
        if y.signum() == a.signum() {
            lo = x
        } else {
            hi = x
        }
    }
    let x = lo.midpoint(hi);
    (f(x)?.abs() <= a.abs().max(b.abs()) * 1e-8).then_some(x)
}

// All curves share the same X grid. Merge only intact edges, never
// connecting points across a domain gap or a detected asymptote.
fn edges(curve: &super::Curve) -> impl Iterator<Item = &[[f64; 2]; 2]> {
    curve
        .data
        .segments
        .iter()
        .flat_map(|line| line.array_windows::<2>())
}

pub(super) fn intersections(a: &super::Curve, b: &super::Curve, axes: Axes, out: &mut Vec<Target>) {
    let difference = |v| {
        let raw = axes.x.original(v)?;
        Some(axes.y.project(a.value(raw)?)? - axes.y.project(b.value(raw)?)?)
    };
    let mut right = edges(b).peekable();
    let mut last = None;
    for edge in edges(a) {
        while right.peek().is_some_and(|r| r[0][0] < edge[0][0]) {
            right.next();
        }
        let Some(other) = right.peek() else { break };
        if edge[0][0] != other[0][0] || edge[1][0] != other[1][0] {
            continue;
        }
        let deltas = [0, 1].map(|i| [edge[i][0], edge[i][1] - other[i][1]]);
        if let Some(root) = intersection_x(deltas, &difference)
            && last != Some(root)
            && let Some(y) = axes.x.original(root).and_then(|raw| a.value(raw))
        {
            last = Some(root);
            out.push(Target {
                x: root,
                y,
                label: "Intersection",
            });
        }
    }
}

// A shared edge has no isolated crossing. Refine strict sign changes
// without rounding near-zero differences to a nearby endpoint.
fn intersection_x(
    [[x, a], [u, b]]: [[f64; 2]; 2],
    difference: &impl Fn(f64) -> Option<f64>,
) -> Option<f64> {
    if !a.is_finite() || !b.is_finite() || a == b {
        return None;
    }
    if a == 0. {
        return Some(x);
    }
    if b == 0. {
        return Some(u);
    }
    if a.signum() == b.signum() {
        return None;
    }
    bisect(x, u, a, b, difference)
}

fn nearest_intersection(
    ui: &Ui,
    plot: &PlotResponse<()>,
    graph: &super::Graph,
    frame: egui::Rect,
) -> Option<(Target, Color32)> {
    let color = ui.visuals().text_color();
    let painter = ui.painter().with_clip_rect(frame);
    let pointer = plot.response.hover_pos();
    let mut best = RADIUS * RADIUS;
    let mut nearest = None;
    for &target in &graph.intersections {
        let Some(pos) = target.screen(&plot.transform, graph.axes) else {
            continue;
        };
        if !frame.contains(pos) {
            continue;
        }
        painter.circle_filled(pos, 3.5, color);
        if let Some(p) = pointer
            && pos.distance_sq(p) < best
        {
            nearest = Some((target, color));
            best = pos.distance_sq(p);
        }
    }
    nearest
}

fn hover_target(
    curve: &super::Curve,
    t: &PlotTransform,
    axes: Axes,
    frame: egui::Rect,
    p: Pos2,
) -> Option<Target> {
    let mut distance = RADIUS;
    let mut nearest = None;
    for &target in &curve.data.targets {
        let Some(pos) = target.screen(t, axes) else {
            continue;
        };
        let dx = (pos.x - p.x).abs();
        if dx < distance && frame.contains(pos) {
            distance = dx;
            nearest = Some(target);
        }
    }
    let x = t.value_from_position(p).x;
    nearest.or_else(|| {
        Some(Target {
            x,
            y: curve.value(axes.x.original(x)?)?,
            label: "",
        })
    })
}

pub(super) fn overlay(ui: &Ui, plot: &PlotResponse<()>, graph: &super::Graph) {
    let curves = &graph.curves;
    let axes = graph.axes;
    let t = &plot.transform;
    let frame = t.frame().intersect(ui.clip_rect());
    if !frame.is_positive() {
        return;
    }
    let painter = ui.painter().with_clip_rect(frame);
    let visible = frame.expand(0.5);
    for curve in curves {
        for target in &curve.data.targets {
            if let Some(pos) = target.screen(t, axes)
                && visible.contains(pos)
            {
                painter.circle_filled(pos, 3., curve.color);
            }
        }
    }
    let intersection = nearest_intersection(ui, plot, graph, visible);
    let Some(p) = plot.response.hover_pos().filter(|p| frame.contains(*p)) else {
        return;
    };
    let nearest = curves
        .iter()
        .filter_map(|curve| {
            let target = hover_target(curve, t, axes, visible, p)?;
            let pos = target.screen(t, axes)?;
            visible
                .contains(pos)
                .then_some((pos.distance_sq(p), target, curve.color))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0));
    let Some((active, color)) =
        intersection.or_else(|| nearest.map(|(_, target, color)| (target, color)))
    else {
        return;
    };
    let Some(pos) = active.screen(t, axes) else {
        return;
    };
    let Some(raw_x) = axes.x.original(active.x) else {
        return;
    };
    if !frame.expand(0.5).contains(pos) {
        return;
    }

    let stroke = egui::Stroke::new(1., color.gamma_multiply(0.55));
    painter.vline(pos.x, frame.y_range(), stroke);
    painter.hline(frame.x_range(), pos.y, stroke);
    painter.circle_filled(pos, 5., color);
    let text = format!(
        "{}  ({}, {})",
        active.label,
        number(raw_x),
        number(active.y)
    );
    let galley = painter.layout_no_wrap(text, FontId::monospace(14.), Color32::WHITE);
    let size = galley.size() + vec2(14., 8.);
    let offset = if pos.y + size.y + 10. > frame.bottom() {
        -size.y - 10.
    } else {
        10.
    };
    let origin = pos + vec2(10., offset);
    let origin = origin.min(frame.max - size).max(frame.min);
    painter.rect_filled(
        egui::Rect::from_min_size(origin, size),
        4.,
        Color32::from_gray(35),
    );
    painter.galley(origin + vec2(7., 4.), galley, Color32::WHITE);
}

pub(super) fn number(x: f64) -> String {
    if x == 0. {
        return "0".into();
    }
    if !(1e-5..1e6).contains(&x.abs()) {
        return format!("{x:.5e}");
    }
    format!("{x:.6}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn stack(functions: &[&str]) -> super::super::Graph {
        use crate::tools::calculator::{expression::Scope, plot::Graph};
        let compile = |function: &str| {
            Scope::default()
                .compile(&format!("plot {function} x=-2..2"))
                .unwrap()
                .expr
        };
        let mut graph = Graph::new(&compile(functions[0])).unwrap();
        for f in &functions[1..] {
            graph.add(&compile(f)).unwrap();
        }
        graph
    }
    #[test]
    fn intersections_refine_every_pair_and_refresh_on_zoom() {
        let mut g = stack(&["x", "-x", "0.321"]);
        let mut points = g.intersections.clone();
        points.sort_by(|a, b| a.x.total_cmp(&b.x));
        assert_eq!(points.len(), 3);
        for (p, x) in points.iter().zip([-0.321, 0., 0.321]) {
            assert!((p.x - x).abs() < 1e-10 && (p.y - x.abs()).abs() < 1e-10);
        }
        g.sample([0.1, 1.]);
        assert_eq!(g.intersections.len(), 1);
        assert!((g.intersections[0].x - 0.321).abs() < 1e-10);
    }
    #[test]
    fn intersections_skip_gaps_poles_and_coincident_curves() {
        for pair in [
            ["1/x", "0"],
            ["1/(x-0.111)", "0"],
            ["sin(x)", "sin(x)"],
            ["sqrt(x)", "-1"],
        ] {
            assert!(stack(&pair).intersections.is_empty(), "{pair:?}");
        }
    }
    #[test]
    fn log_axes_keep_original_crossing_values() {
        use super::super::scale::Scale;
        let mut g = stack(&["x^2", "2"]);
        g.axes = Axes {
            x: Scale::Log,
            y: Scale::Log,
        };
        g.sample([-1., 1.]);
        assert_eq!(g.intersections.len(), 1);
        let p = g.intersections[0];
        assert!((g.axes.x.original(p.x).unwrap() - 2f64.sqrt()).abs() < 1e-10);
        assert!((p.y - 2.).abs() < 1e-10);
    }
    #[test]
    fn refines_turning_points_between_samples() {
        for (sign, label) in [(1., "Min"), (-1., "Max")] {
            let f = |x: f64| Some(sign * (x - 0.3).powi(2));
            let samples = [-1., 0., 1.].map(|x| [x, f(x).unwrap()]);
            let p = turning_point(samples, &f).unwrap();
            assert_eq!(p.label, label);
            assert!((p.x - 0.3).abs() < 1e-12 && p.y.abs() < 1e-12);
        }
    }
    #[test]
    fn roots_are_scale_independent_and_poles_are_excluded() {
        let f = |x: f64| Some(1e6 * (x - 0.4));
        let x = crossing([0., -4e5], [1., 6e5], &f).unwrap();
        assert!((x - 0.4).abs() < 1e-9);
        assert!(crossing([-1., -1.], [2., 0.5], &|x| Some(1. / x)).is_none());
        assert!(crossing([0., 1e-15], [1., 1e-15], &|_| Some(1e-15)).is_none());
    }
    #[test]
    fn sine_has_three_zeros_including_both_endpoints() {
        use std::f64::consts::PI;
        let points = [-PI, -PI / 2., 0., PI / 2., PI].map(|x| [x, x.sin()]);
        let mut targets = vec![];
        collect(&points, |x| Some(x.sin()), &mut targets);
        let zeros: Vec<_> = targets
            .iter()
            .filter(|p| p.label == "Zero")
            .map(|p| p.x)
            .collect();
        assert_eq!(zeros, [-PI, 0., PI]);
    }
}
