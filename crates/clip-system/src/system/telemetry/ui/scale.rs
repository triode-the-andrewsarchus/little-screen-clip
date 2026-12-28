//! A range comes from reported limits or comparable channels. Never infer
//! that any part of the observed span is safe or expected.
use super::{Kind, Point, Series, Telemetry, Ui, WorkbenchColors};
use crate::system::attributes::decimal;
use egui::{Rect, pos2, vec2};

#[derive(Clone, Copy)]
pub(super) struct Scale {
    low: f64,
    high: f64,
    shared: bool,
}

impl Series {
    /// Only observations that can be drawn on this axis get a legend key.
    pub(in crate::system::telemetry) fn references(&self) -> impl Iterator<Item = f64> + '_ {
        self.markers
            .iter()
            .filter(|marker| marker.unit == self.current.unit)
            .filter_map(Point::fresh_value)
    }
}

impl Scale {
    pub(super) fn for_row(data: &Telemetry, row: &Series) -> Option<Self> {
        let value = row.current.fresh_value()?;
        if let Some((low, high)) = row.range {
            if !low.is_finite()
                || !high.is_finite()
                || high <= low
                || value < low
                || value > high
                || row.markers.iter().any(|marker| marker.retained)
            {
                return None;
            }
            return Some(Self {
                low,
                high,
                shared: false,
            });
        }
        if !matches!(data.kind, Kind::Hwmon) || !matches!(row.current.unit.as_str(), "°C" | "RPM")
        {
            return None;
        }
        let mut low = value;
        let mut high = value;
        for series in &data.series {
            if series.current.unit == row.current.unit
                && let Some(n) = series.current.fresh_value()
            {
                low = low.min(n);
                high = high.max(n);
            }
        }
        (low < high).then_some(Self {
            low,
            high,
            shared: true,
        })
    }

    pub(super) fn caption(self, unit: &str) -> String {
        let kind = if self.shared {
            "Channel span"
        } else {
            "Display span"
        };
        format!("{kind} {}–{} {unit}", decimal(self.low), decimal(self.high))
    }

    /// A shared span can cover just a few degrees. A bare rail would make
    /// similar readings look like opposite ends of a device's operating range.
    pub(super) fn compact(
        self,
        ui: &Ui,
        rect: Rect,
        row: &Series,
        reading: &str,
        c: WorkbenchColors,
    ) -> bool {
        let (text, plot) = rect.split_top_bottom_at_fraction(0.55);
        let legend = ui.painter().layout_no_wrap(
            self.caption(&row.current.unit),
            egui::FontId::proportional(11.5),
            c.text_secondary,
        );
        let reading = if self.shared && row.current.label == "Input" {
            &row.current.display
        } else {
            reading
        };
        let value = ui.painter().layout_no_wrap(
            reading.to_owned(),
            egui::FontId::proportional(13.0),
            c.text_primary,
        );
        if value.size().x + 8.0 + legend.size().x > text.width() {
            return false;
        }
        let p = ui.painter().with_clip_rect(text.intersect(ui.clip_rect()));
        p.galley(
            text.left_center() - vec2(0.0, value.size().y * 0.5),
            value,
            c.text_primary,
        );
        p.galley(
            text.right_center() - vec2(legend.size().x, legend.size().y * 0.5),
            legend,
            c.text_secondary,
        );
        self.draw(ui, plot, row, c);
        true
    }

    pub(super) fn draw(self, ui: &Ui, rect: Rect, row: &Series, c: WorkbenchColors) {
        let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let large = rect.height() >= 26.0;
        let radius = if large { 6.5 } else { 4.0 };
        let bar = rect.shrink2(vec2(radius + 1.0, rect.height() * 0.32));
        if !bar.is_positive() {
            return;
        }
        let x = |v: f64| {
            bar.left()
                + ((v - self.low) / (self.high - self.low)).clamp(0.0, 1.0) as f32 * bar.width()
        };
        p.rect_filled(bar, 3.0, c.recessed);
        if large {
            for tick in 0..=10 {
                let x = bar.left() + (tick as f32 / 10.0) * bar.width();
                p.vline(x, bar.y_range(), (1.0, c.border));
            }
        }
        for value in row.references() {
            p.vline(
                x(value),
                bar.y_range().expand(radius * 0.8),
                (2.0, c.text_secondary),
            );
        }
        if let Some(value) = row.current.fresh_value() {
            let point = pos2(x(value), bar.center().y);
            let color = if row.alarm { c.danger } else { c.accent };
            p.circle_filled(point, radius, color);
            p.circle_stroke(point, radius, (1.0, c.panel));
        }
    }
}

pub(super) fn distance(current: &Point, marker: &Point) -> Option<String> {
    if current.unit != marker.unit || !matches!(current.unit.as_str(), "°C" | "RPM") {
        return None;
    }
    let delta = marker.fresh_value()? - current.fresh_value()?;
    if !delta.is_finite() {
        return None;
    }
    if delta == 0.0 {
        return Some("At this reading".into());
    }
    let side = if delta > 0.0 { "above" } else { "below" };
    Some(format!(
        "{} {} {side} reading",
        decimal(delta.abs()),
        current.unit
    ))
}

#[test]
fn compact_sensor_rails_require_a_visible_span_with_units() {
    use crate::system::{
        attributes, collector::registered_fixture, overview::testing::strips, telemetry,
    };
    let values = [
        ("name", "k10temp"),
        ("temp1_input", "86125"),
        ("temp2_input", "83250"),
        ("temp3_input", "83000"),
    ];
    let (_temp, root, mut reads, mut doc) = registered_fixture("hwmon", "hwmon0", &values);
    let context = attributes::Context::discover(&root);
    for (name, _) in values {
        reads.observe(&mut doc, &root, &attributes::rule(&context, name).unwrap());
    }
    let data = telemetry::assemble(&doc, Kind::Hwmon, &root).unwrap();
    for frame in strips([138., 750., 915.], |ui, rect, c, palette| {
        telemetry::paint(ui, rect, &data, c, palette, &doc);
    }) {
        let expected = if frame.rect.width() < 200. { 0 } else { 3 };
        let spans = frame
            .labels
            .iter()
            .filter(|text| text.as_str() == "Channel span 83–86.125 °C")
            .count();
        let markers = frame.shapes.iter().filter(|s| {
            matches!(&s.shape, egui::Shape::Circle(circle) if circle.fill == frame.colors.accent)
        }).count();
        assert!(frame.labels.iter().any(|text| text.contains("86.125 °C")));
        assert_eq!(spans, expected, "{:?}", frame.labels);
        assert_eq!(markers, spans);
    }
}
