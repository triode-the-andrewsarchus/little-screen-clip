//! Native harness selection and worker-owned source transactions.
use crate::diagram_preview::{Camera, GraphicalUpdate, Preview};
use clip_ui::buttons::ButtonRole;
use egui::{Color32, Rect, Sense, Stroke};
use little_clip_core::{
    BackgroundJobs, JobError,
    diagram::{
        Format,
        wireviz::{
            self, Conductor, Endpoint, Harness, LinkKind, PinId,
            edits::{Edit, Editable},
        },
    },
    jobs::task::Task,
    palette::AppPalette,
};
use std::{
    collections::HashSet,
    sync::Arc,
    time::{Duration, Instant},
};

use clip_harness::{
    layout::Drawing,
    project::{Build, Change},
    report::Report,
};
mod canvas;
mod designer;
mod wiring;

struct Model {
    editable: Editable,
    build: Build,
    report: Report,
    drawing: Drawing,
    suggested: Vec<Option<clip_harness::project::Item>>,
}
impl Model {
    fn parse(source: &str) -> Result<Self, String> {
        let editable = Editable::parse(source)?;
        let build = Build::read(source, &editable)?;
        let report = Report::new(editable.harness(), &build);
        let suggested = editable
            .harness()
            .connectors
            .iter()
            .map(|c| clip_harness::parts::suggestion(c, &build.items[&c.name]))
            .collect();
        let drawing = Drawing::new(editable.harness(), &build, &Default::default());
        Ok(Self {
            editable,
            build,
            report,
            drawing,
            suggested,
        })
    }
}
struct Update {
    source: Arc<str>,
    model: Arc<Model>,
    publish: bool,
}
struct TerminalDrag {
    from: Endpoint,
    source: Arc<str>,
    model: Arc<Model>,
}

struct Request {
    edit: Change,
    started: Instant,
}

#[derive(Default)]
pub(crate) struct WireEditor {
    source: Option<Arc<str>>,
    model: Option<Arc<Model>>,
    model_stale: bool,
    pending: Option<Task<Result<Update, String>>>,
    request: Option<Request>,
    retry: Option<Instant>,
    parse_error: Option<String>,
    edit_error: Option<String>,
    canvas_notice: Option<String>,
    camera: Camera,
    selected: Option<Endpoint>,
    drag: Option<TerminalDrag>,
    connected: HashSet<Endpoint>,
    label: String,
    color: String,
    show_source: bool,
    notices: bool,
    designer: designer::Designer,
}
impl WireEditor {
    pub(crate) fn busy(&self) -> bool {
        self.request.is_some()
    }
    pub(crate) fn failed(&self) -> bool {
        self.edit_error.is_some()
    }
    pub(crate) fn suspend(&mut self) {
        self.drag = None;
        self.designer.cancel();
        if !self.busy() {
            self.pending = None;
        }
    }

    pub(crate) fn poll(&mut self, ctx: &egui::Context, source: &str) -> Option<GraphicalUpdate> {
        if self.source.as_deref().is_some_and(|old| old != source) {
            let accepted = self.busy();
            self.pending = None;
            self.request = None;
            if accepted {
                self.model = None;
                self.model_stale = false;
                self.source = None;
            } else {
                self.model_stale = self.model.is_some();
                self.source = Some(Arc::from(source));
            }
            self.designer.reset();
            self.selected = None;
            self.drag = None;
            self.connected.clear();
            self.parse_error = None;
            self.edit_error = accepted
                .then(|| "Harness source changed; the graphical edit was not applied.".into());
            self.retry = Some(Instant::now() + Duration::from_millis(120));
            return accepted.then_some(GraphicalUpdate::Replaced);
        }
        if self
            .request
            .as_ref()
            .is_some_and(|r| r.started.elapsed() > Duration::from_secs(5))
        {
            self.pending = None;
            return self.fail("Harness edit timed out; the source was kept unchanged.".into());
        }
        if self.pending.is_none() && self.busy() {
            self.start_edit();
        }
        if let Some(result) = self.pending.as_ref().and_then(Task::poll) {
            self.pending = None;
            match result {
                Ok(Ok(update)) => {
                    self.source = Some(update.source.clone());
                    self.designer
                        .refresh_report(self.model.as_deref(), &update.model);
                    self.model = Some(update.model);
                    self.model_stale = false;
                    self.parse_error = None;
                    if update.publish {
                        self.edit_error = None;
                    }
                    self.restore_selection();
                    self.request = None;
                    ctx.request_repaint();
                    if update.publish {
                        return Some(GraphicalUpdate::Changed(update.source.to_string()));
                    }
                }
                Err(JobError::QueueFull) => {
                    self.retry = Some(Instant::now() + Duration::from_millis(100))
                }
                Ok(Err(error)) => return self.fail(error),
                Err(error) => return self.fail(error.to_string()),
            }
        }
        if self.pending.is_some() || self.busy() {
            ctx.request_repaint_after(Duration::from_millis(20));
        }
        None
    }

    fn fail(&mut self, error: String) -> Option<GraphicalUpdate> {
        let accepted = self.request.take().is_some();
        if accepted {
            self.designer.after_test = None;
            self.edit_error = Some(error);
        } else {
            // A read-only preview may still succeed. Its generated terminal
            // indices must never resolve against a previous edited circuit.
            self.model = None;
            self.model_stale = false;
            self.parse_error = Some(error);
        }
        accepted.then_some(GraphicalUpdate::Failed)
    }

    fn prepare(&mut self, ui: &egui::Ui, source: &str) {
        if self.source.is_none() {
            self.source = Some(Arc::from(source));
        }
        if self.pending.is_some()
            || (self.model.is_some() && !self.model_stale)
            || self.parse_error.is_some()
        {
            return;
        }
        if self.retry.is_some_and(|at| Instant::now() < at) {
            ui.ctx().request_repaint_after(Duration::from_millis(30));
            return;
        }
        let source = self.source.clone().unwrap_or_else(|| Arc::from(source));
        self.pending = Some(Task::start(
            BackgroundJobs::global(),
            Duration::from_secs(3),
            move |_| {
                let model = Arc::new(Model::parse(&source)?);
                Ok(Update {
                    source,
                    model,
                    publish: false,
                })
            },
        ));
        // The host already polled this frame. A previous board can still
        // be on screen, with no spinner to drive the next poll after Undo.
        ui.ctx().request_repaint_after(Duration::from_millis(20));
    }

    fn start_edit(&mut self) {
        if self.retry.is_some_and(|at| Instant::now() < at) {
            return;
        }
        let (Some(model), Some(source), Some(request)) = (
            self.model.clone(),
            self.source.clone(),
            self.request.as_ref(),
        ) else {
            return;
        };
        let edit = request.edit.clone();
        self.pending = Some(Task::start(
            BackgroundJobs::global(),
            Duration::from_secs(3),
            move |_| edit_source(model, source, edit),
        ));
    }

    fn queue(&mut self, edit: impl Into<Change>) {
        if self.busy()
            || self.pending.is_some()
            || self.model.is_none()
            || self.model_stale
            || self.parse_error.is_some()
        {
            return;
        }
        self.drag = None;
        self.edit_error = None;
        self.retry = None;
        self.request = Some(Request {
            edit: edit.into(),
            started: Instant::now(),
        });
        self.start_edit();
    }

    pub(crate) fn start_design(&mut self) {
        self.designer.active = true;
        self.drag = None;
    }

    pub(crate) fn toolbar(
        &mut self,
        ui: &mut egui::Ui,
        palette: &AppPalette,
        preview: &Preview,
    ) -> bool {
        ui.horizontal_wrapped(|ui| {
            if self.designer.active {
                ui.strong("Harness Maker");
                if ui.button("WireViz preview").clicked() {
                    self.designer.active = false;
                    self.designer.cancel();
                    self.drag = None;
                }
                if ui.checkbox(&mut self.show_source, "Source").changed() {
                    self.designer.camera.fitted = false;
                }
                return;
            }
            ui.strong("Harness explorer");
            if ui
                .add(ButtonRole::Secondary.button("Fit", palette).compact())
                .clicked()
            {
                self.camera.fitted = false;
            }
            if ui.checkbox(&mut self.show_source, "Source").changed() {
                self.camera.fitted = false;
            }
            crate::ui_ext::loading_icon_slot(
                ui,
                ui.scope_id().with("harness_notice_busy"),
                self.busy() || self.pending.is_some(),
                "Updating harness…",
            );
            ui.add_sized(
                [56.0, crate::ui_ext::CONTROL_HEIGHT],
                egui::Label::new(
                    egui::RichText::new(format!("{:.0}%", self.camera.zoom_percent())).monospace(),
                ),
            );
            if ui
                .add(
                    ButtonRole::Secondary
                        .button("Harness Maker", palette)
                        .compact(),
                )
                .clicked()
            {
                self.start_design();
            }
            preview.status_button(ui, &mut self.notices);
            if self.parse_error.is_some() {
                ui.small("Use Source to edit this harness");
            } else {
                ui.small("Select to trace · drag pin to core · middle-drag to pan");
            }
        });
        self.show_source
    }

    pub(crate) fn show(
        &mut self,
        ui: &mut egui::Ui,
        source: &str,
        preview: &mut Preview,
        palette: &AppPalette,
    ) {
        self.prepare(ui, source);
        if self.designer.active {
            self.workshop(ui, palette);
            return;
        }
        let frame = preview.native_frame(ui, Format::Wireviz, source);
        let fresh = frame.as_ref().is_some_and(|f| f.fresh);
        let ready = fresh
            && self.model.is_some()
            && !self.model_stale
            && !self.busy()
            && self.pending.is_none();
        let layout = crate::shell::StudioPanelLayout::default()
            .with_right()
            .allocate_resizable(ui, palette, "harness");
        let rect = layout.center;
        let response = ui.interact(
            rect,
            ui.scope_id().with("harness_canvas"),
            Sense::click_and_drag(),
        );

        self.canvas(ui, rect, &response, frame.as_ref(), ready, palette);
        if let Some(right) = layout.right {
            crate::shell::StudioPanelLayout::show_region(ui, right, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("harness_inspector")
                    .min_scrolled_height(0.0)
                    .show(ui, |ui| {
                        if let Some(error) = &self.parse_error {
                            if fresh {
                                ui.heading("Read-only preview");
                                ui.label("Use Source to edit this harness. A terminal map is unavailable for this drawing.");
                            } else {
                                ui.colored_label(ui.visuals().error_fg_color, error);
                            }
                            return;
                        }
                        ui.add_enabled_ui(ready, |ui| {
                            if let Some(edit) = self.inspector(ui, palette) {
                                self.queue(edit);
                                response.request_focus();
                            }
                        });
                    });
            });
        }
        preview.editor_notices(
            ui,
            layout.center,
            self.edit_error.as_deref(),
            self.canvas_notice.as_deref(),
            self.notices,
        );
    }

    fn select(&mut self, endpoint: Option<Endpoint>) {
        self.selected = endpoint;
        self.designer.whole = matches!(endpoint, Some(Endpoint::Connector(_)));
        self.connected.clear();
        let Some(model) = &self.model else { return };
        let harness = model.editable.harness();
        match endpoint {
            Some(Endpoint::Pin { connector, pin }) => {
                self.label = harness
                    .connectors
                    .get(connector)
                    .and_then(|c| c.pins.get(pin))
                    .and_then(|p| p.label.clone())
                    .unwrap_or_default()
            }
            Some(Endpoint::Cable {
                cable,
                conductor: Conductor::Wire(wire),
            }) => {
                self.label = harness.cables[cable].wires[wire]
                    .label
                    .clone()
                    .unwrap_or_default();
                self.color = harness
                    .cables
                    .get(cable)
                    .and_then(|c| c.wires.get(wire))
                    .and_then(|w| w.color.clone())
                    .unwrap_or_default()
            }
            _ => (),
        }
        if let Some(e) = endpoint {
            self.connected = model.report.trace(e);
        }
    }
}

fn edit_source(
    model: Arc<Model>,
    source: Arc<str>,
    edit: impl Into<Change>,
) -> Result<Update, String> {
    let output = edit.into().apply(&model.editable, &source, &model.build)?;
    let publish = output != source.as_ref();
    let source = Arc::from(output);
    let model = Arc::new(Model::parse(&source)?);
    Ok(Update {
        source,
        model,
        publish,
    })
}

#[cfg(test)]
pub(crate) fn delayed_edit(
    source: &str,
    edit: Edit,
) -> (Box<WireEditor>, std::sync::mpsc::Sender<()>) {
    let source: Arc<str> = Arc::from(source);
    let model = Arc::new(Model::parse(&source).unwrap());
    let captured = source.clone();
    let prepared = model.clone();
    let change = edit.clone();
    let (pending, release) =
        crate::diagram_preview::delayed_update(move || edit_source(prepared, captured, change));
    (
        Box::new(WireEditor {
            source: Some(source),
            model: Some(model),
            request: Some(Request {
                edit: edit.into(),
                started: Instant::now(),
            }),
            pending: Some(pending),
            ..Default::default()
        }),
        release,
    )
}

#[cfg(test)]
mod tests;
