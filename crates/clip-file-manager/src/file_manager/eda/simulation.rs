use super::{ViewerState, render_with_panels};
use crate::file_manager::read_job::RASTER_REPAINT;
use crate::{file_manager::preview_job::Task, file_source::FileSource};
use egui::Ui;
use little_clip_core::{
    BackgroundJobs,
    eda::{
        Document,
        spice::{
            RawAnalysisKind, SpiceRawDocument,
            simulation::{DeckIssue, PreparedDeck, RunError, check_installation, prepare},
        },
    },
    palette::AppPalette,
};
use std::sync::{
    Arc, LazyLock,
    atomic::{AtomicBool, Ordering},
};

static JOBS: LazyLock<BackgroundJobs> =
    LazyLock::new(|| BackgroundJobs::shared(little_clip_core::jobs::Pool::External, 1, 1));

#[derive(Default)]
pub(super) struct View {
    enabled: bool,
    deck: Option<Result<Arc<PreparedDeck>, DeckIssue>>,
    show_result: bool,
    run: Option<Task<Result<SpiceRawDocument, RunError>>>,
    cancelled: bool,
    runner_error: Option<String>,
    error: Option<String>,
    result: Option<ResultView>,
}

struct ResultView {
    doc: Arc<Document>,
    view: ViewerState,
}

impl View {
    pub(super) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled && self.deck.is_some();
    }

    pub(super) fn for_deck(source: &FileSource, cancel: &AtomicBool) -> Self {
        Self {
            deck: Some(prepare(source, cancel).map(Arc::new)),
            runner_error: check_installation().err(),
            ..Self::default()
        }
    }

    pub(super) fn navigation(&mut self, ui: &mut Ui, palette: &AppPalette) {
        if !self.enabled {
            return;
        }
        self.poll();
        if self.show_result {
            if ui
                .add(clip_ui::buttons::ButtonRole::Secondary.for_ui(ui, "Back to deck"))
                .clicked()
            {
                self.show_result = false;
            }
        } else if self.result.is_some()
            && ui
                .add(clip_ui::buttons::ButtonRole::Secondary.for_ui(ui, "View results"))
                .clicked()
        {
            self.show_result = true;
        }

        if let Some(task) = &self.run {
            if ui
                .add_enabled(!self.cancelled, egui::Button::new("Cancel run"))
                .clicked()
            {
                self.cancelled = true;
                task.token.store(true, Ordering::Relaxed);
            }
            ui.ctx().request_repaint_after(RASTER_REPAINT);
            return;
        }

        let eligible = self.deck.as_ref().and_then(|result| result.as_ref().ok());
        if ui
            .add_enabled(
                eligible.is_some() && self.runner_error.is_none(),
                clip_ui::buttons::ButtonRole::Primary.button("Run Simulation", palette),
            )
            .on_disabled_hover_text("See the deck compatibility message below.")
            .on_hover_text("Run this local deck in confined ngspice. Run decks you trust.")
            .clicked()
            && let Some(deck) = eligible.cloned()
        {
            self.cancelled = false;
            self.error = None;
            self.result = None;
            self.show_result = false;
            self.run = Some(Task::start_unbounded(&JOBS, move |cancel| deck.run(cancel)));
            ui.ctx().request_repaint_after(RASTER_REPAINT);
        }
    }

    pub(super) fn status(&self, ui: &mut Ui, state: &mut ViewerState) {
        let show_spinner = clip_ui::ui_ext::debounced_busy(
            ui.ctx(),
            ui.scope_id().with("spice-sim-busy"),
            self.enabled && self.error.is_none() && self.run.is_some(),
            clip_ui::ui_ext::LOADING_SHOW_DELAY_SECS,
        );
        if !self.enabled {
            return;
        }
        if let Some(error) = &self.error {
            ui.label(error);
        } else if self.run.is_some() {
            ui.horizontal(|ui| {
                ui.set_min_height(clip_ui::ui_ext::CONTROL_HEIGHT);
                if show_spinner {
                    ui.spinner();
                    ui.label(if self.cancelled {
                        "Cancelling simulation…"
                    } else {
                        "Running simulation…"
                    });
                }
            });
        } else if let Some(error) = &self.runner_error {
            ui.label(error);
        } else if let Some(deck) = &self.deck {
            match deck {
                Ok(deck) => {
                    ui.weak(format!(
                        "Local ngspice · {} · Run decks you trust",
                        deck.analyses()
                    ));
                }
                Err(issue) => {
                    if let Some(line) = issue.line
                        && line <= state.source_lines.len()
                    {
                        if ui
                            .link(format!("Simulation unavailable · {}", issue.message))
                            .clicked()
                        {
                            state.select_line(line);
                            state.show_spice_source = true;
                        }
                    } else {
                        ui.weak(format!("Simulation unavailable · {}", issue.message));
                    }
                }
            }
        }
    }

    pub(super) fn render_result(&mut self, ui: &mut Ui, palette: &AppPalette) -> bool {
        if self.show_result
            && let Some(result) = &mut self.result
        {
            result.ui(ui, palette);
            true
        } else {
            false
        }
    }

    fn poll(&mut self) {
        let Some(result) = self.run.as_ref().and_then(Task::poll) else {
            return;
        };
        self.run = None;
        match result
            .map_err(|error| RunError::Run(error.to_string()))
            .and_then(|result| result)
        {
            Ok(raw) if !self.cancelled => {
                self.result = Some(ResultView::new(raw));
                self.show_result = true;
            }
            _ if self.cancelled => self.error = Some("Simulation cancelled".into()),
            Err(RunError::Setup(error)) => self.runner_error = Some(error),
            Err(RunError::Run(error)) => self.error = Some(error),
            Ok(_) => {}
        }
    }
}

impl ResultView {
    fn new(raw: SpiceRawDocument) -> Self {
        let mut view = ViewerState::new(Vec::new());
        view.selected_plot = raw
            .plots
            .iter()
            .position(|plot| plot.kind == RawAnalysisKind::Transient)
            .unwrap_or(0);
        if let Some(plot) = raw.plots.get(view.selected_plot)
            && plot.kind == RawAnalysisKind::Transient
            && let Some(output) = plot
                .traces
                .iter()
                .position(|trace| trace.name.eq_ignore_ascii_case("v(out)"))
        {
            view.hidden_traces = (0..plot.traces.len())
                .filter(|&index| index != output)
                .collect();
        }
        Self {
            doc: Arc::new(Document::SpiceRaw(Box::new(raw))),
            view,
        }
    }

    fn ui(&mut self, ui: &mut Ui, palette: &AppPalette) {
        ui.horizontal(|ui| {
            ui.strong("Simulation results");
            ui.weak("ngspice · this deck snapshot");
            if ui
                .add(clip_ui::buttons::ButtonRole::Secondary.for_ui(ui, "Fit view"))
                .clicked()
            {
                self.view.pan = egui::Vec2::ZERO;
                self.view.zoom = 1.0;
            }
        });
        render_with_panels(ui, &self.doc, &mut self.view, palette);
    }
}
