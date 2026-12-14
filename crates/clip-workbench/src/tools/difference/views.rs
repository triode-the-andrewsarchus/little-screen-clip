use super::*;
use compute::{interval, measure};
use difference_equation_calc::{
    document::DocumentState,
    measure::MeasurementType,
    sim::goal_seek_parameter,
    sweep::SweepResult,
    ui::{
        format::format_compact_value,
        phase_view::{PhaseInput, render_phase_panel},
        sweep_view::render_sweep_panel,
        waveforms::*,
    },
};

impl Views {
    pub(super) fn navigation(&mut self, ui: &mut Ui, doc: &mut Document) {
        ui.horizontal_wrapped(|ui| {
            for (view, title) in [
                (View::Waves, "Signals"),
                (View::Measures, "Measurements"),
                (View::Phase, "Phase & spectrum"),
                (View::Sweep, "Sweep"),
            ] {
                ui.selectable_value(&mut self.view, view, title);
            }
            ui.separator();
            if let Some((a, b)) = doc.state.selection {
                ui.monospace(format!("n = {a}…{b}"));
                if ui.small_button("Clear").clicked() {
                    doc.state.selection = None;
                }
            } else {
                ui.weak("All samples");
            }
        });
    }
    pub(super) fn show(&mut self, ui: &mut Ui, doc: &mut Document, h: &History) {
        if let Some(e) = &h.sim.failure {
            ui.colored_label(
                ui.visuals().error_fg_color,
                format!("{}[{}] · {}", e.variable, e.step, e.message),
            );
            if e.step <= 1 {
                return;
            }
        }
        if self.view != View::Sweep {
            self.sweep.data.cancel();
        }
        match self.view {
            View::Waves => self.waves(ui, &mut doc.state, h),
            View::Measures => self.measurements(ui, &mut doc.state, h),
            View::Phase => self.phase(ui, &mut doc.state, h),
            View::Sweep => self.sweep.show(ui, doc, h),
        }
    }
    pub(super) fn waves(&mut self, ui: &mut Ui, s: &mut DocumentState, h: &History) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Find");
            ui.add(
                egui::TextEdit::singleline(&mut s.search_query)
                    .hint_text("a[n] > 0")
                    .char_limit(512)
                    .desired_width((ui.available_width() - 385.).max(120.)),
            );
            self.search.refresh(h, s);
            let result = &self.search.result;
            if !s.search_query.is_empty() {
                if ui.small_button("×").clicked() {
                    s.search_query.clear();
                }
                if ui
                    .add_enabled(
                        result.total_matches > 0,
                        egui::Button::new(format!("{} matches", result.total_matches)),
                    )
                    .on_hover_text("Select the next matching region")
                    .clicked()
                {
                    let end = s.selection.map(|(_, b)| b);
                    if let Some(r) = result
                        .regions
                        .iter()
                        .find(|r| end.is_none_or(|n| r.start > n))
                        .or(result.regions.first())
                    {
                        s.selection = Some((r.start, r.end - 1));
                    }
                }
            }
            let pinned = self.ghost.is_some();
            if ui
                .selectable_label(pinned, if pinned { "Unpin" } else { "Pin" })
                .on_hover_text("Keep this run as a reference while editing")
                .clicked()
            {
                self.ghost = (!pinned).then(|| h.sim.clone());
            }
            ui.checkbox(&mut self.family, "Family")
                .on_hover_text(format!(
                    "Overlay seven runs varying {}",
                    s.sweep_config.parameter_name
                ));
        });
        if let Some(e) = &self.search.error {
            ui.colored_label(ui.visuals().error_fg_color, e);
        }
        self.plot_signals(ui, s, h);
    }

    fn plot_signals(&mut self, ui: &mut Ui, s: &mut DocumentState, h: &History) {
        let clamp = s.clamping_mode.threshold();
        let rows: Vec<_> = h
            .names
            .iter()
            .enumerate()
            .map(|(i, n)| WaveformRowInfo {
                name: n.clone(),
                color: crate::tools::view::trace_color(
                    ui,
                    TRACE_COLORS[h.colors[i] % TRACE_COLORS.len()],
                ),
                values: &h.sim.series[n].values,
                ghost_values: self
                    .ghost
                    .as_ref()
                    .and_then(|g| g.series.get(n))
                    .map(|v| v.values.as_slice()),
                family_traces: h
                    .family
                    .iter()
                    .flat_map(|f| &f.members)
                    .filter_map(|m| m.series.get(n).map(Vec::as_slice))
                    .collect(),
                clamp_threshold: clamp,
                is_clamped: clamp.is_some_and(|c| h.peaks[i] >= c),
                max_peak: h.peaks[i],
            })
            .collect();
        let r = ScrollArea::vertical()
            .id_salt("signals")
            .min_scrolled_height(0.)
            .show(ui, |ui| {
                render_waveform_grid(
                    ui,
                    &mut self.viewport,
                    &rows,
                    &h.sim,
                    &self.search.result,
                    s.selection,
                )
            })
            .inner;
        if let Some(n) = r.hovered_step {
            self.cursor = Some(n);
        }
        if let Some(sel) = r.new_selection {
            s.selection = sel;
        }
        if let Some((name, v)) = r.new_initial_condition {
            s.set_initial_condition(&name, v);
        }
        if let Some(g) = r.goal_seek {
            seek(s, h, g);
        }
    }

    fn phase(&mut self, ui: &mut Ui, s: &mut DocumentState, h: &History) {
        let input = PhaseInput {
            sim_result: &h.sim,
            ghost_sim: self.ghost.as_deref(),
            cursor_step: self.cursor,
            selection: s.selection,
            equations: &h.eqs,
            initial_conditions: &s.initial_conditions,
            parameters: &s.get_parameters_map(),
            clamp_threshold: s.clamping_mode.threshold(),
        };
        let r = render_phase_panel(ui, input, &mut self.phase);
        if let Some(n) = r.clicked_step {
            self.cursor = Some(n);
        }
        for (name, v) in r.new_initial_conditions {
            s.set_initial_condition(&name, v);
        }
    }

    fn measurements(&mut self, ui: &mut Ui, s: &mut DocumentState, h: &History) {
        let range = interval(s);
        if self
            .table
            .as_ref()
            .is_none_or(|(sim, r, _)| !Arc::ptr_eq(sim, &h.sim) || *r != range)
        {
            self.table = Some((h.sim.clone(), range, measure(h, s)));
        }
        let Some((_, _, table)) = &self.table else {
            return;
        };
        ui.weak("Choose a value to sweep that measurement.");
        ScrollArea::both().id_salt("metrics").show(ui, |ui| {
            egui::Grid::new("values").striped(true).show(ui, |ui| {
                ui.strong("Measurement");
                for n in &h.names {
                    ui.strong(n);
                }
                ui.end_row();
                for (&kind, row) in MeasurementType::ALL.iter().zip(table) {
                    ui.label(kind.name());
                    for (name, value) in h.names.iter().zip(row) {
                        let text = value
                            .map(format_compact_value)
                            .unwrap_or_else(|| "—".into());
                        if ui
                            .selectable_label(false, egui::RichText::new(text).monospace())
                            .clicked()
                        {
                            s.sweep_config.measurement =
                                difference_equation_calc::measure::MeasurementSpec::new(name, kind);
                            self.sweep.mode = SweepMode::Measurement;
                            self.view = View::Sweep;
                        }
                    }
                    ui.end_row();
                }
            });
        });
    }
}

fn seek(s: &mut DocumentState, h: &History, g: GoalSeekAction) {
    let Some(p) = s
        .parameters
        .iter()
        .find(|p| p.name == s.sweep_config.parameter_name)
    else {
        return;
    };
    if let Some(v) = goal_seek_parameter(
        &h.eqs,
        &s.initial_conditions,
        &s.get_parameters_map(),
        &p.name,
        p.min,
        p.max,
        &g.target_var,
        g.target_step,
        g.target_value,
        16,
    ) {
        s.set_parameter_value(&p.name.clone(), v);
    }
}

impl Sweeps {
    fn show(&mut self, ui: &mut Ui, doc: &mut Document, h: &History) {
        let s = &doc.state;
        if s.parameters.is_empty() {
            ui.weak("Add a parameter to explore a range of values.");
            return;
        }
        let mut state = s.clone();
        state.search_query.clear();
        let x = &state.sweep_config.parameter_name;
        if self.y == *x || !s.parameters.iter().any(|p| p.name == self.y) {
            self.y = s
                .parameters
                .iter()
                .find(|p| p.name != *x)
                .map(|p| p.name.clone())
                .unwrap_or_default();
        }
        if !h.names.contains(&self.variable) {
            self.variable = h.names[0].clone();
        }
        for p in &mut state.parameters {
            if p.name == *x || self.mode == SweepMode::Heatmap2D && p.name == self.y {
                p.value = p.min;
            }
        }
        let key = Exploration {
            state,
            mode: self.mode,
            variable: self.variable.clone(),
            y: self.y.clone(),
        };
        let chart = self.data.get(ui, false, key, Exploration::run);
        let empty = SweepResult {
            config: Default::default(),
            points: vec![],
            min_measure: 0.,
            max_measure: 1.,
        };
        let (line, orbit, map) = match chart {
            Some(Chart::Line(v)) => (v, None, None),
            Some(Chart::Orbit(v)) => (&empty, Some(v), None),
            Some(Chart::Map(v)) => (&empty, None, Some(v)),
            None => (&empty, None, None),
        };
        let r = render_sweep_panel(
            ui,
            doc,
            line,
            orbit,
            map,
            &mut self.mode,
            &mut self.variable,
            &mut self.y,
            &h.names,
        );
        for (name, v) in r.param_changed.into_iter().chain(r.param_y_changed) {
            doc.state.set_parameter_value(&name, v);
        }
    }
}
