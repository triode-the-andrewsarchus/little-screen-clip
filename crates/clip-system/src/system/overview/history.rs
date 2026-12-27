//! All charts use the same elapsed-time ruler and preserve interrupted samples.
use super::{Comparison, Trend};
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{Align2, FontId, Sense, Ui, pos2, vec2};

/// Formats a millisecond observation timestamp in local time.
pub fn local_time(ms: u64) -> String {
    chrono::DateTime::from_timestamp_millis(ms as i64)
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%H:%M:%S")
                .to_string()
        })
        .unwrap_or_else(|| "unknown time".into())
}

impl Comparison {
    pub(in crate::system) fn trace(
        &self,
        ui: &mut Ui,
        key: &str,
        c: WorkbenchColors,
        minimum_peak: f64,
    ) {
        let Some(trend) = self.recent.iter().find(|t| t.field.label == key) else {
            ui.allocate_ui(vec2(ui.available_width(), 76.0), |ui| {
                ui.centered_and_justified(|ui| ui.weak("Waiting for a comparable reading"));
            });
            return;
        };
        let Some(high) = trend
            .samples
            .iter()
            .max_by(|a, b| a.value.total_cmp(&b.value))
        else {
            return;
        };
        let peak = high.value.max(minimum_peak);
        let label = if minimum_peak > high.value {
            format!("{minimum_peak:.0}%")
        } else {
            high.display.clone()
        };
        trend.draw(ui, c, 0.0, peak, Some(&label));
    }
}

impl Trend {
    /// Draws a time series for the supplied vertical range, with a sample cursor.
    pub fn chart(&self, ui: &mut Ui, c: WorkbenchColors, low: f64, high: f64) {
        self.draw(ui, c, low, high, None);
    }

    fn draw(&self, ui: &mut Ui, c: WorkbenchColors, low: f64, high: f64, top: Option<&str>) {
        let (Some(first), Some(last)) = (self.samples.front(), self.samples.back()) else {
            return;
        };
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 76.0), Sense::hover());
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        painter.rect_filled(rect, 4.0, c.recessed);
        let span = last.time.saturating_sub(first.time).max(1);
        let mut plot = rect.shrink2(vec2(9.0, 7.0));
        if plot.width() < 4.0 {
            return;
        }
        plot.max.y -= 16.0;
        if let Some(label) = top
            && plot.width() > 216.0
        {
            let font = FontId::monospace(11.0);
            let size = painter
                .layout_no_wrap(label.into(), font.clone(), c.text_secondary)
                .size();
            let start = plot.left() + size.x;
            painter.text(
                pos2(start, plot.top()),
                Align2::RIGHT_CENTER,
                label,
                font.clone(),
                c.text_secondary,
            );
            painter.text(
                pos2(start, plot.bottom()),
                Align2::RIGHT_CENTER,
                "0",
                font,
                c.text_secondary,
            );
            plot.min.x = start + 9.0;
        }
        for y in [plot.top(), plot.center().y, plot.bottom()] {
            painter.hline(plot.x_range(), y, (1.0, c.border_subtle));
        }
        let mut previous: Option<egui::Pos2> = None;
        let mut nearest = None;
        let mut distance = f32::INFINITY;
        for sample in &self.samples {
            let x = sample.time.saturating_sub(first.time) as f32 / span as f32;
            let y = if high > low {
                ((high - sample.value) / (high - low)).clamp(0.0, 1.0) as f32
            } else if top.is_some() {
                1.0
            } else {
                0.5
            };
            let point = plot.lerp_inside(vec2(x, y));
            if let Some(from) = previous
                && !sample.gap_before
            {
                if from.y < plot.bottom() || point.y < plot.bottom() {
                    painter.add(egui::Shape::convex_polygon(
                        vec![
                            from,
                            point,
                            pos2(point.x, plot.bottom()),
                            pos2(from.x, plot.bottom()),
                        ],
                        c.accent.gamma_multiply(0.16),
                        egui::Stroke::NONE,
                    ));
                }
                painter.line_segment([from, point], (1.8, c.accent));
            }
            if self.samples.len() <= 16 || sample.gap_before || sample.time == last.time {
                painter.circle_filled(point, 2.5, c.accent);
            }
            if let Some(cursor) = response.hover_pos() {
                let dx = (point.x - cursor.x).abs();
                if dx < distance {
                    nearest = Some((point, sample));
                    distance = dx;
                }
            }
            previous = Some(point);
        }
        for (x, anchor, time) in [
            (plot.left(), Align2::LEFT_BOTTOM, first.time),
            (plot.right(), Align2::RIGHT_BOTTOM, last.time),
        ]
        .into_iter()
        .take(if plot.width() < 130.0 {
            1
        } else {
            self.samples.len()
        }) {
            painter.text(
                pos2(x, rect.bottom() - 2.0),
                anchor,
                local_time(time),
                FontId::monospace(11.0),
                c.text_secondary,
            );
        }
        if let Some((point, sample)) = nearest {
            painter.vline(point.x, plot.y_range(), (1.0, c.text_secondary));
            painter.circle_filled(point, 4.0, c.text_primary);
            response.on_hover_text(format!("{} · {}", local_time(sample.time), sample.display));
        }
    }
}
