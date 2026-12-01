use crate::{
    file_manager::{
        engineering_plot::{self, ActivityBar},
        navigation::{self, TickOffset},
    },
    ui_appearance::WorkbenchColors,
};
use egui::{Painter, Rect, Stroke, pos2};
use little_clip_core::engineering::{
    can::{ActivityBin, Summary},
    waveforms::display_value,
};
use std::ops::Range;

pub(super) type Domain = Range<i128>;

pub(super) fn domain(summary: &Summary) -> Domain {
    let [first, last] = summary.time_bounds_ns.unwrap_or([0, 0]);
    first..last + 1
}

pub(super) fn time_label(time: i128) -> String {
    display_value(time as f64 * 1e-9, "s")
}

pub(super) fn at(rect: Rect, span: &Domain, x: f32) -> i128 {
    span.start.saturating_add(
        engineering_plot::tick_offset(rect, span.end.saturating_sub(span.start), x).round() as i128,
    )
}

pub(super) fn x(rect: Rect, span: &Domain, time: i128) -> f32 {
    engineering_plot::tick_x(rect, span.start, span.end, time).clamp(rect.left(), rect.right())
}

pub(super) fn nearest(bins: &[ActivityBin], time: i128) -> Option<&ActivityBin> {
    let index = bins.partition_point(|bin| bin.time_ns.end <= time);
    match (
        index.checked_sub(1).and_then(|i| bins.get(i)),
        bins.get(index),
    ) {
        (Some(before), Some(after)) if time < after.time_ns.start => {
            if time - before.time_ns.end <= after.time_ns.start - time {
                Some(before)
            } else {
                Some(after)
            }
        }
        (_, Some(after)) => Some(after),
        (before, None) => before,
    }
}

pub(super) fn zoom(full: &Domain, span: &Domain, anchor: i128, delta: f32) -> Domain {
    let width = (span.end - span.start).max(1);
    let scale = f64::from((-delta * 0.003).clamp(-1.2, 1.2).exp());
    let fraction = (anchor - span.start) as f64 / width as f64;
    navigation::zoom_ticks(
        full,
        width,
        1_000,
        anchor,
        fraction,
        scale,
        TickOffset::Nearest,
    )
}

pub(super) fn draw(
    painter: &Painter,
    rect: Rect,
    span: &Domain,
    bins: &[ActivityBin],
    colors: WorkbenchColors,
) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    painter.rect_filled(rect, 3.0, colors.recessed);
    let first = bins.partition_point(|bin| bin.time_ns.end <= span.start);
    let count = bins[first..].partition_point(|bin| bin.time_ns.start < span.end);
    let bins = &bins[first..first + count];
    engineering_plot::activity_bars(
        painter,
        rect,
        span.clone(),
        bins.iter().map(|bin| ActivityBar {
            time: bin.time_ns.clone(),
            count: bin.frames,
            alert: bin.error_frames > 0,
        }),
        [0.0, 0.0],
        colors.accent.gamma_multiply(0.82),
        colors.warning,
    );
}

pub(super) fn highlight(
    painter: &Painter,
    rect: Rect,
    span: &Domain,
    selected: &Domain,
    colors: WorkbenchColors,
) {
    if selected.end <= span.start || selected.start >= span.end {
        return;
    }
    let left = x(rect, span, selected.start);
    let right = x(rect, span, selected.end);
    painter.rect_filled(
        Rect::from_min_max(pos2(left, rect.top()), pos2(right, rect.bottom())),
        0.0,
        colors.focus.gamma_multiply(0.18),
    );
    for x in [left, right] {
        painter.vline(x, rect.y_range(), Stroke::new(1.0, colors.focus));
    }
}

pub(super) fn marker(
    painter: &Painter,
    rect: Rect,
    span: &Domain,
    time: i128,
    colors: WorkbenchColors,
) {
    if span.contains(&time) {
        painter.vline(
            x(rect, span, time),
            rect.y_range(),
            Stroke::new(1.5, colors.focus),
        );
    }
}
