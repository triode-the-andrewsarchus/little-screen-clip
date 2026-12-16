//! Workbench host for the discrete-time simulator.
mod compute;
mod dsp;
mod editor;
mod files;
mod implementation;
mod lab;
mod linear;
mod views;

use super::cache::Cache;
use crate::AppPalette;
use crate::tools::view::number_size;
use compute::{Chart, Exploration, History, Model, Search, Table};
use difference_equation_calc::{
    document::Document,
    presets::ALL_PRESETS,
    sim::SimulationResult,
    sweep::SweepMode,
    ui::{
        export::{ExportState, render_export},
        filter_designer::{FilterDesignerState, apply_filter_to_document, render_filter_designer},
        phase_view::PhaseViewState,
        waveforms::WaveformViewport,
    },
};
use egui::{DragValue, ScrollArea, Ui};
use std::sync::Arc;

#[derive(Default, PartialEq, Clone, Copy)]
enum Page {
    #[default]
    Equations,
    Filter,
    Export,
    Project,
    Lab,
}

#[derive(Default, PartialEq, Clone, Copy)]
enum View {
    #[default]
    Waves,
    Measures,
    Phase,
    Sweep,
}
#[derive(Default)]
pub(super) struct Difference {
    doc: Document,
    lab: lab::Lab,
    project_file: files::Project,
    rate: u32,
    timed: bool,
    history: Cache<Model, History>,
    views: Views,
    page: Page,
    export: ExportState,
    filter: FilterDesignerState,
    implementation: implementation::Export,
    parameter: String,
    json: String,
    json_edited: bool,
    import_error: Option<String>,
}
#[derive(Default)]
struct Views {
    view: View,
    viewport: WaveformViewport,
    phase: PhaseViewState,
    cursor: Option<usize>,
    ghost: Option<Arc<SimulationResult>>,
    family: bool,
    search: Search,
    sweep: Sweeps,
    table: Option<(Arc<SimulationResult>, (usize, usize), Table)>,
}
struct Sweeps {
    mode: SweepMode,
    variable: String,
    y: String,
    data: Cache<Exploration, Chart>,
}
impl Default for Sweeps {
    fn default() -> Self {
        Self {
            mode: SweepMode::Measurement,
            variable: String::new(),
            y: String::new(),
            data: Cache::default(),
        }
    }
}

fn sample_rate(ui: &mut Ui, rate: &mut u32) {
    let id = ui.make_persistent_id("rate_unavailable");
    let edit = ui
        .add(
            DragValue::new(rate)
                .min_size(number_size(ui, "888888 Hz"))
                .range(8000..=384000)
                .speed(100.)
                .suffix(" Hz"),
        )
        .on_hover_text("Double-click to use the playback device’s sample rate");
    // DragValue becomes a text edit on the first click.
    if edit.contains_pointer()
        && ui.input(|i| {
            i.pointer
                .button_double_clicked(egui::PointerButton::Primary)
        })
    {
        edit.surrender_focus();
        let output = clip_studios::shared_output_sample_rate();
        if let Some(fs) = output {
            *rate = fs;
        }
        ui.data_mut(|d| d.insert_temp(id, output.is_none()));
    } else if edit.changed() {
        ui.data_mut(|d| d.remove::<bool>(id));
    }
    if ui.data(|d| d.get_temp::<bool>(id)).unwrap_or_default() {
        ui.colored_label(ui.visuals().warn_fg_color, "Output unavailable");
    }
}

impl Difference {
    pub(super) fn suspend(&mut self) {
        self.lab.suspend();
        self.history.cancel();
        self.views.sweep.data.cancel();
    }

    pub(super) fn show(&mut self, ui: &mut Ui, palette: &AppPalette) {
        if self.rate == 0 {
            self.rate = 48000;
        }
        self.filter.sample_rate = self.rate as f64;
        self.toolbar(ui);
        self.views.viewport.sample_rate = self.timed.then_some(self.rate as f64);
        self.views.phase.sample_rate = self.views.viewport.sample_rate;
        ui.separator();
        match self.page {
            Page::Equations => self.equations(ui, palette),
            Page::Filter => {
                if self.implementation.open {
                    egui::ScrollArea::vertical()
                        .id_salt("filter-code")
                        .show(ui, |ui| self.implementation.show(ui, &self.filter));
                } else if render_filter_designer(ui, &mut self.filter) {
                    self.apply_filter();
                }
            }
            Page::Export => {
                if let Some(h) = self.history.get(
                    ui,
                    false,
                    Model::new(&self.doc.state, false),
                    Model::simulate,
                ) {
                    render_export(ui, &mut self.export, &self.doc.state, &h.eqs, &h.sim);
                }
            }
            Page::Project => self.project(ui),
            Page::Lab => self.lab.show(ui, &self.doc.state, &mut self.rate),
        }
        if !ui.input(|i| i.pointer.any_down()) {
            self.doc.checkpoint();
        }
    }

    fn equations(&mut self, ui: &mut Ui, palette: &AppPalette) {
        let width = (ui.available_width() * 0.35).clamp(295., 440.);
        egui::Panel::left("difference_editor")
            .exact_size(width)
            .resizable(false)
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .id_salt("model")
                    .min_scrolled_height(0.)
                    .show(ui, |ui| self.editor(ui, palette));
            });
        egui::Frame::NONE
            .inner_margin(egui::Margin {
                left: 10,
                ..Default::default()
            })
            .show(ui, |ui| {
                self.views.navigation(ui, &mut self.doc);
                let model = Model::new(
                    &self.doc.state,
                    self.views.family && self.views.view == View::Waves,
                );
                if let Some(h) = self.history.get(
                    ui,
                    !model.1 && model.0.sample_count * model.0.equations.len() <= 8192,
                    model,
                    Model::simulate,
                ) {
                    self.views.show(ui, &mut self.doc, h);
                } else if self.views.view == View::Waves
                    && let Some((previous, h)) = self.history.updating()
                {
                    // Keep the last complete plot visible without accepting edits against old samples.
                    let mut snapshot = previous.0.clone();
                    snapshot
                        .search_query
                        .clone_from(&self.doc.state.search_query);
                    snapshot.selection = self
                        .doc
                        .state
                        .selection
                        .filter(|&(_, end)| end < snapshot.sample_count);
                    snapshot.clamping_mode = self.doc.state.clamping_mode;
                    ui.add_enabled_ui(false, |ui| self.views.waves(ui, &mut snapshot, h));
                }
            });
    }

    fn apply_filter(&mut self) {
        apply_filter_to_document(&self.filter, &mut self.doc);
        let output = &self.doc.state.sweep_config.measurement.variable;
        self.rate = self.filter.sample_rate.round() as u32;
        self.timed = true;
        self.lab.input = "x".into();
        self.lab.output.clone_from(output);
        self.views.sweep.variable.clone_from(output);
        self.views.phase.var_x.clone_from(output);
        self.views.phase.var_y = "x".into();
        self.fit();
    }

    fn fit(&mut self) {
        self.views.viewport = WaveformViewport {
            x_max: self.doc.state.sample_count as f64,
            ..Default::default()
        };
        self.views.cursor = None;
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            let previous = self.page;
            ui.selectable_value(&mut self.page, Page::Equations, "Equations");
            ui.selectable_value(&mut self.page, Page::Filter, "Filter designer");
            ui.selectable_value(&mut self.page, Page::Lab, "Signal lab");
            ui.selectable_value(&mut self.page, Page::Export, "Export");
            ui.selectable_value(&mut self.page, Page::Project, "Project JSON");
            if self.page == Page::Equations {
                sample_rate(ui, &mut self.rate);
                ui.toggle_value(&mut self.timed, "Seconds / Hz");
            }
            if self.page != previous {
                self.suspend();
                if self.page == Page::Project && !self.json_edited {
                    self.refresh_project();
                }
            }
            match self.page {
                Page::Equations => {
                    ui.separator();
                    self.equation_controls(ui);
                }
                Page::Filter => {
                    ui.separator();
                    self.filter_controls(ui);
                }
                _ => {}
            }
        });
    }

    fn filter_controls(&mut self, ui: &mut Ui) {
        let compact = ui.max_rect().width() < 1310.;
        if ui
            .button(if compact {
                "Apply"
            } else {
                "Apply to equations"
            })
            .on_hover_text("Load this filter into Equations")
            .clicked()
        {
            self.apply_filter();
            self.page = Page::Equations;
        }
        if ui
            .button(if compact {
                "Measure"
            } else {
                "Measure response"
            })
            .on_hover_text("Measure the filter in Signal lab")
            .clicked()
        {
            self.apply_filter();
            self.lab.sweep = true;
            self.page = Page::Lab;
        }
        if ui.button("Apply and export").clicked() {
            self.apply_filter();
            self.page = Page::Export;
        }
        self.implementation.controls(ui, &self.filter);
        if ui
            .button(if compact { "Reset" } else { "Reset filter" })
            .clicked()
        {
            self.implementation.open = false;
            let live_preview = self.filter.live_preview;
            self.filter = FilterDesignerState {
                live_preview,
                sample_rate: self.rate as f64,
                ..Default::default()
            };
            if live_preview {
                self.apply_filter();
            }
        }
    }

    fn equation_controls(&mut self, ui: &mut Ui) {
        ui.menu_button("Presets", |ui| {
            for p in ALL_PRESETS {
                if ui.button(p.name).on_hover_text(p.description).clicked() {
                    self.lab = Default::default();
                    self.doc.state = (p.state_builder)();
                    self.views = Views::default();
                    self.views.phase.var_x = p.default_phase_pair.0.into();
                    self.views.phase.var_y = p.default_phase_pair.1.into();
                    self.fit();
                    ui.close();
                }
            }
        });
        let (undo, redo) = super::history::shortcuts(ui, self.doc.can_undo(), self.doc.can_redo());
        if ui
            .add_enabled(self.doc.can_undo(), egui::Button::new("Undo"))
            .on_hover_text("Ctrl+Z")
            .clicked()
            || undo
        {
            self.doc.undo();
            self.fit();
        }
        if ui
            .add_enabled(self.doc.can_redo(), egui::Button::new("Redo"))
            .on_hover_text("Ctrl+Y or Ctrl+Shift+Z")
            .clicked()
            || redo
        {
            self.doc.redo();
            self.fit();
        }
        ui.separator();
        ui.label("Samples");
        if ui
            .add(
                DragValue::new(&mut self.doc.state.sample_count)
                    .min_size(number_size(ui, "88888"))
                    .range(10..=16384)
                    .speed(5),
            )
            .changed()
        {
            let n = self.doc.state.sample_count;
            self.doc.state.selection = self.doc.state.selection.filter(|&(_, end)| end < n);
            self.fit();
        }
    }
}
