use super::{Viewer, plot, spectrum_input};
use crate::file_manager::signal_view::filter_editor::filter_ink;
use crate::file_manager::signal_view::frequency_plot::SpectrumRequest;
pub(super) use crate::file_manager::signal_view::frequency_plot::TraceSpectrum;
use egui::{Rect, Ui};
use little_clip_core::engineering::analysis::Clock;
use std::ops::Range;

#[derive(
    Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, serde::Deserialize, serde::Serialize,
)]
pub(in crate::file_manager) enum Trace {
    Recorded(usize),
    Math,
    Filtered(usize),
}

impl Trace {
    pub fn valid(self, channels: usize) -> bool {
        match self {
            Self::Recorded(index) | Self::Filtered(index) => index < channels,
            Self::Math => true,
        }
    }

    pub(super) fn color(self, ui: &Ui) -> egui::Color32 {
        match self {
            Self::Recorded(index) => plot::color(index),
            Self::Math => super::MATH_COLOR,
            Self::Filtered(_) => filter_ink(ui.visuals().dark_mode),
        }
    }
}

impl Viewer {
    pub(super) fn trace_fft_toggle(&self, ui: &mut Ui, trace: Trace) -> bool {
        let fft = self.trace_fft.contains_key(&trace);
        TraceSpectrum::toggle_button(ui, fft)
    }

    pub(super) fn toggle_trace_fft(&mut self, trace: Trace) {
        if self.trace_fft.remove(&trace).is_none() {
            self.trace_fft.insert(trace, TraceSpectrum::default());
        }
    }

    pub(in crate::file_manager) fn inline_fft_evidence(&self) -> Option<&Range<f64>> {
        self.inline_fft_evidence.as_ref()
    }

    pub(super) fn paint_trace_fft(
        &mut self,
        ui: &mut Ui,
        heading: &mut Ui,
        rect: Rect,
        trace: Trace,
        clock: Clock,
    ) {
        let interval = self
            .selection()
            .filter(|_| self.cursor_scope.includes(trace))
            .unwrap_or_else(|| self.span.clone());
        let input = match trace {
            Trace::Recorded(index) => Some(spectrum_input::Input::recorded(
                self.recording.clone(),
                index,
            )),
            Trace::Math => self.calculated().map(|(raw, _)| {
                spectrum_input::Input::derived("Math".into(), self.math_unit(), raw.clone())
            }),
            Trace::Filtered(index) => self
                .filters
                .input(index, &self.overview.channels[index].unit),
        };
        let color = trace.color(ui);
        if let Some(state) = self.trace_fft.get_mut(&trace) {
            let evidence = state.paint(
                ui,
                heading,
                rect,
                ("scope-trace-fft", trace),
                color,
                SpectrumRequest {
                    input,
                    interval,
                    window: self.spectrum_window,
                    db: self.spectrum_db,
                    clock,
                },
            );
            if evidence.is_some() {
                self.inline_fft_evidence = evidence;
            }
        }
    }
}
