use super::{PlottedChannel, Viewer, plot};
use crate::file_manager::{preview_job::Task, read_job::KeyedJob, signal_view::take_query_result};
use egui::{
    Align2, Color32, Context, FontId, Galley, Painter, Rangef, Rect, Stroke, pos2, text::LayoutJob,
    vec2,
};
use little_clip_core::jobs::task::AsyncSlot;
use little_clip_core::{
    BackgroundJobs,
    engineering::{
        scope::Channel,
        waveforms::{Peak, Recording, display_value},
    },
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, LazyLock},
    time::Duration,
};

static JOBS: LazyLock<BackgroundJobs> =
    LazyLock::new(|| BackgroundJobs::shared(little_clip_core::jobs::Pool::Io, 1, 1));
type Address = (usize, u64);
type Samples = BTreeMap<Address, Option<f32>>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Probe {
    Value(f32),
    Gap,
    Outside,
    Pending,
    Unavailable,
}

impl Probe {
    fn from_sample(value: f32) -> Self {
        if value.is_finite() {
            Self::Value(value)
        } else {
            Self::Gap
        }
    }

    pub fn text(self, unit: &str) -> String {
        match self {
            Self::Value(value) => display_value(f64::from(value), unit),
            Self::Gap => "No sample".into(),
            Self::Outside => "Outside recording".into(),
            Self::Pending => "Reading…".into(),
            Self::Unavailable => "Sample unavailable".into(),
        }
    }
}

#[derive(Default)]
pub(super) struct Hover {
    pub time: Option<f64>,
    samples: Samples,
    job: KeyedJob<BTreeSet<Address>, Samples>,
}

impl Hover {
    pub fn pending(&self) -> bool {
        self.job.is_some()
    }

    fn value(&self, address: Address) -> Probe {
        match self.samples.get(&address) {
            Some(Some(value)) => Probe::from_sample(*value),
            Some(None) => Probe::Unavailable,
            None => Probe::Pending,
        }
    }

    fn update(&mut self, ctx: &Context, recording: &Arc<Recording>, wanted: &BTreeSet<Address>) {
        if let Some((requested, result)) = take_query_result(&mut self.job) {
            self.samples.extend(
                result.unwrap_or_else(|_| requested.into_iter().map(|row| (row, None)).collect()),
            );
        }
        self.samples.retain(|row, _| wanted.contains(row));
        let needed = wanted
            .iter()
            .copied()
            .filter(|row| !self.samples.contains_key(row))
            .collect::<BTreeSet<_>>();
        if self.job.is_some() || needed.is_empty() {
            return;
        }
        let request = needed.clone();
        let recording = recording.clone();
        let repaint = ctx.clone();
        let task = Task::start(&JOBS, Duration::from_secs(3), move |cancel| {
            let result = recording.checked(cancel, |capture| {
                // A failed channel read should leave the other channels readable.
                Ok(request
                    .into_iter()
                    .map(|address @ (index, row)| {
                        let value = capture
                            .read_samples(index, row..row + 1, cancel)
                            .ok()
                            .and_then(|samples| samples.first().copied());
                        (address, value)
                    })
                    .collect())
            });
            repaint.request_repaint();
            result
        });
        self.job = Some(AsyncSlot::new(needed, task));
    }
}

fn coordinate(channel: &Channel, time: f64) -> Option<u64> {
    if channel.sample_count == 0
        || !(channel.start_seconds..channel.time_at(channel.sample_count)).contains(&time)
    {
        return None;
    }
    let position = (time - channel.start_seconds) / channel.interval_seconds;
    Some((position.round() as u64).min(channel.sample_count - 1))
}

impl Viewer {
    pub(super) fn cursor_trace(&self) -> Option<super::ScopeTrace> {
        self.cursor_scope
            .preferred(super::ScopeTrace::Recorded(self.active), |trace| {
                trace.valid(self.overview.channels.len())
            })
    }

    pub(super) fn cursor_reading_label(&self, trace: super::ScopeTrace) -> (String, String, f64) {
        use super::ScopeTrace;
        match trace {
            ScopeTrace::Recorded(index) => {
                let channel = &self.overview.channels[index];
                (
                    channel.name.clone(),
                    channel.unit.clone(),
                    channel.interval_seconds,
                )
            }
            ScopeTrace::Math => {
                let step = self.calculated().map_or(
                    self.overview.channels[self.active].interval_seconds,
                    |(raw, _)| raw.step,
                );
                ("Math".into(), self.math_unit(), step)
            }
            ScopeTrace::Filtered(index) => {
                let channel = &self.overview.channels[index];
                let name = self
                    .filtered_channels()
                    .find(|lane| lane.channel == index)
                    .map_or_else(
                        || format!("{} filtered", channel.name),
                        |lane| lane.name.into(),
                    );
                (name, channel.unit.clone(), channel.interval_seconds)
            }
        }
    }

    pub(super) fn cursor_probe(&self, trace: super::ScopeTrace, time: f64) -> (Option<u64>, Probe) {
        use super::ScopeTrace;
        let value = match trace {
            ScopeTrace::Recorded(index) => return self.recorded_probe(index, time),
            ScopeTrace::Filtered(index) => self.filters.probe(index, time).map(|probe| probe.value),
            ScopeTrace::Math => self
                .calculated()
                .and_then(|(samples, _)| samples.value_at(time)),
        };
        (None, value.map_or(Probe::Unavailable, Probe::from_sample))
    }

    pub(super) fn update_hover(&mut self, ctx: &Context) {
        let pointed = self
            .hover
            .time
            .into_iter()
            .flat_map(|time| self.visible_channels().map(move |index| (index, time)));
        let index = match self.cursor_trace() {
            Some(super::ScopeTrace::Recorded(index)) => Some(index),
            _ => None,
        };
        let cursors = index.into_iter().flat_map(|index| {
            self.cursors
                .into_iter()
                .flatten()
                .map(move |time| (index, time))
        });
        let wanted = pointed
            .chain(cursors)
            .filter_map(|(index, time)| {
                Some((index, coordinate(&self.overview.channels[index], time)?))
            })
            .filter(|&(index, row)| self.raw_value(index, row).is_none())
            .collect();
        self.hover.update(ctx, &self.recording, &wanted);
    }

    pub(super) fn recorded_probe(&self, index: usize, time: f64) -> (Option<u64>, Probe) {
        let Some(row) = coordinate(&self.overview.channels[index], time) else {
            return (None, Probe::Outside);
        };
        let value = self
            .raw_value(index, row)
            .map_or_else(|| self.hover.value((index, row)), Probe::from_sample);
        (Some(row), value)
    }

    fn raw_value(&self, index: usize, row: u64) -> Option<f32> {
        self.detail
            .as_ref()
            .and_then(|(_, data)| data.raw(index))
            .and_then(|raw| raw.sample_at(row))
            .or_else(|| {
                (self.measurement_key.as_ref()?.channel == index)
                    .then_some(&self.measurements.as_ref()?.raw)?
                    .sample_at(row)
            })
    }

    pub(super) fn paint_hover(
        &self,
        painter: &Painter,
        rect: Rect,
        visuals: &egui::Visuals,
        clock: little_clip_core::engineering::analysis::Clock,
        channels: &[PlottedChannel],
        time_plots: &[Rect],
    ) {
        let Some(time) = self.hover.time else { return };
        let ink = visuals.text_color();
        let fill = visuals.window_fill();
        let x = plot::x_at(rect, &self.span, time);
        let Some(layout) = ProbeLayout::new(painter, rect, x) else {
            return;
        };
        for plot in time_plots {
            painter.vline(x, plot.y_range(), Stroke::new(1.0, ink));
        }
        if let Some(first) = time_plots.first() {
            let visible = first.intersect(layout.visible);
            selection_label(
                &painter.with_clip_rect(visible),
                visible,
                x,
                visible.top() + 5.0,
                &display_value(clock.to_workspace(time), "s"),
                ink,
                fill,
            );
        }
        let mut labels = Vec::new();
        for channel in channels {
            labels.extend(layout.label(painter, self.recorded_label(channel, time, true), None));
        }
        let math_slot = self.physical_lanes();
        if let Some((raw, bounds)) = self.calculated()
            && let Some(value) = raw.value_at(time)
            && time_plots.contains(&self.lane(rect, math_slot).plot)
        {
            labels.extend(layout.label(
                painter,
                ProbeReading {
                    plot: self.lane(rect, math_slot).plot,
                    bounds: *bounds,
                    value: Probe::from_sample(value),
                    name: "Math",
                    unit: &self.math_unit(),
                    offset: 0.0,
                    unshifted_label: "unshifted",
                    color: super::MATH_COLOR,
                },
                None,
            ));
        }
        let filter_start = math_slot + usize::from(self.math_state.numeric().is_some());
        for (slot, probe) in self.filters.probes(time) {
            let plot = self.lane(rect, filter_start + slot).plot;
            if !time_plots.contains(&plot) {
                continue;
            }
            labels.extend(layout.label(
                painter,
                self.filtered_reading(painter, plot, probe, true),
                None,
            ));
        }
        layout.paint(painter, fill, &mut labels);
    }

    pub(super) fn paint_lane_probe(&self, painter: &Painter, channel: PlottedChannel) {
        if let Some(time) = self.hover.time.filter(|time| self.span.contains(time)) {
            self.paint_probe_reading(painter, time, self.recorded_label(&channel, time, false));
        }
    }

    pub(super) fn paint_filtered_probe(&self, painter: &Painter, rect: Rect, index: usize) {
        if let Some(time) = self.hover.time.filter(|time| self.span.contains(time))
            && let Some(probe) = self.filters.probe(index, time)
        {
            self.paint_probe_reading(
                painter,
                time,
                self.filtered_reading(painter, rect, probe, false),
            );
        }
    }

    fn paint_probe_reading(&self, painter: &Painter, time: f64, reading: ProbeReading<'_>) {
        reading.paint(painter, plot::x_at(reading.plot, &self.span, time));
    }

    fn filtered_reading<'a>(
        &'a self,
        painter: &Painter,
        plot: Rect,
        probe: super::filters::FilterProbe<'a>,
        show_name: bool,
    ) -> ProbeReading<'a> {
        ProbeReading {
            plot,
            bounds: probe.bounds,
            value: Probe::from_sample(probe.value),
            name: if show_name { probe.name } else { "" },
            unit: &self.overview.channels[probe.index].unit,
            offset: probe.offset,
            unshifted_label: "unshifted",
            color: crate::file_manager::signal_view::filter_editor::filter_ink(
                painter.ctx().global_style().visuals.dark_mode,
            ),
        }
    }

    fn recorded_label<'a>(
        &'a self,
        plotted: &PlottedChannel,
        time: f64,
        name: bool,
    ) -> ProbeReading<'a> {
        let index = plotted.index;
        let channel = &self.overview.channels[index];
        ProbeReading {
            plot: plotted.plot,
            bounds: plotted.bounds,
            value: self.recorded_probe(index, time).1,
            name: if name { &channel.name } else { "" },
            unit: &channel.unit,
            offset: plotted.display_offset,
            unshifted_label: "raw",
            color: plot::color(index),
        }
    }
}

pub(in crate::file_manager) struct ProbeReading<'a> {
    plot: Rect,
    bounds: Peak,
    value: Probe,
    name: &'a str,
    unit: &'a str,
    offset: f32,
    unshifted_label: &'static str,
    color: Color32,
}

impl<'a> ProbeReading<'a> {
    pub(in crate::file_manager) fn derived(
        plot: Rect,
        bounds: Peak,
        value: f32,
        unit: &'a str,
        offset: f32,
        color: Color32,
    ) -> Self {
        Self {
            plot,
            bounds,
            value: Probe::from_sample(value),
            name: "",
            unit,
            offset,
            unshifted_label: "unshifted",
            color,
        }
    }

    pub(in crate::file_manager) fn paint(&self, painter: &Painter, x: f32) {
        paint_trace_readout(
            painter,
            self.plot,
            x,
            self.intersection(),
            Some(self.caption()),
            self.color,
        );
    }

    fn intersection(&self) -> Option<f32> {
        match self.value {
            Probe::Value(value) if self.bounds.valid() => {
                Some(plot::y_at(self.plot, self.bounds, value))
            }
            _ => None,
        }
    }

    fn caption(&self) -> String {
        let mut caption = if self.name.is_empty() {
            self.value.text(self.unit)
        } else {
            format!("{}  {}", self.name, self.value.text(self.unit))
        };
        if self.offset != 0.0
            && let Probe::Value(value) = self.value
        {
            let displayed = display_value(f64::from(value) + f64::from(self.offset), self.unit);
            caption.push_str(&format!(" {} · {displayed} shifted", self.unshifted_label));
        }
        caption
    }
}

pub(in crate::file_manager) fn paint_trace_readout(
    painter: &Painter,
    rect: Rect,
    x: f32,
    intersection: Option<f32>,
    caption: Option<String>,
    accent: Color32,
) {
    let Some(layout) = ProbeLayout::new(painter, rect, x) else {
        return;
    };
    let painter = painter.with_clip_rect(layout.visible);
    let visuals = &painter.ctx().global_style().visuals;
    let text = visuals.text_color();
    painter.vline(x, layout.visible.y_range(), Stroke::new(1.0, text));
    if let Some(caption) = caption {
        layout.paint_readout(&painter, intersection, rect.center().y, caption, accent);
    }
}

pub(in crate::file_manager) fn paint_point_readout(
    painter: &Painter,
    point: egui::Pos2,
    caption: String,
    accent: Color32,
) {
    if let Some(layout) = ProbeLayout::new(painter, painter.clip_rect(), point.x) {
        layout.paint_readout(painter, Some(point.y), point.y, caption, accent);
    }
}

pub(in crate::file_manager) fn paint_intersections(
    painter: &Painter,
    rect: Rect,
    x: f32,
    readings: impl IntoIterator<Item = (f32, String, Color32)>,
) {
    let Some(layout) = ProbeLayout::new(painter, rect, x) else {
        return;
    };
    let painter = painter.with_clip_rect(layout.visible);
    let visuals = &painter.ctx().global_style().visuals;
    painter.vline(
        x,
        layout.visible.y_range(),
        Stroke::new(1.0, visuals.text_color()),
    );
    let mut labels: Vec<_> = readings
        .into_iter()
        .filter_map(|(y, caption, color)| {
            layout.label_at(
                &painter,
                Some(y),
                y,
                || caption,
                color,
                visuals.text_color(),
            )
        })
        .collect();
    layout.paint(&painter, visuals.window_fill(), &mut labels);
}

struct ProbeLayout {
    visible: Rect,
    x: f32,
    to_right: bool,
    text_width: f32,
}

const PANEL_PADDING: f32 = 6.0;

impl ProbeLayout {
    fn new(painter: &Painter, rect: Rect, x: f32) -> Option<Self> {
        let visible = rect.intersect(painter.clip_rect());
        if !visible.is_positive() || !visible.x_range().contains(x) {
            return None;
        }
        let left = x - visible.left();
        let right = visible.right() - x;
        Some(Self {
            visible,
            x,
            to_right: right >= left,
            text_width: (left.max(right) - 19.0).max(1.0),
        })
    }

    fn paint_readout(
        &self,
        painter: &Painter,
        intersection: Option<f32>,
        fallback_y: f32,
        caption: String,
        accent: Color32,
    ) {
        let visuals = &painter.ctx().global_style().visuals;
        if let Some(label) = self.label_at(
            painter,
            intersection,
            fallback_y,
            || caption,
            accent,
            visuals.text_color(),
        ) {
            let height = label.1.size().y + PANEL_PADDING;
            let top = panel_top(label.0, height, self.visible.y_range());
            self.paint_panel(painter, visuals.window_fill(), &[label], top, height);
        }
    }

    fn label(
        &self,
        painter: &Painter,
        reading: ProbeReading<'_>,
        foreground: Option<Color32>,
    ) -> Option<(f32, Arc<Galley>)> {
        self.label_at(
            painter,
            reading.intersection(),
            reading.plot.center().y,
            || reading.caption(),
            reading.color,
            foreground.unwrap_or(reading.color),
        )
    }

    fn label_at(
        &self,
        painter: &Painter,
        intersection: Option<f32>,
        fallback_y: f32,
        caption: impl FnOnce() -> String,
        accent: Color32,
        foreground: Color32,
    ) -> Option<(f32, Arc<Galley>)> {
        let y = intersection.unwrap_or(fallback_y);
        if !self.visible.y_range().contains(y) {
            return None;
        }
        if intersection.is_some() {
            painter.circle_filled(pos2(self.x, y), 3.0, accent);
        }
        let mut job = LayoutJob::simple(
            caption(),
            FontId::monospace(12.0),
            foreground,
            self.text_width,
        );
        job.wrap.max_rows = 2;
        Some((y, painter.layout_job(job)))
    }

    fn paint(&self, painter: &Painter, fill: Color32, labels: &mut [(f32, Arc<Galley>)]) {
        labels.sort_by(|first, second| first.0.total_cmp(&second.0));
        let panels = label_panels(
            labels.iter().map(|(y, label)| (*y, label.size().y)),
            self.visible.y_range(),
        );
        for panel in panels {
            self.paint_panel(painter, fill, &labels[panel.rows], panel.top, panel.height);
        }
    }

    fn paint_panel(
        &self,
        painter: &Painter,
        fill: Color32,
        rows: &[(f32, Arc<Galley>)],
        top: f32,
        height: f32,
    ) {
        let width = rows
            .iter()
            .map(|(_, line)| line.size().x)
            .fold(0.0_f32, f32::max)
            + 12.0;
        let left = if self.to_right {
            self.x + 7.0
        } else {
            self.x - width - 7.0
        };
        let rect = Rect::from_min_size(pos2(left, top), vec2(width, height));
        painter.rect_filled(rect, 3.0, fill);
        let mut top = rect.top() + 3.0;
        for (_, line) in rows {
            painter.galley(pos2(left + 6.0, top), line.clone(), Color32::PLACEHOLDER);
            top += line.size().y;
        }
    }
}

fn panel_top(y: f32, height: f32, area: Rangef) -> f32 {
    (y - height * 0.5).clamp(area.min, (area.max - height).max(area.min))
}

struct LabelPanel {
    rows: std::ops::Range<usize>,
    top: f32,
    height: f32,
    first_y: f32,
}

fn label_panels(labels: impl Iterator<Item = (f32, f32)>, area: Rangef) -> Vec<LabelPanel> {
    let mut panels: Vec<LabelPanel> = Vec::new();
    for (index, (y, height)) in labels.enumerate() {
        let height = height + PANEL_PADDING;
        let mut panel = LabelPanel {
            rows: index..index + 1,
            top: panel_top(y, height, area),
            height,
            first_y: y,
        };
        while panels
            .last()
            .is_some_and(|prev| prev.top + prev.height > panel.top)
        {
            let prev = panels.pop().expect("overlapping panel");
            panel.height += prev.height - PANEL_PADDING;
            panel.first_y = prev.first_y;
            panel.rows.start = prev.rows.start;
            panel.top = panel_top((prev.first_y + y) * 0.5, panel.height, area);
        }
        panels.push(panel);
    }
    panels
}

pub(super) fn selection_label(
    painter: &Painter,
    rect: Rect,
    x: f32,
    y: f32,
    label: &str,
    ink: Color32,
    fill: Color32,
) {
    let galley = painter.layout_no_wrap(label.to_owned(), FontId::monospace(11.0), ink);
    let size = galley.size() + vec2(10.0, 4.0);
    let left = (x + 4.0).min(rect.right() - size.x).max(rect.left());
    let panel = Rect::from_min_size(pos2(left, y), size);
    painter.rect_filled(panel, 3.0, fill);
    painter.galley(
        Align2::CENTER_CENTER
            .align_size_within_rect(galley.size(), panel)
            .min,
        galley,
        ink,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gap_zero_failed_and_unread_addresses_stay_distinct() {
        let hover = Hover {
            samples: BTreeMap::from([
                ((0, 100), Some(f32::NAN)),
                ((1, 100), Some(0.0)),
                ((2, 100), None),
            ]),
            ..Default::default()
        };
        assert_eq!(hover.value((0, 100)), Probe::Gap);
        assert_eq!(hover.value((1, 100)), Probe::Value(0.0));
        assert_eq!(hover.value((2, 100)), Probe::Unavailable);
        assert_eq!(hover.value((1, 101)), Probe::Pending);
        assert_eq!(Probe::Value(0.0).text("A"), "0 A");
    }

    #[test]
    fn probe_rows_are_native_to_each_channel_and_stop_at_its_coverage() {
        let channel = Channel {
            name: "CH1".into(),
            unit: "V".into(),
            sample_count: 4,
            start_seconds: -0.5,
            interval_seconds: 0.125,
        };
        assert_eq!(coordinate(&channel, -0.51), None);
        assert_eq!(coordinate(&channel, -0.5), Some(0));
        assert_eq!(coordinate(&channel, -0.26), Some(2));
        assert_eq!(coordinate(&channel, -0.01), Some(3));
        assert_eq!(coordinate(&channel, 0.0), None);
    }

    #[test]
    fn shifted_probe_reports_original_units_and_preserves_missing_sample_state() {
        let reading = |value, offset| ProbeReading {
            plot: Rect::NOTHING,
            bounds: Peak::default(),
            value,
            name: "",
            unit: "V",
            offset,
            unshifted_label: "raw",
            color: Color32::WHITE,
        };
        assert_eq!(
            reading(Probe::Value(1.0), 0.5).caption(),
            "1 V raw · 1.5 V shifted"
        );
        let filtered = ProbeReading {
            unshifted_label: "unshifted",
            ..reading(Probe::Value(1.0), 0.5)
        };
        assert_eq!(filtered.caption(), "1 V unshifted · 1.5 V shifted");
        assert_eq!(reading(Probe::Value(1.0), 0.0).caption(), "1 V");
        assert_eq!(reading(Probe::Gap, 0.5).caption(), "No sample");
    }

    #[test]
    fn probe_panels_merge_overlapping_labels_and_keep_separate_intersections() {
        let panels = label_panels(
            [(15.0, 12.0), (28.0, 12.0), (96.0, 12.0)].into_iter(),
            Rangef::new(0.0, 100.0),
        );
        assert_eq!(
            panels
                .iter()
                .map(|panel| panel.rows.clone())
                .collect::<Vec<_>>(),
            [0..2, 2..3]
        );
        assert_eq!(panels[1].top + panels[1].height, 100.0);
        assert!(panels[0].top + panels[0].height < panels[1].top);
    }
}
