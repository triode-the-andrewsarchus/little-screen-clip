//! File-backed oscilloscope plots with one timeline shared by cursors and analysis.
use little_clip_core::jobs::task::AsyncSlot;

mod channels;
mod comparison;
mod digital;
pub(super) use digital::ThresholdInput;
mod filters;
pub(super) use filters::{FilterSamples, FilteredChannel};
#[cfg(test)]
mod frame_benchmark;
pub(super) mod hover;
pub(super) mod lanes;
pub(super) use comparison::TraceInteraction;
pub(super) use lanes::COLLAPSED_HEIGHT;
pub(super) use lanes::{Lane, trace_header};
pub(super) use lanes::{move_trace, scroll_trace_drag, trace_drop};
mod logic_export;
mod math;
pub(super) mod plot;
pub(super) mod reads;
mod session;
mod snap;
mod trace_fft;
pub(super) use session::{AnalysisEdits, Settings as SessionSettings};
pub(super) use trace_fft::Trace as ScopeTrace;
pub(super) mod strip;

use super::signal_view::spectra as spectrum_input;
use super::{
    preview_copy::Copies,
    preview_job::Task,
    read_job::KeyedJob,
    signal_view::{
        frequency_plot::paint_window,
        lane_range::{self, Drag, Scope},
        timeline::{self, Interaction, Link},
    },
};
use crate::file_source::ReadCheck;
use egui::{Color32, Context, PointerButton, Rect, Sense, Stroke, Ui, pos2};
use little_clip_core::{
    BackgroundJobs, JobError,
    engineering::{
        analysis::{Clock, Dimension, SignalType, SpectrumWindow},
        waveforms::{
            Envelope, Overview, Peak, Recording, display_axis_value, display_value, sample_span,
            time_span,
        },
    },
};
use reads::{AnalysisRequest, Measurements, RangePeaks, RawChannel};
use snap::CursorSnap;
use std::{
    ops::Range,
    path::Path,
    sync::{Arc, LazyLock, atomic::AtomicBool},
    time::Duration,
};

static JOBS: LazyLock<BackgroundJobs> =
    LazyLock::new(|| BackgroundJobs::shared(little_clip_core::jobs::Pool::Compute, 3, 4));

const MATH_COLOR: Color32 = Color32::from_rgb(215, 153, 246);

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct MarkedRange {
    span: Range<f64>,
    #[serde(default, skip_serializing_if = "Scope::legacy")]
    scope: Scope<ScopeTrace>,
    #[serde(default)]
    peaks: RangePeaks,
    #[serde(default, rename = "channel_peaks", skip_serializing)]
    legacy_channel_peaks: Vec<Option<reads::RangePeak>>,
    #[serde(
        default,
        rename = "peak_to_peak",
        skip_serializing_if = "Option::is_none"
    )]
    legacy_peak: Option<(f32, String)>,
}

#[derive(Clone, Copy)]
struct CursorDrag {
    slot: usize,
    origin: egui::Pos2,
    trace: ScopeTrace,
    resizing: Option<[Option<f64>; 2]>,
    free: bool,
}

#[derive(Default)]
struct RecordedHeading {
    select: bool,
    visibility: bool,
    fft: bool,
    reorder: Option<(usize, usize, bool)>,
}

struct PlottedChannel {
    index: usize,
    plot: Rect,
    bounds: Peak,
    display_offset: f32,
}

pub(super) struct Viewer {
    recording: Arc<Recording>,
    overview: Overview,
    domain: Range<f64>,
    span: Range<f64>,
    active: usize,
    cursors: [Option<f64>; 2],
    cursor_scope: Scope<ScopeTrace>,
    marks: Vec<MarkedRange>,
    stacked: bool,
    visible: Vec<bool>,
    channel_order: Vec<usize>,
    display_offsets: Vec<f32>,
    trace_fft: std::collections::BTreeMap<ScopeTrace, trace_fft::TraceSpectrum>,
    inline_fft_evidence: Option<Range<f64>>,
    hover: hover::Hover,
    digital: digital::Digital,
    drag: Option<CursorDrag>,
    index: Option<Vec<Envelope>>,
    index_job: Option<Task<Result<Vec<Envelope>, String>>>,
    index_started: bool,
    detail: Option<(Range<f64>, PlotData)>,
    detail_job: KeyedJob<Range<f64>, PlotData>,
    measurements: Option<Measurements>,
    measurement_key: Option<AnalysisKey>,
    analysis_job: Option<Task<Result<Measurements, String>>>,
    analysis_key: Option<AnalysisKey>,
    analysis_dirty_at: f64,
    math: String,
    math_state: math::Math,
    filters: filters::Filters,
    spectra: spectrum_input::Spectra,
    spectrum: bool,
    spectrum_window: SpectrumWindow,
    spectrum_db: bool,
    spectrum_marker: Option<f64>,
    spectrum_span: Option<Range<f64>>,
    snaps: [CursorSnap; 2],
    error: Option<String>,
}

enum PlotData {
    Raw(Vec<RawChannel>),
    Summary(Vec<Envelope>),
}

impl PlotData {
    fn raw(&self, index: usize) -> Option<&RawChannel> {
        match self {
            Self::Raw(channels) => channels.get(index),
            Self::Summary(_) => None,
        }
    }
}

#[derive(Clone, PartialEq)]
struct AnalysisKey {
    span: Range<f64>,
    channel: usize,
    expression: String,
    math_span: Range<f64>,
    filter_generations: Vec<(usize, u64)>,
}

impl Viewer {
    pub fn load(path: &Path, cancel: &AtomicBool) -> Result<Self, String> {
        let recording = Recording::open(path, ReadCheck::default(), cancel)?;
        let overview = recording.overview(cancel)?;
        let domain = time_span(&overview.channels);
        let segmented = recording.triggered_segments();
        let mut visible: Vec<_> = overview
            .channels
            .iter()
            .map(|channel| {
                !segmented
                    && !(recording.power_recording() && channels::instrument_channel(&channel.name))
            })
            .collect();
        visible[0] = true;
        let display_offsets = vec![0.0; visible.len()];
        let span = if segmented {
            time_span(&overview.channels[..1])
        } else {
            domain.clone()
        };
        let recording = Arc::new(recording);
        let digital = digital::Digital::new(&recording);
        let math_state = if recording.power_recording() {
            math::Math::numbered_channels(overview.channels.len())
        } else {
            math::Math::default()
        };
        Ok(Self {
            recording,
            overview,
            span,
            domain,
            active: 0,
            cursors: [None; 2],
            cursor_scope: Scope::default(),
            marks: Vec::new(),
            stacked: true,
            channel_order: (0..visible.len()).collect(),
            visible,
            display_offsets,
            trace_fft: Default::default(),
            inline_fft_evidence: None,
            hover: hover::Hover::default(),
            digital,
            drag: None,
            index: None,
            index_job: None,
            index_started: false,
            detail: None,
            detail_job: None,
            measurements: None,
            measurement_key: None,
            analysis_job: None,
            analysis_key: None,
            analysis_dirty_at: 0.0,
            math: String::new(),
            math_state,
            filters: filters::Filters::default(),
            spectra: spectrum_input::Spectra::default(),
            spectrum: false,
            spectrum_window: SpectrumWindow::Hann,
            spectrum_db: true,
            spectrum_marker: None,
            spectrum_span: None,
            snaps: std::array::from_fn(|_| CursorSnap::default()),
            error: None,
        })
    }

    pub fn set_check(&mut self, check: ReadCheck) {
        // The loading job has not submitted any deferred reads when it hands
        // this recording to the session.
        if let Some(recording) = Arc::get_mut(&mut self.recording) {
            recording.set_read_check(check);
        }
    }

    pub fn focus_samples(&mut self, start: u64, end: u64) {
        let channel = &self.overview.channels[0];
        let left = channel.time_at(start.min(channel.sample_count.saturating_sub(1)));
        let right = channel.time_at(end.max(start.saturating_add(1)).min(channel.sample_count));
        self.cursors = [Some(left), Some(right)];
        self.cursor_scope = Scope::new(vec![ScopeTrace::Recorded(0)], None);
        let pad = (right - left) * 0.08;
        self.span = self.clamp_span(left - pad..right + pad);
    }

    pub(super) fn domain(&self) -> Range<f64> {
        self.domain.clone()
    }

    pub(super) fn span(&mut self) -> &mut Range<f64> {
        &mut self.span
    }

    pub(super) fn filtered_channels(&self) -> impl Iterator<Item = FilteredChannel<'_>> {
        self.filters.channels()
    }

    pub(super) fn recording(&self) -> &Arc<Recording> {
        &self.recording
    }

    pub(super) fn threshold_inputs(&self) -> Arc<ThresholdInput> {
        self.digital.input(self.recording.clone())
    }

    pub(super) fn measurement_channel(&self) -> usize {
        self.active
    }

    pub(super) fn cursor(&self) -> Option<f64> {
        self.cursors[0].or(self.cursors[1])
    }

    pub(super) fn min_height(&self) -> f32 {
        if self.spectrum { 410.0 } else { 205.0 }
    }

    fn reveal_recorded(&mut self, index: usize) {
        self.visible[index] = true;
        self.trace_fft.remove(&ScopeTrace::Recorded(index));
        self.spectra.only = false;
    }

    pub(super) fn content(
        &mut self,
        ui: &mut Ui,
        copies: &mut Copies,
        link: Option<&Link>,
        can_add_equation: bool,
    ) -> Interaction {
        self.poll(ui.ctx());
        if let Some(channel) = link.and_then(|link| link.reveal_input) {
            self.reveal_recorded(channel);
        }
        let (spectrum_opened, derive_predicate) = ui
            .scope(|ui| {
                ui.spacing_mut().interact_size.y = 24.0;
                ui.spacing_mut().button_padding.y = 2.0;
                let spectrum_opened = self.toolbar(ui, copies);
                let derive_predicate = self.math_controls(ui, copies, can_add_equation);
                (spectrum_opened, derive_predicate)
            })
            .inner;
        self.power_totals(ui);
        let returned = super::signal_view::frequency_plot::origin_controls(
            ui,
            &mut self.spectra,
            &mut self.span,
            Link::clock(link),
        );
        let showing_spectrum = self.spectrum && self.spectra.origin().is_none();
        let show_time = !showing_spectrum || !self.spectra.only;
        let docked = link.is_none() && showing_spectrum && show_time;
        if docked {
            super::signal_view::frequency_plot::spectrum_dock(ui, "scope-spectrum", |ui| {
                self.spectrum_ui(ui, None, true, None, true);
            });
        }
        let mut interaction = if show_time {
            if link.is_none() {
                egui::ScrollArea::vertical()
                    .id_salt("scope-content")
                    .auto_shrink([false, false])
                    .min_scrolled_height(0.0)
                    .show(ui, |ui| self.capture_time_content(ui, None, false))
                    .inner
            } else {
                self.capture_time_content(ui, link, showing_spectrum)
            }
        } else {
            self.hover.time = None;
            self.digital.suspend();
            Interaction::default()
        };
        interaction.derive_predicate = derive_predicate;
        if !docked && self.spectrum && self.spectra.origin().is_none() {
            let view = ui.scope(|ui| self.spectrum_ui(ui, link, true, None, false));
            let near_edge = view.response.rect.top() > ui.clip_rect().bottom() - 166.0;
            if (spectrum_opened && near_edge) || returned {
                view.response.scroll_to_me(Some(egui::Align::Min));
            }
        } else if !self.spectrum || self.spectra.origin().is_some() {
            self.spectra.suspend();
        }
        self.update_source(ui);
        interaction
    }

    fn capture_time_content(
        &mut self,
        ui: &mut Ui,
        link: Option<&Link>,
        inline_spectrum: bool,
    ) -> Interaction {
        let clock = Link::clock(link);
        let domain = link.map_or_else(|| self.domain.clone(), |link| link.domain.clone());
        let selection = self.selection();
        ui.scope(|ui| {
            ui.spacing_mut().interact_size.y = 24.0;
            ui.spacing_mut().button_padding.y = 2.0;
            self.digital.content(
                ui,
                &self.recording,
                &mut self.span,
                &domain,
                clock,
                selection.as_ref(),
            );
        });
        let available = ui.available_height();
        let content = (available - 92.0 - self.digital.result_height()).max(100.0);
        let height = if inline_spectrum {
            (content * 0.60).min(content - 220.0).max(68.0)
        } else {
            content
        };
        let probe = self.waveform(ui, height, link);
        self.overview_ui(ui);
        let share = ui
            .scope(|ui| {
                ui.spacing_mut().interact_size.y = 24.0;
                ui.spacing_mut().button_padding.y = 2.0;
                self.cursor_readout(ui, link)
            })
            .inner;
        self.digital
            .table(ui, &mut self.span, &domain, probe, clock);
        Interaction {
            probe,
            share,
            ..Interaction::default()
        }
    }

    fn update_source(&mut self, ui: &Ui) {
        self.request_detail();
        self.update_hover(ui.ctx());
        self.math_state
            .request(&self.recording, ui.ctx(), &self.span);
        for snap in &mut self.snaps {
            snap.request(&self.recording, ui.ctx());
        }
        self.request_analysis(ui.ctx());
        self.filters.update(ui, &self.recording, self.active);
        if self.pending() {
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        }
    }

    fn toolbar(&mut self, ui: &mut Ui, copies: &mut Copies) -> bool {
        let mut spectrum_opened = false;
        let mut decoder_row = false;
        ui.horizontal_wrapped(|ui| {
            ui.strong(&self.overview.model);
            ui.weak(display_value(self.overview.duration_seconds(), "s"));
            ui.separator();
            if ui
                .add(clip_ui::buttons::ButtonRole::Secondary.for_ui(ui, "Fit"))
                .clicked()
            {
                self.span = self.domain.clone();
            }
            if self.recording.triggered_segments()
                && ui
                    .add(clip_ui::buttons::ButtonRole::Secondary.for_ui(ui, "Fit segment"))
                    .clicked()
            {
                self.fit_active();
            }
            if self.spectra.origin().is_none()
                && ui
                    .add(clip_ui::buttons::selection_button(
                        None,
                        "Spectrum",
                        self.spectrum,
                        clip_ui::ui_appearance::palette_for_ui(ui),
                    ))
                    .clicked()
            {
                self.spectrum = !self.spectrum;
                spectrum_opened = self.spectrum;
            }
            let same_units = self
                .overview
                .channels
                .windows(2)
                .all(|pair| pair[0].unit == pair[1].unit);
            if same_units
                && ui
                    .add(clip_ui::buttons::ButtonRole::Secondary.for_ui(
                        ui,
                        if self.stacked {
                            "Overlay traces"
                        } else {
                            "Stack traces"
                        },
                    ))
                    .clicked()
            {
                self.stacked = !self.stacked;
            }
            self.copy_selection(ui, copies);
            self.digital.toggle_lanes(ui);
            decoder_row = ui.available_size_before_wrap().x < 114.0;
            if !decoder_row {
                self.digital.decoder_buttons(ui, &mut self.span);
            }
        });
        if decoder_row {
            self.digital.decoder_buttons(ui, &mut self.span);
        }
        if !self.stacked || self.recording.triggered_segments() {
            self.channel_controls(ui);
        }
        if self.filters.any() {
            ui.horizontal_wrapped(|ui| self.filters.visibility_controls(ui));
        }
        spectrum_opened
    }

    fn copy_selection(&mut self, ui: &mut Ui, copies: &mut Copies) {
        let selection = self.selection().zip(self.copy_lane());
        let help = selection.as_ref().map_or_else(
            || "Select a range on a recorded waveform to copy its samples".into(),
            |&(_, lane)| format!("Copy samples from {}", self.overview.channels[lane].name),
        );
        if ui
            .add_enabled(
                selection.is_some() && !copies.busy(),
                egui::Button::new("Copy samples"),
            )
            .on_hover_text(help)
            .clicked()
            && let Some((range, index)) = selection
        {
            let recording = self.recording.clone();
            copies.start(ui.ctx(), move |cancel| {
                copy_samples(&recording, index, range, cancel)
            });
        }
    }

    fn copy_lane(&self) -> Option<usize> {
        match self.cursor_scope.preferred(ScopeTrace::Recorded(self.active), |trace| {
            matches!(trace, ScopeTrace::Recorded(index) if index < self.overview.channels.len())
        })? {
            ScopeTrace::Recorded(index) => Some(index),
            _ => None,
        }
    }

    fn math_controls(&mut self, ui: &mut Ui, copies: &mut Copies, can_add_equation: bool) -> bool {
        let promote = ui
            .horizontal_wrapped(|ui| {
                let channel = &self.overview.channels[self.active];
                if Dimension::from_unit(&channel.unit).is_some() {
                    ui.label("Math");
                    let hint = if let Some(name) = self.math_state.channel_number(self.active) {
                        format!("{name} > 1{}", channel.unit)
                    } else {
                        match channel.unit.as_str() {
                            "V" => "> 1V or CH1 - CH2".into(),
                            "FS" => "abs(x) > 0.1 FS".into(),
                            "" => "abs(x) > 0.1".into(),
                            unit => format!("x > 1{unit}"),
                        }
                    };
                    ui.add(
                        egui::TextEdit::singleline(&mut self.math)
                            .id_salt("scope_math_expression")
                            .hint_text(hint)
                            .char_limit(256)
                            .desired_width((ui.available_width() - 10.0).clamp(140.0, 320.0)),
                    )
                    .on_hover_text(
                        "Use channel names in expressions. x means the selected channel.",
                    );
                }
                self.math_state
                    .compile(&self.math, self.active, &self.overview.channels);
                let promote = self.predicate_actions(ui, copies, can_add_equation);
                if let Some(status) =
                    self.math_state
                        .status(channel, &self.span, self.math_envelope())
                {
                    ui.weak(status);
                }
                promote
            })
            .inner;
        if let Some(message) = self.math_state.error().or(self.error.as_deref()) {
            ui.colored_label(ui.visuals().error_fg_color, message);
        } else if self.index_job.is_some() {
            ui.weak("Refining overview…");
        }
        promote
    }

    pub(super) fn explicit_predicate(&self, names: &[String]) -> Result<String, String> {
        self.math_state
            .explicit_predicate(&self.overview.channels, names)
    }

    fn math_envelope(&self) -> &Envelope {
        if let Some((cover, PlotData::Summary(envelopes))) = &self.detail
            && contains(cover, &self.span)
            && let Some(envelope) = envelopes.get(self.active)
        {
            return envelope;
        }
        &self.index.as_ref().unwrap_or(&self.overview.envelopes)[self.active]
    }

    fn waveform(&mut self, ui: &mut Ui, height: f32, link: Option<&Link>) -> Option<f64> {
        lanes::scroll_trace_drag::<usize>(ui);
        self.inline_fft_evidence = None;
        let lane_height = if self.trace_fft.is_empty() {
            lanes::MIN_HEIGHT
        } else {
            95.0
        };
        let collapsed = if self.has_collapsed_rows() {
            self.visible.iter().filter(|&&visible| !visible).count()
        } else {
            0
        };
        let open = self.lane_count() - collapsed;
        let height =
            height.max(lane_height * open as f32 + COLLAPSED_HEIGHT * collapsed as f32 + 20.0);
        let (outer, frame) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), height), Sense::hover());
        let rect = Rect::from_min_max(
            outer.min + egui::vec2(78.0, 4.0),
            outer.max - egui::vec2(9.0, 16.0),
        );
        let response = ui.interact(rect, frame.id.with("waveform"), Sense::click_and_drag());
        let fft_lanes = self
            .fft_slots()
            .map(|slot| self.lane(rect, slot).frame)
            .collect::<Vec<_>>();
        let in_fft_lane = |point| fft_lanes.iter().any(|lane| lane.contains(point));
        let hover_in_fft = ui.input(|input| input.pointer.hover_pos().is_some_and(in_fft_lane));
        let domain = link.map_or(&self.domain, |link| &link.domain);
        if !hover_in_fft
            && let Some(span) = timeline::navigate(
                rect,
                &response,
                &self.span,
                domain,
                self.overview.channels[self.active].interval_seconds,
                true,
            )
        {
            self.span = span;
        }
        if response.interact_pointer_pos().is_some() || self.drag.is_some() {
            let all = ui.input(|input| input.modifiers.shift);
            let plots = self.brush_plots(rect, all);
            self.move_cursors(ui, &response, &plots, true);
        }
        let painter = ui.painter_at(outer);
        let lane_count = self.lane_count();
        let lanes = (0..lane_count)
            .map(|slot| self.lane(rect, slot))
            .filter(|lane| painter.clip_rect().intersects(lane.frame));
        for lane in lanes.clone() {
            lane.background(ui, &painter);
        }
        let ink = ui.visuals().weak_text_color();
        let axis = Link::clock(link).workspace_range(&self.span);
        plot::x_axis_with_grid(
            &painter,
            rect,
            &axis,
            "s",
            ink,
            lanes
                .filter(|lane| lane.plot.is_positive() && !in_fft_lane(lane.plot.center()))
                .map(|lane| lane.plot.y_range()),
        );
        let clipped = painter.with_clip_rect(rect);
        let probe = response
            .hover_pos()
            .filter(|point| rect.contains(*point) && !in_fft_lane(*point))
            .map(|point| plot::at(rect, &self.span, point.x));
        self.hover.time = probe
            .or(link.and_then(|link| link.probe))
            .or_else(|| self.digital.cursor());
        let (channels, fft_change) = self.draw_channels(ui, &painter, rect, ink, link);
        self.digital
            .highlight_analog_inputs(&clipped, &self.span, &channels, self.stacked);
        let clock = Link::clock(link);
        self.draw_math(ui, &painter, &clipped, rect, clock);
        let edit_filters = self.draw_filters(ui, &painter, rect, clock);
        self.paint_waveform_annotations(ui, &clipped, rect, link, &channels, &fft_lanes);
        if let Some(index) = fft_change {
            self.toggle_trace_fft(ScopeTrace::Recorded(index));
            ui.ctx().request_repaint();
        }
        if let Some(index) = edit_filters {
            self.edit_filter_output(ui, index);
        }
        probe
    }

    fn paint_waveform_annotations(
        &self,
        ui: &Ui,
        clipped: &egui::Painter,
        rect: Rect,
        link: Option<&Link>,
        channels: &[PlottedChannel],
        fft_lanes: &[Rect],
    ) {
        let mut show_summary = true;
        let mut time_plots = Vec::new();
        let physical = self.physical_lanes();
        let math = self.math_state.numeric().is_some();
        let derived = math
            .then_some(ScopeTrace::Math)
            .into_iter()
            .chain(self.filters.visible_indices().map(ScopeTrace::Filtered))
            .collect::<Vec<_>>();
        for slot in 0..self.lane_count() {
            let lane = self.lane(rect, slot);
            if !lane.plot.is_positive()
                || !ui.is_rect_visible(lane.plot)
                || fft_lanes.iter().any(|fft| fft.contains(lane.plot.center()))
            {
                continue;
            }
            time_plots.push(lane.plot);
            let painter = clipped.with_clip_rect(lane.plot.intersect(clipped.clip_rect()));
            if let Some(interval) = self.inline_fft_evidence() {
                paint_window(ui, &painter, lane.plot, &self.span, interval);
            }
            let traces: Vec<_> = channels
                .iter()
                .filter(|channel| channel.plot == lane.plot)
                .map(|channel| ScopeTrace::Recorded(channel.index))
                .chain(
                    slot.checked_sub(physical)
                        .and_then(|i| derived.get(i).copied()),
                )
                .collect();
            self.paint_time_markers(ui, &painter, lane.plot, link, show_summary, &traces);
            show_summary = false;
        }
        self.paint_hover(
            clipped,
            rect,
            ui.visuals(),
            Link::clock(link),
            channels,
            &time_plots,
        );
    }

    fn paint_time_markers(
        &self,
        ui: &Ui,
        clipped: &egui::Painter,
        rect: Rect,
        link: Option<&Link>,
        show_labels: bool,
        traces: &[ScopeTrace],
    ) {
        let clock = Link::clock(link);
        self.paint_marks(ui, clipped, rect, clock.scale(), show_labels, traces);
        super::signal_view::frequency_plot::paint_origin(
            ui,
            clipped,
            rect,
            &self.span,
            &self.spectra,
        );
        if let Some(link) = link {
            link.paint_markers(clipped, rect, &self.span);
        }
        if !traces
            .iter()
            .any(|&trace| self.cursor_scope.includes(trace))
        {
            return;
        }
        let show_labels = self
            .cursor_scope
            .lanes
            .as_ref()
            .map_or(show_labels, |lanes| {
                lanes.first().is_some_and(|first| traces.contains(first))
            });
        for (label, time) in ["A", "B"]
            .into_iter()
            .zip(self.cursors)
            .filter_map(|(label, time)| time.map(|time| (label, time)))
        {
            let x = plot::x_at(rect, &self.span, time);
            if (rect.left()..=rect.right()).contains(&x) {
                clipped.line_segment(
                    [pos2(x, rect.top()), pos2(x, rect.bottom())],
                    Stroke::new(1.4, Color32::WHITE),
                );
                if show_labels {
                    clipped.text(
                        pos2(x + 4.0, rect.top() + 2.0),
                        egui::Align2::LEFT_TOP,
                        label,
                        egui::FontId::monospace(12.0),
                        Color32::WHITE,
                    );
                }
            }
        }
    }

    fn draw_channels(
        &mut self,
        ui: &mut Ui,
        painter: &egui::Painter,
        rect: Rect,
        ink: Color32,
        link: Option<&Link>,
    ) -> (Vec<PlottedChannel>, Option<usize>) {
        let overlay = self.overlay_scale();
        let order = self.channel_slots().collect::<Vec<_>>();
        let mut plotted = Vec::with_capacity(order.len());
        let mut change = None;
        let mut overlay_axis = false;
        let mut reorder = None;
        let mut controls = None;
        for (slot, index) in order {
            let lane = self.lane(rect, slot);
            Link::reveal_trace(link, ui, lane.frame, index);
            if !ui.is_rect_visible(lane.frame) {
                if let Some(spectrum) = self.trace_fft.get_mut(&ScopeTrace::Recorded(index)) {
                    spectrum.suspend();
                }
                continue;
            }
            let color = plot::color(index);
            let trace = ScopeTrace::Recorded(index);
            let fft = self.trace_fft.contains_key(&trace);
            let visible = self.visible[index];
            let raw = (self.stacked && visible && !fft).then(|| self.channel_bounds(index));
            let heading = self.recorded_heading(ui, lane, index, visible, fft, Link::clock(link));
            if heading.select || heading.visibility {
                controls = Some((index, heading.select, heading.visibility));
            }
            reorder = heading.reorder.or(reorder);
            if heading.fft {
                change = Some(index);
            }
            if !visible || fft {
                continue;
            }
            let channel = &self.overview.channels[index];
            let offset = if self.stacked {
                0.0
            } else {
                self.display_offsets[index]
            };
            let display = overlay.unwrap_or_else(|| raw.unwrap_or_default());
            if self.stacked || !overlay_axis {
                if overlay.is_some() {
                    lane.label(painter, "Shared scale", ink);
                }
                lane.scale(
                    painter,
                    display,
                    &channel.unit,
                    if self.stacked { color } else { ink },
                );
                overlay_axis = true;
            }
            let bounds = lanes::shifted(display, -offset);
            self.paint_channel(painter, index, lane.plot, bounds, color);
            Link::paint_trace_evidence(link, painter, lane.plot, &self.span, index);
            plotted.push(PlottedChannel {
                index,
                plot: lane.plot,
                bounds,
                display_offset: offset,
            });
        }
        if let Some((index, select, visibility)) = controls {
            self.apply_recorded_controls(index, select, visibility);
            ui.ctx().request_repaint();
        }
        if let Some(movement) = reorder {
            lanes::move_trace(&mut self.channel_order, movement);
            ui.ctx().request_repaint();
        }
        (plotted, change)
    }

    fn recorded_heading(
        &mut self,
        ui: &mut Ui,
        lane: lanes::Lane,
        index: usize,
        visible: bool,
        fft: bool,
        clock: Clock,
    ) -> RecordedHeading {
        let mut action = RecordedHeading::default();
        if !self.stacked && !fft {
            return action;
        }
        let mut heading = lane.heading(ui, ("scope-channel", index));
        let label = self.channel_label(index);
        let color = plot::color(index);
        if self.stacked && !self.recording.triggered_segments() {
            (action.select, action.visibility) = lanes::trace_header(
                &mut heading,
                index,
                &label,
                None,
                color,
                self.active == index,
                visible,
            );
            action.reorder = lanes::trace_drop(ui, lane.frame, index);
        } else {
            heading.colored_label(color, label);
        }
        if visible {
            let trace = ScopeTrace::Recorded(index);
            action.fft = self.trace_fft_toggle(&mut heading, trace);
            if fft {
                self.paint_trace_fft(ui, &mut heading, lane.plot, trace, clock);
            }
        }
        action
    }

    fn apply_recorded_controls(&mut self, index: usize, select: bool, visibility: bool) {
        if visibility {
            self.toggle_channel_visibility(index);
        }
        if select {
            self.visible[index] = true;
            self.activate_channel(index);
        } else if !self.visible[self.active] {
            let next = self.visible_channels().next();
            if let Some(next) = next {
                self.activate_channel(next);
            }
        }
    }

    fn overlay_scale(&self) -> Option<Peak> {
        (!self.stacked).then(|| {
            let mut bounds = Peak::default();
            for index in self
                .visible_channels()
                .filter(|index| !self.trace_fft.contains_key(&ScopeTrace::Recorded(*index)))
            {
                let original = self.channel_bounds(index);
                bounds.merge(original);
                bounds.merge(lanes::shifted(original, self.display_offsets[index]));
            }
            bounds
        })
    }

    fn channel_bounds(&self, index: usize) -> Peak {
        self.index.as_ref().unwrap_or(&self.overview.envelopes)[index].extrema()
    }

    fn paint_channel(
        &self,
        painter: &egui::Painter,
        index: usize,
        plot: Rect,
        bounds: Peak,
        color: Color32,
    ) {
        if !bounds.valid() {
            return;
        }
        let clipped = painter.with_clip_rect(plot.intersect(painter.clip_rect()));
        let visible = self.span.start.max(self.domain.start)..self.span.end.min(self.domain.end);
        let detail = self
            .detail
            .as_ref()
            .filter(|(cover, _)| contains(cover, &visible))
            .map(|(_, detail)| detail);
        if let Some(raw) = detail.and_then(|detail| detail.raw(index)) {
            let (start, samples) = raw.visible(&self.span);
            plot::draw_raw(
                &clipped,
                plot,
                &self.span,
                plot::SampleSeries {
                    start,
                    step: raw.step,
                    values: samples,
                },
                bounds,
                color,
            );
        } else {
            let envelopes = match detail {
                Some(PlotData::Summary(envelopes)) => envelopes,
                _ => self.index.as_ref().unwrap_or(&self.overview.envelopes),
            };
            plot::draw_envelope(
                &clipped,
                plot,
                &self.span,
                &self.overview.channels[index],
                &envelopes[index],
                bounds,
                color,
            );
        }
    }

    fn fft_slots(&self) -> impl Iterator<Item = usize> + '_ {
        let math = self.math_state.numeric().is_some();
        let physical = self.physical_lanes();
        self.channel_slots()
            .filter(|&(_, index)| {
                self.visible[index] && self.trace_fft.contains_key(&ScopeTrace::Recorded(index))
            })
            .map(|(slot, _)| slot)
            .chain((math && self.trace_fft.contains_key(&ScopeTrace::Math)).then_some(physical))
            .chain(
                self.filters
                    .visible_indices()
                    .enumerate()
                    .filter_map(move |(slot, index)| {
                        self.trace_fft
                            .contains_key(&ScopeTrace::Filtered(index))
                            .then_some(physical + usize::from(math) + slot)
                    }),
            )
    }

    fn channel_slots(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        let mut next_fft = usize::from(
            self.visible_channels()
                .any(|index| !self.trace_fft.contains_key(&ScopeTrace::Recorded(index))),
        );
        self.channel_order
            .iter()
            .copied()
            .filter(|&index| {
                (self.stacked && !self.recording.triggered_segments()) || self.visible[index]
            })
            .enumerate()
            .map(move |(slot, index)| {
                if self.stacked {
                    return (slot, index);
                }
                if !self.trace_fft.contains_key(&ScopeTrace::Recorded(index)) {
                    return (0, index);
                }
                // Overlay keeps all time traces on the first lane. FFTs stay independent.
                let slot = next_fft;
                next_fft += 1;
                (slot, index)
            })
    }

    fn visible_channels(&self) -> impl Iterator<Item = usize> + '_ {
        self.channel_order
            .iter()
            .copied()
            .filter(|&index| self.visible[index])
    }

    fn has_collapsed_rows(&self) -> bool {
        self.stacked
            && !self.recording.triggered_segments()
            && self.visible.iter().any(|shown| !shown)
    }

    fn physical_lanes(&self) -> usize {
        if self.stacked {
            if self.recording.triggered_segments() {
                self.visible_channels().count()
            } else {
                self.channel_order.len()
            }
        } else {
            let total = self.visible_channels().count();
            let spectra = self
                .visible_channels()
                .filter(|index| self.trace_fft.contains_key(&ScopeTrace::Recorded(*index)))
                .count();
            spectra + usize::from(total > spectra)
        }
    }

    fn lane_count(&self) -> usize {
        self.physical_lanes()
            + usize::from(self.math_state.numeric().is_some())
            + self.filters.len()
    }

    fn calculated(&self) -> Option<&(Arc<RawChannel>, Peak)> {
        let key = self.measurement_key.as_ref()?;
        if key.expression != self.math || key.channel != self.active {
            return None;
        }
        self.measurements.as_ref()?.math.as_ref()
    }

    fn math_unit(&self) -> String {
        match self
            .math_state
            .numeric()
            .map(|expression| expression.signal_type())
        {
            Some(SignalType::Analog(dimension)) => dimension.to_string(),
            _ => String::new(),
        }
    }

    fn draw_math(
        &mut self,
        ui: &mut Ui,
        painter: &egui::Painter,
        clip: &egui::Painter,
        rect: Rect,
        clock: Clock,
    ) {
        if let Some((slot, _)) = self
            .channel_slots()
            .find(|&(_, index)| index == self.active)
            && !self
                .trace_fft
                .contains_key(&ScopeTrace::Recorded(self.active))
        {
            let lane = self.lane(rect, slot);
            self.math_state.paint(
                clip,
                lane.plot,
                &self.span,
                &self.overview.channels[self.active],
                self.math_envelope(),
            );
        }
        if self.math_state.numeric().is_none() {
            return;
        }
        let lane = self.lane(rect, self.physical_lanes());
        if !painter.clip_rect().intersects(lane.frame) {
            if let Some(state) = self.trace_fft.get_mut(&ScopeTrace::Math) {
                state.suspend();
            }
            return;
        }
        let calculated = self.calculated();
        let status = match calculated {
            Some((raw, _))
                if raw.start > self.span.start + 2.0 * raw.step
                    || raw.time(raw.samples.len()) < self.span.end - 2.0 * raw.step =>
            {
                " · bounded sample window"
            }
            Some(_) => "",
            None => " · calculating…",
        };
        let mut heading = lane.heading(ui, "scope-math-lane");
        let toggle = self.trace_fft_toggle(&mut heading, ScopeTrace::Math);
        heading.add(
            egui::Label::new(
                egui::RichText::new(format!("{}{status}", self.math)).color(MATH_COLOR),
            )
            .truncate(),
        );
        if self.trace_fft.contains_key(&ScopeTrace::Math) {
            self.paint_trace_fft(ui, &mut heading, lane.plot, ScopeTrace::Math, clock);
        } else if let Some((raw, bounds)) = calculated.filter(|(_, bounds)| bounds.valid()) {
            lane.scale(painter, *bounds, &self.math_unit(), MATH_COLOR);
            let (start, samples) = raw.visible(&self.span);
            let stride = samples
                .len()
                .div_ceil((lane.plot.width() as usize).max(8))
                .max(1);
            let display = samples.iter().copied().step_by(stride).collect::<Vec<_>>();
            plot::draw_raw(
                &clip.with_clip_rect(lane.plot),
                lane.plot,
                &self.span,
                plot::SampleSeries {
                    start,
                    step: raw.step * stride as f64,
                    values: &display,
                },
                *bounds,
                MATH_COLOR,
            );
        }
        if toggle {
            self.toggle_trace_fft(ScopeTrace::Math);
            ui.ctx().request_repaint();
        }
    }

    fn paint_marks(
        &self,
        ui: &Ui,
        painter: &egui::Painter,
        rect: Rect,
        time_scale: f64,
        show_summary: bool,
        traces: &[ScopeTrace],
    ) {
        let selection = self.selection();
        let active = selection.as_ref().map(|span| {
            (
                span,
                self.measurements_for(span).map(|data| &data.peaks),
                &self.cursor_scope,
            )
        });
        let marks = self
            .marks
            .iter()
            .map(|mark| (&mark.span, Some(&mark.peaks), &mark.scope))
            .chain(active);
        let ink = ui.visuals().text_color();
        let fill = ui.visuals().window_fill();
        for (index, (span, peaks, scope)) in marks.enumerate() {
            if span.end <= self.span.start
                || span.start >= self.span.end
                || !traces.iter().any(|&trace| scope.includes(trace))
            {
                continue;
            }
            lane_range::paint(
                painter,
                rect,
                &self.span,
                span,
                scope.color.unwrap_or(index),
            );
            let x = plot::x_at(rect, &self.span, span.start).max(rect.left());
            let inset = ((rect.height() - 72.0) * 0.25).clamp(0.0, 14.0);
            let stagger = (index % 3) as f32 * inset;
            let y = (rect.bottom() - 21.0 - stagger).max(rect.top());
            if scope.lanes.as_ref().map_or(show_summary, |lanes| {
                lanes.first().is_some_and(|first| traces.contains(first))
            }) {
                let length = (span.end - span.start) * time_scale;
                let caption = format!(
                    "{}  Δt {}  1/Δt {}",
                    index + 1,
                    display_value(length, "s"),
                    display_value(length.recip(), "Hz")
                );
                hover::selection_label(
                    painter,
                    rect,
                    x,
                    rect.top() + 16.0 + stagger,
                    &caption,
                    ink,
                    fill,
                );
            }
            for (offset, trace) in traces
                .iter()
                .copied()
                .filter(|&trace| scope.includes(trace))
                .enumerate()
            {
                let Some(peak) = peaks.and_then(|peaks| self.range_peak(peaks, trace)) else {
                    continue;
                };
                let (name, unit) = match trace {
                    ScopeTrace::Recorded(index) | ScopeTrace::Filtered(index) => {
                        let channel = &self.overview.channels[index];
                        (
                            channel.name.as_str(),
                            std::borrow::Cow::Borrowed(channel.unit.as_str()),
                        )
                    }
                    ScopeTrace::Math => ("Math", std::borrow::Cow::Owned(self.math_unit())),
                };
                let value = display_value(f64::from(peak.amplitude), &unit);
                let statistic = if peak.observed {
                    "Observed Pk–Pk"
                } else {
                    "Pk–Pk"
                };
                let name = if traces.len() == 1 { "" } else { name };
                let caption = format!("{name} {statistic} {value}");
                hover::selection_label(
                    painter,
                    rect,
                    x,
                    y - offset as f32 * 16.0,
                    caption.trim_start(),
                    ink,
                    fill,
                );
            }
        }
    }

    fn range_peak(&self, peaks: &RangePeaks, trace: ScopeTrace) -> Option<reads::RangePeak> {
        let math = self
            .math_state
            .numeric_for(&self.math, self.active)
            .map(|_| (self.math.as_str(), self.active));
        peaks.get(trace, math, &self.filters)
    }

    fn active_mark(&self) -> Option<MarkedRange> {
        let span = self.selection()?;
        let peaks = self
            .measurements_for(&span)
            .map(|data| data.peaks.clone())
            .unwrap_or_default();
        Some(MarkedRange {
            span,
            scope: self.cursor_scope.clone(),
            peaks,
            legacy_channel_peaks: Vec::new(),
            legacy_peak: None,
        })
    }

    fn archive_mark(&mut self) {
        if let Some(mark) = self.active_mark() {
            self.marks.push(mark);
        }
        self.cursors = [None; 2];
        self.cursor_scope = Scope::default();
        self.snaps.iter_mut().for_each(CursorSnap::clear);
    }

    fn overview_ui(&mut self, ui: &mut Ui) {
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), 26.0),
            Sense::click_and_drag(),
        );
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 3.0, ui.visuals().extreme_bg_color);
        let segmented = self.recording.triggered_segments();
        if segmented {
            self.paint_segment_rail(&painter, rect);
        } else {
            let channel = &self.overview.channels[self.active];
            let envelope = &self.index.as_ref().unwrap_or(&self.overview.envelopes)[self.active];
            plot::draw_envelope(
                &painter,
                rect.shrink(2.0),
                &self.domain,
                channel,
                envelope,
                envelope.extrema(),
                plot::color(self.active),
            );
        }
        plot::highlight(
            &painter,
            rect,
            &self.domain,
            self.span.clone(),
            Color32::from_white_alpha(65),
        );
        if let Some(interval) = self.inline_fft_evidence() {
            paint_window(ui, &painter, rect, &self.domain, interval);
        }
        if (response.clicked() || response.dragged())
            && let Some(pointer) = response.interact_pointer_pos()
        {
            let center = plot::at(rect, &self.domain, pointer.x);
            if segmented && response.clicked() {
                self.open_segment_near(center);
            } else {
                let half = (self.span.end - self.span.start) / 2.0;
                self.span = self.clamp_span(center - half..center + half);
            }
        }
        response.on_hover_text(if segmented {
            "Click a trigger segment to open it. Drag to pan across the capture."
        } else {
            "Navigate the full capture"
        });
    }

    fn measurements_for(&self, range: &Range<f64>) -> Option<&Measurements> {
        let key = self.measurement_key.as_ref()?;
        (key.channel == self.active && key.span == *range).then_some(self.measurements.as_ref()?)
    }

    fn cursor_readout(&mut self, ui: &mut Ui, link: Option<&Link>) -> Option<Range<f64>> {
        let clock = Link::clock(link);
        let mut center = None;
        let trace = self
            .cursor_trace()
            .unwrap_or(ScopeTrace::Recorded(self.active));
        let (name, unit, step) = self.cursor_reading_label(trace);
        let selection = self.selection();
        ui.horizontal_wrapped(|ui| {
            if self.cursors.iter().any(Option::is_some) {
                ui.colored_label(trace.color(ui), &name);
            }
            for (label, time) in ["A", "B"].into_iter().zip(self.cursors) {
                if let Some(time) = time {
                    let (row, probe) = self.cursor_probe(trace, time);
                    let position = display_axis_value(
                        clock.to_workspace(time),
                        step * clock.scale(),
                        "s",
                    );
                    let sample =
                        row.map_or_else(String::new, |row| format!("sample {} · ", row + 1));
                    ui.horizontal(|ui| {
                        if ui.add(clip_ui::buttons::ButtonRole::Secondary.for_ui(ui, format!("Center {label}"))).clicked() {
                            center = Some(time);
                        }
                        ui.label(format!(
                            "{position} · {sample}{}",
                            probe.text(&unit)
                        ));
                    });
                }
            }
            if selection.is_some() {
                ui.weak("Shift-drag all shown traces · Right-click to remove");
            } else {
                ui.weak("Scroll to zoom · Middle-drag to pan · Drag to measure · Shift-drag for all traces");
            }
        });
        let share = ui
            .horizontal_wrapped(|ui| {
                let ready = selection
                    .as_ref()
                    .filter(|_| self.snaps.iter().all(|snap| !snap.pending()));
                let share = Link::share_button(link, ui, ready);
                if let Some(range) = &selection {
                    let width = (range.end - range.start) * clock.scale();
                    ui.label(format!(
                        "Δt  {}    1/Δt  {}",
                        display_value(width, "s"),
                        display_value(width.recip(), "Hz")
                    ));
                    if let ScopeTrace::Recorded(index) = trace {
                        let rows = sample_span(&self.overview.channels[index], range.clone());
                        ui.weak(format!("{} samples in range", rows.end - rows.start));
                    }
                }
                if let Some(measured) =
                    self.measurements_for(selection.as_ref().unwrap_or(&self.span))
                {
                    self.paint_cursor_measurement(ui, trace, &unit, measured, clock);
                }
                share
            })
            .inner;
        if let Some(time) = center {
            let half = (self.span.end - self.span.start) / 2.0;
            let domain = link.map_or(&self.domain, |link| &link.domain);
            self.span = timeline::fit(domain, time - half..time + half, step);
        }
        share
    }

    fn paint_cursor_measurement(
        &self,
        ui: &mut Ui,
        trace: ScopeTrace,
        unit: &str,
        measured: &Measurements,
        clock: Clock,
    ) {
        if let Some(peak) = self.range_peak(&measured.peaks, trace) {
            let value = display_value(f64::from(peak.amplitude), unit);
            let prefix = if peak.observed { "Observed " } else { "" };
            ui.weak(format!("{prefix}Pk–Pk  {value}"));
        }
        if trace != ScopeTrace::Recorded(self.active) {
            return;
        }
        let missing = measured.raw.samples.len() - measured.valid_samples;
        if missing > 0 {
            ui.weak(format!(
                "{missing} missing samples{}",
                if measured.limited { " in window" } else { "" }
            ));
        }
        if measured.limited {
            let start = clock.to_workspace(measured.raw.start);
            let end = clock.to_workspace(measured.raw.time(measured.raw.samples.len()));
            ui.weak(format!(
                "Measured {}–{}",
                display_value(start, "s"),
                display_value(end, "s"),
            ));
        }
    }

    fn power_totals(&self, ui: &mut Ui) {
        if !self.recording.power_recording() {
            return;
        }
        let selected = self.selection();
        let span = selected.as_ref().unwrap_or(&self.span);
        let totals = self
            .measurement_key
            .as_ref()
            .filter(|key| key.span == *span)
            .and_then(|_| self.measurements.as_ref()?.power_totals.as_ref());
        ui.horizontal_wrapped(|ui| {
            ui.strong(if selected.is_some() {
                "Selected interval"
            } else {
                "Visible interval"
            });
            ui.weak(display_value(span.end - span.start, "s"));
            if let Some(totals) = totals {
                for (name, unit, integral) in [
                    ("Charge", "C", &totals.charge),
                    ("Energy", "J", &totals.energy),
                ] {
                    let value = integral.as_ref().map_or_else(
                        || format!("- {unit}"),
                        |integral| {
                            format!(
                                "{}{}{}",
                                if integral.approximate { "≈ " } else { "" },
                                display_value(integral.value, unit),
                                if integral.partial { " (partial)" } else { "" },
                            )
                        },
                    );
                    ui.label(format!("{name}  {value}"));
                }
            } else {
                ui.weak("Measuring charge and energy…");
            }
        });
    }

    fn pending(&self) -> bool {
        self.index_job.is_some()
            || self.detail_job.is_some()
            || self.analysis_job.is_some()
            || self.snaps.iter().any(CursorSnap::pending)
            || self.filters.pending()
            || self.spectra.busy()
            || self.hover.pending()
            || self.math_state.pending()
            || self.analysis_key.is_none()
    }

    fn selection(&self) -> Option<Range<f64>> {
        let [Some(a), Some(b)] = self.cursors else {
            return None;
        };
        (a != b).then(|| a.min(b)..a.max(b))
    }

    fn clamp_span(&self, requested: Range<f64>) -> Range<f64> {
        timeline::fit(
            &self.domain,
            requested,
            self.overview.channels[self.active].interval_seconds,
        )
    }

    fn brush_plots(&self, area: Rect, all: bool) -> Vec<(ScopeTrace, Rect)> {
        let time = |index| !self.trace_fft.contains_key(&ScopeTrace::Recorded(index));
        let focused = if self.stacked || all {
            None
        } else {
            self.visible_channels()
                .filter(|&index| time(index))
                .min_by_key(|&index| index != self.active)
        };
        let recorded = self.channel_slots().filter_map(|(slot, index)| {
            (self.visible[index] && focused.is_none_or(|focused| index == focused))
                .then_some((slot, ScopeTrace::Recorded(index)))
        });
        let physical = self.physical_lanes();
        let derived = self
            .math_state
            .numeric()
            .is_some()
            .then_some(ScopeTrace::Math)
            .into_iter()
            .chain(self.filters.visible_indices().map(ScopeTrace::Filtered));
        recorded
            .chain(
                derived
                    .enumerate()
                    .map(|(slot, trace)| (physical + slot, trace)),
            )
            .filter(|(_, trace)| !self.trace_fft.contains_key(trace))
            .map(|(slot, trace)| (trace, self.lane(area, slot).plot))
            .filter(|(_, plot)| plot.is_positive())
            .collect()
    }

    fn move_cursors(
        &mut self,
        ui: &Ui,
        response: &egui::Response,
        plots: &[(ScopeTrace, Rect)],
        allow_drag: bool,
    ) {
        if allow_drag && let Some(brush) = Drag::read(ui, response) {
            self.drag_cursors(brush, plots);
            return;
        }
        if allow_drag && !ui.input(|input| input.pointer.primary_down()) {
            self.drag = None;
        }
        let Some(point) = response.interact_pointer_pos() else {
            return;
        };
        let Some(&(trace, rect)) = plots.iter().find(|(_, rect)| rect.contains(point)) else {
            return;
        };
        let time = plot::at(rect, &self.span, point.x);
        if response.secondary_clicked() {
            self.remove_mark(time, trace);
        } else if response.clicked_by(PointerButton::Primary) {
            let radius = self.snap_radius(rect);
            let free = ui.input(|input| input.modifiers.shift);
            self.select_at(time, radius, free, trace);
        }
    }

    fn drag_cursors(&mut self, brush: Drag, plots: &[(ScopeTrace, Rect)]) {
        let Some(&(trace, rect)) = plots
            .iter()
            .filter(|(_, rect)| rect.contains(brush.start))
            .min_by_key(|(trace, _)| *trace != ScopeTrace::Recorded(self.active))
        else {
            return;
        };
        let [start, end] = brush.times(rect, &self.span);
        let radius = self.snap_radius(rect);
        let targets = brush.targets(plots.iter().copied());
        let single = !brush.all && targets.len() == 1;
        let continuing = self.drag.filter(|drag| drag.origin == brush.start);
        let mut drag = if let Some(drag) = continuing {
            drag
        } else if let Some(slot) = single
            .then(|| self.closest_cursor(start, radius, trace))
            .flatten()
            && self.selection().is_some()
        {
            CursorDrag {
                slot,
                origin: brush.start,
                trace,
                resizing: Some(self.cursors),
                free: false,
            }
        } else {
            self.begin_region(brush, trace, start, radius)
        };
        if let Some(original) = drag.resizing.filter(|_| !single) {
            self.cursors = original;
            drag = self.begin_region(brush, trace, start, radius);
        }
        if drag.resizing.is_none() {
            if drag.free != brush.all {
                self.place_cursor(0, start, radius, brush.all, drag.trace);
            }
            let color = self.cursor_scope.color.or(Some(self.marks.len()));
            self.cursor_scope = Scope::new(targets, color);
        }
        drag.free = brush.all;
        self.place_cursor(drag.slot, end, radius, brush.all, drag.trace);
        self.drag = (!brush.finished).then_some(drag);
    }

    fn begin_region(
        &mut self,
        brush: Drag,
        trace: ScopeTrace,
        start: f64,
        radius: f64,
    ) -> CursorDrag {
        self.archive_mark();
        self.select_cursor_trace(trace);
        self.place_cursor(0, start, radius, brush.all, trace);
        CursorDrag {
            slot: 1,
            origin: brush.start,
            trace,
            resizing: None,
            free: brush.all,
        }
    }

    fn snap_radius(&self, rect: Rect) -> f64 {
        (self.span.end - self.span.start) * 10.0 / f64::from(rect.width().max(1.0))
    }

    fn closest_cursor(&self, time: f64, radius: f64, trace: ScopeTrace) -> Option<usize> {
        if !self.cursor_scope.includes(trace) {
            return None;
        }
        let [a, b] = self
            .cursors
            .map(|at| at.map_or(f64::INFINITY, |at| (at - time).abs()));
        (a.min(b) <= radius).then_some(usize::from(b < a))
    }

    fn select_cursor_trace(&mut self, trace: ScopeTrace) {
        if let ScopeTrace::Recorded(index) | ScopeTrace::Filtered(index) = trace
            && self.active != index
        {
            let span = self.span.clone();
            self.activate_channel(index);
            self.span = span;
        }
    }

    fn remove_mark(&mut self, time: f64, trace: ScopeTrace) {
        if self.cursor_scope.includes(trace)
            && self
                .selection()
                .is_some_and(|range| time >= range.start && time <= range.end)
        {
            if !self.cursor_scope.remove(trace) {
                self.cursors = [None; 2];
                self.cursor_scope = Scope::default();
                self.snaps.iter_mut().for_each(CursorSnap::clear);
            }
        } else if let Some(index) = self.mark_at(time, trace)
            && !self.marks[index].scope.remove(trace)
        {
            self.marks.remove(index);
        }
    }

    fn mark_at(&self, time: f64, trace: ScopeTrace) -> Option<usize> {
        self.marks.iter().rposition(|mark| {
            mark.scope.includes(trace) && time >= mark.span.start && time <= mark.span.end
        })
    }

    fn select_at(&mut self, time: f64, radius: f64, free: bool, trace: ScopeTrace) {
        let cursor = self.closest_cursor(time, radius, trace);
        self.snaps.iter_mut().for_each(CursorSnap::clear);
        if cursor.is_none() {
            let mark = self
                .mark_at(time, trace)
                .map(|index| self.marks.remove(index));
            self.archive_mark();
            self.select_cursor_trace(trace);
            if let Some(mark) = mark {
                self.cursors = [Some(mark.span.start), Some(mark.span.end)];
                self.cursor_scope = mark.scope;
                return;
            }
            self.cursor_scope = Scope::new(vec![trace], None);
        }
        self.place_cursor(cursor.unwrap_or(0), time, radius, free, trace);
    }

    fn place_cursor(&mut self, slot: usize, time: f64, radius: f64, free: bool, trace: ScopeTrace) {
        self.cursors[slot] = Some(match trace {
            ScopeTrace::Recorded(index) if !free => {
                let detail = self.detail.as_ref().and_then(|(_, data)| data.raw(index));
                let meta = &self.overview.channels[index];
                self.snaps[slot].place(index, meta, time, radius, false, detail)
            }
            ScopeTrace::Filtered(index) if !free => {
                self.snaps[slot].clear();
                self.filters.snap(index, time, radius).unwrap_or(time)
            }
            _ => {
                self.snaps[slot].clear();
                time
            }
        });
    }

    fn poll(&mut self, ctx: &Context) {
        if !self.index_started {
            self.index_started = true;
            if self.recording.power_recording()
                || self
                    .overview
                    .envelopes
                    .iter()
                    .any(|envelope| envelope.step > 1)
            {
                let recording = self.recording.clone();
                self.index_job = Some(Task::start(
                    &JOBS,
                    Duration::from_secs(120),
                    move |cancel| recording.index(cancel),
                ));
            }
        }
        if let Some(result) = self.index_job.as_ref().and_then(Task::poll) {
            self.index_job = None;
            match result {
                Ok(Ok(index)) => self.index = Some(index),
                Err(JobError::QueueFull) => {
                    self.index_started = false;
                    ctx.request_repaint_after(Duration::from_millis(16));
                }
                Ok(Err(error)) => self.error = Some(error),
                Err(error) => self.error = Some(error.to_string()),
            }
        }
        if let Some((cover, result)) = self
            .detail_job
            .as_ref()
            .and_then(|slot| slot.task.poll().map(|result| (slot.key.clone(), result)))
        {
            self.detail_job = None;
            if let Ok(Ok(raw)) = result {
                self.detail = Some((cover, raw));
            }
        }
        if let Some(result) = self.analysis_job.as_ref().and_then(Task::poll) {
            self.analysis_job = None;
            match result {
                Ok(Ok(data)) => {
                    if let Some(key) = &self.analysis_key {
                        for mark in self.marks.iter_mut().filter(|mark| {
                            mark.span == key.span && mark.peaks.channel_peaks.is_empty()
                        }) {
                            mark.peaks = data.peaks.clone();
                        }
                    }
                    self.measurements = Some(data);
                    self.measurement_key = self.analysis_key.clone();
                }
                Err(JobError::QueueFull) => self.analysis_key = None,
                Ok(Err(error)) => self.error = Some(error),
                Err(error) => self.error = Some(error.to_string()),
            }
        }
        self.math_state.poll();
        for (cursor, snap) in self.cursors.iter_mut().zip(&mut self.snaps) {
            if let Some(time) = snap.poll() {
                *cursor = Some(time);
            }
        }
        if self.pending() {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }

    fn request_detail(&mut self) {
        if self.detail_job.is_some()
            || self.span.end <= self.domain.start
            || self.span.start >= self.domain.end
        {
            return;
        }
        let span = self.span.end - self.span.start;
        let raw = self
            .overview
            .channels
            .iter()
            .all(|channel| span / channel.interval_seconds <= reads::DETAIL_SAMPLES as f64);
        if !raw
            && (!self.recording.power_recording()
                || span * 3.0 >= self.domain.end - self.domain.start)
        {
            return;
        }
        let visible = self.span.start.max(self.domain.start)..self.span.end.min(self.domain.end);
        if !raw
            && self.index.as_ref().is_some_and(|envelopes| {
                envelopes
                    .iter()
                    .zip(&self.overview.channels)
                    .all(|(envelope, channel)| {
                        let rows = sample_span(channel, visible.clone());
                        envelope.exact
                            && envelope.step <= (rows.end - rows.start).div_ceil(1024).max(1)
                    })
            })
        {
            return;
        }
        if self.detail.as_ref().is_some_and(|(cover, detail)| {
            contains(cover, &visible)
                && matches!(detail, PlotData::Raw(_)) == raw
                && cover.end - cover.start <= span * 4.0
        }) {
            return;
        }
        let cover = (self.span.start - span).max(self.domain.start)
            ..(self.span.end + span).min(self.domain.end);
        let recording = self.recording.clone();
        let load = cover.clone();
        self.detail_job = Some(AsyncSlot::new(
            cover,
            Task::start(&JOBS, Duration::from_secs(10), move |cancel| {
                if raw {
                    reads::detail(&recording, load, cancel).map(PlotData::Raw)
                } else {
                    recording
                        .power_envelopes(load, cancel)
                        .map(PlotData::Summary)
                }
            }),
        ));
    }

    fn request_analysis(&mut self, ctx: &Context) {
        let now = ctx.input(|input| input.time);
        let selection = self.selection();
        let filtered: Vec<_> = selection
            .as_ref()
            .into_iter()
            .flat_map(|_| self.filters.range_inputs())
            .collect();
        let math = self.math_state.numeric_for(&self.math, self.active);
        let key = AnalysisKey {
            span: selection.unwrap_or_else(|| self.span.clone()),
            channel: self.active,
            math_span: math.map_or(0.0..0.0, |_| self.span.clone()),
            expression: math.map_or_else(String::new, |_| self.math.clone()),
            filter_generations: filtered
                .iter()
                .map(|(filter, samples)| (filter.channel, samples.generation))
                .collect(),
        };
        if self.analysis_key.as_ref() == Some(&key) {
            return;
        }
        if self.analysis_job.is_some() {
            return;
        }
        if now < self.analysis_dirty_at {
            ctx.request_repaint_after(Duration::from_secs_f64(self.analysis_dirty_at - now));
            return;
        }
        self.analysis_dirty_at = now + 0.1;
        let request = AnalysisRequest {
            span: key.span.clone(),
            active: key.channel,
            math: math
                .cloned()
                .map(|expression| (expression, key.math_span.clone(), key.expression.clone())),
            filters: filtered
                .into_iter()
                .map(|(filter, samples)| (filter.clone(), samples.raw.clone()))
                .collect(),
        };
        self.analysis_key = Some(key);
        let recording = self.recording.clone();
        self.analysis_job = Some(Task::start(&JOBS, Duration::from_secs(15), move |cancel| {
            reads::analyze(&recording, request, cancel)
        }));
    }
}

fn contains(outer: &Range<f64>, inner: &Range<f64>) -> bool {
    outer.start <= inner.start && inner.end <= outer.end
}

fn copy_samples(
    recording: &Recording,
    channel: usize,
    span: Range<f64>,
    cancel: &AtomicBool,
) -> Result<String, String> {
    let mut rows = 0;
    super::preview_copy::copy_file(recording.source().path(), "samples", "csv", |file| {
        let mut output = std::io::BufWriter::new(file);
        rows = recording.export_channel(channel, span, cancel, &mut output)?;
        std::io::Write::flush(&mut output).map_err(|error| error.to_string())
    })?;
    Ok(format!("Copied {rows} samples"))
}

mod spectrum;
