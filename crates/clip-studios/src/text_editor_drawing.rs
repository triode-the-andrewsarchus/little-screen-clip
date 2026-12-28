//! Native whiteboard interaction, owning only derived in-memory editing work.
use crate::diagram_preview::Preview;
use egui::{Color32, Rect, Vec2};
use little_clip_core::{
    BackgroundJobs, JobError,
    diagram::{
        Format,
        drawing::{Bounds, Change, Item, Kind, LayerAction, Paint, Scene, Style},
    },
    jobs::task::Task,
    palette::AppPalette,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

mod canvas;
mod connections;
mod controls;
mod ink;
mod layers;
mod path;
mod resize;
mod samples;
mod selection;
mod snapping;
mod text;
use crate::diagram_preview::Camera;
use canvas::{Gesture, distance};
use connections::{Connections, Lines, group_id};
use text::{Action, TextDraft};

struct Update {
    source: String,
    scene: Arc<Scene>,
    publish: bool,
    lines: Arc<Lines>,
}
impl Update {
    fn parse(source: String, publish: bool) -> Result<Self, String> {
        let scene = Arc::new(Scene::parse(&source).map_err(|error| error.to_string())?);
        let lines = Arc::new(clip_diagrams::diagram::retained::drawing_lines(&source)?);
        Ok(Self {
            source,
            scene,
            publish,
            lines,
        })
    }
}
struct RetainedMove {
    gesture: Gesture,
    model: Arc<Scene>,
    lines: Arc<Lines>,
}
struct PendingEdit {
    change: Action,
    started: Instant,
}

use crate::diagram_preview::GraphicalUpdate as Poll;

#[derive(Default)]
pub(crate) struct DrawingEditor {
    source: Option<Arc<str>>,
    model: Option<Arc<Scene>>,
    pending: Option<Task<Result<Update, String>>>,
    queued: Option<PendingEdit>,
    retry: Option<Instant>,
    parse_error: Option<String>,
    edit_error: Option<String>,
    camera: Camera,
    snapping: snapping::Snapping,
    pencil: ink::Pencil,
    tool: Option<Kind>,
    panning: bool,
    selected: Vec<String>,
    layers_open: bool,
    layer_filter: String,
    bend: Option<usize>,
    free_arrow: bool,
    notices: bool,
    gesture: Option<Gesture>,
    ghost: Option<Gesture>,
    retained_move: Option<RetainedMove>,
    lines: Arc<Lines>,
    connections: Connections,
    style: Style,
    text_draft: Option<TextDraft>,
    text_preview: Option<Box<text::LiveText>>,
    text_focus: bool,
    text_selection: Option<String>,
    resize_available: bool,
    text_notice: Option<String>,
    focus: Option<egui::Id>,
}
impl DrawingEditor {
    pub(crate) fn has_focus(&self, ctx: &egui::Context) -> bool {
        self.focus
            .is_some_and(|id| ctx.memory(|memory| memory.has_focus(id)))
    }

    pub(crate) fn busy(&self) -> bool {
        self.queued.is_some()
    }
    pub(crate) fn failed(&self) -> bool {
        self.edit_error.is_some()
    }
    pub(crate) fn error(&self) -> Option<&str> {
        self.edit_error.as_deref()
    }

    pub(crate) fn suspend(&mut self) {
        self.gesture = None;
        self.text_preview = None;
        self.connections.clear();
        // Accepted edits keep their owner and publish through Editor::poll even
        // after switching tabs. Hidden read-only model preparation can retire.
        if !self.busy() {
            self.pending = None;
        }
    }

    pub(crate) fn poll(&mut self, ctx: &egui::Context, source: &str) -> Option<Poll> {
        if self.source.as_deref().is_some_and(|old| old != source) {
            let accepted = self.busy();
            self.pending = None;
            self.queued = None;
            self.source = None;
            self.model = None;
            self.bend = None;
            self.connections.clear();
            self.gesture = None;
            self.ghost = None;
            self.retained_move = None;
            self.parse_error = None;
            self.text_draft = None;
            self.text_preview = None;
            self.text_selection = None;
            self.text_notice = None;
            return accepted.then_some(Poll::Replaced);
        }
        if self
            .queued
            .as_ref()
            .is_some_and(|edit| edit.started.elapsed() > Duration::from_secs(3))
        {
            self.pending = None;
            return self
                .task_error("The canvas edit timed out; the source was kept unchanged.".into());
        }
        if self.busy() && self.pending.is_none() {
            self.start_edit();
        }
        let result = self.pending.as_ref().and_then(Task::poll);
        if let Some(result) = result {
            self.pending = None;
            match result {
                Ok(Ok(update)) => {
                    if let Some(edit) = self.queued.take() {
                        self.accept_edit(edit.change, &update.scene);
                    }
                    self.selected =
                        selection::roots(&update.scene, &self.selected).unwrap_or_default();
                    if self.tool.is_none()
                        && let Some(item) = self
                            .selected
                            .first()
                            .and_then(|id| update.scene.items.iter().find(|item| &item.id == id))
                    {
                        self.style = item.style.clone();
                    }
                    self.model = Some(update.scene);
                    self.lines = update.lines;
                    self.source = Some(Arc::from(update.source.as_str()));
                    self.parse_error = None;
                    ctx.request_repaint();
                    if update.publish {
                        self.ghost = None;
                        self.edit_error = None;
                        return Some(Poll::Changed(update.source));
                    }
                }
                Err(JobError::QueueFull) => {
                    self.retry = Some(Instant::now() + Duration::from_millis(100))
                }
                Ok(Err(error)) => return self.task_error(error),
                Err(error) => return self.task_error(error.to_string()),
            }
        }
        if self.pending.is_some() || self.busy() {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
        None
    }

    fn task_error(&mut self, error: String) -> Option<Poll> {
        if let Some(edit) = self.queued.take() {
            self.text_preview = None;
            self.reject_text(edit.change);
            self.ghost = None;
            self.retained_move = None;
            self.edit_error = Some(error);
            Some(Poll::Failed)
        } else {
            self.parse_error = Some(error);
            None
        }
    }

    fn start_edit(&mut self) {
        if self.retry.is_some_and(|due| Instant::now() < due) {
            return;
        }
        let (Some(model), Some(edit)) = (self.model.clone(), self.queued.as_ref()) else {
            return;
        };
        let change = edit.change.clone();
        self.pending = Some(Task::start(
            BackgroundJobs::global(),
            Duration::from_secs(3),
            move |_| edit_source(model, change),
        ));
    }

    fn prepare_model(&mut self, source: &str) {
        let source = self.source.get_or_insert_with(|| Arc::from(source));
        if self.pending.is_some()
            || self.model.is_some()
            || self.parse_error.is_some()
            || self.retry.is_some_and(|due| Instant::now() < due)
        {
            return;
        }
        let source = Arc::clone(source);
        self.pending = Some(Task::start(
            BackgroundJobs::global(),
            Duration::from_secs(3),
            move |_| Update::parse(source.to_string(), false),
        ));
    }

    fn queue(&mut self, change: impl Into<Action>) {
        if self.busy() || self.model.is_none() || self.pending.is_some() {
            return;
        }
        self.edit_error = None;
        let change = change.into();
        self.text_preview = self
            .text_preview
            .take()
            .filter(|live| live.matches(&change));
        self.queued = Some(PendingEdit {
            change,
            started: Instant::now(),
        });
        self.start_edit();
    }

    pub(crate) fn show(
        &mut self,
        ui: &mut egui::Ui,
        source: &str,
        preview: &mut Preview,
        palette: &AppPalette,
    ) {
        self.prepare_model(source);
        self.toolbar(ui, palette);
        let has_notices = self.has_footer_notice(preview);
        egui::Panel::bottom(ui.scope_id().with("drawing_nav"))
            .resizable(false)
            .frame(egui::Frame::NONE)
            .show(ui, |ui| self.navigation(ui, palette, preview));
        let layout = crate::shell::StudioPanelLayout::default()
            .with_left()
            .allocate_resizable(ui, palette, "drawing");
        if let Some(left) = layout.left {
            crate::shell::StudioPanelLayout::show_region(ui, left, |ui| {
                egui::Frame::group(ui.style())
                    .corner_radius(8.0)
                    .inner_margin(12.0)
                    .show(ui, |ui| {
                        if self.layers_open {
                            self.layers_panel(ui, palette, layout.center);
                            return;
                        }
                        egui::ScrollArea::vertical()
                            .id_salt("drawing_properties")
                            .min_scrolled_height(0.0)
                            .show(ui, |ui| {
                                self.text_controls(ui, palette);
                                self.properties(ui, palette);
                            });
                    });
            });
        }
        crate::shell::StudioPanelLayout::show_region(ui, layout.center, |ui| {
            self.canvas_ui(ui, layout.center.size(), source, preview, palette)
        });
        if has_notices {
            crate::diagram_preview::show_notices(ui, layout.center, |ui| {
                self.footer(ui);
                if self.notices || preview.failed() {
                    preview.status_ui(ui);
                }
            });
        }
    }

    fn fit_drawing(
        &mut self,
        layout: little_clip_render::diagram::DrawingLayout,
        rect: Rect,
        fresh: bool,
    ) {
        let ready = self.model.is_some() || self.parse_error.is_some();
        let fit = self.camera.needs_fit(rect);
        self.camera.fit_if_ready(layout, rect, fresh && ready);
        // The renderer returns a tiny, valid image for an empty board. Its
        // padding is not a drawing extent. New strokes start at actual size.
        if fit && self.camera.fitted && self.model.as_ref().is_some_and(|m| m.items.is_empty()) {
            self.camera.scale = 1.;
        }
    }

    fn canvas_ui(
        &mut self,
        ui: &mut egui::Ui,
        size: Vec2,
        source: &str,
        preview: &mut Preview,
        palette: &AppPalette,
    ) {
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
        self.focus = Some(response.id);
        let frame = preview.native_frame(ui, Format::Excalidraw, source);
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 4.0, Color32::WHITE);
        self.resize_available = frame.as_ref().is_some_and(|frame| frame.vector.is_some());
        if let Some(frame) = frame {
            if response.double_clicked_by(egui::PointerButton::Middle) {
                self.camera.fitted = false;
            }
            self.fit_drawing(frame.layout, rect, frame.fresh);
            self.camera.input(ui, &response, rect);
            let map = self
                .gesture
                .is_none()
                .then(|| self.camera.overview(ui, rect, frame.layout))
                .flatten();
            let ready = frame.fresh && !self.busy();
            if ready {
                self.ghost = None;
                self.retained_move = None;
            }
            // The draft can cover a bend or extend beyond the committed label.
            // Only show and hit-test handles that belong to the visible artwork.
            let draft = self.text_frame(ui.ctx(), ready);
            if draft.is_none() && !map.as_ref().is_some_and(|m| m.captured) {
                self.canvas_input(ui, &response, rect, ready);
            }
            let art = draft.as_ref().unwrap_or(&frame);
            let image = self.camera.image_rect(art.layout, rect);
            let motion = self.vector_motion(ui.ctx(), art.layout.origin);
            if let Some(error) = art.paint(ui, rect, image, motion, Color32::WHITE) {
                self.parse_error = Some(error);
            }
            crate::diagram_preview::paint_updating_badge(
                &painter,
                ui,
                rect,
                !frame.fresh || draft.is_some(),
                match (&draft, ready) {
                    (Some(art), true) if art.fresh => "Text preview",
                    (Some(_), true) => "Updating text…",
                    _ => "Updating drawing…",
                },
                "drawing_canvas_updating",
                palette,
            );
            if draft.is_none() {
                self.paint_feedback(&painter, rect, palette);
            }
            if let Some(map) = map {
                map.artwork(&painter, &self.camera, rect, palette, frame.texture);
            }
        } else {
            crate::diagram_preview::paint_updating_badge(
                &painter,
                ui,
                rect,
                !preview.failed() && self.parse_error.is_none(),
                "Loading drawing…",
                "drawing_canvas_updating",
                palette,
            );
        }
        self.keyboard(ui, &response);
    }

    fn canvas_input(
        &mut self,
        ui: &mut egui::Ui,
        response: &egui::Response,
        rect: Rect,
        ready: bool,
    ) {
        if response.clicked() {
            response.request_focus();
        }
        if self.panning {
            if response.dragged_by(egui::PointerButton::Primary) {
                self.camera.pan(ui.input(|input| input.pointer.delta()));
            }
        } else if ready {
            self.interact(ui, response, rect);
        } else {
            return;
        }
        if let Some(pointer) = response.hover_pos() {
            let cursor = if self.panning {
                egui::CursorIcon::Grab
            } else if self.tool.is_some() {
                egui::CursorIcon::Crosshair
            } else if self.handle_drag(self.camera.world(pointer, rect)).is_some() {
                egui::CursorIcon::Grab
            } else {
                egui::CursorIcon::Default
            };
            ui.ctx().set_cursor_icon(cursor);
        }
    }

    fn vector_motion(
        &mut self,
        ctx: &egui::Context,
        origin: [f64; 2],
    ) -> clip_ui::vectors::svg::Changes {
        let mut changes = clip_ui::vectors::svg::Changes::default();
        let retained = self.retained_move.as_ref();
        let gesture = self
            .gesture
            .as_ref()
            .or(self.ghost.as_ref())
            .or(retained.map(|retained| &retained.gesture));
        let model = retained
            .map(|retained| &retained.model)
            .or(self.model.as_ref());
        let lines = retained.map_or(&self.lines, |retained| &retained.lines);
        if let (Some(Gesture::Path(d)), Some(model)) = (gesture, model)
            && d.changed
            && let Some(id) = &d.id
        {
            match model.route_motion(id, &d.route) {
                Ok(movement) => {
                    return self.movement_artwork(
                        ctx,
                        &model.clone(),
                        &lines.clone(),
                        movement,
                        origin,
                    );
                }
                Err(error) => {
                    self.edit_error = Some(error.to_string());
                    return changes;
                }
            }
        }
        if let (Some(Gesture::Resize { id, current, .. }), Some(model)) = (gesture, model) {
            let model = model.clone();
            let lines = lines.clone();
            let id = id.clone();
            let current = *current;
            match self.resize_motion(ctx, &model, &lines, &id, current, origin) {
                Ok(changes) => return changes,
                Err(error) => {
                    self.edit_error = Some(error);
                    return changes;
                }
            }
        }
        if let (
            Some(Gesture::Move {
                start,
                current,
                ids,
            }),
            Some(model),
        ) = (gesture, model)
        {
            let delta = [current[0] - start[0], current[1] - start[1]];
            match model.movement(ids, delta) {
                Ok(movement) => {
                    let model = model.clone();
                    let lines = lines.clone();
                    changes = self.movement_artwork(ctx, &model, &lines, movement, origin);
                }
                Err(error) => self.edit_error = Some(error.to_string()),
            }
        } else {
            self.connections.clear();
        }
        changes
    }

    fn paint_control(&mut self, paint: Paint) {
        if self.busy() {
            return;
        }
        match &paint {
            Paint::Stroke(v) => self.style.stroke = v.clone(),
            Paint::Fill(v) => self.style.fill = v.clone(),
            Paint::Width(v) => self.style.width = *v,
            Paint::Roughness(v) => self.style.roughness = *v,
            Paint::Opacity(v) => self.style.opacity = *v,
            Paint::Pattern(v) => self.style.stroke_style = v.clone(),
            Paint::Shading(v) => self.style.fill_style = v.clone(),
            Paint::Head { start, marker } => self.style.heads[usize::from(!start)] = marker.clone(),
        }
        if self.tool.is_none() && !self.selected.is_empty() {
            self.queue(Change::Paint {
                ids: self.selected.clone(),
                paint,
            });
        }
    }
    fn has_footer_notice(&self, preview: &Preview) -> bool {
        self.parse_error.is_some()
            || self.edit_error.is_some()
            || self.connections.error.is_some()
            || self.text_notice.is_some()
            || preview.failed()
            || (self.notices && preview.has_status())
            || self.handle_notice().is_some()
    }

    fn handle_notice(&self) -> Option<String> {
        let (model, item) = (self.model.as_ref()?, self.single()?);
        if item.is_connector() {
            return model.route(&item.id).err().map(|e| e.message);
        }
        if !self.resize_available {
            return Some("Resize needs native vector artwork. Use Source for this effect.".into());
        }
        model.resize(&item.id, item.bounds).err().map(|e| e.message)
    }

    fn footer(&self, ui: &mut egui::Ui) {
        if let Some(error) = self
            .parse_error
            .as_ref()
            .or(self.edit_error.as_ref())
            .or(self.connections.error.as_ref())
        {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        if let Some(notice) = &self.text_notice {
            ui.small(notice);
        }
        if let Some(message) = self.handle_notice()
            && self.text_notice.as_ref() != Some(&message)
        {
            ui.small(message);
        }
        if crate::ui_ext::debounced_busy(
            ui.ctx(),
            ui.scope_id().with("applying_gesture"),
            self.busy(),
            crate::ui_ext::LOADING_SHOW_DELAY_SECS,
        ) {
            ui.small("Applying gesture…");
        } else {
            ui.small("Wheel zooms · middle-drag pans · Shift selects more · Delete removes");
        }
    }
}

fn edit_source(model: Arc<Scene>, change: Action) -> Result<Update, String> {
    if let Some(source) = change.apply(&model)? {
        Update::parse(source, true)
    } else {
        Ok(Update {
            source: model.source().into(),
            lines: Arc::new(clip_diagrams::diagram::retained::drawing_lines(
                model.source(),
            )?),
            scene: model,
            publish: false,
        })
    }
}

#[cfg(test)]
pub(crate) fn delayed_edit(
    source: &str,
    change: Change,
) -> (Box<DrawingEditor>, std::sync::mpsc::Sender<()>) {
    let model = Arc::new(Scene::parse(source).unwrap());
    let worker_model = Arc::clone(&model);
    let worker_change = change.clone();
    let (task, release) = crate::diagram_preview::delayed_update(move || {
        edit_source(worker_model, worker_change.into())
    });
    (
        Box::new(DrawingEditor {
            source: Some(Arc::from(source)),
            model: Some(model),
            pending: Some(task),
            queued: Some(PendingEdit {
                change: change.into(),
                started: Instant::now(),
            }),
            ..Default::default()
        }),
        release,
    )
}

#[cfg(test)]
pub(crate) fn focused_fixture(id: egui::Id) -> Box<DrawingEditor> {
    Box::new(DrawingEditor {
        focus: Some(id),
        ..Default::default()
    })
}
