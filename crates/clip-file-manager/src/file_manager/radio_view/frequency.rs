use crate::{
    file_manager::{preview_copy, scope_view::plot as axis, signal_view::timeline},
    ui_appearance::WorkbenchColors,
};
use egui::{Align2, Color32, FontId, Mesh, Painter, Rect, Response, Sense, Stroke, Ui, pos2, vec2};
use little_clip_core::engineering::radio::{Channel, frequency_label};
use std::ops::{Range, RangeInclusive};

pub(super) struct View {
    pub open: bool,
    pub brush: Option<RangeInclusive<u64>>,
    lanes: [Vec<Tick>; 2],
    domain: Range<f64>,
    span: Range<f64>,
}

#[derive(Clone, Copy)]
struct Tick {
    hz: u64,
    channel: usize,
}

pub(super) enum Action {
    Select(usize),
    Filter,
}

impl Default for View {
    fn default() -> Self {
        Self {
            open: true,
            brush: None,
            lanes: [Vec::new(), Vec::new()],
            domain: 0.0..1.0,
            span: 0.0..1.0,
        }
    }
}

impl View {
    pub(super) fn rebuild(&mut self, channels: &[Channel], matched: &[usize]) {
        self.set_ticks(matched.iter().map(|&index| {
            let channel = &channels[index];
            (index, channel.receive_hz, channel.transmit_hz())
        }));
    }

    pub(super) fn set_ticks(&mut self, channels: impl Iterator<Item = (usize, u64, Option<u64>)>) {
        self.lanes.iter_mut().for_each(Vec::clear);
        for (channel, rx, tx) in channels {
            self.lanes[0].push(Tick { hz: rx, channel });
            if let Some(hz) = tx {
                self.lanes[1].push(Tick { hz, channel });
            }
        }
        for lane in &mut self.lanes {
            lane.sort_unstable_by_key(|tick| (tick.hz, tick.channel));
        }
        let low = self
            .lanes
            .iter()
            .filter_map(|lane| lane.first())
            .map(|tick| tick.hz)
            .min();
        let high = self
            .lanes
            .iter()
            .filter_map(|lane| lane.last())
            .map(|tick| tick.hz)
            .max();
        self.domain = low.zip(high).map_or(0.0..1.0, |(low, high)| {
            let padding = (((high - low) as f64) * 0.035).max(500.0);
            (low as f64 - padding).max(0.0)..high as f64 + padding
        });
        self.fit();
    }

    pub(super) fn fit(&mut self) {
        self.span = self.domain.clone();
    }

    pub(super) fn includes(&self, channel: &Channel) -> bool {
        self.brush.as_ref().is_none_or(|brush| {
            brush.contains(&channel.receive_hz)
                || channel.transmit_hz().is_some_and(|hz| brush.contains(&hz))
        })
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        channels: &[Channel],
        selected: Option<usize>,
        colors: WorkbenchColors,
    ) -> Option<Action> {
        if !self.open || self.lanes[0].is_empty() {
            return None;
        }
        let (outer, _) = ui.allocate_exact_size(vec2(ui.available_width(), 83.0), Sense::hover());
        let rect = Self::plot_rect(outer);
        let response = ui.interact(
            rect,
            ui.make_persistent_id("radio frequency map"),
            Sense::click_and_drag(),
        );
        if let Some(next) = timeline::navigate(ui.ctx(), rect, &response, &self.span, true) {
            self.span = timeline::fit(&self.domain, next, 10.0);
        }
        let modifier = ui.input(|input| input.modifiers.command || input.modifiers.alt);
        let (_, brush) = preview_copy::drag_range(ui, &response, response.id, modifier);
        let action = if let Some((start, end)) = brush {
            let left = (self.span.end - self.span.start).mul_add(f64::from(start), self.span.start);
            let right = (self.span.end - self.span.start).mul_add(f64::from(end), self.span.start);
            let limits = left.ceil() as u64..=right.floor() as u64;
            self.update_brush(Some(limits))
        } else if response.secondary_clicked() {
            self.update_brush(None)
        } else {
            None
        };
        let frequencies =
            selected.map(|index| (channels[index].receive_hz, channels[index].transmit_hz()));
        self.paint(ui.painter_at(outer), rect, frequencies, colors);
        let hovered = self.probe(
            ui.painter_at(rect),
            rect,
            &response,
            selected,
            colors,
            |index| {
                let channel = &channels[index];
                format!("{} {}", channel.number, channel.name)
            },
        );
        if response.clicked()
            && let Some(index) = hovered
        {
            if !self.includes(&channels[index]) {
                self.brush = None;
            }
            return Some(Action::Select(index));
        }
        action
    }

    pub(super) fn plot_rect(outer: Rect) -> Rect {
        Rect::from_min_max(outer.min + vec2(27.0, 2.0), outer.max - vec2(5.0, 15.0))
    }

    pub(super) fn probe(
        &self,
        painter: Painter,
        rect: Rect,
        response: &Response,
        selected: Option<usize>,
        colors: WorkbenchColors,
        channel_label: impl FnOnce(usize) -> String,
    ) -> Option<usize> {
        let pointer = response.hover_pos()?;
        let lane = usize::from(pointer.y >= rect.center().y);
        let hz = axis::at(rect, &self.span, pointer.x);
        let tick = self.nearest(rect, lane, hz, selected);
        let frequency = tick.map_or(hz.round() as u64, |tick| tick.hz);
        let mut label = format!("{} {}", ["RX", "TX"][lane], frequency_label(frequency));
        if let Some(tick) = tick {
            label.push_str(" · ");
            label.push_str(&channel_label(tick.channel));
        }
        crate::file_manager::scope_view::hover::paint_trace_readout(
            &painter,
            rect,
            tick.map_or(pointer.x, |tick| {
                axis::x_at(rect, &self.span, tick.hz as f64)
            }),
            Some(axis::lane(rect, lane, 2).center().y),
            Some(label),
            if lane == 0 {
                colors.accent
            } else {
                colors.focus
            },
        );
        tick.map(|tick| tick.channel)
    }

    fn update_brush(&mut self, brush: Option<RangeInclusive<u64>>) -> Option<Action> {
        if self.brush == brush || brush.as_ref().is_some_and(RangeInclusive::is_empty) {
            return None;
        }
        self.brush = brush;
        Some(Action::Filter)
    }

    fn nearest(&self, rect: Rect, lane: usize, hz: f64, selected: Option<usize>) -> Option<Tick> {
        let positions = &self.lanes[lane];
        let index = positions.partition_point(|tick| (tick.hz as f64) < hz);
        let previous = index.checked_sub(1).map(|index| positions[index]);
        let next = positions.get(index).copied();
        let chosen = [previous, next]
            .into_iter()
            .flatten()
            .filter(|tick| (self.span.start..=self.span.end).contains(&(tick.hz as f64)))
            .min_by(|a, b| ((a.hz as f64 - hz).abs()).total_cmp(&(b.hz as f64 - hz).abs()))?;
        let max_distance =
            (self.span.end - self.span.start) * 9.0 / f64::from(rect.width().max(1.0));
        if (chosen.hz as f64 - hz).abs() > max_distance {
            return None;
        }
        let first = positions.partition_point(|tick| tick.hz < chosen.hz);
        let end = positions.partition_point(|tick| tick.hz <= chosen.hz);
        positions[first..end]
            .iter()
            .find(|tick| Some(tick.channel) == selected)
            .or_else(|| positions.get(first))
            .copied()
    }

    pub(super) fn paint(
        &self,
        painter: Painter,
        rect: Rect,
        frequencies: Option<(u64, Option<u64>)>,
        colors: WorkbenchColors,
    ) {
        painter.rect_filled(rect, 3.0, colors.recessed);
        let clipped = painter.with_clip_rect(rect);
        if let Some(brush) = &self.brush {
            axis::highlight(
                &clipped,
                rect,
                &self.span,
                *brush.start() as f64..*brush.end() as f64,
                colors.accent.gamma_multiply(0.23),
            );
        }
        axis::labelled_x_axis(&painter, rect, &self.span, "Hz", colors.text_muted);
        for (index, label) in ["RX", "TX"].into_iter().enumerate() {
            let lane = axis::lane(rect, index, 2);
            painter.text(
                lane.left_center() - vec2(6.0, 0.0),
                Align2::RIGHT_CENTER,
                label,
                FontId::monospace(11.0),
                colors.text_primary,
            );
            clipped.hline(
                lane.x_range(),
                lane.center().y,
                Stroke::new(0.7, colors.text_muted.gamma_multiply(0.27)),
            );
            self.paint_lane(&clipped, lane, index, axis::color(index));
        }
        if let Some((rx, tx)) = frequencies {
            self.paint_selected(&clipped, rect, rx, tx, colors.focus);
        }
    }

    fn paint_lane(&self, painter: &Painter, lane: Rect, index: usize, color: Color32) {
        let positions = &self.lanes[index];
        let start = positions.partition_point(|tick| (tick.hz as f64) < self.span.start);
        let end = positions.partition_point(|tick| (tick.hz as f64) <= self.span.end);
        let mut marks = Mesh::default();
        let mut ticks = positions[start..end].iter().peekable();
        let column = |tick: &Tick| axis::x_at(lane, &self.span, tick.hz as f64).round();
        while let Some(tick) = ticks.next() {
            let x = column(tick);
            let mut count = 1;
            while ticks.next_if(|tick| column(tick) == x).is_some() {
                count += 1;
            }
            let height = (5.0 + (count as f32).log2() * 2.1).min(lane.height() * 0.42);
            let y = lane.center().y;
            marks.add_colored_rect(
                Rect::from_min_max(pos2(x - 0.6, y - height), pos2(x + 0.6, y + height)),
                color,
            );
        }
        painter.add(marks);
    }

    pub(super) fn paint_selected(
        &self,
        painter: &Painter,
        rect: Rect,
        rx: u64,
        tx: Option<u64>,
        color: Color32,
    ) {
        let [rx, tx] = [Some(rx), tx]
            .map(|frequency| frequency.map(|hz| axis::x_at(rect, &self.span, hz as f64)));
        let rx_y = axis::lane(rect, 0, 2).center().y;
        let tx_y = axis::lane(rect, 1, 2).center().y;
        if let Some((rx, tx)) = rx.zip(tx)
            && rect.x_range().contains(rx)
            && rect.x_range().contains(tx)
        {
            painter.line_segment(
                [pos2(rx, rx_y), pos2(tx, tx_y)],
                Stroke::new(1.0, color.gamma_multiply(0.55)),
            );
        }
        for (x, y) in [(rx, rx_y), (tx, tx_y)] {
            if let Some(x) = x.filter(|&x| rect.x_range().contains(x)) {
                painter.circle_stroke(pos2(x, y), 6.5, Stroke::new(1.35, color));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receive_and_transmit_resolve_to_the_same_source_channel() {
        let mut map = View::default();
        map.set_ticks([(0, 146_000_000, None), (15, 432_000_000, Some(439_000_000))].into_iter());
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 65.0));
        for (lane, hz) in [(0, 432_000_000.0), (1, 439_000_000.0)] {
            let hit = map.nearest(rect, lane, hz, None).unwrap();
            assert_eq!(hit.channel, 15);
            assert_eq!(hit.hz as f64, hz);
        }
    }
}
