//! Shared FIT plots for the activity viewer, geography strips and Canvas.
use crate::{geography::preview_hovered, ui_appearance::WorkbenchColors};
use egui::{Align2, Rect, Stroke, TextStyle, Ui, pos2, vec2};
use little_clip_core::geography::{ActivityMetric, ActivityPlot, units::Units};

pub(in crate::geography) fn paint(
    ui: &Ui,
    rect: Rect,
    plots: &[ActivityPlot],
    colors: WorkbenchColors,
    units: Option<Units>,
) {
    if !rect.is_positive() || plots.is_empty() {
        return;
    }
    let stacked = units.is_some();
    let width = rect.width() / if stacked { 1.0 } else { plots.len() as f32 };
    let height = rect.height() / if stacked { plots.len() as f32 } else { 1.0 };
    let step = if stacked {
        vec2(0.0, height)
    } else {
        vec2(width, 0.0)
    };
    for (i, plot) in plots.iter().enumerate() {
        let card = Rect::from_min_size(rect.min + step * i as f32, vec2(width, height)).shrink(1.0);
        chart(ui, card, plot, colors, units);
    }
}

fn chart(ui: &Ui, card: Rect, plot: &ActivityPlot, colors: WorkbenchColors, units: Option<Units>) {
    if !card.is_positive() {
        return;
    }
    let painter = ui.painter_at(card);
    painter.rect_filled(card, 3.0, colors.recessed);
    let (label, color) = match plot.metric {
        ActivityMetric::Elevation => ("Elevation", colors.success),
        ActivityMetric::HeartRate => ("Heart rate", colors.danger),
        ActivityMetric::Cadence => ("Cadence", colors.link),
        ActivityMetric::Speed => ("Speed", colors.accent),
    };
    let mut graph = card.shrink(4.0);
    let side = units.is_some() && card.width() >= 310.0;
    let title = graph.left_top();
    if side {
        graph.min.x += 154.0;
    } else if card.height() > 32.0 && card.width() >= 60.0 {
        graph.min.y += 15.0;
    }
    if !graph.is_positive() {
        return;
    }
    let hovered = preview_hovered(ui, graph)
        .then(|| ui.ctx().pointer_hover_pos())
        .flatten();
    if let Some(pos) = hovered {
        painter.vline(pos.x, graph.y_range(), Stroke::new(1.0, colors.text_muted));
    }
    if side || graph.top() > title.y {
        let position = hovered.map(|pos| ((pos.x - graph.left()) / graph.width()).clamp(0.0, 1.0));
        let label = caption(plot, label, units, position, card.size(), side);
        painter.text(
            title,
            Align2::LEFT_TOP,
            label,
            TextStyle::Small.resolve(ui.style()),
            colors.text_primary,
        );
    }
    trace(&painter, graph, plot, color);
}

fn caption(
    plot: &ActivityPlot,
    label: &str,
    units: Option<Units>,
    position: Option<f32>,
    size: egui::Vec2,
    side: bool,
) -> String {
    let range = if let Some(position) = position {
        let index = (position * plot.columns.len().saturating_sub(1) as f32).round() as usize;
        plot.columns
            .get(index)
            .copied()
            .flatten()
            .map(|(bounds, _)| bounds)
    } else {
        Some(plot.range)
    };
    let value = range.map_or_else(
        || "—".into(),
        |bounds| format_range(plot.metric, bounds, units.unwrap_or_default()),
    );
    if side && size.y >= 34.0 {
        format!("{label}\n{value}")
    } else if size.x >= 164.0 {
        format!("{label}  {value}")
    } else if position.is_some() {
        value
    } else {
        label.to_owned()
    }
}

fn format_range(metric: ActivityMetric, [low, high]: [f32; 2], units: Units) -> String {
    let (scale, suffix, decimals) = match (metric, units) {
        (ActivityMetric::Elevation, Units::Metric) => (1.0, "m", 1),
        (ActivityMetric::Elevation, Units::Imperial) => (1.0 / 0.3048, "ft", 1),
        (ActivityMetric::HeartRate, _) => (1.0, "bpm", 0),
        (ActivityMetric::Cadence, _) => (1.0, "rpm", 0),
        (ActivityMetric::Speed, Units::Metric) => (3.6, "km/h", 1),
        (ActivityMetric::Speed, Units::Imperial) => (3600.0 / 1609.344, "mph", 1),
    };
    let low = low * scale;
    let high = high * scale;
    if low == high {
        format!("{low:.decimals$} {suffix}")
    } else {
        format!("{low:.decimals$}–{high:.decimals$} {suffix}")
    }
}

fn trace(painter: &egui::Painter, rect: Rect, plot: &ActivityPlot, color: egui::Color32) {
    let [low, high] = plot.range;
    let y = |value| {
        if low == high {
            rect.center().y
        } else {
            rect.bottom() - rect.height() * ((value - low) / (high - low))
        }
    };
    let step = rect.width() / plot.columns.len().saturating_sub(1).max(1) as f32;
    let stroke = Stroke::new(1.5, color);
    let mut previous = None;
    for (i, column) in plot.columns.iter().enumerate() {
        let Some(([min, max], complete)) = *column else {
            previous = None;
            continue;
        };
        let x = rect.left() + step * i as f32;
        let middle = pos2(x, y(min.midpoint(max)));
        if min != max {
            painter.vline(x, y(max)..=y(min), stroke);
        }
        if complete && let Some(last) = previous {
            painter.line_segment([last, middle], stroke);
        } else {
            painter.circle_filled(middle, 1.5, color);
        }
        previous = complete.then_some(middle);
    }
}
