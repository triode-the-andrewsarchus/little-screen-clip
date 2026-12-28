//! All charts use the same elapsed-time ruler and preserve interrupted samples.
use super::{Comparison, Trend};
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{Align2, FontId, Painter, Pos2, Rect, Sense, Ui, pos2, vec2};

/// Formats a millisecond observation timestamp in local time.
pub fn local_time(ms: u64) -> String {
    i64::try_from(ms)
        .ok()
        .and_then(chrono::DateTime::from_timestamp_millis)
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

/// Keep room for both ends of the ruler even if the peak has a long unit.
fn axes(
    painter: &Painter,
    rect: Rect,
    c: WorkbenchColors,
    top: Option<&str>,
    first: u64,
    last: u64,
) -> Option<Rect> {
    const RULER_WIDTH: f32 = 130.0;
    let mut plot = rect.shrink2(vec2(9.0, 7.0));
    if plot.width() < 4.0 {
        return None;
    }
    plot.max.y -= 16.0;
    let font = FontId::monospace(11.0);
    if let Some(label) = top.filter(|_| plot.width() > 216.0) {
        let peak = painter.layout_no_wrap(label.into(), font.clone(), c.text_secondary);
        let start = plot.left() + peak.size().x;
        if plot.right() - start - 9.0 >= RULER_WIDTH {
            painter.galley(
                pos2(plot.left(), plot.top() - peak.size().y / 2.0),
                peak,
                c.text_secondary,
            );
            painter.text(
                pos2(start, plot.bottom()),
                Align2::RIGHT_CENTER,
                "0",
                font.clone(),
                c.text_secondary,
            );
            plot.min.x = start + 9.0;
        }
    }
    for y in [plot.top(), plot.bottom()] {
        painter.hline(plot.x_range(), y, (1.0, c.border_subtle));
    }
    if first == last {
        let note = painter.layout_no_wrap(
            "First reading".into(),
            FontId::proportional(12.0),
            c.text_secondary,
        );
        if note.size().x + 20.0 <= plot.width() {
            painter.galley(plot.center() - note.size() / 2.0, note, c.text_secondary);
        }
    } else {
        painter.hline(plot.x_range(), plot.center().y, (1.0, c.border_subtle));
    }
    let y = rect.bottom() - 2.0;
    painter.text(
        pos2(plot.left(), y),
        Align2::LEFT_BOTTOM,
        local_time(first),
        font.clone(),
        c.text_secondary,
    );
    if last != first && plot.width() >= RULER_WIDTH {
        painter.text(
            pos2(plot.right(), y),
            Align2::RIGHT_BOTTOM,
            local_time(last),
            font,
            c.text_secondary,
        );
    }
    Some(plot)
}

fn segment(painter: &Painter, c: WorkbenchColors, bottom: f32, from: Pos2, to: Pos2) {
    if from.x < to.x && from.y.min(to.y) < bottom {
        painter.add(egui::Shape::convex_polygon(
            vec![from, to, pos2(to.x, bottom), pos2(from.x, bottom)],
            c.accent.gamma_multiply(0.16),
            egui::Stroke::NONE,
        ));
    }
    painter.line_segment([from, to], (1.8, c.accent));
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
        let Some(plot) = axes(&painter, rect, c, top, first.time, last.time) else {
            return;
        };
        let mut previous = None;
        let cursor = response.hover_pos();
        let mut nearest = None;
        let mut distance = f32::INFINITY;
        for (index, sample) in self.samples.iter().enumerate() {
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
                segment(&painter, c, plot.bottom(), from, point);
            }
            // On a dense chart, mark both edges of each break. The first
            // reading may be isolated even after a long continuous run.
            let ends_run = self
                .samples
                .get(index + 1)
                .is_none_or(|next| next.gap_before);
            if self.samples.len() <= 16 || sample.gap_before || ends_run {
                let radius = if self.samples.len() == 1 { 4.0 } else { 2.5 };
                painter.circle_filled(point, radius, c.accent);
            }
            if let Some(cursor) = cursor {
                let dx = (point.x - cursor.x).abs();
                if dx < distance {
                    nearest = Some((point, sample));
                    distance = dx;
                }
            }
            previous = Some(point);
        }
        if let Some((point, sample)) = nearest {
            painter.vline(point.x, plot.y_range(), (1.0, c.text_secondary));
            painter.circle_filled(point, 4.0, c.text_primary);
            response.on_hover_text(format!("{} · {}", local_time(sample.time), sample.display));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::{model::Fact, retained_provenance_fixture};
    use clip_ui::{test_support::run_frame, ui_appearance::palette_for_ui};

    #[test]
    fn dense_plot_keeps_an_isolated_sample_and_a_long_peak_cannot_hide_the_ruler() {
        let mut doc = retained_provenance_fixture();
        doc.path = "/proc/loadavg".into();
        doc.facts = vec![Fact::counter(
            "Runnable tasks",
            3,
            &doc.path,
            "procfs task counts",
        )];
        doc.facts[0].observed_ms = 10_000;
        doc.stamp_fact_generations();
        let mut history = Comparison::start(&doc);
        let initial = run_frame(&egui::Context::default(), Default::default(), |ctx| {
            ctx.root_ui(|ui| {
                let c = WorkbenchColors::from_palette(palette_for_ui(ui));
                history.trace(ui, "Runnable tasks", c, 0.0);
            });
        });
        assert!(initial.shapes.iter().any(|shape| matches!(
            &shape.shape,
            egui::Shape::Text(text) if text.galley.job.text == "First reading"
        )));
        assert_eq!(
            initial
                .shapes
                .iter()
                .filter(|s| matches!(s.shape, egui::Shape::Circle(_)))
                .count(),
            1
        );
        history.interrupt();
        for _ in 0..18 {
            let old = doc.clone();
            doc.facts[0].observed_ms += 1000;
            history.refresh(&old, &doc);
        }
        let trend = &history.recent[0];
        let frame = run_frame(&egui::Context::default(), Default::default(), |ctx| {
            ctx.root_ui(|ui| {
                ui.set_max_width(265.0);
                let c = WorkbenchColors::from_palette(palette_for_ui(ui));
                trend.draw(ui, c, 0.0, 6.0, Some(&"X".repeat(80)));
            });
        });
        let mut dots = Vec::new();
        let mut times = Vec::new();
        let mut segments = Vec::new();
        for shape in frame.shapes {
            match shape.shape {
                egui::Shape::Circle(dot) => dots.push(dot.center.x),
                egui::Shape::Text(text) => times.push(text.galley.job.text.clone()),
                egui::Shape::LineSegment { points, stroke } if stroke.width > 1.0 => {
                    segments.push(points)
                }
                _ => {}
            }
        }
        assert_eq!(times, [local_time(10_000), local_time(28_000)]);
        assert_eq!(dots.len(), 3);
        assert!(dots[0] < dots[1] && dots[2] - dots[0] > 200.0);
        assert_eq!(segments.len(), 17);
        assert_eq!(segments[0][0].x, dots[1]);
        assert_eq!(local_time(u64::MAX), "unknown time");
    }
}
