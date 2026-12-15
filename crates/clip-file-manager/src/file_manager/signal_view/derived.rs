use little_clip_core::jobs::task::AsyncSlot;
mod compute;
mod decoders;
mod display;
mod equations;
mod filtering;
mod frequency;
mod measurements;

use super::{
    inputs::{Input, Signature},
    lane_range::{Draft, Drag, Marks},
    take_query_result, timeline,
};
use crate::file_manager::{logic_view, preview_job::Task, read_job::KeyedJob, scope_view::plot};
use compute::{Frame, Lane};
use display::{EquationDisplay, RangeLane, Trace, TracePlot};
use egui::{Context, Rect, Sense, Ui, pos2, vec2};
use little_clip_core::{BackgroundJobs, engineering::waveforms::display_value};
use std::{collections::BTreeMap, ops::Range, sync::Arc, time::Duration};

#[derive(Default)]
pub(super) struct Derived {
    equations: equations::Book,
    decoders: decoders::Decoders,
    frequency: frequency::Frequency,
    display: BTreeMap<u64, EquationDisplay>,
    measurements: measurements::View,
    program: String,
    program_rate: Option<f64>,
    history_span: Option<Range<f64>>,
    selected: Option<Range<f64>>,
    ranges: Marks<RangeLane>,
    reveal_equation: Option<u64>,
    revision: u64,
    request_after: f64,
    pending: KeyedJob<Key, Arc<Frame>>,
    accepted: Option<(Key, Result<Arc<Frame>, String>)>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct SessionSettings {
    equations: Vec<equations::Equation>,
    sample_rate: Option<f64>,
    history_span: Option<Range<f64>>,
    selected: Option<Range<f64>>,
    #[serde(default, skip_serializing_if = "Marks::empty")]
    ranges: Marks<RangeLane>,
    frequency: frequency::SavedFrequency,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    display: BTreeMap<u64, EquationDisplay>,
    measurements: measurements::SavedMeasurements,
    decoders: logic_view::protocols::SessionSettings,
}

#[derive(PartialEq)]
pub(super) struct AnalysisEdits {
    equations: Vec<equations::Equation>,
    sample_rate: Option<f64>,
    history_span: Option<Range<f64>>,
    filters: std::collections::BTreeMap<usize, filtering::Settings>,
    decoders: logic_view::protocols::SessionSettings,
    marks: Vec<super::lane_range::Mark<RangeLane>>,
}

impl SessionSettings {
    pub(super) fn equation_count(&self) -> usize {
        self.equations.len()
    }
}

#[derive(Clone, PartialEq)]
struct Key {
    revision: u64,
    inputs: Vec<Signature>,
    span: Range<f64>,
}

impl Key {
    fn matches_inputs(&self, inputs: &[Input]) -> bool {
        self.inputs.len() == inputs.len()
            && self
                .inputs
                .iter()
                .zip(inputs)
                .all(|(old, input)| *old == input.signature())
    }
}

impl Derived {
    pub(super) fn analysis_edits(&self) -> AnalysisEdits {
        AnalysisEdits {
            equations: self.equations.rows.clone(),
            sample_rate: self.program_rate,
            history_span: self.history_span.clone(),
            filters: self.frequency.filter_settings().clone(),
            decoders: self.decoders.save().analysis_edits(),
            marks: self.ranges.archived().to_vec(),
        }
    }

    pub(super) fn session_settings(&self) -> SessionSettings {
        SessionSettings {
            equations: self.equations.rows.clone(),
            sample_rate: self.program_rate,
            history_span: self.history_span.clone(),
            selected: self.selected.clone(),
            ranges: self.ranges.clone(),
            frequency: self.frequency.save(),
            display: self
                .display
                .iter()
                .filter_map(|(&id, &state)| {
                    (state != EquationDisplay::default()).then_some((id, state))
                })
                .collect(),
            measurements: self.measurements.save(),
            decoders: self.decoders.save(),
        }
    }

    pub(super) fn restore_session(&mut self, state: SessionSettings) -> Result<(), String> {
        if state
            .sample_rate
            .is_some_and(|rate| !(1e-6..=1e15).contains(&rate))
            || state
                .history_span
                .as_ref()
                .is_some_and(|span| span.is_empty())
        {
            return Err("Invalid saved equation clock or history interval".into());
        }
        let count = state.equations.len();
        if state.display.len() > count
            || state.display.iter().any(|(&id, value)| {
                !value.valid() || !state.equations.iter().any(|equation| equation.id == id)
            })
        {
            return Err("Invalid saved equation display settings".into());
        }
        self.display = state.display;
        self.program = self.equations.restore(state.equations)?;
        self.program_rate = state.sample_rate;
        self.history_span = state.history_span;
        self.selected = state.selected.filter(|span| !span.is_empty());
        self.ranges = state.ranges;
        self.frequency.restore(state.frequency, count)?;
        self.measurements.restore(state.measurements, count);
        self.decoders.restore(state.decoders)?;
        self.invalidate();
        Ok(())
    }

    pub(super) fn open(&self) -> bool {
        self.equations.open()
    }

    pub(super) fn has_draft_edits(&self) -> bool {
        self.equations.has_draft_edits()
    }

    pub(super) fn calculating(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn button(&mut self, ui: &mut Ui) {
        if ui
            .add_enabled(self.can_add_equation(), egui::Button::new("Add equation"))
            .clicked()
        {
            self.equations.add("");
        }
    }

    pub(super) fn can_add_equation(&self) -> bool {
        !self.equations.editing()
    }

    pub(super) fn add_predicate(&mut self, expression: &str, inputs: &[Input], span: &Range<f64>) {
        if self.can_add_equation() {
            self.equations.add(expression);
            self.apply(equations::Action::Apply, inputs, span);
        }
    }

    fn rate_controls(&mut self, ui: &mut Ui, span: &mut Range<f64>) {
        let before = self.program_rate;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Derived lanes").on_hover_text(
                "Drag a waveform to select a time range. Right-click to clear. Scroll to zoom.",
            );
            let mut custom = self.program_rate.is_some();
            if ui.checkbox(&mut custom, "Set sample rate").changed() {
                self.program_rate = custom.then_some(100_000.0);
            }
            if let Some(rate) = &mut self.program_rate {
                let speed = (*rate * 0.005).max(1.0);
                ui.add(
                    egui::DragValue::new(rate)
                        .range(1e-6..=1e15)
                        .speed(speed)
                        .suffix(" Hz")
                        .update_while_editing(false),
                );
            } else {
                ui.weak("Highest input rate");
            }
            if let Some(history) = &self.history_span {
                ui.weak(format!(
                    "History starts at {}",
                    display_value(history.start, "s")
                ));
            }
            clip_ui::ui_ext::loading_icon_slot(
                ui,
                ui.scope_id().with("signal-derived-pending"),
                self.pending.is_some(),
                "Calculating derived signals…",
            );
        });
        if before != self.program_rate {
            self.frequency.spectra.finish_inspection(span);
            self.invalidate();
        }
    }

    fn apply(&mut self, action: equations::Action, inputs: &[Input], span: &Range<f64>) -> bool {
        let bindings = inputs.iter().map(Input::binding).collect::<Vec<_>>();
        let previous = self
            .equations
            .rows
            .iter()
            .map(|row| (row.id, row.kind))
            .collect::<BTreeMap<_, _>>();
        let Some(change) = self
            .equations
            .apply(action, &bindings, &Input::channel_names(inputs))
        else {
            return false;
        };
        self.program = change.program;
        if change.requires_history {
            self.history_span.get_or_insert_with(|| span.clone());
        } else {
            self.history_span = None;
        }
        self.display.retain(|id, display| {
            let Some(row) = self.equations.rows.iter().find(|row| row.id == *id) else {
                return false;
            };
            if previous.get(id).is_some_and(|kind| *kind != row.kind) {
                display.equation.offset = 0.0;
                display.filtered.offset = 0.0;
            }
            true
        });
        self.frequency.remap(&change.lanes);
        self.measurements.remap(&change.lanes);
        self.decoders.remap(&change.digital);
        self.reveal_equation = change.reveal;
        self.invalidate();
        true
    }

    fn invalidate(&mut self) {
        self.decoders.retire_frame();
        self.revision = self.revision.wrapping_add(1);
        self.accepted = None;
        self.pending = None;
        self.request_after = 0.0;
    }

    pub(super) fn update(&mut self, ctx: &Context, inputs: &[Input], span: &Range<f64>) {
        self.poll();
        if self.program.is_empty() || self.pending.is_some() {
            return;
        }
        let span = self.history_span.as_ref().unwrap_or(span);
        let key = Key {
            revision: self.revision,
            inputs: inputs.iter().map(Input::signature).collect(),
            span: span.clone(),
        };
        if self
            .accepted
            .as_ref()
            .is_some_and(|(previous, _)| previous == &key)
        {
            return;
        }
        let now = ctx.input(|input| input.time);
        if now < self.request_after {
            ctx.request_repaint_after(Duration::from_secs_f64(self.request_after - now));
            return;
        }
        self.request_after = now + 0.12;
        let input = inputs.to_owned();
        let span = span.clone();
        let program = self.program.clone();
        let rate = self.program_rate;
        let repaint = ctx.clone();
        let task = Task::start(
            BackgroundJobs::global(),
            Duration::from_secs(20),
            move |cancel| {
                let output = compute::calculate(&program, &input, span, rate, cancel).map(Arc::new);
                repaint.request_repaint();
                output
            },
        );
        self.pending = Some(AsyncSlot::new(key, task));
        ctx.request_repaint_after(Duration::from_millis(35));
    }

    fn poll(&mut self) {
        if let Some(result) = take_query_result(&mut self.pending) {
            self.accepted = Some(result);
        }
    }

    pub(super) fn source_windows(
        &mut self,
        span: &Range<f64>,
        inputs: &[Input],
    ) -> Vec<super::evidence::Window> {
        match &self.accepted {
            Some((key, Ok(_))) if key.matches_inputs(inputs) => self.decoders.source_windows(span),
            Some((key, _)) if !key.matches_inputs(inputs) => {
                self.decoders.retire_frame();
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    pub(super) fn return_to_event(&mut self, ui: &mut Ui, span: &mut Range<f64>) {
        self.decoders.return_to_event(ui, span);
    }

    pub(super) fn visiting_input(&self) -> Option<super::evidence::TraceTarget> {
        self.decoders.visiting_input()
    }

    pub(super) fn take_source_target(&mut self) -> Option<super::evidence::TraceTarget> {
        self.decoders.take_source_target()
    }

    pub(super) fn content(
        &mut self,
        ui: &mut Ui,
        span: &mut Range<f64>,
        domain: &Range<f64>,
        inputs: &[Input],
        probe: Option<f64>,
        timeline: super::LinkedTimeline<'_>,
    ) -> Option<f64> {
        if !self.open() {
            return None;
        }
        self.rate_controls(ui, span);
        let returned = super::frequency_plot::origin_controls(
            ui,
            &mut self.frequency.spectra,
            span,
            Default::default(),
        );
        if self.frequency.spectra.origin().is_none() {
            self.update(ui.ctx(), inputs, span);
        }
        let frame = self.current_frame(ui, inputs);
        if let Some(frame) = &frame {
            self.frequency.update_filters(ui, frame);
            let region = self.selected.clone().unwrap_or_else(|| span.clone());
            self.measurements
                .ui(ui, frame, region, self.selected.is_some());
            self.decoders.controls(ui, frame, span);
        }
        let annotations = frame.is_some() && self.decoders.active() && !self.frequency.only();
        let band = annotations.then(|| {
            ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover())
                .0
        });
        self.decoders.return_controls(ui, span);
        let (plots, action) = self.equation_plots(ui, inputs, frame.as_deref());
        if let Some(action) = action {
            if self.apply(action, inputs, span) {
                ui.ctx().request_repaint();
                return None;
            }
            ui.ctx().request_repaint();
        }
        let frame = frame?;
        let pointed = self.time_plot(
            ui,
            &plots,
            &frame,
            span,
            domain,
            probe,
            timeline.reference,
            band,
            timeline.shared,
        );
        let reveal = self.frequency.take_reveal();
        let spectrum = ui.scope(|ui| {
            self.frequency
                .content(ui, &frame, self.selected.clone(), span)
        });
        if reveal || returned {
            spectrum.response.scroll_to_me(None);
        }
        if let Some(window) = spectrum.inner {
            self.frequency
                .spectra
                .inspect(window, span, domain, frame.step);
            ui.ctx().request_repaint();
        }
        pointed
    }

    fn current_frame(&self, ui: &mut Ui, inputs: &[Input]) -> Option<Arc<Frame>> {
        let (key, result) = self.accepted.as_ref()?;
        if !key.matches_inputs(inputs) {
            return None;
        }
        match result {
            Ok(frame) => Some(frame.clone()),
            Err(error) => {
                ui.colored_label(ui.visuals().error_fg_color, error);
                None
            }
        }
    }

    fn equation_plots(
        &mut self,
        ui: &mut Ui,
        inputs: &[Input],
        frame: Option<&Frame>,
    ) -> (Vec<TracePlot>, Option<equations::Action>) {
        let mut plots = Vec::new();
        let mut action = None;
        let show_time = frame.is_some() && !self.frequency.only();
        for index in 0..self.equations.rows.len() {
            let id = self.equations.rows[index].id;
            let row = ui.push_id(id, |ui| {
                self.equation_row(ui, inputs, frame, index, show_time, &mut plots)
            });
            action = row.inner.or(action);
            if frame.is_some() && self.reveal_equation == Some(id) {
                row.response.scroll_to_me(None);
                self.reveal_equation = None;
            }
        }
        let response = self.equations.editor(ui, None, inputs);
        (plots, response.or(action))
    }

    fn equation_row(
        &mut self,
        ui: &mut Ui,
        inputs: &[Input],
        frame: Option<&Frame>,
        index: usize,
        show_time: bool,
        plots: &mut Vec<TracePlot>,
    ) -> Option<equations::Action> {
        let equation = &self.equations.rows[index];
        let id = equation.id;
        let mut action = None;
        let editing = self.equations.editing();
        let (edit, remove) = ui
            .horizontal_wrapped(|ui| {
                ui.colored_label(Trace::Equation(index).color(ui), &equation.name);
                if let Some(lane) = frame.and_then(|frame| frame.lanes.get(index)) {
                    self.frequency.button(ui, Trace::Equation(index));
                    if show_time {
                        let origin = self.frequency.origin_trace() == Some(Trace::Equation(index));
                        self.display.entry(id).or_default().equation.controls(
                            ui,
                            Some(lane),
                            origin,
                        );
                    }
                }
                let edit = ui
                    .add_enabled(!editing, egui::Button::new("Edit").small())
                    .clicked();
                let remove = ui
                    .add_enabled(!editing, egui::Button::new("Remove").small())
                    .clicked();
                (edit, remove)
            })
            .inner;
        ui.add(egui::Label::new(egui::RichText::new(&equation.text).monospace()).wrap());
        if edit {
            self.equations.edit(index);
        }
        if remove {
            action = Some(equations::Action::Remove(id));
        }
        if let Some(error) = self.equations.row_error(id) {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        let response = self.equations.editor(ui, Some(id), inputs);
        action = response.or(action.take());
        if show_time {
            let display = self.display.get(&id).copied().unwrap_or_default().equation;
            let trace = Trace::Equation(index);
            if !display.hidden || self.frequency.origin_trace() == Some(trace) {
                plots.push(TracePlot::allocate(ui, trace, id, display.offset));
            }
        }
        if let Some(frame) = frame
            && matches!(frame.lanes.get(index), Some(Lane::Analog { .. }))
            && self.frequency.filter_settings().contains_key(&index)
        {
            self.filtered_plot(ui, id, index, frame, show_time, plots);
        }
        action
    }

    fn filtered_plot(
        &mut self,
        ui: &mut Ui,
        id: u64,
        index: usize,
        frame: &Frame,
        show_time: bool,
        plots: &mut Vec<TracePlot>,
    ) {
        let trace = Trace::Filtered(index);
        let name = frame.lanes[index].name();
        ui.push_id("filtered-output", |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(trace.color(ui), format!("{name} filtered"));
                self.frequency.button(ui, trace);
                if show_time {
                    let origin = self.frequency.origin_trace() == Some(trace);
                    let state = &mut self.display.entry(id).or_default().filtered;
                    state.controls(ui, self.frequency.filtered_lane(index), origin);
                    if !state.hidden && self.frequency.filtered_lane(index).is_none() {
                        ui.weak(self.frequency.filtered_status(frame, index));
                    }
                }
            });
            if show_time {
                let state = self.display.get(&id).copied().unwrap_or_default().filtered;
                if !state.hidden || self.frequency.origin_trace() == Some(trace) {
                    plots.push(TracePlot::allocate(ui, trace, id, state.offset));
                }
            }
        });
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "plot geometry and shared timeline"
    )]
    fn time_plot(
        &mut self,
        ui: &mut Ui,
        plots: &[TracePlot],
        frame: &Frame,
        span: &mut Range<f64>,
        domain: &Range<f64>,
        probe: Option<f64>,
        reference: Option<f64>,
        annotations: Option<Rect>,
        shared: Option<&Range<f64>>,
    ) -> Option<f64> {
        if self.frequency.only() {
            return None;
        }
        if plots.is_empty() {
            if annotations.is_some() {
                self.decoders.table(ui, span, domain, None, frame.step);
            }
            return self.decoders.cursor();
        }
        let rect = plots.first()?.rect.union(plots.last()?.rect);
        let mut pointed = None;
        for plot in plots {
            if let Some(next) =
                timeline::navigate(plot.rect, &plot.response, span, domain, frame.step, true)
            {
                *span = next;
                ui.ctx().request_repaint();
            }
            if let Some(point) = plot.response.hover_pos() {
                pointed = Some(plot::at(plot.rect, span, point.x));
            }
        }
        let draft = self.select_interval(ui, plots, span);
        let cursor = pointed.or(self.decoders.cursor());
        frame.paint(
            ui,
            plots,
            span,
            &self.frequency,
            cursor.or(probe),
            reference,
        );
        self.paint_time_markers(ui, plots, span, shared, draft.as_ref());
        if self.measurements.take_reveal() {
            ui.scroll_to_rect(rect, Some(egui::Align::Max));
        }
        if let Some(band) = annotations {
            let band = Rect::from_min_max(
                pos2(rect.left(), band.top()),
                pos2(rect.right(), band.bottom()),
            );
            let equations = plots.iter().filter_map(|plot| match plot.trace {
                Trace::Equation(index) => Some((index, plot.rect)),
                Trace::Filtered(_) => None,
            });
            if let Some(action) = self.decoders.paint(ui, band, equations, span) {
                self.decoders
                    .follow_event(ui, action, span, domain, frame.step);
            }
            self.decoders.table(ui, span, domain, pointed, frame.step);
        }
        pointed.or(self.decoders.cursor())
    }

    fn paint_time_markers(
        &self,
        ui: &Ui,
        plots: &[TracePlot],
        span: &Range<f64>,
        shared: Option<&Range<f64>>,
        draft: Option<&Draft<RangeLane>>,
    ) {
        for plot in plots.iter().filter(|plot| ui.is_rect_visible(plot.rect)) {
            self.ranges.paint(
                ui.painter(),
                plot.rect,
                span,
                self.selected.as_ref(),
                plot.range_lane,
                draft,
            );
            self.measurements.paint(ui.painter(), plot.rect, span);
            timeline::paint_shared(ui.painter(), plot.rect, span, shared);
        }
        if let Some(trace) = self.frequency.origin_trace()
            && let Some(plot) = plots.iter().find(|plot| plot.trace == trace)
        {
            let painter = ui
                .painter()
                .with_clip_rect(plot.rect.intersect(ui.clip_rect()));
            super::frequency_plot::paint_origin(
                ui,
                &painter,
                plot.rect,
                span,
                &self.frequency.spectra,
            );
        }
    }

    fn select_interval(
        &mut self,
        ui: &Ui,
        plots: &[TracePlot],
        visible: &Range<f64>,
    ) -> Option<Draft<RangeLane>> {
        for row in plots {
            if row.response.secondary_clicked()
                && let Some(point) = row.response.interact_pointer_pos()
            {
                self.ranges.clear_lane(
                    &mut self.selected,
                    row.range_lane,
                    plot::at(row.rect, visible, point.x),
                );
            }
        }
        if ui.input(|input| input.modifiers.command || input.modifiers.alt) {
            return None;
        }
        let (plot, drag) = plots
            .iter()
            .find_map(|plot| Drag::read(ui, &plot.response).map(|drag| (plot, drag)))?;
        let draft = Draft::new(
            drag,
            plot.rect,
            visible,
            plots.iter().map(|row| (row.range_lane, row.rect)),
        );
        if drag.finished {
            self.ranges
                .select(&mut self.selected, draft.interval(), draft.lanes, None);
            None
        } else {
            Some(draft)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use little_clip_core::engineering::analysis::{Dimension, SignalType};

    #[test]
    fn equation_display_is_saved_as_browsing_state_and_follows_the_equation_id() {
        let volts = SignalType::Analog(Dimension::from_unit("V").unwrap());
        let saved = serde_json::from_value(serde_json::json!({
            "alias": "s1_c1", "label": "Voltage", "kind": volts, "rate": 1000.0
        }))
        .unwrap();
        let inputs = [Input::missing(&saved, Default::default())];
        let mut view = Derived::default();
        view.program = view
            .equations
            .restore(vec![
                equations::Equation {
                    id: 3,
                    text: "A = s1_c1".into(),
                    name: "A".into(),
                    kind: volts,
                },
                equations::Equation {
                    id: 7,
                    text: "B = 2 * s1_c1".into(),
                    name: "B".into(),
                    kind: volts,
                },
            ])
            .unwrap();
        let legacy = serde_json::to_value(view.session_settings()).unwrap();
        assert!(legacy.get("display").is_none());
        let old = view.analysis_edits();
        let state = view.display.entry(7).or_default();
        state.equation.offset = 0.5;
        state.filtered.hidden = true;
        assert!(view.analysis_edits() == old);

        let saved = serde_json::to_value(view.session_settings()).unwrap();
        let mut reopened = Derived::default();
        reopened
            .restore_session(serde_json::from_value(saved).unwrap())
            .unwrap();
        assert_eq!(reopened.display[&7].equation.offset, 0.5);
        assert!(reopened.display[&7].filtered.hidden);
        assert!(reopened.apply(equations::Action::Remove(3), &inputs, &(0.0..1.0)));
        assert_eq!(reopened.equations.rows[0].id, 7);
        assert_eq!(reopened.display[&7].equation.offset, 0.5);
        assert!(reopened.apply(equations::Action::Remove(7), &inputs, &(0.0..1.0)));
        assert!(reopened.display.is_empty());

        let mut legacy_view = Derived::default();
        legacy_view
            .restore_session(serde_json::from_value(legacy).unwrap())
            .unwrap();
        assert!(legacy_view.display.is_empty());
    }
}
