use super::{Capture, JOBS, activity, database};
use crate::file_manager::engineering_plot::{self, Labels};
use crate::{
    file_manager::{
        capture_browse::{KeyedJob, keyed_poll, start},
        preview_copy::Copies,
    },
    ui_appearance::WorkbenchColors,
};
use egui::{Align2, FontId, Painter, Rect, Sense, Stroke, Ui, pos2, vec2};
use little_clip_core::engineering::can::{
    Channel, Identifier, Index,
    dbc::Database,
    series::{Point, Series},
};
use little_clip_core::jobs::task::AsyncSlot;
use std::{fmt::Write, sync::Arc, time::Duration};

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Signal {
    pub channel: Channel,
    pub id: Identifier,
    pub field: usize,
}

pub(super) struct Hit {
    pub signal: Signal,
    pub point: Point,
}

#[derive(Clone, Copy)]
pub(super) struct FrameCursor {
    pub row: u64,
    pub time_ns: i128,
    pub evidence_visit: bool,
}

#[derive(Clone, PartialEq, Eq)]
struct Query {
    signal: Signal,
    span: activity::Domain,
}

#[derive(Default)]
pub(super) struct Plot {
    primary: Option<Lane>,
    comparison: Option<Lane>,
    interval: Option<activity::Domain>,
}

struct Lane {
    signal: Signal,
    task: KeyedJob<Query, Arc<Series>>,
    accepted: Option<(Query, Result<Arc<Series>, String>)>,
}

pub(super) struct Viewport<'a> {
    pub span: &'a activity::Domain,
    pub selection: Option<activity::Domain>,
    pub cursor: Option<FrameCursor>,
    pub origin: i128,
    pub colors: WorkbenchColors,
}

struct Chart<'a> {
    capture: &'a Arc<Capture>,
    database: &'a Arc<Database>,
    index: Option<&'a Arc<Index>>,
    span: &'a activity::Domain,
    cursor: Option<FrameCursor>,
    origin: i128,
    colors: WorkbenchColors,
    paired: bool,
}

impl Plot {
    pub fn pending(&self) -> bool {
        [&self.primary, &self.comparison]
            .into_iter()
            .flatten()
            .any(|lane| lane.task.is_some())
    }

    pub fn active(&self) -> bool {
        self.primary.is_some()
    }

    pub fn field_actions(&mut self, ui: &mut Ui, signal: Signal) {
        let primary = self
            .primary
            .as_ref()
            .is_some_and(|lane| lane.signal == signal);
        let comparison = self
            .comparison
            .as_ref()
            .is_some_and(|lane| lane.signal == signal);
        if ui
            .add_enabled(!primary, egui::Button::new("Plot signal").small())
            .on_hover_text("Start a plot for this decoded field.")
            .clicked()
        {
            *self = Self {
                primary: Some(Lane::new(signal.clone())),
                ..Self::default()
            };
            return;
        }
        if self.active()
            && ui
                .add_enabled(
                    !primary && !comparison,
                    egui::Button::new("Compare signal").small(),
                )
                .on_hover_text("Show this decoded field on the same time axis.")
                .clicked()
        {
            self.comparison = Some(Lane::new(signal));
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        capture: &Arc<Capture>,
        database: &Arc<Database>,
        index: Option<&Arc<Index>>,
        viewport: Viewport<'_>,
        copies: &mut Copies,
    ) -> Option<Hit> {
        if !self.active() {
            return None;
        }
        if !self.toolbar(ui, viewport.selection) {
            *self = Self::default();
            return None;
        }
        let chart = Chart {
            capture,
            database,
            index,
            span: self.interval.as_ref().unwrap_or(viewport.span),
            cursor: viewport.cursor,
            origin: viewport.origin,
            colors: viewport.colors,
            paired: self.comparison.is_some(),
        };
        let row = self.primary.as_mut()?.show(ui, &chart, copies, true);
        let comparison_row = self
            .comparison
            .as_mut()
            .and_then(|lane| lane.show(ui, &chart, copies, false));
        let (axis, _) = ui.allocate_exact_size(vec2(ui.available_width(), 12.0), Sense::hover());
        paint_time_axis(
            &ui.painter_at(axis),
            data_rect(axis),
            chart.span,
            chart.origin,
            chart.colors,
        );
        row.or(comparison_row)
    }

    fn toolbar(&mut self, ui: &mut Ui, selection: Option<activity::Domain>) -> bool {
        ui.horizontal_wrapped(|ui| {
            let capable = selection
                .as_ref()
                .is_some_and(|span| self.interval.as_ref() != Some(span));
            if ui
                .add_enabled(capable, egui::Button::new("Use selected time").small())
                .clicked()
            {
                self.interval = selection;
            }
            if ui
                .add_enabled(
                    self.interval.is_some(),
                    egui::Button::new("Follow timeline").small(),
                )
                .clicked()
            {
                self.interval = None;
            }
            if self.comparison.is_some()
                && ui
                    .add(
                        clip_ui::buttons::ButtonRole::Secondary
                            .for_ui(ui, "Remove comparison")
                            .small(),
                    )
                    .clicked()
            {
                self.comparison = None;
            }
            !ui.add(
                clip_ui::buttons::ButtonRole::Secondary
                    .for_ui(ui, "Close plot")
                    .small(),
            )
            .clicked()
        })
        .inner
    }
}

impl Lane {
    fn new(signal: Signal) -> Self {
        Self {
            signal,
            task: None,
            accepted: None,
        }
    }

    fn show(
        &mut self,
        ui: &mut Ui,
        chart: &Chart<'_>,
        copies: &mut Copies,
        primary: bool,
    ) -> Option<Hit> {
        let field = chart
            .database
            .message(self.signal.id)?
            .signals
            .get(self.signal.field)?;
        if let Some(ready) = keyed_poll(&mut self.task) {
            self.accepted = Some(ready);
        }
        let key = Query {
            signal: self.signal.clone(),
            span: chart.span.clone(),
        };
        if let Some(index) = chart.index {
            self.request(ui, &key, chart.capture, chart.database, index);
        }
        let result = self
            .accepted
            .as_ref()
            .filter(|(ready, _)| ready == &key)
            .map(|(_, result)| result);
        ui.horizontal_wrapped(|ui| {
            ui.strong(if field.unit.is_empty() {
                field.name.clone()
            } else {
                format!("{} ({})", field.name, field.unit)
            });
            ui.weak(format!("{} · {}", self.signal.channel, self.signal.id));
            match result {
                Some(Ok(series)) => series_actions(ui, series, &field.unit, copies),
                Some(Err(error)) => {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                None => {
                    ui.weak(if chart.index.is_some() {
                        "Reading decoded values…"
                    } else {
                        "Waiting for the CAN index…"
                    });
                }
            }
        });
        let height = if chart.paired { 82.0 } else { 96.0 };
        let (area, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
        let rect = data_rect(area).shrink2(vec2(0.0, 8.0));
        if !rect.is_positive() {
            return None;
        }
        let painter = ui.painter_at(area);
        painter.rect_filled(rect, 3.0, chart.colors.recessed);
        for tick in 1..4 {
            let x = rect.left() + rect.width() * tick as f32 / 4.0;
            painter.vline(
                x,
                rect.y_range(),
                Stroke::new(0.5, chart.colors.text_muted.gamma_multiply(0.35)),
            );
        }
        let Some(Ok(series)) = result else {
            return None;
        };
        let scale = paint_series(
            &painter,
            rect,
            chart.span,
            series,
            &field.unit,
            chart.colors,
        );
        if let Some(cursor) = chart.cursor {
            paint_selected(
                &painter,
                rect,
                chart,
                &series.points,
                cursor,
                scale,
                primary,
            );
        }
        let point_at = |pos| pick_signal_point(pos, rect, chart.span, series, scale);
        let clicked = response
            .clicked()
            .then(|| response.interact_pointer_pos().and_then(point_at))
            .flatten();
        if let Some(point) = response.hover_pos().and_then(point_at) {
            activity::marker(&painter, rect, chart.span, point.time_ns, chart.colors);
            response.on_hover_text(tooltip(point, &field.unit, chart.origin));
        }
        clicked.map(|point| Hit {
            signal: self.signal.clone(),
            point,
        })
    }

    fn request(
        &mut self,
        ui: &Ui,
        key: &Query,
        capture: &Arc<Capture>,
        database: &Arc<Database>,
        index: &Arc<Index>,
    ) {
        if self
            .accepted
            .as_ref()
            .is_some_and(|(ready, _)| ready == key)
            || self
                .task
                .as_ref()
                .is_some_and(|AsyncSlot { key: loading, .. }| loading == key)
        {
            return;
        }
        let requested = key.clone();
        let capture = capture.clone();
        let database = database.clone();
        let index = index.clone();
        self.task = Some(AsyncSlot::new(
            key.clone(),
            start(&JOBS, ui.ctx(), Duration::from_secs(30), move |cancel| {
                capture
                    .signal_series(&index, &database, &requested.signal, requested.span, cancel)
                    .map(Arc::new)
            }),
        ));
    }
}

fn data_rect(area: Rect) -> Rect {
    Rect::from_min_max(area.min + vec2(76.0, 0.0), area.max - vec2(4.0, 0.0))
}

fn paint_time_axis(
    painter: &Painter,
    rect: Rect,
    span: &activity::Domain,
    origin: i128,
    colors: WorkbenchColors,
) {
    if !rect.is_positive() {
        return;
    }
    let divisions = if rect.width() >= 460.0 { 4 } else { 1 };
    let width = span.end.saturating_sub(1) - span.start;
    let marks = engineering_plot::fractions(divisions)
        .enumerate()
        .map(|(tick, fraction)| {
            let time = span.start + width * tick as i128 / divisions as i128;
            (
                egui::lerp(rect.x_range(), fraction),
                fraction,
                activity::time_label(time - origin),
            )
        });
    engineering_plot::x_ticks(
        painter,
        rect.top(),
        Labels::mono(colors.text_muted, 0.0),
        std::iter::empty(),
        Stroke::NONE,
        marks,
    );
}

fn pick_signal_point(
    pos: egui::Pos2,
    rect: Rect,
    span: &activity::Domain,
    series: &Series,
    scale: Option<ValueScale>,
) -> Option<Point> {
    if !rect.with_max_y(missing_y(rect) + 3.0).contains(pos) {
        return None;
    }
    nearest_point(&series.points, activity::at(rect, span, pos.x), |point| {
        let y = scale
            .and_then(|scale| finite_value(point).map(|value| scale.y(rect, value)))
            .unwrap_or_else(|| missing_y(rect));
        (y - pos.y).abs()
    })
    .filter(|point| {
        let close_x = (activity::x(rect, span, point.time_ns) - pos.x).abs() <= 8.0;
        if finite_value(point).is_none() {
            close_x && (missing_y(rect) - pos.y).abs() <= 7.0
        } else {
            !series.reduced || close_x
        }
    })
}

fn points_at(points: &[Point], time: i128) -> &[Point] {
    let first = points.partition_point(|point| point.time_ns < time);
    let end = points[first..].partition_point(|point| point.time_ns == time) + first;
    &points[first..end]
}

fn nearest_point(
    points: &[Point],
    time: i128,
    vertical_distance: impl Fn(&Point) -> f32,
) -> Option<Point> {
    let next = points.partition_point(|point| point.time_ns < time);
    let before = next.checked_sub(1).and_then(|index| points.get(index));
    let near = match (before, points.get(next)) {
        (Some(before), Some(after)) if time - before.time_ns < after.time_ns - time => before,
        (_, Some(after)) => after,
        (before, None) => before?,
    };
    points_at(points, near.time_ns)
        .iter()
        .min_by(|a, b| vertical_distance(a).total_cmp(&vertical_distance(b)))
        .copied()
}

fn paint_selected(
    painter: &Painter,
    rect: Rect,
    chart: &Chart<'_>,
    points: &[Point],
    cursor: FrameCursor,
    scale: Option<ValueScale>,
    primary: bool,
) {
    activity::marker(painter, rect, chart.span, cursor.time_ns, chart.colors);
    if primary && cursor.evidence_visit && chart.span.contains(&cursor.time_ns) {
        paint_cursor_label(painter, rect, chart, cursor);
    }
    if let Some(scale) = scale
        && let Some(value) = points_at(points, cursor.time_ns)
            .iter()
            .find(|point| point.row == cursor.row)
            .and_then(finite_value)
    {
        painter.circle_stroke(
            pos2(
                activity::x(rect, chart.span, cursor.time_ns),
                scale.y(rect, value),
            ),
            4.0,
            Stroke::new(1.3, chart.colors.focus),
        );
    }
}

fn paint_cursor_label(painter: &Painter, rect: Rect, chart: &Chart<'_>, cursor: FrameCursor) {
    let x = activity::x(rect, chart.span, cursor.time_ns);
    let (x, align) = if x < rect.center().x {
        (x + 4.0, Align2::LEFT_TOP)
    } else {
        (x - 4.0, Align2::RIGHT_TOP)
    };
    painter.with_clip_rect(rect).text(
        pos2(x, rect.top() + 2.0),
        align,
        format!("Frame {}", cursor.row + 1),
        FontId::monospace(11.0),
        chart.colors.focus,
    );
}

fn finite_value(point: &Point) -> Option<f64> {
    point
        .decoded
        .map(|reading| reading.value)
        .filter(|value| value.is_finite())
}

fn tooltip(point: Point, unit: &str, origin: i128) -> String {
    let value = finite_value(&point).map_or_else(
        || "No value in this frame".into(),
        |value| database::physical(value, unit),
    );
    format!(
        "{} · Frame {} · {value}",
        activity::time_label(point.time_ns - origin),
        point.row + 1
    )
}

#[derive(Clone, Copy)]
struct ValueScale {
    gain: f64,
    floor: f64,
    width: f64,
}

impl ValueScale {
    fn from_points(points: &[Point]) -> Option<Self> {
        let (low, high) = points
            .iter()
            .filter_map(finite_value)
            .map(|value| (value, value))
            .reduce(|(low, high), (min, max)| (low.min(min), high.max(max)))?;
        let gain = low.abs().max(high.abs()).max(f64::MIN_POSITIVE);
        let floor = low / gain;
        Some(Self {
            gain,
            floor,
            width: high / gain - floor,
        })
    }

    fn y(self, rect: Rect, value: f64) -> f32 {
        let fraction = if self.width == 0.0 {
            0.5
        } else {
            (value / self.gain - self.floor) / self.width
        };
        let rect = rect.shrink2(vec2(0.0, 3.0));
        rect.bottom() - rect.height() * fraction as f32
    }
}

fn paint_series(
    painter: &Painter,
    rect: Rect,
    span: &activity::Domain,
    series: &Series,
    unit: &str,
    colors: WorkbenchColors,
) -> Option<ValueScale> {
    let mut gaps = egui::Mesh::default();
    for point in series
        .points
        .iter()
        .filter(|point| finite_value(point).is_none())
    {
        let position = pos2(activity::x(rect, span, point.time_ns), missing_y(rect));
        gaps.add_colored_rect(
            Rect::from_center_size(position, vec2(1.5, 4.0)),
            colors.text_muted,
        );
    }
    if !gaps.is_empty() {
        painter
            .with_clip_rect(rect.with_max_y(missing_y(rect) + 3.0))
            .add(gaps);
    }
    let scale = ValueScale::from_points(&series.points)?;
    let ticks: &[f64] = if scale.width == 0.0 {
        &[0.5]
    } else {
        &[0.0, 0.5, 1.0]
    };
    let marks = ticks.iter().map(|&tick| {
        let y = rect.bottom() - rect.height() * tick as f32;
        let value = database::physical(scale.width.mul_add(tick, scale.floor) * scale.gain, unit);
        (y, value)
    });
    engineering_plot::y_ticks(
        painter,
        rect,
        Labels::mono(colors.text_muted, 4.0),
        Stroke::new(0.5, colors.text_muted.gamma_multiply(0.35)),
        0.0,
        marks,
    );
    let plot = painter.with_clip_rect(rect.expand(2.0).intersect(painter.clip_rect()));
    let mut dots = egui::Mesh::default();
    engineering_plot::runs(
        &series.points,
        |point| {
            finite_value(point)
                .map(|value| pos2(activity::x(rect, span, point.time_ns), scale.y(rect, value)))
        },
        |_, _| false,
        |run| paint_points(&plot, run, &mut dots, colors.accent, series.reduced),
    );
    if !dots.is_empty() {
        plot.add(dots);
    }
    Some(scale)
}

fn missing_y(rect: Rect) -> f32 {
    rect.bottom() + 4.0
}

fn paint_points(
    painter: &Painter,
    points: Vec<egui::Pos2>,
    dots: &mut egui::Mesh,
    color: egui::Color32,
    reduced: bool,
) {
    if reduced || points.len() <= 1 {
        for point in points {
            dots.add_colored_rect(Rect::from_center_size(point, vec2(2.6, 2.6)), color);
        }
    } else {
        if points.len() <= 160 {
            for &point in &points {
                painter.circle_filled(point, 1.7, color);
            }
        }
        engineering_plot::paint_run(painter, points, Stroke::new(1.1, color), 0.0);
    }
}

fn series_actions(ui: &mut Ui, series: &Arc<Series>, unit: &str, copies: &mut Copies) {
    ui.weak(format!(
        "{} decoded · {} frames scanned",
        series.observations, series.frames_read
    ));
    if series.unavailable > 0 {
        ui.weak(format!("{} unavailable (ticks below)", series.unavailable));
    }
    if series.reduced {
        ui.weak("Showing time-binned extrema · Zoom for individual values");
    }
    if series.truncated {
        ui.weak("Scan limit reached · Zoom into a time range");
    }
    let exact = !series.truncated && !series.reduced && series.observations > 0;
    if ui
        .add_enabled(
            exact && !copies.busy(),
            egui::Button::new("Copy signal CSV").small(),
        )
        .clicked()
    {
        let series = series.clone();
        let unit = unit.to_owned();
        copies.start(ui.ctx(), move |_| copy_values(&series, &unit));
    }
}

fn copy_values(series: &Series, unit: &str) -> Result<String, String> {
    let mut csv = String::from("frame,timestamp_ns,value,unit,raw\n");
    let unit = unit.replace('"', "\"\"");
    for point in &series.points {
        let row = point.row + 1;
        let timestamp = point.time_ns;
        if let Some(reading) = point.decoded {
            let raw = database::raw_value(reading.raw);
            let value = reading.value;
            let _ = writeln!(csv, "{row},{timestamp},{value},\"{unit}\",{raw}");
        } else {
            let _ = writeln!(csv, "{row},{timestamp},,\"{unit}\",");
        }
    }
    little_clip_core::copy_text_to_system_clipboard(&csv).map_err(|error| error.to_string())?;
    Ok(format!("Copied {} decoded values", series.observations))
}

#[cfg(test)]
mod tests {
    use super::*;
    use little_clip_core::engineering::can::dbc::{DecodedValue, RawValue};

    #[test]
    fn invalid_physical_values_split_the_trace_and_do_not_change_its_scale() {
        let values = [1.0, 2.0, f64::INFINITY, 3.0, 4.0, f64::NAN];
        let points: Vec<_> = values
            .into_iter()
            .enumerate()
            .map(|(index, value)| Point {
                row: index as u64,
                time_ns: index as i128,
                decoded: Some(DecodedValue {
                    value,
                    raw: RawValue::Float(value),
                }),
            })
            .collect();
        let scale = ValueScale::from_points(&points).unwrap();
        assert_eq!(scale.gain, 4.0);
        assert_eq!(scale.floor, 0.25);
        assert!(ValueScale::from_points(&points[2..3]).is_none());
        let series = Series {
            points,
            observations: 4,
            unavailable: 2,
            frames_read: 6,
            reduced: false,
            truncated: false,
        };
        let palette =
            crate::ui_appearance::palette(little_clip_core::config::WorkbenchAppearance::Dark);
        let colors = WorkbenchColors::from_palette(&palette);
        let lengths = crate::file_manager::tests::painted_path_lengths(|painter| {
            let rect = Rect::from_min_size(pos2(20.0, 20.0), vec2(200.0, 100.0));
            assert!(paint_series(painter, rect, &(0..6), &series, "V", colors).is_some());
        });
        assert_eq!(lengths, [2, 2]);
    }

    #[test]
    fn coincident_points_select_the_value_closest_to_the_pointer() {
        let point = |row, time_ns, decoded| Point {
            row,
            time_ns,
            decoded,
        };
        let value = |value| {
            Some(DecodedValue {
                value,
                raw: RawValue::Float(value),
            })
        };
        let points = [
            point(1, 10, value(1.0)),
            point(2, 20, value(3.0)),
            point(3, 20, None),
            point(4, 20, value(9.0)),
            point(5, 30, value(2.0)),
        ];
        let rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 46.0));
        let scale = ValueScale::from_points(&points).unwrap();
        for (expected, height) in [(2, scale.y(rect, 3.0)), (4, scale.y(rect, 9.0))] {
            let pick = nearest_point(&points, 21, |point| {
                point.decoded.map_or(f32::INFINITY, |value| {
                    (scale.y(rect, value.value) - height).abs()
                })
            });
            assert_eq!(pick.map(|point| point.row), Some(expected));
        }
    }
}
