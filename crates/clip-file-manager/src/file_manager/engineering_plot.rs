//! Shared scales, labels and finite path rendering for engineering viewers.

use egui::{Align2, Color32, FontId, Painter, Pos2, Rangef, Rect, Shape, Stroke, pos2};
use std::ops::Range;

pub(super) struct Labels {
    pub color: Color32,
    pub font: FontId,
    pub offset: f32,
}

impl Labels {
    pub fn mono(color: Color32, offset: f32) -> Self {
        Self {
            color,
            font: FontId::monospace(10.0),
            offset,
        }
    }
}

pub(super) fn fractions(divisions: usize) -> impl Iterator<Item = f32> {
    (0..=divisions).map(move |i| i as f32 / divisions.max(1) as f32)
}

pub(super) fn x_ticks(
    painter: &Painter,
    label_y: f32,
    labels: Labels,
    grid: impl Iterator<Item = Rangef> + Clone,
    stroke: Stroke,
    marks: impl IntoIterator<Item = (f32, f32, String)>,
) {
    for (x, fraction, text) in marks {
        if !x.is_finite() {
            continue;
        }
        for height in grid.clone() {
            painter.vline(x, height, stroke);
        }
        let align = if fraction <= 0.0 {
            Align2::LEFT_TOP
        } else if fraction >= 1.0 {
            Align2::RIGHT_TOP
        } else {
            Align2::CENTER_TOP
        };
        painter.text(
            pos2(x, label_y + labels.offset),
            align,
            text,
            labels.font.clone(),
            labels.color,
        );
    }
}

pub(super) fn y_ticks(
    painter: &Painter,
    rect: Rect,
    labels: Labels,
    stroke: Stroke,
    padding: f32,
    marks: impl IntoIterator<Item = (f32, String)>,
) {
    for (y, text) in marks {
        if !y.is_finite() {
            continue;
        }
        if stroke.width > 0.0 {
            painter.hline(rect.x_range(), y, stroke);
        }
        if rect.height() >= 2.0 * padding {
            let y = y.clamp(rect.top() + padding, rect.bottom() - padding);
            painter.text(
                pos2(rect.left() - labels.offset, y),
                Align2::RIGHT_CENTER,
                text,
                labels.font.clone(),
                labels.color,
            );
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Scale {
    Linear,
    Log10,
    Log1p,
}

impl Scale {
    pub fn decades(log: bool) -> Self {
        if log { Self::Log10 } else { Self::Linear }
    }

    pub fn duration(log: bool) -> Self {
        if log { Self::Log1p } else { Self::Linear }
    }

    pub fn position(self, value: f64) -> f64 {
        match self {
            Self::Linear => value,
            Self::Log10 => value.log10(),
            Self::Log1p => value.ln_1p(),
        }
    }

    pub fn value(self, position: f64) -> f64 {
        match self {
            Self::Linear => position,
            Self::Log10 => 10_f64.powf(position),
            Self::Log1p => position.exp_m1(),
        }
    }
}

/// Emits maximal finite runs, with an optional domain discontinuity such as phase wrap.
pub(super) fn runs<T>(
    data: impl IntoIterator<Item = T>,
    project: impl FnMut(&T) -> Option<Pos2>,
    breaks: impl Fn(&T, &T) -> bool,
    mut emit: impl FnMut(Vec<Pos2>),
) {
    let mut project = project;
    let mut previous = None;
    let mut run = Vec::new();
    for value in data {
        let point = project(&value).filter(|point| point.is_finite());
        if (point.is_none() || previous.as_ref().is_some_and(|last| breaks(last, &value)))
            && !run.is_empty()
        {
            emit(std::mem::take(&mut run));
        }
        previous = point.map(|point| {
            run.push(point);
            value
        });
    }
    if !run.is_empty() {
        emit(run);
    }
}

pub(super) fn paint_run(painter: &Painter, run: Vec<Pos2>, stroke: Stroke, dot: f32) {
    match run.as_slice() {
        [] => {}
        [point] if dot > 0.0 => {
            painter.circle_filled(*point, dot, stroke.color);
        }
        [_] => {}
        _ => {
            painter.add(Shape::line(run, stroke));
        }
    }
}

pub(super) fn tick_x(rect: Rect, start: i128, end: i128, value: i128) -> f32 {
    let fraction = value.saturating_sub(start) as f64 / end.saturating_sub(start).max(1) as f64;
    rect.left() + rect.width() * fraction as f32
}

pub(super) fn tick_offset(rect: Rect, width: i128, x: f32) -> f64 {
    let fraction = ((x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
    width as f64 * f64::from(fraction)
}

pub(super) struct ActivityBar {
    pub time: Range<i128>,
    pub count: u64,
    pub alert: bool,
}

pub(super) fn activity_bars(
    painter: &Painter,
    rect: Rect,
    domain: Range<i128>,
    bars: impl Iterator<Item = ActivityBar> + Clone,
    padding: [f32; 2],
    color: Color32,
    alert: Color32,
) {
    if !rect.is_positive() {
        return;
    }
    let peak = bars.clone().map(|bar| bar.count).max().unwrap_or(0);
    if peak == 0 {
        return;
    }
    let baseline = rect.bottom() - padding[1];
    let height = baseline - rect.top() - padding[0];
    if height <= 0.0 {
        return;
    }
    let peak = (peak as f64).ln_1p();
    let clipped = painter.with_clip_rect(rect);
    let mut mesh = egui::Mesh::default();
    for bar in bars.filter(|bar| bar.count != 0) {
        let x =
            |value| tick_x(rect, domain.start, domain.end, value).clamp(rect.left(), rect.right());
        let left = x(bar.time.start);
        let right = x(bar.time.end).max(left + 1.0).min(rect.right());
        let ratio = ((bar.count as f64).ln_1p() / peak) as f32;
        let top = baseline - (height * ratio).max(1.0).min(height);
        mesh.add_colored_rect(
            Rect::from_min_max(pos2(left, top), pos2(right, baseline)),
            color,
        );
        if bar.alert {
            mesh.add_colored_rect(
                Rect::from_min_max(pos2(left, top), pos2(right, (top + 3.0).min(baseline))),
                alert,
            );
        }
    }
    clipped.add(mesh);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_log_axes_convert_back_to_data_units() {
        for (scale, value, position) in [(Scale::Log10, 1_000.0, 3.0), (Scale::Log1p, 0.0, 0.0)] {
            assert_eq!(scale.position(value), position);
            assert_eq!(scale.value(position), value);
        }
        let duration = 8_000.0;
        assert!((Scale::Log1p.value(Scale::Log1p.position(duration)) - duration).abs() < 1e-9);
    }

    #[test]
    fn paths_break_on_invalid_coordinates_and_domain_discontinuities() {
        let mut actual = Vec::new();
        runs(
            [0.0, 1.0, f32::NAN, 3.0, 4.0, 8.0, 9.0],
            |&x| Some(pos2(x, 0.0)),
            |last, current| current - last > 2.0,
            |run| actual.push(run.into_iter().map(|point| point.x).collect::<Vec<_>>()),
        );
        assert_eq!(actual, [vec![0.0, 1.0], vec![3.0, 4.0], vec![8.0, 9.0]]);
    }

    #[test]
    fn integral_axis_retains_small_offsets_from_large_origins() {
        let rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 30.0));
        let start = 1_i128 << 100;
        assert_eq!(tick_x(rect, start, start + 500, start + 250), 50.0);
    }
}
