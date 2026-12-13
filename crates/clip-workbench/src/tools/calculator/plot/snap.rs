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
fn bisect(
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

pub(super) fn overlay(ui: &Ui, plot: &PlotResponse<()>, curves: &[super::Curve], axes: Axes) {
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
    let Some((_, active, color)) = nearest else {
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
