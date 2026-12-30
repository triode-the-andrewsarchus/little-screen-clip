//! Native diagram preview ownership shared by document and source editors.
use little_clip_core::{BackgroundJobs, diagram::Format, jobs::task::Task};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
mod camera;
mod playback;
pub(crate) use camera::Camera;

/// Rendered proposals and ordinary previews use the same native workers.
/// The outer job must allow time for the worker's own bounded process.
pub(crate) const RENDER_BUDGET: Duration = Duration::from_secs(10);

/// Delivery from a graphical source transaction to the session's undo owner.
pub(crate) enum GraphicalUpdate {
    Changed(String),
    Replaced,
    Failed,
}

/// Let an editor test exercise navigation or Save before its edit completes.
#[cfg(test)]
pub(crate) fn delayed_update<T: Send + 'static>(
    edit: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> (Task<Result<T, String>>, std::sync::mpsc::Sender<()>) {
    let (release, wait) = std::sync::mpsc::channel();
    let task = Task::start(
        BackgroundJobs::global(),
        Duration::from_secs(3),
        move |_| {
            wait.recv_timeout(Duration::from_secs(2))
                .map_err(|error| error.to_string())?;
            edit()
        },
    );
    (task, release)
}

#[derive(Default)]
struct Artwork {
    chart_frame: Option<little_clip_render::diagram::ChartFrame>,
    math: Option<little_clip_render::diagram::MathLayout>,
    drawing: Option<little_clip_render::diagram::DrawingLayout>,
    vector: Option<Arc<clip_ui::vectors::svg::Scene>>,
    geometry: Option<Arc<clip_ui::vectors::svg::Geometry>>,
}
pub(crate) struct Pixels {
    image: egui::ColorImage,
    warnings: Vec<String>,
    artwork: Artwork,
}

fn preview_aspect(size: egui::Vec2) -> Option<f32> {
    if !size.x.is_finite() || size.x <= 0.0 || !size.y.is_finite() || size.y <= 0.0 {
        return None;
    }
    let aspect = size.x / size.y;
    (aspect.is_finite() && aspect > 0.0).then_some(aspect)
}

impl Artwork {
    /// Keep picking coordinates even when the native SVG needs the canonical
    /// raster for painting. Geometry and pixels always belong to one result.
    fn prepare(&mut self, svg: &str, format: Format) -> Result<(), String> {
        use clip_diagrams::diagram::{d2_source, retained};
        use clip_ui::vectors::svg::{Geometry, Scene};
        if format == Format::D2 {
            if svg.starts_with("<svg data-d2-boards=\"true\" ") {
                return Ok(());
            }
            // D2 lays out its labels in HTML. Its simplified geometry tree
            // describes hit areas only and must never replace the full image.
            let paper = d2_source::artwork(svg)?;
            self.geometry = Some(Arc::new(Geometry::with_traces(
                &paper.tree,
                "d2-clip-",
                "d2-clip-edge_",
            )));
            return Ok(());
        }
        let prepared = if matches!(
            format,
            Format::Excalidraw | Format::Wireviz | Format::Mermaid
        ) {
            retained::prepare(svg)
        } else {
            retained::prepare_preview(svg)
        }?;
        let tree = &prepared.tree;
        self.geometry = match format {
            Format::Symbolator => Some(Geometry::from_tree(tree, "graph-")),
            Format::Wireviz => Some(Geometry::from_tree(tree, "graph-0-")),
            Format::Graphviz => Some(Geometry::with_traces(tree, "graph-0-", "graph-0-edge")),
            Format::Actdiag | Format::Blockdiag => Some(Geometry::with_traces(
                tree,
                "graph-0-bd-",
                "graph-0-bd-edge-",
            )),
            Format::Mermaid => Some(Geometry::collect(
                tree,
                "graph-0-clip-mermaid-",
                Some("graph-0-clip-mermaid-"),
                |group| {
                    // Merman draws a service title before the icon. A long
                    // caption must not count as overlapping equipment.
                    if !group.id().starts_with("graph-0-architecture-service-") {
                        return None;
                    }
                    group.children().last()?.abs_bounding_box()
                },
            )),
            Format::Lini => Some(Geometry::with_traces(
                tree,
                clip_diagrams::diagram::lini::PREFIX,
                "clip-lini-part_",
            )),
            Format::Pikchr => Some(Geometry::with_traces(
                tree,
                clip_diagrams::diagram::pikchr::PREFIX,
                "clip-pikchr-object_",
            )),
            Format::Tikz => Some(Geometry::with_traces(
                tree,
                clip_diagrams::diagram::tikz::PREFIX,
                "graph-0-clip-tikz-part_",
            )),
            _ => None,
        }
        .map(Arc::new);
        let scene = Scene::new(prepared.tree, prepared.images)?;
        if preview_aspect(scene.size()).is_none() {
            self.geometry = None;
            return Err("Diagram vector dimensions cannot form a usable aspect ratio.".into());
        }
        self.vector = Some(scene);
        Ok(())
    }
}

impl Pixels {
    pub(crate) fn geometry(&self) -> Option<&clip_ui::vectors::svg::Geometry> {
        self.artwork.geometry.as_deref()
    }

    pub(crate) fn render(
        format: Format,
        source: &str,
        foreground: Option<[u8; 3]>,
        cancelled: &std::sync::atomic::AtomicBool,
    ) -> Result<Self, String> {
        // The unit-test binary uses the Rust harness and cannot dispatch
        // the host's --internal-diagram-worker mode. Use the same renderer
        // on owned fixture text only in that binary.
        #[cfg(test)]
        let rendered = {
            if cancelled.load(std::sync::atomic::Ordering::Relaxed) {
                return Err("Diagram preview cancelled".into());
            }
            clip_diagrams::diagram::render_fixture(format, source, foreground)?
        };
        #[cfg(not(test))]
        let rendered = if let Some(color) = foreground {
            little_clip_render::diagram::render_math(
                source,
                format == Format::Math,
                color,
                cancelled,
            )?
        } else {
            little_clip_render::diagram::render(format, source, cancelled)?
        };
        Pixels::from_rendered(rendered, format)
    }

    // Both derived representations share one bounded preparation job. The UI
    // only receives ready pixels/geometry, never a decoder or source resolver.
    fn from_rendered(
        mut rendered: little_clip_render::diagram::Rendered,
        format: Format,
    ) -> Result<Self, String> {
        let mut artwork = Artwork {
            chart_frame: rendered.chart_frame,
            math: rendered.math,
            drawing: rendered.drawing,
            ..Default::default()
        };
        if let Err(error) = artwork.prepare(&rendered.svg, format)
            && !rendered.warnings.contains(&error)
        {
            rendered.warnings.push(error);
        }
        let mut reader = image::ImageReader::with_format(
            std::io::Cursor::new(&rendered.png),
            image::ImageFormat::Png,
        );
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(1536);
        limits.max_image_height = Some(1024);
        limits.max_alloc = Some(8 * 1024 * 1024);
        reader.limits(limits);
        let image = reader
            .decode()
            .map_err(|error| error.to_string())?
            .to_rgba8();
        let pixels = egui::ColorImage::from_rgba_unmultiplied(
            [image.width() as usize, image.height() as usize],
            image.as_raw(),
        );
        Ok(Pixels {
            image: pixels,
            warnings: rendered.warnings,
            artwork,
        })
    }
}

/// The last canonical drawing image, with explicit source freshness.
pub(crate) struct NativeFrame {
    pub texture: egui::TextureId,
    pub layout: little_clip_render::diagram::DrawingLayout,
    pub fresh: bool,
    pub vector: Option<Arc<clip_ui::vectors::svg::Scene>>,
    pub geometry: Option<Arc<clip_ui::vectors::svg::Geometry>>,
}
impl NativeFrame {
    /// Paints ready vectors, retaining the bounded raster as an explicit fallback.
    pub(crate) fn paint(
        &self,
        ui: &egui::Ui,
        rect: egui::Rect,
        image: egui::Rect,
        changes: clip_ui::vectors::svg::Changes,
        tint: egui::Color32,
    ) -> Option<String> {
        let result = self
            .vector
            .as_ref()
            .map(|scene| scene.paint(ui, rect, image, changes));
        if matches!(result, Some(Ok(()))) {
            return None;
        }
        ui.painter_at(rect).image(
            self.texture,
            image,
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
            tint,
        );
        result.and_then(Result::err)
    }
}

/// Status of a live-typed equation preview in the calculator prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveEquationState {
    Ready,
    Stale { error: bool },
    Pending,
    Error,
}

/// Owns debouncing, cancellation and the last valid image for one diagram source.
#[derive(Default)]
pub struct Preview {
    playback: playback::Playback,
    source: Option<(Format, String, Option<[u8; 3]>)>,
    pending: Option<Task<Result<Pixels, String>>>,
    due: Option<Instant>,
    texture: Option<egui::TextureHandle>,
    aspect: Option<f32>,
    artwork: Artwork,
    prepared_at: Option<Instant>,
    error: Option<String>,
    warnings: Vec<String>,
    stale: bool,
}
impl Preview {
    #[cfg(test)]
    pub(crate) fn drawing_fixture(ctx: &egui::Context, source: &str) -> Self {
        Self {
            source: Some((Format::Excalidraw, source.into(), None)),
            texture: Some(ctx.load_texture(
                "drawing fixture",
                egui::ColorImage::filled([2, 2], egui::Color32::WHITE),
                egui::TextureOptions::LINEAR,
            )),
            artwork: Artwork {
                drawing: Some(little_clip_render::diagram::DrawingLayout {
                    origin: [0.0; 2],
                    size: [100.0; 2],
                }),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[cfg(test)]
    pub(crate) fn equation_fixture(
        ctx: &egui::Context,
        layout: little_clip_render::diagram::MathLayout,
    ) -> (Self, egui::TextureId) {
        let texture = ctx.load_texture(
            "equation geometry fixture",
            egui::ColorImage::filled([1, 1], egui::Color32::GREEN),
            egui::TextureOptions::LINEAR,
        );
        let id = texture.id();
        (
            Self {
                texture: Some(texture),
                artwork: Artwork {
                    math: Some(layout),
                    ..Default::default()
                },
                ..Default::default()
            },
            id,
        )
    }

    /// Cancels hidden reads and releases GPU pixels, retaining only layout geometry.
    pub fn suspend(&mut self) {
        self.playback = playback::Playback::default();
        self.artwork.chart_frame = None;
        let pending = self.pending.take().is_some();
        let texture = self.texture.take().is_some();
        let vector = self.artwork.vector.take().is_some();
        if pending || texture || vector {
            self.due = Some(Instant::now());
            self.stale = true;
        }
    }

    fn update_source(&mut self, format: Format, source: &str, foreground: Option<[u8; 3]>) {
        if self
            .source
            .as_ref()
            .is_some_and(|(old_format, old, old_color)| {
                *old_format == format && old == source && *old_color == foreground
            })
        {
            return;
        }
        self.source = Some((format, source.to_owned(), foreground));
        self.invalidate();
    }

    fn invalidate(&mut self) {
        self.playback = playback::Playback::default();
        self.artwork.chart_frame = None;
        self.pending = None;
        self.due = Some(Instant::now() + Duration::from_millis(120));
        self.prepared_at = None;
        self.error = None;
        self.warnings.clear();
        self.stale = true;
    }

    /// Use the checked result of a graphical edit without another debounce or render.
    pub(crate) fn accepted(
        &mut self,
        ctx: &egui::Context,
        format: Format,
        source: &str,
        pixels: Pixels,
    ) {
        self.update_source(format, source, None);
        self.pending = None;
        self.due = None;
        self.publish(ctx, pixels);
    }

    fn publish(&mut self, ctx: &egui::Context, pixels: Pixels) {
        let raster_size = egui::vec2(
            pixels.image.resolution()[0] as f32,
            pixels.image.resolution()[1] as f32,
        );
        let Some(raster_aspect) = preview_aspect(raster_size) else {
            self.error = Some("Diagram preview has invalid raster dimensions.".into());
            return;
        };
        self.playback.requested = None;
        self.warnings = pixels.warnings;
        self.artwork = pixels.artwork;
        self.prepared_at = Some(Instant::now());
        self.aspect = Some(
            self.artwork
                .vector
                .as_ref()
                .and_then(|scene| preview_aspect(scene.size()))
                .unwrap_or(raster_aspect),
        );
        self.texture =
            Some(ctx.load_texture("native diagram", pixels.image, egui::TextureOptions::LINEAR));
        self.error = None;
        self.stale = false;
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(result) = self.pending.as_ref().and_then(Task::poll) {
            self.pending = None;
            ctx.request_repaint();
            match result {
                Ok(Ok(pixels)) => self.publish(ctx, pixels),
                Ok(Err(error)) => self.error = Some(error),
                Err(little_clip_core::JobError::QueueFull) => {
                    self.due = Some(Instant::now() + Duration::from_millis(250));
                }
                Err(error) => self.error = Some(error.to_string()),
            }
            if self.error.is_some() {
                self.playback = playback::Playback::default();
            }
        }
    }

    pub(crate) fn tick(&mut self, ctx: &egui::Context) {
        self.poll(ctx);
        if self
            .source
            .as_ref()
            .is_some_and(|(format, ..)| *format == Format::Mermaid)
            && self.pending.is_none()
            && self.due.is_none()
            && self
                .prepared_at
                .is_some_and(|at| at.elapsed() >= Duration::from_secs(60))
        {
            self.due = Some(Instant::now());
        }
        self.start_due(ctx, |preview| {
            let (format, source, foreground) = preview.source.clone()?;
            let frame = preview.playback.requested;
            Some(Task::start(
                BackgroundJobs::global(),
                RENDER_BUDGET,
                move |cancelled| {
                    let Some(frame) = frame else {
                        return Pixels::render(format, &source, foreground, cancelled);
                    };
                    #[cfg(test)]
                    let rendered =
                        clip_diagrams::diagram::render_chart_fixture(format, &source, frame)?;
                    #[cfg(not(test))]
                    let rendered = little_clip_render::diagram::render_chart_frame(
                        format, &source, frame, cancelled,
                    )?;
                    Pixels::from_rendered(rendered, format)
                },
            ))
        });
    }

    fn start_due(
        &mut self,
        ctx: &egui::Context,
        start: impl FnOnce(&Self) -> Option<Task<Result<Pixels, String>>>,
    ) {
        if self.due.is_some_and(|due| Instant::now() >= due) && self.pending.is_none() {
            self.due = None;
            // Count failed refreshes too, so an expired image cannot cause a
            // render attempt every frame after a transient worker failure.
            self.prepared_at = Some(Instant::now());
            // The displayed tick is still current for this source during
            // playback. A source change clears the request in invalidate().
            self.stale = self.playback.requested.is_none();
            self.pending = start(self);
        }
        if self.pending.is_some() || self.due.is_some() {
            ctx.request_repaint_after(Duration::from_millis(30));
        }
    }

    fn prepare(
        &mut self,
        ui: &egui::Ui,
        format: Format,
        source: &str,
        foreground: Option<[u8; 3]>,
    ) {
        self.update_source(format, source, foreground);
        if let Some(due) = self.due {
            ui.ctx()
                .request_repaint_after(due.saturating_duration_since(Instant::now()));
        }
    }

    /// Paint one bounded display equation once its current artwork is ready.
    /// Callers can display plain text while pending or on a typesetting error.
    pub fn show_equation(&mut self, ui: &mut egui::Ui, source: &str) -> Option<egui::Response> {
        self.prepare_math(ui, source, true, ui.visuals().text_color());
        self.tick(ui.ctx());
        let layout = self
            .math_layout()
            .filter(|_| !self.stale && self.error.is_none())?;
        let max_h_scale = 180.0 / layout.height_em;
        let available_width = ui.available_width();
        let scale = 24.0_f32
            .min(available_width / layout.width_em)
            .min(max_h_scale)
            .max(14.0_f32.min(max_h_scale));
        if !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        let size = egui::vec2(layout.width_em, layout.height_em) * scale;
        let response = if size.x > available_width {
            egui::ScrollArea::horizontal()
                .id_salt(("tape_equation_scroll", source))
                .show(ui, |ui| {
                    let (id, rect) = ui.allocate_space(size);
                    self.paint_math(ui, rect, source, id)
                })
                .inner
        } else {
            let (id, rect) = ui.allocate_space(size);
            self.paint_math(ui, rect, source, id)
        };
        Some(response)
    }

    /// Paint a live-typed equation without collapsing height while re-rendering or recovering
    /// from incomplete LaTeX input. Retains the last valid texture dimmed when stale.
    pub fn show_live_equation(&mut self, ui: &mut egui::Ui, source: &str) -> LiveEquationState {
        self.prepare_math(ui, source, true, ui.visuals().text_color());
        self.tick(ui.ctx());
        if let Some(layout) = self.math_layout() {
            let max_h_scale = 220.0 / layout.height_em;
            let available_width = ui.available_width();
            let scale = 24.0_f32
                .min(available_width / layout.width_em)
                .min(max_h_scale)
                .max(14.0_f32.min(max_h_scale));
            if scale.is_finite() && scale > 0.0 {
                let size = egui::vec2(layout.width_em, layout.height_em) * scale;
                let paint_live = |ui: &mut egui::Ui| -> LiveEquationState {
                    let (id, rect) = ui.allocate_space(size);
                    if !self.stale && self.error.is_none() {
                        self.paint_artwork(ui, rect, rect);
                        let _ = ui.interact(rect, id, egui::Sense::hover());
                        return LiveEquationState::Ready;
                    }
                    if let Some(texture) = &self.texture {
                        egui::Image::new(texture)
                            .tint(egui::Color32::from_white_alpha(145))
                            .paint_at(ui, rect);
                    }
                    LiveEquationState::Stale {
                        error: self.error.is_some(),
                    }
                };
                if size.x > available_width {
                    return egui::ScrollArea::horizontal()
                        .id_salt("live_equation_scroll")
                        .show(ui, paint_live)
                        .inner;
                }
                return paint_live(ui);
            }
        }
        if self.error.is_some() {
            LiveEquationState::Error
        } else {
            LiveEquationState::Pending
        }
    }

    /// Whether no source, cached texture, math layout, or error state is held.
    pub fn is_clear(&self) -> bool {
        self.source.is_none()
            && self.texture.is_none()
            && self.error.is_none()
            && self.artwork.math.is_none()
    }

    pub(crate) fn prepare_math(
        &mut self,
        ui: &egui::Ui,
        source: &str,
        display: bool,
        color: egui::Color32,
    ) {
        self.prepare(
            ui,
            if display {
                Format::Math
            } else {
                Format::MathInline
            },
            source,
            Some([color.r(), color.g(), color.b()]),
        );
    }

    pub(crate) fn math_layout(&self) -> Option<little_clip_render::diagram::MathLayout> {
        self.artwork.math
    }

    pub(crate) fn paint_math(
        &self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        source: &str,
        id: egui::Id,
    ) -> egui::Response {
        self.paint_artwork(ui, rect, rect);
        ui.interact(rect, id, egui::Sense::click())
            .on_hover_ui(|ui| {
                ui.monospace(source.chars().take(2048).collect::<String>());
                if source.chars().nth(2048).is_some() {
                    ui.small(
                        "Source shortened; use the document source view for the complete equation.",
                    );
                }
                if let Some(error) = &self.error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                if self.stale && self.texture.is_some() {
                    ui.small("Preview shows the last valid equation.");
                }
            })
    }

    pub(crate) fn paint_math_linked(
        &self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        id: egui::Id,
    ) -> egui::Response {
        self.paint_artwork(ui, rect, rect);
        ui.interact(rect, id, egui::Sense::click())
    }

    pub(crate) fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Prepares the same native image used by passive previews. Canvas hit tests
    /// must use `fresh`; an old texture never authorizes editing newer source.
    pub(crate) fn native_frame(
        &mut self,
        ui: &egui::Ui,
        format: Format,
        source: &str,
    ) -> Option<NativeFrame> {
        self.prepare(ui, format, source, None);
        self.frame(format)
    }

    /// Paint-only proposals share the normal debounce, cancellation and
    /// queue retry. Retire the previous request before polling its channel.
    pub(crate) fn draft_frame(
        &mut self,
        ctx: &egui::Context,
        format: Format,
        changed: bool,
        start: impl FnOnce() -> Task<Result<Pixels, String>>,
    ) -> Option<NativeFrame> {
        if changed {
            self.invalidate();
        }
        self.poll(ctx);
        self.start_due(ctx, |_| Some(start()));
        self.frame(format)
    }

    pub(crate) fn frame(&self, format: Format) -> Option<NativeFrame> {
        let texture = self.texture.as_ref()?;
        let layout = if format == Format::Excalidraw {
            self.artwork.drawing?
        } else {
            let size = self
                .artwork
                .geometry
                .as_ref()
                .map(|g| g.size)
                .or_else(|| self.artwork.vector.as_ref().map(|scene| scene.size()))
                .unwrap_or_else(|| texture.resolution_vec2());
            preview_aspect(size)?;
            little_clip_render::diagram::DrawingLayout {
                origin: [0.; 2],
                size: [size.x.into(), size.y.into()],
            }
        };
        Some(NativeFrame {
            texture: texture.id(),
            layout,
            fresh: !self.stale,
            vector: self.artwork.vector.clone(),
            geometry: self.artwork.geometry.clone(),
        })
    }

    /// Shows a live preview without parsing, decoding or waiting on the UI thread.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        format: Format,
        source: &str,
        palette: &little_clip_core::palette::AppPalette,
    ) {
        let width = ui.available_width().clamp(1.0, 1536.0);
        let height = self
            .aspect
            .map_or(140.0, |aspect| (width / aspect).clamp(1.0, 520.0));
        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
        if !ui.is_rect_visible(rect) {
            self.suspend();
            return;
        }
        self.prepare(ui, format, source, None);
        ui.painter().rect_filled(rect, 4.0, egui::Color32::WHITE);
        if let Some(texture) = &self.texture {
            let size = self
                .artwork
                .vector
                .as_ref()
                .map_or_else(|| texture.resolution_vec2(), |scene| scene.size());
            if preview_aspect(size).is_some() {
                let scale = (rect.width() / size.x).min(rect.height() / size.y);
                let fitted = size * scale;
                if preview_aspect(fitted).is_some() {
                    let image = egui::Rect::from_center_size(rect.center(), fitted);
                    self.paint_artwork(ui, rect, image);
                }
            }
        }
        if format == Format::Mermaid && self.texture.is_some() {
            ui.ctx().request_repaint_after(Duration::from_secs(60));
        }
        let busy = self.pending.is_some() || self.due.is_some();
        if busy {
            ui.ctx().request_repaint_after(Duration::from_millis(30));
        }
        paint_updating_badge(
            &ui.painter_at(rect),
            ui,
            rect,
            busy,
            &format!("Rendering {}…", format.name()),
            "diagram_preview_status_busy",
            palette,
        );
        self.status_ui(ui);
    }

    fn paint_artwork(&self, ui: &egui::Ui, rect: egui::Rect, image: egui::Rect) {
        if let Some(scene) = &self.artwork.vector
            && scene.paint(ui, rect, image, Default::default()).is_ok()
        {
            return;
        }
        if let Some(texture) = &self.texture {
            egui::Image::new(texture).paint_at(ui, image);
        }
    }

    pub(crate) fn failed(&self) -> bool {
        self.error.is_some()
    }

    pub(crate) fn has_status(&self) -> bool {
        self.error.is_some() || !self.warnings.is_empty()
    }

    pub(crate) fn status_button(&self, ui: &mut egui::Ui, notices: &mut bool) {
        if self.has_status() {
            let label = if self.failed() { "Error" } else { "Notes" };
            let color = if self.failed() {
                ui.visuals().error_fg_color
            } else {
                ui.visuals().warn_fg_color
            };
            ui.toggle_value(notices, egui::RichText::new(label).color(color))
                .on_hover_ui(|ui| self.status_ui(ui));
        }
    }

    pub(crate) fn editor_notices(
        &self,
        ui: &egui::Ui,
        viewport: egui::Rect,
        edit_error: Option<&str>,
        notice: Option<&str>,
        show_warnings: bool,
    ) {
        let show_status = self.failed() || show_warnings && self.has_status();
        if edit_error.is_none() && notice.is_none() && !show_status {
            return;
        }
        show_notices(ui, viewport, |ui| {
            if let Some(error) = edit_error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            if let Some(notice) = notice {
                ui.small(notice);
            }
            if show_status {
                self.status_ui(ui);
            }
        });
    }

    pub(crate) fn status_ui(&self, ui: &mut egui::Ui) {
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
            if self.stale && self.texture.is_some() {
                ui.small("Preview shows the last valid source.");
            }
        }
        for warning in &self.warnings {
            ui.colored_label(ui.visuals().warn_fg_color, warning);
        }
    }
}

/// Float diagnostics over the editor viewport without moving the canvas or its controls.
pub(crate) fn show_notices(
    ui: &egui::Ui,
    viewport: egui::Rect,
    content: impl FnOnce(&mut egui::Ui),
) {
    let bounds = viewport
        .intersect(ui.clip_rect())
        .shrink(crate::ui_ext::SPACE_SM);
    if !bounds.is_positive() {
        return;
    }
    egui::Area::new(ui.scope_id().with("diagram_notices"))
        .order(egui::Order::Foreground)
        .movable(false)
        .fade_in(false)
        .constrain_to(bounds)
        .pivot(egui::Align2::LEFT_BOTTOM)
        .fixed_pos(bounds.left_bottom())
        .show(ui.ctx(), |ui| {
            ui.set_max_width((bounds.width() - 24.0).clamp(1.0, 620.0));
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .min_scrolled_height(0.0)
                    .max_height((bounds.height() - 24.0).clamp(1.0, 76.0))
                    .show(ui, content);
            });
        });
}

/// Paints a non-disruptive debounced corner pill while retained canvas artwork refreshes.
pub(crate) fn paint_updating_badge(
    painter: &egui::Painter,
    ui: &egui::Ui,
    rect: egui::Rect,
    updating: bool,
    label: &str,
    id_salt: &str,
    palette: &little_clip_core::palette::AppPalette,
) {
    if !crate::ui_ext::debounced_busy(
        ui.ctx(),
        ui.scope_id().with(id_salt),
        updating,
        crate::ui_ext::LOADING_SHOW_DELAY_SECS,
    ) {
        return;
    }
    let colors = crate::ui_appearance::WorkbenchColors::from_palette(palette);
    let font = egui::FontId::proportional(crate::ui_ext::SMALL_FONT_SIZE);
    let galley = ui.fonts_mut(|f| f.layout_no_wrap(label.to_owned(), font, colors.text_primary));
    let badge_size =
        galley.size() + egui::vec2(crate::ui_ext::SPACE_SM * 2.0, crate::ui_ext::SPACE_XS * 2.0);
    let badge_rect = egui::Rect::from_min_size(
        rect.right_top()
            + egui::vec2(
                -(badge_size.x + crate::ui_ext::SPACE_SM),
                crate::ui_ext::SPACE_SM,
            ),
        badge_size,
    );
    painter.rect_filled(
        badge_rect,
        crate::ui_ext::CONTROL_CORNER_RADIUS,
        colors.panel,
    );
    painter.rect_stroke(
        badge_rect,
        crate::ui_ext::CONTROL_CORNER_RADIUS,
        egui::Stroke::new(1.0_f32, colors.border_subtle),
        egui::StrokeKind::Inside,
    );
    painter.galley(
        badge_rect.min + egui::vec2(crate::ui_ext::SPACE_SM, crate::ui_ext::SPACE_XS),
        galley,
        colors.text_primary,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_rejects_zero_and_nonrepresentable_aspect_ratios() {
        for size in [
            egui::vec2(0.0, 10.0),
            egui::vec2(10.0, 0.0),
            egui::vec2(f32::NAN, 10.0),
            egui::vec2(16384.0, f32::MIN_POSITIVE),
            egui::vec2(f32::from_bits(1), 16384.0),
        ] {
            assert_eq!(preview_aspect(size), None, "{size:?}");
        }
        assert_eq!(preview_aspect(egui::vec2(240.0, 120.0)), Some(2.0));
    }

    fn preview_pair(svg: &str, width: u32, height: u32) -> little_clip_render::diagram::Rendered {
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::new(width, height)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        little_clip_render::diagram::Rendered {
            svg: svg.into(),
            png: png.into_inner(),
            width,
            height,
            warnings: Vec::new(),
            math: None,
            drawing: None,
            chart_frame: None,
        }
    }

    #[test]
    fn labels_that_exceed_the_vector_budget_show_one_notice() {
        let mut preview = preview_pair(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="60"><text y="20">Read</text></svg>"#,
            80,
            60,
        );
        let note = clip_diagrams::diagram::retained::prepare_preview(&preview.svg)
            .err()
            .unwrap();
        preview.warnings.push(note.clone());
        let pixels = Pixels::from_rendered(preview, Format::Umlet).unwrap();
        assert!(pixels.artwork.vector.is_none());
        assert_eq!(pixels.image.resolution(), [80, 60]);
        assert_eq!(pixels.warnings, [note]);
    }

    #[test]
    fn passive_formats_prepare_vectors_at_logical_size_independent_of_thumbnail_pixels() {
        for format in [
            Format::Pikchr,
            Format::Svgbob,
            Format::Wavedrom,
            Format::Dbml,
            Format::Math,
        ] {
            let preview = preview_pair(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="1000" height="800"><path d="M1 2C4 8 10 3 40 50" fill="none" stroke="black"/></svg>"#,
                10,
                8,
            );
            let pixels = Pixels::from_rendered(preview, format).unwrap();
            assert_eq!(
                pixels.artwork.vector.unwrap().size(),
                egui::vec2(1000.0, 800.0)
            );
            assert_eq!(
                pixels.image.resolution(),
                [10, 8],
                "fallback pixels must not set vector resolution"
            );
            assert!(pixels.warnings.is_empty());
        }
    }

    #[test]
    fn native_d2_keeps_html_labels_in_the_raster_and_picks_in_the_svg_viewport() {
        let pixels = Pixels::render(
            Format::D2,
            "one: Start\ntwo: Finish\none -> two: route\n",
            None,
            &Default::default(),
        )
        .unwrap();
        let geometry = pixels.geometry().unwrap();
        assert!(pixels.artwork.vector.is_none());
        assert!(
            geometry
                .groups
                .keys()
                .any(|id| id.starts_with("d2-clip-edge_"))
        );
        assert!(!geometry.traces.is_empty());
        let ratio = preview_aspect(geometry.size).unwrap();
        let [width, height] = pixels.image.resolution();
        assert!((width as f32 - height as f32 * ratio).abs() <= 1. + ratio);
    }

    #[test]
    fn architecture_geometry_tracks_icons_independently_of_their_caption() {
        let rendered=clip_diagrams::diagram::render_fixture(
            Format::Mermaid,
            "architecture-beta\n    service api(server)[A long title on a short icon]\n    service db(database)[Storage]\n    api:R --> L:db\n",
            None,
        ).unwrap();
        let pixels = Pixels::from_rendered(rendered, Format::Mermaid).unwrap();
        let groups = &pixels.geometry().unwrap().groups;
        let api = groups["graph-0-architecture-service-api"];
        let db = groups["graph-0-architecture-service-db"];
        assert!(api.is_positive() && db.is_positive());
        assert!(
            (api.aspect_ratio() - 1.).abs() < 0.2,
            "icon bounds include the label: {api:?}"
        );
        assert!(!api.intersects(db));
    }

    #[test]
    fn raster_effect_fallback_retains_mermaid_semantic_hit_geometry() {
        let rendered = preview_pair(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="80"><defs><mask id="m"><rect width="100" height="80" fill="white"/></mask></defs><g id="graph-0-clip-mermaid-node-61-part-0" transform="translate(10 20)"><g mask="url(#m)"><path d="M0 0h10v8h-10Z"/></g></g></svg>"##,
            100,
            80,
        );
        let pixels = Pixels::from_rendered(rendered, Format::Mermaid).unwrap();
        assert!(pixels.artwork.vector.is_none());
        assert!(
            pixels
                .warnings
                .iter()
                .any(|warning| warning.contains("raster preview"))
        );
        let geometry = pixels.artwork.geometry.unwrap();
        assert_eq!(geometry.size, egui::vec2(100.0, 80.0));
        assert_eq!(
            geometry.groups["graph-0-clip-mermaid-node-61-part-0"],
            egui::Rect::from_min_max(egui::pos2(10.0, 20.0), egui::pos2(20.0, 28.0))
        );
    }

    #[test]
    fn drawing_revisions_keep_old_pixels_but_disable_old_geometry_for_new_source() {
        let ctx = egui::Context::default();
        let mut preview = Preview::drawing_fixture(&ctx, "old source");
        let _ = clip_ui::test_support::run_frame(&ctx, Default::default(), |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    assert!(
                        preview
                            .native_frame(ui, Format::Excalidraw, "old source")
                            .unwrap()
                            .fresh
                    );
                    let old = preview
                        .native_frame(ui, Format::Excalidraw, "new source")
                        .unwrap();
                    assert!(!old.fresh);
                    assert_eq!(old.layout.size, [100.0; 2]);
                })
            });
        });
        preview.suspend();
    }
    #[test]
    fn source_revisions_cancel_pending_work_and_keep_the_new_source() {
        let jobs = BackgroundJobs::new(1, 2);
        let task = Task::start(&jobs, Duration::from_secs(2), |_| {
            Ok(Pixels {
                image: egui::ColorImage::example(),
                warnings: Vec::new(),
                artwork: Artwork::default(),
            })
        });
        let token = task.token.clone();
        let mut preview = Preview {
            pending: Some(task),
            ..Default::default()
        };
        preview.update_source(Format::Pikchr, "box", None);
        assert!(token.load(std::sync::atomic::Ordering::Relaxed));
        assert!(preview.pending.is_none());
        assert_eq!(preview.source, Some((Format::Pikchr, "box".into(), None)));
        let due = preview.due;
        preview.update_source(Format::Pikchr, "box", None);
        assert_eq!(
            preview.due, due,
            "unchanged source must not restart debounce"
        );
    }
    #[test]
    fn math_theme_changes_cancel_the_previous_color_request() {
        let jobs = BackgroundJobs::new(1, 2);
        let mut preview = Preview::default();
        preview.update_source(Format::MathInline, "x", Some([17; 3]));
        let task = Task::start(&jobs, Duration::from_secs(2), |_| Err("unused".into()));
        let token = task.token.clone();
        preview.pending = Some(task);
        preview.update_source(Format::MathInline, "x", Some([240; 3]));
        assert!(token.load(std::sync::atomic::Ordering::Relaxed));
        assert!(preview.pending.is_none());
        assert_eq!(
            preview.source,
            Some((Format::MathInline, "x".into(), Some([240; 3])))
        );
    }
    #[test]
    fn live_equation_retains_last_texture_when_stale() {
        let ctx = egui::Context::default();
        let layout = little_clip_render::diagram::MathLayout {
            width_em: 4.0,
            height_em: 1.5,
            baseline_em: 1.0,
        };
        let (mut preview, _id) = Preview::equation_fixture(&ctx, layout);
        let text_color = ctx.global_style().visuals.text_color();
        preview.source = Some((
            Format::Math,
            "x".into(),
            Some([text_color.r(), text_color.g(), text_color.b()]),
        ));
        let mut state = None;
        let _ = clip_ui::test_support::run_frame(&ctx, Default::default(), |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    state = Some(preview.show_live_equation(ui, r"\frac{1}{"));
                });
            });
        });
        assert_eq!(state, Some(LiveEquationState::Stale { error: false }));
        assert!(preview.math_layout().is_some());
    }

    #[test]
    fn live_equation_wide_equation_scrolls_instead_of_hiding() {
        let ctx = egui::Context::default();
        let layout = little_clip_render::diagram::MathLayout {
            width_em: 80.0,
            height_em: 1.5,
            baseline_em: 1.0,
        };
        let (mut preview, _id) = Preview::equation_fixture(&ctx, layout);
        let text_color = ctx.global_style().visuals.text_color();
        preview.source = Some((
            Format::Math,
            "x".into(),
            Some([text_color.r(), text_color.g(), text_color.b()]),
        ));
        let mut state = None;
        let _ = clip_ui::test_support::run_frame(&ctx, Default::default(), |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    state = Some(preview.show_live_equation(ui, "x"));
                });
            });
        });
        assert_eq!(state, Some(LiveEquationState::Ready));
    }

    #[test]
    fn live_equation_tall_summation_allocates_full_height_without_shrinking() {
        let ctx = egui::Context::default();
        let text_color = ctx.global_style().visuals.text_color();

        for layout in [
            little_clip_render::diagram::MathLayout {
                width_em: 1.6,
                height_em: 2.6632,
                baseline_em: 1.5824,
            },
            little_clip_render::diagram::MathLayout {
                width_em: 6.0,
                height_em: 6.0,
                baseline_em: 3.0,
            },
        ] {
            let (mut preview, _id) = Preview::equation_fixture(&ctx, layout);
            preview.source = Some((
                Format::Math,
                "x".into(),
                Some([text_color.r(), text_color.g(), text_color.b()]),
            ));
            let mut allocated = 0.0_f32;
            let mut state = None;
            let _ = clip_ui::test_support::run_frame(&ctx, Default::default(), |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        let before = ui.cursor().top();
                        state = Some(preview.show_live_equation(ui, "x"));
                        allocated = ui.cursor().top() - before;
                    });
                });
            });
            assert_eq!(state, Some(LiveEquationState::Ready));
            let expected = layout.height_em * 24.0;
            assert!(
                allocated >= expected,
                "expected allocated height >= {expected}, got {allocated}"
            );
        }
    }
}
