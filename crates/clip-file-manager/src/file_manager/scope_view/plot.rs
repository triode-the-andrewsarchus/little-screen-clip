use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Stroke, pos2};
use little_clip_core::engineering::{
    scope::Channel,
    waveforms::{
        Envelope, Overview, Peak, display_axis_value, display_value, sample_span, time_span,
    },
};
use std::ops::Range;

const COLORS: [Color32; 4] = [
    Color32::from_rgb(80, 190, 248),
    Color32::from_rgb(249, 191, 72),
    Color32::from_rgb(104, 211, 143),
    Color32::from_rgb(238, 131, 184),
];

pub(in crate::file_manager) fn color(index: usize) -> Color32 {
    COLORS[index % COLORS.len()]
}

pub(super) fn fraction(range: &Range<f64>, x: f64) -> f32 {
    ((x - range.start) / (range.end - range.start).max(f64::MIN_POSITIVE)) as f32
}

pub(in crate::file_manager) fn at(rect: Rect, range: &Range<f64>, x: f32) -> f64 {
    range.start
        + f64::from(((x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0))
            * (range.end - range.start)
}

pub(in crate::file_manager) fn x_at(rect: Rect, range: &Range<f64>, time: f64) -> f32 {
    rect.left() + rect.width() * fraction(range, time)
}

pub(in crate::file_manager) fn lane(rect: Rect, index: usize, count: usize) -> Rect {
    let height = rect.height() / count.max(1) as f32;
    Rect::from_min_size(
        pos2(rect.left(), rect.top() + index as f32 * height),
        egui::vec2(rect.width(), height),
    )
}

pub(in crate::file_manager) fn axes(
    painter: &Painter,
    rect: Rect,
    span: &Range<f64>,
    foreground: Color32,
) {
    labelled_x_axis(painter, rect, span, "s", foreground);
}

pub(in crate::file_manager) fn labelled_x_axis(
    painter: &Painter,
    rect: Rect,
    span: &Range<f64>,
    unit: &str,
    foreground: Color32,
) {
    x_axis_with_grid(
        painter,
        rect,
        span,
        unit,
        foreground,
        std::iter::once(rect.y_range()),
    );
}

pub(super) fn x_divisions(rect: Rect) -> usize {
    (rect.width() / 90.0).round().clamp(2.0, 6.0) as usize
}

pub(in crate::file_manager) fn x_axis_with_grid(
    painter: &Painter,
    rect: Rect,
    span: &Range<f64>,
    unit: &str,
    foreground: Color32,
    grid: impl Iterator<Item = egui::Rangef> + Clone,
) {
    let divisions = x_divisions(rect);
    let spacing = (span.end - span.start) / divisions as f64;
    for bin in 0..=divisions {
        let fraction = bin as f32 / divisions as f32;
        let x = rect.left() + rect.width() * fraction;
        for range in grid.clone() {
            painter.vline(x, range, Stroke::new(1.0, foreground.gamma_multiply(0.21)));
        }
        let align = match bin {
            0 => Align2::LEFT_TOP,
            bin if bin == divisions => Align2::RIGHT_TOP,
            _ => Align2::CENTER_TOP,
        };
        painter.text(
            pos2(x, rect.bottom() + 2.0),
            align,
            display_axis_value((bin as f64).mul_add(spacing, span.start), spacing, unit),
            FontId::monospace(10.0),
            foreground,
        );
    }
}

pub(super) fn overview(painter: &Painter, rect: Rect, overview: &Overview) {
    let span = time_span(&overview.channels);
    for (index, (channel, envelope)) in overview
        .channels
        .iter()
        .zip(&overview.envelopes)
        .enumerate()
    {
        let lane = lane(rect, index, overview.channels.len()).shrink2(egui::vec2(0.0, 2.0));
        draw_envelope(
            painter,
            lane,
            &span,
            channel,
            envelope,
            envelope.extrema(),
            color(index),
        );
    }
}

pub(in crate::file_manager) fn draw_envelope(
    painter: &Painter,
    rect: Rect,
    span: &Range<f64>,
    channel: &Channel,
    envelope: &Envelope,
    bounds: Peak,
    stroke: Color32,
) {
    if !bounds.valid() {
        return;
    }
    let samples = sample_span(channel, span.clone());
    let first = samples.start;
    let count = samples.end.saturating_sub(first);
    if count == 0 {
        return;
    }
    let width = (rect.width() * painter.ctx().pixels_per_point())
        .ceil()
        .clamp(1.0, 4096.0) as usize;
    if envelope.step > count.div_ceil(width as u64) {
        draw_native_bins(
            painter, rect, span, channel, envelope, samples, bounds, stroke,
        );
        return;
    }
    let bins = envelope.columns(samples, width);
    let dt = count as f64 / bins.len().max(1) as f64;
    // A one-sample bin has a measured time. Wider columns represent intervals.
    let sample_offset = if envelope.exact && envelope.step == 1 && bins.len() as u64 == count {
        0.0
    } else {
        0.5
    };
    let mut mesh = egui::Mesh::default();
    let mut line = Vec::with_capacity(bins.len());
    let finish_segment = |line: &mut Vec<Pos2>| {
        if line.len() > 1 {
            painter.add(egui::Shape::line(
                std::mem::take(line),
                Stroke::new(1.05, stroke.gamma_multiply(0.84)),
            ));
        }
        line.clear();
    };
    for (index, peak) in bins.into_iter().enumerate() {
        if !peak.valid() {
            finish_segment(&mut line);
            continue;
        }
        let time = channel.start_seconds
            + (first as f64 + (index as f64 + sample_offset) * dt) * channel.interval_seconds;
        let x = x_at(rect, span, time);
        let (top, bottom) = (y_at(rect, bounds, peak.max), y_at(rect, bounds, peak.min));
        mesh.add_colored_rect(
            Rect::from_min_max(pos2(x - 0.45, top), pos2(x + 0.45, bottom.max(top + 0.8))),
            stroke,
        );
        line.push(pos2(x, (top + bottom) * 0.5));
    }
    painter.add(mesh);
    finish_segment(&mut line);
}

#[expect(
    clippy::too_many_arguments,
    reason = "native bins share the waveform axes"
)]
fn draw_native_bins(
    painter: &Painter,
    rect: Rect,
    span: &Range<f64>,
    channel: &Channel,
    envelope: &Envelope,
    samples: Range<u64>,
    bounds: Peak,
    color: Color32,
) {
    let first = samples.start.saturating_sub(envelope.start) / envelope.step;
    let end = samples
        .end
        .saturating_sub(envelope.start)
        .div_ceil(envelope.step);
    let mut mesh = egui::Mesh::default();
    let ink = color.gamma_multiply(if envelope.exact { 0.48 } else { 0.28 });
    // A subpixel plateau can disappear entirely when painted as a mesh.
    let pixel = painter.ctx().pixels_per_point().recip();
    for index in first..end.min(envelope.peaks.len() as u64) {
        let peak = envelope.peaks[index as usize];
        if !peak.valid() {
            continue;
        }
        let start = envelope.start + index * envelope.step;
        let end = start
            .saturating_add(envelope.step)
            .min(channel.sample_count);
        let left = x_at(rect, span, channel.time_at(start)).max(rect.left());
        let right = x_at(rect, span, channel.time_at(end)).min(rect.right());
        let top = y_at(rect, bounds, peak.max);
        let bottom = y_at(rect, bounds, peak.min).max(top + pixel);
        if left < right {
            mesh.add_colored_rect(
                Rect::from_min_max(pos2(left, top), pos2(right, bottom)),
                ink,
            );
        }
    }
    painter.add(mesh);
}

pub(in crate::file_manager) fn draw_raw(
    painter: &Painter,
    rect: Rect,
    span: &Range<f64>,
    start: f64,
    step: f64,
    values: &[f32],
    bounds: Peak,
    color: Color32,
) {
    if values.is_empty() || !bounds.valid() {
        return;
    }
    let mut first = 0;
    for segment in values.split(|value| !value.is_finite()) {
        let points = segment
            .iter()
            .enumerate()
            .map(|(index, &value)| {
                let time = start + (first + index) as f64 * step;
                pos2(x_at(rect, span, time), y_at(rect, bounds, value))
            })
            .collect::<Vec<Pos2>>();
        if points.len() == 1 {
            painter.circle_filled(points[0], 2.0, color);
        } else if !points.is_empty() {
            painter.add(egui::Shape::line(points, Stroke::new(1.3, color)));
        }
        first += segment.len() + 1;
    }
}

pub(in crate::file_manager) fn paint_y_scale(
    painter: &Painter,
    rect: Rect,
    bounds: Peak,
    unit: &str,
    color: Color32,
) {
    if !bounds.valid() {
        return;
    }
    let tick = |y, value| {
        painter.text(
            pos2(rect.left() - 6.0, y),
            Align2::RIGHT_CENTER,
            display_value(f64::from(value), unit),
            FontId::monospace(11.0),
            color,
        );
    };
    if bounds.min == bounds.max {
        tick(rect.center().y, bounds.min);
    } else {
        tick(rect.top(), bounds.max);
        tick(rect.bottom(), bounds.min);
    }
    if bounds.min <= 0.0 && bounds.max >= 0.0 {
        painter.hline(
            rect.x_range(),
            y_at(rect, bounds, 0.0),
            Stroke::new(1.0, color.gamma_multiply(0.30)),
        );
    }
}

pub(in crate::file_manager) fn y_at(rect: Rect, bounds: Peak, value: f32) -> f32 {
    let scale = (bounds.max - bounds.min).max(f32::MIN_POSITIVE);
    if bounds.min == bounds.max {
        rect.center().y
    } else {
        rect.bottom() - ((value - bounds.min) / scale).clamp(0.0, 1.0) * rect.height()
    }
}

pub(in crate::file_manager) fn highlight(
    painter: &Painter,
    rect: Rect,
    span: &Range<f64>,
    selection: Range<f64>,
    color: Color32,
) {
    let left = x_at(rect, span, selection.start).max(rect.left());
    let right = x_at(rect, span, selection.end).min(rect.right());
    if left <= right {
        painter.rect_filled(
            Rect::from_min_max(
                pos2(left, rect.top()),
                pos2(right.max(left + 0.75), rect.bottom()),
            ),
            0.0,
            color,
        );
    }
}
