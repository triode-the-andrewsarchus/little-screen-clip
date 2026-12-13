//! Workbench host for the discrete-time simulator.
mod compute;
mod editor;
mod views;

use crate::AppPalette;
use compute::{Cache, Chart, Exploration, History, Model, Search, Table};
use difference_equation_calc::{
    document::Document,
    presets::ALL_PRESETS,
    sim::SimulationResult,
    sweep::SweepMode,
    ui::{
        codegen_modal::{CodegenModalState, render_codegen_modal},
        filter_designer::{FilterDesignerState, render_filter_designer_window},
        phase_view::PhaseViewState,
        waveforms::WaveformViewport,
    },
};
use egui::{DragValue, ScrollArea, Ui};
use std::sync::Arc;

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
    history: Cache<Model, History>,
    views: Views,
    export: CodegenModalState,
    filter: FilterDesignerState,
    parameter: String,
    json: Option<String>,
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

impl Difference {
    pub(super) fn suspend(&mut self) {
        self.history.cancel();
        self.views.sweep.data.cancel();
    }

    pub(super) fn show(&mut self, ui: &mut Ui, palette: &AppPalette) {
        self.toolbar(ui);
        ui.separator();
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
                    render_codegen_modal(ui.ctx(), &mut self.export, &self.doc.state, &h.sim);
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
        let filter = render_filter_designer_window(ui.ctx(), &mut self.filter, &mut self.doc);
        if filter.applied {
            self.fit();
        }
        self.export.is_open |= filter.export_code_requested;
        self.project(ui);
        if !ui.input(|i| i.pointer.any_down()) {
            self.doc.checkpoint();
        }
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
            ui.menu_button("Presets", |ui| {
                for p in ALL_PRESETS {
                    if ui.button(p.name).on_hover_text(p.description).clicked() {
                        self.doc.state = (p.state_builder)();
                        self.views = Views::default();
                        self.views.phase.var_x = p.default_phase_pair.0.into();
                        self.views.phase.var_y = p.default_phase_pair.1.into();
                        self.fit();
                        ui.close();
                    }
                }
            });
            if ui
                .add_enabled(self.doc.can_undo(), egui::Button::new("Undo"))
                .clicked()
            {
                self.doc.undo();
                self.fit();
            }
            if ui
                .add_enabled(self.doc.can_redo(), egui::Button::new("Redo"))
                .clicked()
            {
                self.doc.redo();
                self.fit();
            }
            ui.separator();
            ui.label("Samples");
            if ui
                .add(
                    DragValue::new(&mut self.doc.state.sample_count)
                        .range(10..=16384)
                        .speed(5),
                )
                .changed()
            {
                let n = self.doc.state.sample_count;
                self.doc.state.selection = self.doc.state.selection.filter(|&(_, end)| end < n);
                self.fit();
            }
            ui.separator();
            if ui.button("Filter designer").clicked() {
                self.filter.is_open = true;
            }
            if ui
                .button("Export")
                .on_hover_text("Copy CSV, C, Python or Rust")
                .clicked()
            {
                self.export.is_open = true;
            }
            if ui.button("Project JSON").clicked() {
                self.json = self.doc.to_json().ok();
                self.import_error = None;
            }
        });
    }
}
