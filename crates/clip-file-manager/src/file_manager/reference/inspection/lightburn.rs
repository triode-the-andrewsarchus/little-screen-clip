use super::{Color32, Rect, Report, Ui, graph::Camera, pos2, vec2};
use clip_file_formats::inspection::lightburn::Project;
use egui::{ColorImage, Pos2, TextureHandle, Vec2};
use little_clip_core::{
    BackgroundJobs,
    jobs::{
        JobError,
        task::{AsyncSlot, Task},
    },
};
use std::{
    sync::{Arc, LazyLock, Weak},
    time::Duration,
};

static JOBS: LazyLock<BackgroundJobs> = LazyLock::new(|| BackgroundJobs::new(2, 6));

#[derive(Clone, Copy, PartialEq)]
struct Viewport {
    size: [u32; 2],
    scale: f32,
    origin: Vec2,
    mask: u32,
    fill: bool,
}

impl Viewport {
    fn world(self) -> Rect {
        Rect::from_min_size(
            (-self.origin / self.scale).to_pos2(),
            vec2(self.size[0] as f32, self.size[1] as f32) / self.scale,
        )
    }
}

#[derive(Default)]
pub(super) struct State {
    source: Weak<Project>,
    mask: u32,
    fill: bool,
    camera: Camera,
    current: Option<Viewport>,
    started: f64,
    pending: Option<AsyncSlot<Viewport, Result<ColorImage, String>>>,
    shown: Option<(Viewport, TextureHandle)>,
    error: Option<String>,
}

impl State {
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        poster: Option<&TextureHandle>,
        doc: &Report,
        project: &Arc<Project>,
    ) {
        if !self.source.ptr_eq(&Arc::downgrade(project)) {
            *self = Self {
                source: Arc::downgrade(project),
                mask: project.visible(),
                fill: true,
                ..Default::default()
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.strong(&doc.summary);
            self.camera.tools(ui, false);
            ui.checkbox(&mut self.fill, "Fill engravings");
            if project.skipped != 0 {
                ui.weak(format!("{} unreadable shapes", project.skipped));
            }
            if project.substituted != 0 {
                ui.weak(format!(
                    "{} labels use a substitute font",
                    project.substituted
                ));
            }
        });
        if let Some(err) = &self.error {
            ui.label(err);
        }
        let size = ui.available_size();
        let compact = size.x < 450.;
        let mut area = Rect::from_min_size(ui.next_widget_position(), size);
        let mut sidebar = area;
        if compact {
            sidebar.max.y = area.top() + size.y * 0.34;
            area.min.y = sidebar.bottom() + 6.;
        } else {
            sidebar.max.x = area.left() + (size.x * 0.26).clamp(185., 275.);
            area.min.x = sidebar.right() + 8.;
        }
        ui.scope_builder(egui::UiBuilder::new().max_rect(sidebar), |ui| {
            self.layers(ui, doc, project)
        });
        self.canvas(ui, area, poster, project);
    }

    fn layers(&mut self, ui: &mut Ui, doc: &Report, project: &Project) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Layers");
            if ui.small_button("All").clicked() {
                self.mask = u32::MAX;
            }
            if ui.small_button("Saved").clicked() {
                self.mask = project.visible();
            }
            if ui
                .small_button("Output")
                .on_hover_text("Show only layers enabled for output")
                .clicked()
            {
                self.mask = project
                    .layers
                    .iter()
                    .filter(|l| l.output)
                    .fold(0, |m, l| m | l.mask());
            }
        });
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (row, layer) in doc.rows.iter().zip(&project.layers) {
                    ui.push_id(layer.index, |ui| {
                        ui.horizontal(|ui| {
                            let mut visible = self.mask & layer.mask() != 0;
                            if ui
                                .checkbox(&mut visible, "")
                                .on_hover_text("Show layer")
                                .changed()
                            {
                                self.mask ^= layer.mask();
                            }
                            let [r, g, b] = layer.rgb();
                            let (rect, _) =
                                ui.allocate_exact_size(Vec2::splat(13.), egui::Sense::hover());
                            ui.painter()
                                .rect_filled(rect, 3., Color32::from_rgb(r, g, b));
                            ui.painter().rect_stroke(
                                rect,
                                3.,
                                (1., ui.visuals().weak_text_color()),
                                egui::StrokeKind::Outside,
                            );
                            if ui.small_button("Solo").clicked() {
                                self.mask = layer.mask();
                            }
                            ui.add(
                                egui::Label::new(egui::RichText::new(&row.name).strong())
                                    .truncate(),
                            );
                        });
                        ui.label(&row.value);
                        if !row.detail.is_empty() {
                            ui.weak(&row.detail);
                        }
                        ui.separator();
                    });
                }
            });
    }

    fn canvas(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        poster: Option<&TextureHandle>,
        project: &Arc<Project>,
    ) {
        if !area.is_positive() {
            return;
        }
        let response = ui.allocate_rect(area, egui::Sense::drag());
        self.camera.navigate(ui, area, &response);
        let [w, h] = project.size();
        let bounds = Rect::from_min_size(Pos2::ZERO, vec2(w, h));
        let Some(t) = self
            .camera
            .transform_capped(area, bounds, None, f32::INFINITY)
        else {
            return;
        };
        let density = ui
            .ctx()
            .pixels_per_point()
            .min(2304. / area.size().max_elem());
        let size = (area.size() * density).round().max(Vec2::splat(1.));
        let view = Viewport {
            size: [size.x as u32, size.y as u32],
            scale: t.scaling * density,
            origin: (t.translation - area.min.to_vec2()) * density,
            mask: self.mask,
            fill: self.fill,
        };
        let p = ui.painter_at(area);
        p.rect_filled(area, 0., Color32::from_rgb(251, 250, 247));
        self.update(ui, project, view);
        let uv = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
        // Keep the previous pixels attached to their world coordinates while
        // a new viewport is being rasterized. Never show a disabled layer.
        if self.mask == project.visible()
            && self.fill
            && let Some(tex) = poster
        {
            let padding = 4. * w.max(h).max(0.1) / 1016.;
            p.image(tex.id(), t * bounds.expand(padding), uv, Color32::WHITE);
        }
        if let Some((shown, tex)) = &self.shown
            && shown.mask == view.mask
            && shown.fill == view.fill
        {
            p.image(tex.id(), t * shown.world(), uv, Color32::WHITE);
        }
        if self.current != self.shown.as_ref().map(|x| x.0) && self.error.is_none() {
            egui::Spinner::new().paint_at(
                ui,
                Rect::from_min_size(area.min + Vec2::splat(8.), Vec2::splat(16.)),
            );
        }
    }

    fn update(&mut self, ui: &Ui, project: &Arc<Project>, view: Viewport) {
        let now = ui.input(|i| i.time);
        if self.current != Some(view) {
            self.started = now;
            self.current = Some(view);
            self.pending = None;
            self.error = None;
        }
        if self.shown.as_ref().is_some_and(|s| s.0 == view) || self.error.is_some() {
            return;
        }
        ui.ctx().request_repaint_after(Duration::from_millis(24));
        if now - self.started < 0.045 {
            return;
        }
        self.pending.get_or_insert_with(|| {
            let source = project.clone();
            AsyncSlot::new(
                view,
                Task::start(&JOBS, Duration::from_secs(10), move |cancel| {
                    let image = source.render(
                        view.size,
                        view.scale,
                        [view.origin.x, view.origin.y],
                        view.mask,
                        view.fill,
                        cancel,
                    )?;
                    Ok(ColorImage::from_rgba_premultiplied(
                        view.size.map(|x| x as usize),
                        &image.premultiplied_rgba,
                    ))
                }),
            )
        });
        if let Some((key, result)) = AsyncSlot::take_ready(&mut self.pending) {
            match result {
                Ok(Ok(image)) => {
                    self.shown = Some((
                        key,
                        ui.ctx()
                            .load_texture("LightBurn", image, egui::TextureOptions::LINEAR),
                    ))
                }
                Err(JobError::QueueFull) => self.started = now,
                Ok(Err(e)) => self.error = Some(e),
                Err(e) => self.error = Some(e.to_string()),
            }
        }
    }
}

#[test]
fn resizing_and_switching_layers_never_publishes_an_obsolete_view() {
    let doc = super::fixture("tile.lbrn2");
    let super::Visual::LightBurn(source) = &doc.visual else {
        panic!()
    };
    let ctx = egui::Context::default();
    let mut state = State::default();
    let frame = |state: &mut State, width: f32| {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 520.))),
                ..Default::default()
            },
            |ui| state.show(ui, None, &doc, source),
        )
        .drop_without_applying_deltas();
    };
    frame(&mut state, 940.);
    state.started -= 1.;
    frame(&mut state, 940.);
    state.mask = 1 << 2;
    frame(&mut state, 360.);
    state.started -= 1.;
    crate::file_manager::tests::wait_for_preview(|| {
        frame(&mut state, 360.);
        state.shown.as_ref().is_some_and(|s| s.0.mask == 1 << 2)
    });
    let (shown, texture) = state.shown.unwrap();
    assert!(Some(shown) == state.current);
    assert!(texture.resolution_vec2().x <= 360.);
    assert!(state.error.is_none());
}
