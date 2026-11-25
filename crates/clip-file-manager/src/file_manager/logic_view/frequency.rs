use super::{Viewer, Wave};
use crate::file_manager::{
    scope_view::plot,
    signal_view::{
        frequency_plot::{
            Display, TraceSpectrum, measurement_readout, paint_measurement, settings, spectrum_rect,
        },
        spectra::{Input, PeakWindow, Spectra},
        timeline::Link,
    },
};
use egui::{Color32, Rect, Ui};
use little_clip_core::engineering::{
    analysis::{Clock, SpectrumWindow},
    waveforms::display_value,
};
use std::ops::Range;

#[derive(Default)]
pub(super) struct Frequency {
    pub visible: bool,
    pub(super) spectra: Spectra,
    window: SpectrumWindow,
    span: Option<Range<f64>>,
    marker: Option<f64>,
    selected_lane: usize,
    sampled_rate: Option<f64>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct SavedFrequency {
    visible: bool,
    spectra: super::super::signal_view::spectra::DisplaySettings,
    window: SpectrumWindow,
    span: Option<Range<f64>>,
    marker: Option<f64>,
    selected_lane: usize,
    sampled_rate: Option<f64>,
}

impl Viewer {
    pub(in crate::file_manager) fn comparison_time_trace(&self, index: usize) -> bool {
        !self.trace_fft.contains_key(&index)
    }

    pub(super) fn toggle_lane_fft(&mut self, index: usize) {
        if self.trace_fft.remove(&index).is_none() {
            self.trace_fft.insert(index, TraceSpectrum::default());
        }
    }

    pub(super) fn time_wave(&self, index: usize) -> Option<&Wave> {
        let frame = self.frame.as_ref()?;
        if frame.key.span.start > self.span.start || frame.key.span.end < self.span.end {
            return None;
        }
        let offset = frame.key.visible.iter().position(|&shown| shown == index)?;
        frame.lanes.get(offset)
    }

    pub(super) fn paint_lane_fft(
        &mut self,
        ui: &mut Ui,
        heading: &mut Ui,
        rect: Rect,
        index: usize,
        color: Color32,
        clock: Clock,
    ) {
        let lane = &self.overview.lanes[index];
        let interval = self
            .selected
            .clone()
            .filter(|_| self.ranges.active.includes(index))
            .unwrap_or_else(|| self.span.clone());
        let default_rate = (32_768.0 / (interval.end - interval.start)).clamp(1.0, 1e12);
        let rate = lane
            .sample_rate
            .or(self.frequency.sampled_rate)
            .unwrap_or(default_rate);
        let input = self.logic_spectrum_input(index, rate);
        if let Some(fft) = self.trace_fft.get_mut(&index) {
            fft.paint(
                ui,
                heading,
                rect,
                ("logic-fft", index),
                color,
                Some(input),
                interval,
                self.frequency.window,
                true,
                clock,
            );
        }
    }

    fn logic_spectrum_input(&self, index: usize, rate: f64) -> Input {
        let lane = &self.overview.lanes[index];
        let domain = if lane.sample_rate.is_none() {
            self.overview.span.clone()
        } else {
            lane.start_seconds..lane.end_seconds.max(lane.start_seconds + rate.recip())
        };
        Input::logic(self.recording.clone(), index, &lane.name, domain, rate)
    }

    pub(super) fn frequency(&mut self, ui: &mut Ui, link: Option<&Link>) {
        if link.is_some_and(|link| link.clock.scale() != 1.0) {
            ui.weak("Frequency uses the recording clock");
        }
        let index = self.active;
        let lane = &self.overview.lanes[index];
        let default_rate = (32_768.0 / (self.span.end - self.span.start)).clamp(1.0, 1e12);
        let panel = &mut self.frequency;
        panel.controls(ui, index, lane, default_rate);
        let rate = lane
            .sample_rate
            .or(panel.sampled_rate)
            .unwrap_or(default_rate);
        let input = self.logic_spectrum_input(index, rate);
        let panel = &mut self.frequency;
        let interval = panel.spectra.region.interval(
            self.selected
                .clone()
                .filter(|_| self.ranges.active.includes(index)),
            &self.span,
        );
        panel
            .spectra
            .update(ui.ctx(), Some(input), interval, panel.window);
        if let Some(window) = panel.plot(ui, link) {
            let domain = link.map_or(&self.overview.span, |link| &link.domain);
            panel
                .spectra
                .inspect(window, &mut self.span, domain, rate.recip());
            ui.ctx().request_repaint();
        }
    }
}

impl Frequency {
    pub(super) fn save(&self) -> SavedFrequency {
        SavedFrequency {
            visible: self.visible,
            spectra: self.spectra.settings(),
            window: self.window,
            span: self.span.clone(),
            marker: self.marker,
            selected_lane: self.selected_lane,
            sampled_rate: self.sampled_rate,
        }
    }

    pub(super) fn restore(&mut self, state: SavedFrequency, lanes: usize) {
        self.visible = state.visible;
        self.spectra.restore_settings(state.spectra);
        self.window = state.window;
        self.span = state.span.filter(|span| !span.is_empty());
        self.marker = state.marker;
        self.selected_lane = state.selected_lane.min(lanes.saturating_sub(1));
        self.sampled_rate = state.sampled_rate.filter(|rate| *rate > 0.0);
    }
    fn controls(
        &mut self,
        ui: &mut Ui,
        index: usize,
        lane: &little_clip_core::engineering::logic::Lane,
        default_rate: f64,
    ) {
        if index != self.selected_lane {
            self.selected_lane = index;
            self.span = None;
            self.marker = None;
            self.sampled_rate = None;
            self.spectra.clear_result();
        }
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{} spectrum", lane.name));
            if lane.sample_rate.is_none() {
                let rate = self.sampled_rate.get_or_insert(default_rate);
                let speed = (*rate * 0.005).max(1.0);
                ui.label("Analysis rate");
                ui.add(
                    egui::DragValue::new(rate)
                        .range(1e-6..=1e15)
                        .speed(speed)
                        .suffix(" Hz"),
                );
            } else {
                ui.weak(display_value(lane.sample_rate.unwrap_or_default(), "Hz"));
            }
            if ui.button("Fit frequencies").clicked() {
                self.span = None;
            }
        });
        settings(ui, &mut self.spectra.region, &mut self.window);
    }

    fn plot(&mut self, ui: &mut Ui, link: Option<&Link>) -> Option<PeakWindow> {
        let (rect, response) = spectrum_rect(ui, 90.0);
        let ready = self.spectra.ready();
        let shown = ready.or_else(|| self.spectra.latest());
        let mut span = self.span.clone().unwrap_or(0.0..1.0);
        let color = plot::color(2);
        let mut display = Display {
            span: &mut self.span,
            marker: &mut self.marker,
            db: true,
            color: if ready.is_some() {
                color
            } else {
                color.gamma_multiply(0.48)
            },
        };
        let cursor = paint_measurement(ui, rect, &response, &mut span, &mut display, shown);
        measurement_readout(
            ui,
            ready,
            cursor,
            true,
            Link::clock(link),
            "Computing spectrum…",
        )
    }
}
