//! A range comes from reported limits or comparable channels. Never infer
//! that any part of the observed span is safe or expected.
use super::{Kind, Point, Series, Telemetry, Ui, WorkbenchColors};
use crate::system::{attributes::decimal, model::Outcome};
use egui::{Rect, pos2, vec2};

#[derive(Clone, Copy)]
pub(super) struct Scale {
    low: f64,
    high: f64,
    shared: bool,
}

fn fresh(point: &Point) -> Option<f64> {
    point
        .value
        .filter(|value| value.is_finite() && !point.retained && point.outcome == Outcome::Observed)
}

impl Scale {
    pub(super) fn for_row(data: &Telemetry, row: &Series) -> Option<Self> {
        let value = fresh(&row.current)?;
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
                && let Some(n) = fresh(&series.current)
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
        format!(
            "{kind}  {} – {} {unit}",
            decimal(self.low),
            decimal(self.high)
        )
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
        for marker in &row.markers {
            if marker.unit == row.current.unit
                && let Some(value) = fresh(marker)
            {
                p.vline(
                    x(value),
                    bar.y_range().expand(radius * 0.8),
                    (2.0, c.text_secondary),
                );
            }
        }
        if let Some(value) = fresh(&row.current) {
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
    let delta = fresh(marker)? - fresh(current)?;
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
