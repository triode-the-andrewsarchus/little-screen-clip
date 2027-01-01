//! 3D model inspection and orbital viewport workbench view.
//!
//! Full OBJ and STEP scenes use resident OpenGL geometry when available.
//! Inline views and the software fallback share the same orbital camera.

mod gpu;
mod projection;
pub use gpu::GpuRuntime;
use projection::View;
mod scad;
mod scene;
mod spatial;
use crate::icons::Icon;
use crate::shell::{EscapeHatch, EscapeHatchLauncher, StudioShell};
use crate::ui_ext::StatusToast;
use egui::{self, Color32, CornerRadius, Pos2, Stroke, Vec2};
use little_clip_core::JobTicket;
use little_clip_core::palette::AppPalette;
use little_clip_core::presentation::model3d::{Model3d, ModelFormat, SceneFormat, Vec3};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

const INLINE_MODEL3D_TRIANGLE_BUDGET: usize = 2_000;
static NEXT_INLINE_MODEL3D_ID: AtomicU64 = AtomicU64::new(1);

/// Caps the number of facets submitted per frame for extreme high-poly meshes based on configured budget.
/// Preserves full triangle density without dropping facets during interactive dragging.
fn triangle_sample_step(total_triangles: usize, budget: usize) -> usize {
    total_triangles.div_ceil(budget.max(100)).max(1)
}

/// Status of background model parsing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelLoadingStatus {
    Loading,
    /// The STEP boundary is interactive while the converter builds surfaces.
    Refining,
    Ready,
    Error(String),
}

/// Up-axis orientation convention for 3D model orbit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpAxis {
    /// Screen Y is up (standard 3D computer graphics / glTF / OBJ convention).
    YUp,
    /// Model Z is up (standard 3D printing, CAD, and STL convention).
    ZUp,
}

/// Interactive 3D orbital viewer state for supported triangle meshes.
pub struct Model3dViewerState {
    pub path: Option<PathBuf>,
    pub title: String,
    pub status: ModelLoadingStatus,
    pub mesh: Option<Arc<Model3d>>,
    pub rx: Option<little_clip_core::jobs::JobReceiver<Result<Arc<Model3d>, String>>>,
    outline: Option<std::sync::mpsc::Receiver<Arc<Model3d>>>,
    cover: Option<SavedPreview>,
    load_ticket: Option<JobTicket>,
    cancelled: Arc<std::sync::atomic::AtomicBool>,
    plates: Vec<egui::TextureHandle>,
    spatial: spatial::Controls,
    scad: Option<Box<scad::Controls>>,
    pub pitch: f32, // X rotation (radians)
    pub yaw: f32,   // Y rotation (radians)
    pub zoom: f32,
    pub pan_offset: Vec2,
    pub auto_rotate: bool,
    pub wireframe: bool,
    pub up_axis: UpAxis,
    pub status_toast: StatusToast,
    pub config: Option<little_clip_core::config::Model3dConfig>,
}

// Saved project pictures are distinct from interactive geometry. A cover
// can still be useful when the converter doesn't support the file version.
enum SavedPreview {
    Pending(std::sync::mpsc::Receiver<little_clip_core::ImageThumbnail>),
    Ready(egui::TextureHandle),
}

/// Compact 3D mesh preview for embedding in another view.
///
/// Parsed geometry is shared across hosts; orbit, zoom, pan, and wireframe
/// state belong to each preview instance.
pub struct InlineModel3dPreview {
    mesh: Arc<Model3d>,
    host_size: Vec2,
    id: egui::Id,
    pitch: f32,
    yaw: f32,
    zoom: f32,
    pan_offset: Vec2,
    up_axis: UpAxis,
    wireframe: bool,
}

// Both hosts use the same primary orbit, secondary pan and wheel limits.
fn orbit_input(
    response: &egui::Response,
    yaw: &mut f32,
    pitch: &mut f32,
    pan_offset: &mut Vec2,
    zoom: &mut f32,
) -> bool {
    let rotating = response.dragged_by(egui::PointerButton::Primary);
    if rotating {
        let delta = response.drag_delta();
        *yaw += delta.x * 0.01;
        *pitch = (*pitch + delta.y * 0.01).clamp(-1.5, 1.5);
    }
    if response.dragged_by(egui::PointerButton::Secondary)
        || response.dragged_by(egui::PointerButton::Middle)
    {
        *pan_offset += response.drag_delta();
    }
    let scroll = clip_ui::ui_ext::wheel_delta(&response.ctx).y;
    if scroll.abs() > 0.1 && response.hovered() {
        *zoom = (*zoom * if scroll > 0.0 { 1.15 } else { 0.85 }).clamp(0.1, 20.0);
    }

    rotating
}

impl InlineModel3dPreview {
    /// Creates a compact preview with a fixed finite host size.
    pub fn new(mesh: Arc<Model3d>, host_size: Vec2) -> Self {
        assert!(
            host_size.x.is_finite()
                && host_size.y.is_finite()
                && host_size.x > 0.0
                && host_size.y > 0.0,
            "inline Model3D preview requires a positive finite host size"
        );
        let up_axis = if mesh.format.z_up() {
            UpAxis::ZUp
        } else {
            UpAxis::YUp
        };
        Self {
            mesh,
            host_size,
            id: egui::Id::unique((
                "inline-model3d-preview",
                NEXT_INLINE_MODEL3D_ID.fetch_add(1, Ordering::Relaxed),
            )),
            pitch: 0.4,
            yaw: 0.6,
            zoom: 1.0,
            pan_offset: Vec2::ZERO,
            up_axis,
            wireframe: false,
        }
    }

    /// Replace the displayed geometry without resetting the orbit camera.
    pub fn set_view(&mut self, mesh: Arc<Model3d>, size: Vec2) {
        self.mesh = mesh;
        self.host_size = size.max(Vec2::splat(1.));
    }

    /// Draws a bounded mesh preview; drag to orbit/pan and scroll to zoom.
    pub fn show(&mut self, ui: &mut egui::Ui, palette: &AppPalette) -> egui::Response {
        let (rect, response) = ui
            .push_id(self.id, |ui| {
                ui.allocate_exact_size(self.host_size, egui::Sense::click_and_drag())
            })
            .inner;
        if !ui.is_rect_visible(rect) {
            return response;
        }
        orbit_input(
            &response,
            &mut self.yaw,
            &mut self.pitch,
            &mut self.pan_offset,
            &mut self.zoom,
        );
        let painter = ui.painter_at(rect);
        let background = crate::hex_to_c32(&palette.colors.surface_recessed);
        painter.rect_filled(
            rect,
            CornerRadius::from(crate::ui_ext::PANEL_CORNER_RADIUS),
            background,
        );
        painter.rect_stroke(
            rect,
            CornerRadius::from(crate::ui_ext::PANEL_CORNER_RADIUS),
            Stroke::new(
                1.0_f32,
                clip_ui::ui_appearance::WorkbenchColors::from_palette(palette).border_subtle,
            ),
            egui::StrokeKind::Middle,
        );
        let accent = crate::hex_to_c32(&palette.harmonies.base);
        View {
            rect: rect.shrink(crate::ui_ext::SPACE_XS),
            pan: self.pan_offset,
            zoom: self.zoom,
            yaw: self.yaw,
            pitch: self.pitch,
            wireframe: self.wireframe,
            axis: self.up_axis,
            accent,
        }
        .paint(&self.mesh, &painter, None, None);
        response
    }
}

fn publish_blend_cover(
    input: &mut std::fs::File,
    check: &crate::file_source::ReadCheck,
    token: &std::sync::atomic::AtomicBool,
    tx: std::sync::mpsc::SyncSender<little_clip_core::ImageThumbnail>,
) -> Result<(), String> {
    use std::io::Seek;
    let cover = little_clip_core::blend_image::thumbnail_input(input, token);
    input.rewind().map_err(|err| err.to_string())?;
    check.validate(token)?;
    if let Ok(image) = cover {
        tx.try_send(image).map_err(|_| "Model viewer closed")?;
    }
    Ok(())
}

fn load_cached_model(
    path: &std::path::Path,
    check: &crate::file_source::ReadCheck,
    token: &std::sync::atomic::AtomicBool,
    outline: Option<std::sync::mpsc::SyncSender<Arc<Model3d>>>,
    cover: Option<std::sync::mpsc::SyncSender<little_clip_core::ImageThumbnail>>,
) -> Result<Arc<Model3d>, String> {
    let (mut input, source) = check.open(path, None, token)?;
    if let Some(tx) = cover {
        publish_blend_cover(&mut input, check, token, tx)?;
    }
    if let Some(tx) = outline
        && let Some(mesh) = Model3d::step_preview_input(path, &mut input, token)?
    {
        source.check_file(&input)?;
        check.validate(token)?;
        if !mesh.is_step_outline() {
            return Ok(mesh);
        }
        tx.try_send(mesh).map_err(|_| "Model viewer closed")?;
    }
    let mesh = Model3d::load_cached_input_cancellable(path, input, usize::MAX, token)?;
    source.check()?;
    Ok(mesh)
}

impl Model3dViewerState {
    /// Begins loading a 3D model asynchronously from disk on a background thread.
    pub fn from_file(path: PathBuf) -> Self {
        Self::from_file_checked(path, crate::file_source::ReadCheck::default())
    }
    pub fn from_file_checked(path: PathBuf, check: crate::file_source::ReadCheck) -> Self {
        let mut viewer = Self::new(Some(path.clone()), None);
        let token = viewer.cancelled.clone();
        let format = ModelFormat::from_path(&path);
        let outline = format.is_some_and(ModelFormat::is_step).then(|| {
            let (tx, rx) = std::sync::mpsc::sync_channel(1);
            viewer.outline = Some(rx);
            tx
        });
        let cover = (format == Some(ModelFormat::Scene(SceneFormat::Blend))).then(|| {
            let (tx, rx) = std::sync::mpsc::sync_channel(1);
            viewer.cover = Some(SavedPreview::Pending(rx));
            tx
        });
        let (ticket, rx) =
            little_clip_core::BackgroundJobs::global().submit(Duration::from_secs(30), move || {
                check.read(&token, || {
                    if cover.is_none()
                        && outline.is_none()
                        && !matches!(format, Some(ModelFormat::Scad | ModelFormat::Obj))
                    {
                        return Model3d::load_file_cancellable(&path, &token).map(Arc::new);
                    }
                    load_cached_model(&path, &check, &token, outline, cover)
                })
            });

        viewer.rx = Some(rx);
        viewer.load_ticket = Some(ticket);
        viewer
    }

    /// Attaches 3D configuration settings (e.g. facet budgets).
    pub fn with_config(mut self, config: little_clip_core::config::Model3dConfig) -> Self {
        self.config = Some(config);
        self
    }

    /// Constructs a ready viewer from parsed model data for in-module tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn from_model(mesh: Model3d, path: Option<PathBuf>) -> Self {
        Self::from_shared_model(Arc::new(mesh), path)
    }

    /// Constructs an immediate ready viewer from shared parsed model data.
    pub fn from_shared_model(mesh: Arc<Model3d>, path: Option<PathBuf>) -> Self {
        Self::new(path, Some(mesh))
    }

    fn new(path: Option<PathBuf>, mesh: Option<Arc<Model3d>>) -> Self {
        let title = path
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("3D Model")
            .to_string();

        let format = mesh
            .as_ref()
            .map(|m| m.format)
            .or_else(|| ModelFormat::from_path(path.as_ref()?));
        let up_axis = if format.is_some_and(ModelFormat::z_up) {
            UpAxis::ZUp
        } else {
            UpAxis::YUp
        };
        Self {
            path,
            title,
            status: if mesh.is_some() {
                ModelLoadingStatus::Ready
            } else {
                ModelLoadingStatus::Loading
            },
            mesh,
            rx: None,
            outline: None,
            cover: None,
            load_ticket: None,
            cancelled: Default::default(),
            pitch: 0.4,
            yaw: 0.6,
            zoom: 1.0,
            pan_offset: Vec2::ZERO,
            auto_rotate: !format.is_some_and(ModelFormat::is_spatial),
            wireframe: false,
            up_axis,
            status_toast: StatusToast::new(),
            config: None,
            plates: Vec::new(),
            spatial: Default::default(),
            scad: Default::default(),
        }
    }

    fn poll_loader(&mut self) {
        if let Some(result) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.rx = None;
            self.outline = None;
            self.load_ticket = None;
            // The initial camera comes from the path. Keep any orbit, zoom,
            // up-axis or pan adjustments the user made on the boundary.
            match result.map_err(|e| e.to_string()).and_then(|model| model) {
                Ok(mesh) => {
                    self.cover = None;
                    self.mesh = Some(mesh);
                    self.status = ModelLoadingStatus::Ready;
                }
                Err(error) => {
                    self.mesh = None;
                    self.status = ModelLoadingStatus::Error(error);
                }
            }
        } else if let Some(rx) = self.outline.take() {
            use std::sync::mpsc::TryRecvError;
            match rx.try_recv() {
                Ok(edges) => {
                    self.mesh = Some(edges);
                    self.status = ModelLoadingStatus::Refining;
                }
                Err(TryRecvError::Empty) => self.outline = Some(rx),
                Err(TryRecvError::Disconnected) => {}
            }
        }
    }

    pub fn tick(&mut self, ctx: &egui::Context) {
        self.poll_loader();
        if let Some(SavedPreview::Pending(rx)) = &self.cover {
            match rx.try_recv() {
                Ok(image) => {
                    let pixels = egui::ColorImage::from_rgba_premultiplied(
                        [image.width as usize, image.height as usize],
                        &image.premultiplied_rgba,
                    );
                    self.cover = Some(SavedPreview::Ready(ctx.load_texture(
                        "Saved Blender preview",
                        pixels,
                        Default::default(),
                    )));
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.cover = None,
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        if self.rx.is_some() {
            let wait = if self.outline.is_some() { 8 } else { 50 };
            ctx.request_repaint_after(Duration::from_millis(wait));
        }
    }

    pub fn render_ui(&mut self, ui: &mut egui::Ui, palette: &AppPalette, close: &mut bool) {
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            *close = true;
            return;
        }

        let now = crate::ui_ext::feedback_time();

        let bg = crate::hex_to_c32(&palette.colors.canvas);
        let b_low = crate::hex_to_c32(&palette.colors.surface_recessed);

        let show_busy = crate::ui_ext::debounced_busy(
            ui.ctx(),
            ui.scope_id().with("model_loading"),
            matches!(self.status, ModelLoadingStatus::Loading),
            crate::ui_ext::LOADING_SHOW_DELAY_SECS,
        );
        match &self.status {
            ModelLoadingStatus::Loading => {
                self.render_loading(ui, palette, close, bg, b_low, show_busy);
            }
            ModelLoadingStatus::Error(err) => {
                let err_msg = err.clone();
                self.render_error(ui, &err_msg, palette, close, now, bg);
            }
            ModelLoadingStatus::Refining | ModelLoadingStatus::Ready => {
                if self
                    .mesh
                    .as_ref()
                    .is_some_and(|model| model.details.scad.is_some())
                {
                    self.scad
                        .get_or_insert_with(Default::default)
                        .update(ui.ctx(), &mut self.mesh);
                }
                self.render_ready(ui, palette, close, now, bg, b_low);
            }
        }
    }

    fn render_control_buttons(
        ui: &mut egui::Ui,
        palette: &AppPalette,
        enabled: bool,
        auto_rotate: bool,
        wireframe: Option<bool>,
        up_axis: UpAxis,
        reverse: bool,
    ) -> (bool, bool, bool, bool) {
        let toggle = |icon, label: &'static str, selected| {
            let width = crate::ui_ext::equal_button_width(ui, &[label], true);
            clip_ui::buttons::selection_button(Some(icon), label, selected, palette)
                .min_size(Vec2::new(width, crate::ui_ext::CONTROL_HEIGHT))
        };
        let auto_rot_btn = toggle(Icon::Play, "Auto-Rotate", auto_rotate);
        let wire_btn = wireframe.map(|selected| toggle(Icon::Teapot, "Wireframe", selected));

        let axis_label = match up_axis {
            UpAxis::ZUp => "Axis: Z-Up",
            UpAxis::YUp => "Axis: Y-Up",
        };
        let axis_w = crate::ui_ext::equal_button_width(ui, &["Axis: Z-Up", "Axis: Y-Up"], true);
        let axis_btn = clip_ui::buttons::ButtonRole::Secondary
            .button_with_icon(Some(Icon::ArrowUp), axis_label, palette)
            .min_size(Vec2::new(axis_w, crate::ui_ext::CONTROL_HEIGHT));

        let reset_btn = clip_ui::buttons::ButtonRole::Secondary.button_with_icon(
            Some(Icon::RotateCcw),
            "Reset View",
            palette,
        );

        let axis_tooltip =
            "Toggle between Z-Up (standard 3D printing / CAD) and Y-Up (3D graphics convention)";

        let rotate = |ui: &mut egui::Ui| ui.add_enabled(enabled, auto_rot_btn).clicked();
        let wire = |ui: &mut egui::Ui| {
            wire_btn.is_some_and(|button| ui.add_enabled(enabled, button).clicked())
        };
        let axis = |ui: &mut egui::Ui| {
            ui.add_enabled(enabled, axis_btn)
                .on_hover_text(axis_tooltip)
                .clicked()
        };
        let reset = |ui: &mut egui::Ui| ui.add_enabled(enabled, reset_btn).clicked();
        if reverse {
            let reset_clicked = reset(ui);
            let axis_clicked = axis(ui);
            let wire_clicked = wire(ui);
            (rotate(ui), wire_clicked, axis_clicked, reset_clicked)
        } else {
            (rotate(ui), wire(ui), axis(ui), reset(ui))
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Shared toolbar helper keeps loading and ready viewer states aligned without borrowing self"
    )]
    fn render_toolbar(
        ui: &mut egui::Ui,
        palette: &AppPalette,
        b_low: Color32,
        b_med: Color32,
        enabled: bool,
        auto_rotate: bool,
        wireframe: Option<bool>,
        up_axis: UpAxis,
    ) -> (bool, bool, bool, bool) {
        let mut clicked = (false, false, false, false);

        egui::Frame::NONE
            .fill(b_low)
            .stroke(Stroke::new(1.0_f32, b_med))
            .inner_margin(egui::Margin::from(egui::vec2(
                crate::ui_ext::PANEL_INSET,
                crate::ui_ext::CONTROL_GROUP_INSET_Y,
            )))
            .show(ui, |ui| {
                // Keep every viewer action one click away while allowing
                // the controls to wrap on narrower fixed popup sizes.
                ui.horizontal_wrapped(|ui| {
                    clicked = Self::render_control_buttons(
                        ui,
                        palette,
                        enabled,
                        auto_rotate,
                        wireframe,
                        up_axis,
                        false,
                    );
                });
            });

        clicked
    }

    fn render_loading(
        &self,
        ui: &mut egui::Ui,
        palette: &AppPalette,
        close: &mut bool,
        bg: Color32,
        b_low: Color32,
        show_busy: bool,
    ) {
        ui.ctx().request_repaint_after(Duration::from_millis(50));
        let b_med = crate::hex_to_c32(&palette.colors.surface_panel);
        let now = crate::ui_ext::feedback_time();
        egui::Frame::NONE.fill(bg).show(ui, |ui| {
            let controls_in_header = ui.available_width() >= 900.0;
            let mut shell = StudioShell::new(&self.title, Icon::Model3d, palette, close)
                .with_footer_hints("Drag: Orbit • Right/Mid: Pan • Scroll: Zoom • Esc: Close");
            let _ = shell.render_header(ui, |ui| {
                if controls_in_header {
                    let _ = Self::render_control_buttons(
                        ui,
                        palette,
                        false,
                        self.auto_rotate,
                        None,
                        self.up_axis,
                        true,
                    );
                }
            });

            ui.add_space(crate::ui_ext::SPACE_XS);
            if !controls_in_header {
                let _ = Self::render_toolbar(
                    ui,
                    palette,
                    b_low,
                    b_med,
                    false,
                    self.auto_rotate,
                    None,
                    self.up_axis,
                );
                ui.add_space(crate::ui_ext::SPACE_XS);
                ui.separator();
                ui.add_space(crate::ui_ext::SPACE_XS);
            }

            let toast_tuple = self.status_toast.active(now).cloned();
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                shell.render_footer(ui, &toast_tuple, now);

                let available_size = ui.available_size();
                let (rect, _) = ui.allocate_exact_size(available_size, egui::Sense::hover());
                let painter = ui.painter_at(rect);
                painter.rect_filled(
                    rect,
                    CornerRadius::from(crate::ui_ext::PANEL_CORNER_RADIUS),
                    b_low,
                );

                if let Some(SavedPreview::Ready(cover)) = &self.cover {
                    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                        ui.vertical_centered(|ui| {
                            ui.label("Saved preview · Loading 3D model…");
                            saved_preview(ui, cover);
                        });
                    });
                } else if show_busy {
                    let size =
                        egui::vec2(180.0_f32.min(rect.width()), crate::ui_ext::CONTROL_HEIGHT);
                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .max_rect(egui::Rect::from_center_size(rect.center(), size)),
                        |ui| {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label("Loading 3D model…");
                            });
                        },
                    );
                }
            });
        });
    }

    fn external(&self) -> Option<EscapeHatch> {
        let path = self.path.as_deref()?;
        let (label, command, tooltip) = if self
            .mesh
            .as_ref()
            .is_some_and(|m| m.format == ModelFormat::Scad)
            || ModelFormat::from_path(path) == Some(ModelFormat::Scad)
        {
            ("OpenSCAD", "openscad", "Open original script in OpenSCAD")
        } else {
            ("Blender", "blender", "Open 3D model in Blender / FreeCAD")
        };
        Some(EscapeHatch::primary(label, command, tooltip).with_icon(Icon::Model3d))
    }

    fn render_error(
        &mut self,
        ui: &mut egui::Ui,
        err: &str,
        palette: &AppPalette,
        close: &mut bool,
        now: f64,
        bg: Color32,
    ) {
        egui::Frame::NONE.fill(bg).show(ui, |ui| {
            let external = self.external();
            let mut shell = StudioShell::new(&self.title, Icon::Alert, palette, close)
                .with_badge(
                    if self.cover.is_some() {
                        "Saved preview"
                    } else {
                        "Failed to load"
                    }
                    .to_owned(),
                    None,
                )
                .with_footer_hints("Press Esc to close");

            shell.escape_hatches.extend(external);
            let clicked_hatch = shell.render_header(ui, |_ui| {});
            launch_original(
                clicked_hatch.and_then(|index| shell.escape_hatches.get(index)),
                self.path.as_ref(),
                &mut self.status_toast,
                now,
            );

            shell.body_above_footer(ui, self.status_toast.active(now).cloned(), now, |ui| {
                if let Some(SavedPreview::Ready(cover)) = &self.cover {
                    ui.vertical_centered(|ui| {
                        ui.add(
                            egui::Label::new("3D import unavailable · Showing the saved picture")
                                .truncate(),
                        )
                        .on_hover_text(err);
                        saved_preview(ui, cover);
                    });
                    return;
                }
                crate::ui_ext::empty_state(
                    ui,
                    Icon::Alert,
                    "Unable to load 3D model:",
                    Some(err),
                    palette,
                );
            });
        });
    }

    fn render_ready(
        &mut self,
        ui: &mut egui::Ui,
        palette: &AppPalette,
        close: &mut bool,
        now: f64,
        bg: Color32,
        b_low: Color32,
    ) {
        let Some(mesh) = &self.mesh else {
            return;
        };

        // Frame-rate independent auto-rotation
        let dt = ui.input(|i| i.stable_dt).min(0.1);
        if self.auto_rotate {
            self.yaw += 0.9 * dt;
            ui.ctx().request_repaint();
        }

        let summary = mesh.summary();
        let size_x = mesh.size.x;
        let size_y = mesh.size.y;
        let size_z = mesh.size.z;
        let format_badge = mesh.format.badge_label();
        let external = self.external();
        let auto_rotate = self.auto_rotate;
        let wireframe = (!mesh.triangles.is_empty()).then_some(self.wireframe);
        let up_axis = self.up_axis;
        let b_med = crate::hex_to_c32(&palette.colors.surface_panel);
        let accent = crate::hex_to_c32(&palette.harmonies.base);

        egui::Frame::NONE.fill(bg).show(ui, |ui| {
            let controls_in_header = ui.available_width() >= 900.0;
            let info_badge = format!(
                "{} • {} • {:.1}×{:.1}×{:.1} {}",
                format_badge,
                summary,
                size_x,
                size_y,
                size_z,
                mesh.format.units()
            );

            let mut shell = StudioShell::new(&self.title, Icon::Model3d, palette, close)
                .with_badge(info_badge, None)
                .with_footer_hints("Drag: Orbit • Right/Mid: Pan • Scroll: Zoom • Esc: Close")
                .with_footer_readout(format!(
                    "Pitch {:.1}° • Yaw {:.1}° • Zoom {:.1}×",
                    self.pitch.to_degrees(),
                    self.yaw.to_degrees(),
                    self.zoom
                ));

            let mut header_clicked = (false, false, false, false);
            shell.escape_hatches.extend(external);
            let clicked_hatch = shell.render_header(ui, |ui| {
                if controls_in_header {
                    header_clicked = Self::render_control_buttons(
                        ui,
                        palette,
                        true,
                        auto_rotate,
                        wireframe,
                        up_axis,
                        true,
                    );
                }
            });
            launch_original(
                clicked_hatch.and_then(|index| shell.escape_hatches.get(index)),
                self.path.as_ref(),
                &mut self.status_toast,
                now,
            );

            let (rot, wire, axis_clicked, reset) = if controls_in_header {
                header_clicked
            } else {
                ui.add_space(crate::ui_ext::SPACE_XS);
                Self::render_toolbar(
                    ui,
                    palette,
                    b_low,
                    b_med,
                    true,
                    auto_rotate,
                    wireframe,
                    up_axis,
                )
            };

            if axis_clicked {
                self.up_axis = match self.up_axis {
                    UpAxis::ZUp => UpAxis::YUp,
                    UpAxis::YUp => UpAxis::ZUp,
                };
                self.status_toast.set(
                    match self.up_axis {
                        UpAxis::ZUp => "Orientation set to Z-Up (CAD / 3D printing)",
                        UpAxis::YUp => "Orientation set to Y-Up (3D Graphics)",
                    },
                    now,
                );
            }

            self.auto_rotate ^= rot;
            self.wireframe ^= wire;
            if reset {
                self.pitch = 0.4;
                self.yaw = 0.6;
                self.zoom = 1.0;
                self.pan_offset = Vec2::ZERO;
            }

            ui.add_space(crate::ui_ext::SPACE_XS);
            if !controls_in_header {
                ui.separator();
                ui.add_space(crate::ui_ext::SPACE_XS);
            }

            if let Some((controls, script)) = self.scad.as_mut().zip(mesh.details.scad.as_deref()) {
                controls.show(ui, script, &mesh.details.scad_libraries);
            }
            self.spatial.show(ui, mesh);
            source_details(ui, mesh, &mut self.plates);
            let toast_tuple = self.status_toast.active(now).cloned();
            // Place the footer first in a bottom-up region. Its actual wrapped height is
            // reserved before allocating the canvas, so narrow hosts do not clip it and
            // wide hosts keep the extra height for the model.
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                shell.render_footer(ui, &toast_tuple, now);

                // Interactive 3D Canvas
                let available_size = ui.available_size();
                let (canvas_rect, response) =
                    ui.allocate_exact_size(available_size, egui::Sense::click_and_drag());
                let painter = ui.painter_at(canvas_rect);

                // Background dark canvas
                painter.rect_filled(
                    canvas_rect,
                    CornerRadius::from(crate::ui_ext::PANEL_CORNER_RADIUS),
                    b_low,
                );

                if let Some(error) = &mesh.details.scad_error {
                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .max_rect(canvas_rect.shrink(12.))
                            .layout(egui::Layout::top_down(egui::Align::Min)),
                        |ui| {
                            ui.heading("Source preview");
                            egui::ScrollArea::vertical()
                                .min_scrolled_height(0.)
                                .show(ui, |ui| {
                                    ui.label(error);
                                });
                        },
                    );
                    return;
                }
                if orbit_input(
                    &response,
                    &mut self.yaw,
                    &mut self.pitch,
                    &mut self.pan_offset,
                    &mut self.zoom,
                ) {
                    self.auto_rotate = false;
                }
                View {
                    rect: canvas_rect,
                    pan: self.pan_offset,
                    zoom: self.zoom,
                    yaw: self.yaw,
                    pitch: self.pitch,
                    wireframe: self.wireframe,
                    axis: self.up_axis,
                    accent,
                }
                .paint(
                    mesh,
                    &painter,
                    self.config.as_ref(),
                    Some((&self.spatial, response.dragged() || self.auto_rotate)),
                );
            });
        });
    }
}

fn launch_original(
    clicked: Option<&EscapeHatch>,
    path: Option<&PathBuf>,
    toast: &mut StatusToast,
    now: f64,
) {
    if let (Some(editor), Some(path)) = (clicked, path) {
        EscapeHatchLauncher::launch("3D Model Viewer", &editor.command, path, toast, now);
    }
}

fn saved_preview(ui: &mut egui::Ui, texture: &egui::TextureHandle) {
    let rect = ui
        .available_rect_before_wrap()
        .shrink(crate::ui_ext::SPACE_XS);
    if rect.is_positive() {
        let [width, height] = texture.resolution();
        let fit = crate::page_view::fitted_page_rect(rect, (width as u32, height as u32));
        ui.put(
            fit,
            egui::Image::from_texture(texture)
                .fit_to_exact_size(fit.size())
                .alt_text("Saved Blender preview"),
        );
    }
}

fn source_details(ui: &mut egui::Ui, mesh: &Model3d, plates: &mut Vec<egui::TextureHandle>) {
    if mesh.details.properties.is_empty() && mesh.details.plates.is_empty() {
        return;
    }
    egui::CollapsingHeader::new(format!("{} details", mesh.format.badge_label())).show(ui, |ui| {
        egui::ScrollArea::vertical()
            .max_height((ui.available_height() * 0.4).max(0.))
            .min_scrolled_height(0.)
            .show(ui, |ui| {
                if plates.is_empty() {
                    for plate in &mesh.details.plates {
                        let image = egui::ColorImage::from_rgba_premultiplied(
                            [plate.width as _, plate.height as _],
                            &plate.premultiplied_rgba,
                        );
                        plates.push(ui.ctx().load_texture(
                            "Slicer plate",
                            image,
                            Default::default(),
                        ));
                    }
                }
                if !plates.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        for plate in plates.iter() {
                            ui.add(egui::Image::from_texture(plate).max_width(164.));
                        }
                    });
                }
                for (key, value) in &mesh.details.properties {
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(key);
                        ui.label(value);
                    });
                }
            });
    });
}

impl Drop for Model3dViewerState {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
        if let Some(ticket) = &self.load_ticket {
            ticket.cancel();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paint_model(
        ctx: &egui::Context,
        viewer: &mut Model3dViewerState,
        input: egui::RawInput,
    ) -> egui::FullOutput {
        let palette = AppPalette::default();
        clip_ui::test_support::run_ui(ctx, input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let mut close = false;
                viewer.render_ui(ui, &palette, &mut close);
            });
        })
    }

    #[test]
    fn blend_cover_fits_while_loading_and_after_an_unsupported_scene() {
        let ctx = egui::Context::default();
        crate::ui_ext::configure_workbench_style(&ctx);
        let mut viewer = Model3dViewerState::new(Some("sample.BLEND".into()), None);
        assert_eq!(viewer.up_axis, UpAxis::ZUp);
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        viewer.cover = Some(SavedPreview::Pending(rx));
        tx.send(little_clip_core::ImageThumbnail {
            width: 80,
            height: 40,
            premultiplied_rgba: vec![255; 80 * 40 * 4],
        })
        .unwrap();
        drop(tx);
        let mut previous = None;
        for (state, width) in [
            (ModelLoadingStatus::Loading, 460.),
            (ModelLoadingStatus::Error("No mesh".into()), 1000.),
        ] {
            viewer.status = state;
            let host = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 500.));
            viewer.tick(&ctx);
            let frame = paint_model(
                &ctx,
                &mut viewer,
                egui::RawInput {
                    screen_rect: Some(host),
                    ..Default::default()
                },
            );
            let Some(SavedPreview::Ready(image)) = &viewer.cover else {
                panic!("no saved picture")
            };
            assert_eq!(*previous.get_or_insert(image.id()), image.id());
            let picture = ctx
                .tessellate(frame.shapes, frame.pixels_per_point)
                .into_iter()
                .find_map(|shape| match shape.primitive {
                    egui::epaint::Primitive::Mesh(mesh) if mesh.texture_id == image.id() => {
                        Some(mesh.calc_bounds())
                    }
                    _ => None,
                })
                .expect("painted saved preview");
            assert!(host.contains_rect(picture));
            assert!(picture.width() > 100. && (picture.aspect_ratio() - 2.).abs() < 0.03);
        }
    }

    pub(super) fn inline_test_mesh() -> Arc<Model3d> {
        let triangle = little_clip_core::presentation::model3d::Triangle::new(
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(-0.5, -0.5, 0.0),
            Vec3::new(0.5, -0.5, 0.0),
            Vec3::new(0.0, 0.5, 0.0),
        );
        Arc::new(Model3d {
            name: "inline-shape.obj".to_owned(),
            format: ModelFormat::Obj,
            details: Default::default(),
            triangles: vec![triangle; INLINE_MODEL3D_TRIANGLE_BUDGET * 3],
            thumbnail_triangles: vec![triangle],
            min_bounds: Vec3::new(-0.5, -0.5, 0.0),
            max_bounds: Vec3::new(0.5, 0.5, 0.0),
            center: Vec3::ZERO,
            size: Vec3::new(1.0, 1.0, 0.0),
            max_dimension: 1.0,
        })
    }

    fn render_inline_pair(
        ctx: &egui::Context,
        first: &mut InlineModel3dPreview,
        second: &mut InlineModel3dPreview,
        events: Vec<egui::Event>,
        time: f64,
    ) -> (egui::FullOutput, [egui::Rect; 2]) {
        let palette = AppPalette::default();
        let mut rects = [egui::Rect::NOTHING; 2];
        let output = clip_ui::test_support::run_frame(
            ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    Pos2::ZERO,
                    Vec2::new(500.0, 240.0),
                )),
                events,
                time: Some(time),
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            rects[0] = first.show(ui, &palette).rect;
                            rects[1] = second.show(ui, &palette).rect;
                        });
                    })
                });
            },
        );
        (output, rects)
    }

    #[test]
    fn inline_model3d_previews_share_mesh_with_independent_camera_and_bounded_paint() {
        let mesh = inline_test_mesh();
        let mut first = InlineModel3dPreview::new(Arc::clone(&mesh), Vec2::new(180.0, 140.0));
        let mut second = InlineModel3dPreview::new(Arc::clone(&mesh), Vec2::new(180.0, 140.0));
        assert!(Arc::ptr_eq(&first.mesh, &second.mesh));
        assert_ne!(first.id, second.id);

        let ctx = egui::Context::default();
        let initial_yaw = second.yaw;
        second.yaw = std::f32::consts::PI;
        let (initial, rects) = render_inline_pair(&ctx, &mut first, &mut second, Vec::new(), 0.0);
        let mesh_shapes: Vec<_> = initial
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::epaint::Shape::Mesh(mesh) => Some((shape.clip_rect, mesh)),
                _ => None,
            })
            .collect();
        assert_eq!(mesh_shapes.len(), 2, "each visible host paints its mesh");
        assert!(mesh_shapes.iter().all(|(_, m)| !m.vertices.is_empty()));
        second.yaw = initial_yaw;
        for (clip_rect, mesh_shape) in mesh_shapes {
            assert!(rects.iter().any(|host| {
                clip_rect.intersects(*host)
                    && clip_rect.min.x >= host.min.x
                    && clip_rect.max.x <= host.max.x
                    && clip_rect.min.y >= host.min.y
                    && clip_rect.max.y <= host.max.y
            }));
            assert!(
                mesh_shape.vertices.len() <= INLINE_MODEL3D_TRIANGLE_BUDGET * 3,
                "preview mesh paint must respect its triangle budget"
            );
        }

        let start = rects[0].center();
        let yaw = first.yaw;
        let pitch = first.pitch;
        render_inline_pair(
            &ctx,
            &mut first,
            &mut second,
            vec![
                egui::Event::PointerMoved(start),
                egui::Event::PointerButton {
                    pos: start,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            0.1,
        );
        render_inline_pair(
            &ctx,
            &mut first,
            &mut second,
            vec![egui::Event::PointerMoved(start + Vec2::new(20.0, 10.0))],
            0.2,
        );
        render_inline_pair(
            &ctx,
            &mut first,
            &mut second,
            vec![egui::Event::PointerButton {
                pos: start + Vec2::new(20.0, 10.0),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            0.3,
        );
        assert_ne!((first.yaw, first.pitch), (yaw, pitch));
        assert_eq!((second.yaw, second.pitch), (0.6, 0.4));

        let zoom_before = first.zoom;
        render_inline_pair(
            &ctx,
            &mut first,
            &mut second,
            vec![
                egui::Event::PointerMoved(rects[0].center()),
                clip_ui::test_support::scroll(Vec2::new(0.0, 80.0)),
            ],
            0.4,
        );
        assert!(first.zoom > zoom_before);
        assert_eq!(second.zoom, 1.0);
    }

    fn test_mesh() -> Model3d {
        Model3d {
            name: "shape.obj".to_owned(),
            format: ModelFormat::Obj,
            details: Default::default(),
            triangles: vec![],
            thumbnail_triangles: vec![],
            min_bounds: Vec3::ZERO,
            max_bounds: Vec3::ZERO,
            center: Vec3::ZERO,
            size: Vec3::ZERO,
            max_dimension: 1.0,
        }
    }

    #[test]
    fn independent_model_views_share_mesh_and_keep_camera_state_separate() {
        let source = Arc::new(test_mesh());
        let mut first = Model3dViewerState::from_shared_model(Arc::clone(&source), None);
        let second = Model3dViewerState::from_shared_model(Arc::clone(&source), None);

        assert!(Arc::ptr_eq(
            first.mesh.as_ref().unwrap(),
            second.mesh.as_ref().unwrap()
        ));
        assert!(Arc::ptr_eq(first.mesh.as_ref().unwrap(), &source));
        first.pitch = 1.1;
        first.yaw = -0.3;
        first.zoom = 2.0;
        first.pan_offset = Vec2::new(12.0, -8.0);
        first.wireframe = true;

        assert_eq!(second.pitch, 0.4);
        assert_eq!(second.yaw, 0.6);
        assert_eq!(second.zoom, 1.0);
        assert_eq!(second.pan_offset, Vec2::ZERO);
        assert!(!second.wireframe);
    }

    #[test]
    fn inline_model_source_seeds_independent_full_studios_without_loading_again() {
        let source = Arc::new(test_mesh());
        let inline = InlineModel3dPreview::new(Arc::clone(&source), Vec2::new(180.0, 140.0));
        let mut first = Model3dViewerState::from_shared_model(Arc::clone(&source), None);
        let second = Model3dViewerState::from_shared_model(Arc::clone(&source), None);

        assert!(Arc::ptr_eq(&inline.mesh, &source));
        assert!(Arc::ptr_eq(first.mesh.as_ref().unwrap(), &source));
        assert!(Arc::ptr_eq(second.mesh.as_ref().unwrap(), &source));
        assert_eq!(first.status, ModelLoadingStatus::Ready);
        assert!(first.rx.is_none() && first.load_ticket.is_none());
        assert!(second.rx.is_none() && second.load_ticket.is_none());

        first.pitch = 1.0;
        first.yaw = -0.5;
        first.zoom = 3.0;
        first.wireframe = true;
        assert_eq!(second.pitch, 0.4);
        assert_eq!(second.yaw, 0.6);
        assert_eq!(second.zoom, 1.0);
        assert!(!second.wireframe);
        assert_eq!((inline.pitch, inline.yaw, inline.zoom), (0.4, 0.6, 1.0));
    }

    #[test]
    fn deferred_model_parse_checks_the_original_source_before_opening() {
        let source = tempfile::tempdir().unwrap();
        let viewer = Model3dViewerState::from_file_checked(
            source.path().join("missing.obj"),
            crate::file_source::ReadCheck::new(|_| Err("source context expired".into())),
        );
        crate::file_source::read_check_tests::assert_deferred_rejected(viewer.rx.as_ref().unwrap());
    }

    #[test]
    fn file_and_byte_loaders_keep_distinct_source_identity() {
        let temp_dir = tempfile::tempdir().unwrap();
        let path = temp_dir.path().join("cached_shape.stl");
        let bytes = br#"solid test_cache
  facet normal 0 0 1
    outer loop
      vertex 0 0 0
      vertex 1 0 0
      vertex 0 1 0
    endloop
  endfacet
endsolid test_cache
"#;
        std::fs::write(&path, bytes).unwrap();
        let viewer = Model3dViewerState::from_file(path);
        let loaded = viewer
            .rx
            .as_ref()
            .unwrap()
            .recv_timeout(Duration::from_secs(5))
            .expect("file loader should finish")
            .expect("worker should not panic")
            .expect("valid STL should load");
        let from_bytes =
            Arc::new(Model3d::load_bytes(bytes, "stl", "cached_shape".to_owned()).unwrap());
        assert_eq!(loaded.name, "cached_shape");
        assert!(!Arc::ptr_eq(&loaded, &from_bytes));
    }

    fn render_text_at_width(
        viewer: &mut Model3dViewerState,
        width: f32,
    ) -> Vec<(String, egui::Rect, bool, egui::Rect)> {
        render_text_at_size(viewer, width, 720.0)
    }

    fn render_text_at_size(
        viewer: &mut Model3dViewerState,
        width: f32,
        height: f32,
    ) -> Vec<(String, egui::Rect, bool, egui::Rect)> {
        let ctx = egui::Context::default();
        crate::ui_ext::configure_workbench_style(&ctx);
        let host = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, height));
        let mut frame = |time| {
            paint_model(
                &ctx,
                viewer,
                egui::RawInput {
                    screen_rect: Some(host),
                    time: Some(time),
                    ..Default::default()
                },
            )
        };
        let first = frame(0.0);
        assert!(!first.shapes.iter().any(|shape| matches!(&shape.shape, egui::epaint::Shape::Text(t) if t.galley.text().contains("Loading 3D model…"))));
        let output = frame(0.3);
        output
            .shapes
            .iter()
            .filter_map(|clipped| {
                let egui::epaint::Shape::Text(text) = &clipped.shape else {
                    return None;
                };
                let bounds = text.galley.rect.translate(text.pos.to_vec2());
                Some((
                    text.galley.job.text.clone(),
                    bounds,
                    text.galley.elided,
                    clipped.clip_rect,
                ))
            })
            .collect()
    }

    #[test]
    fn spatial_sources_present_their_own_controls_in_the_orbit_view() {
        for (name, expected) in [
            ("survey.las", "Classification"),
            ("survey.laz", "Intensity"),
            ("atrium.e57", "All scans"),
            ("colmap/images.txt", "All cameras"),
            ("walk.bvh", "Play"),
            ("arm.urdf", "Reset joints"),
            ("lab.sdf", "Collision"),
        ] {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../little-clip-core/tests/fixtures/models")
                .join(name);
            let model = Model3d::load_file(&path).unwrap();
            let mut viewer = Model3dViewerState::from_model(model, None);
            assert!(!viewer.auto_rotate);
            let output = render_text_at_width(&mut viewer, 1024.);
            assert!(
                output.iter().any(|(s, _, _, _)| s.contains(expected)),
                "{name} missing {expected}"
            );
        }
    }

    fn render_interaction_frame(
        ctx: &egui::Context,
        viewer: &mut Model3dViewerState,
        time: f64,
        events: Vec<egui::Event>,
    ) -> egui::Rect {
        let palette = AppPalette::default();
        let canvas_fill = crate::hex_to_c32(&palette.colors.surface_recessed);
        let output = paint_model(
            ctx,
            viewer,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900.0, 700.0),
                )),
                time: Some(time),
                events,
                ..Default::default()
            },
        );
        output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::epaint::Shape::Rect(rect) if rect.fill == canvas_fill => Some(rect.rect),
                _ => None,
            })
            .max_by(|left, right| left.area().total_cmp(&right.area()))
            .expect("ready viewer should paint its canvas")
    }

    fn pointer_button_event(pos: Pos2, button: egui::PointerButton, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn test_triangle_sample_step_preserves_full_density() {
        let budget = 120_000;
        // Normal models (including complex 30k-100k triangle meshes like the Utah teapot)
        // should never drop triangles or create checkerboard holes.
        assert_eq!(triangle_sample_step(0, budget), 1);
        assert_eq!(triangle_sample_step(1_000, budget), 1);
        assert_eq!(triangle_sample_step(15_000, budget), 1);
        assert_eq!(triangle_sample_step(30_000, budget), 1);
        assert_eq!(triangle_sample_step(60_000, budget), 1);
        assert_eq!(triangle_sample_step(120_000, budget), 1);

        // Safety fallback only kicks in for extreme multi-hundred-thousand facet scans
        assert_eq!(triangle_sample_step(240_000, budget), 2);
    }

    #[test]
    fn test_up_axis_defaults_and_toggle() {
        let stl_model = Model3d {
            name: "test.stl".to_string(),
            format: ModelFormat::Stl,
            details: Default::default(),
            triangles: vec![],
            thumbnail_triangles: vec![],
            min_bounds: Vec3::ZERO,
            max_bounds: Vec3::ZERO,
            center: Vec3::ZERO,
            size: Vec3::ZERO,
            max_dimension: 1.0,
        };
        let obj_model = Model3d {
            name: "test.obj".to_string(),
            format: ModelFormat::Obj,
            details: Default::default(),
            triangles: vec![],
            thumbnail_triangles: vec![],
            min_bounds: Vec3::ZERO,
            max_bounds: Vec3::ZERO,
            center: Vec3::ZERO,
            size: Vec3::ZERO,
            max_dimension: 1.0,
        };

        let stl_viewer = Model3dViewerState::from_model(stl_model, None);
        assert_eq!(stl_viewer.up_axis, UpAxis::ZUp);

        let obj_viewer = Model3dViewerState::from_model(obj_model, None);
        assert_eq!(obj_viewer.up_axis, UpAxis::YUp);
    }

    #[test]
    fn interactive_step_refinement_keeps_the_camera_and_retires_stale_edges() {
        let mut viewer = Model3dViewerState::new(Some("plate.stp".into()), None);
        let connect = |viewer: &mut Model3dViewerState| {
            let (ed, outlines) = std::sync::mpsc::channel();
            let (tx, surfaces) = std::sync::mpsc::channel();
            viewer.rx = Some(surfaces);
            viewer.outline = Some(outlines);
            (ed, tx)
        };
        let (ed, tx) = connect(&mut viewer);
        let mut outline = test_mesh();
        outline.format = ModelFormat::Step;
        outline.details.marks.push(little_clip_core::model3d::Mark {
            start: Vec3::ZERO,
            end: Some(Vec3::new(1., 0., 0.)),
            color: None,
        });
        let outline = Arc::new(outline);
        ed.send(Arc::clone(&outline)).unwrap();
        viewer.poll_loader();
        assert_eq!(viewer.status, ModelLoadingStatus::Refining);
        assert!(viewer.mesh.as_ref().unwrap().is_step_outline());
        assert!(viewer.rx.is_some());
        viewer.yaw = 0.9;
        viewer.zoom = 2.5;
        viewer.pan_offset = Vec2::new(7., 21.);
        viewer.up_axis = UpAxis::YUp;
        let surface = Arc::new(Model3d {
            format: ModelFormat::Step,
            ..test_mesh()
        });
        tx.send(Ok(Ok(surface.clone()))).unwrap();
        viewer.poll_loader();
        assert_eq!(viewer.status, ModelLoadingStatus::Ready);
        assert!(Arc::ptr_eq(viewer.mesh.as_ref().unwrap(), &surface));
        assert_eq!((viewer.yaw, viewer.zoom), (0.9, 2.5));
        assert_eq!(viewer.pan_offset, Vec2::new(7., 21.));
        assert_eq!(viewer.up_axis, UpAxis::YUp);
        assert!(viewer.outline.is_none() && viewer.rx.is_none());

        let (ed, tx) = connect(&mut viewer);
        ed.send(outline).unwrap();
        tx.send(Ok(Err("stale source".into()))).unwrap();
        viewer.poll_loader();
        viewer.poll_loader();
        assert!(matches!(viewer.status, ModelLoadingStatus::Error(_)));
        assert!(viewer.mesh.is_none());
    }

    #[test]
    fn dropping_file_load_viewer_cancels_queued_parse_publication() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let jobs = little_clip_core::BackgroundJobs::new(1, 1);
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let (_blocker_ticket, blocker_result) = jobs.submit(Duration::MAX, move || {
            started_tx.send(()).unwrap();
            release_rx.recv().unwrap();
        });
        started_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("worker should reach blocker");

        let parse_ran = std::sync::Arc::new(AtomicBool::new(false));
        let parse_ran_worker = std::sync::Arc::clone(&parse_ran);
        let (ticket, rx) = jobs.submit(Duration::MAX, move || {
            parse_ran_worker.store(true, Ordering::SeqCst);
            Ok(Arc::new(test_mesh()))
        });
        let mut viewer = Model3dViewerState::from_model(test_mesh(), None);
        viewer.status = ModelLoadingStatus::Loading;
        viewer.rx = Some(rx);
        viewer.load_ticket = Some(ticket);

        drop(viewer);
        release_tx.send(()).unwrap();
        assert_eq!(
            blocker_result
                .recv_timeout(Duration::from_secs(2))
                .expect("blocker should finish"),
            Ok(())
        );

        // A following accepted job completes only after the canceled parse has
        // been dequeued, making the non-execution assertion deterministic.
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        loop {
            let (_ticket, result) = jobs.submit(Duration::MAX, || ());
            match result.recv_timeout(Duration::from_millis(10)) {
                Ok(Ok(())) => break,
                Ok(Err(little_clip_core::JobError::QueueFull))
                | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    assert!(
                        std::time::Instant::now() < deadline,
                        "executor did not admit the follow-up job"
                    );
                }
                result => panic!("unexpected follow-up job result: {result:?}"),
            }
        }
        assert!(!parse_ran.load(Ordering::SeqCst));
    }

    #[test]
    fn dropping_file_load_viewer_drops_running_parse_result() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let jobs = little_clip_core::BackgroundJobs::new(1, 1);
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let parse_finished = std::sync::Arc::new(AtomicBool::new(false));
        let parse_finished_worker = std::sync::Arc::clone(&parse_finished);
        let (ticket, rx) = jobs.submit(Duration::MAX, move || {
            started_tx.send(()).unwrap();
            release_rx.recv().unwrap();
            let parsed = Arc::new(test_mesh());
            parse_finished_worker.store(true, Ordering::Release);
            Ok(parsed)
        });
        started_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("parse worker should be running before viewer drop");

        let mut viewer = Model3dViewerState::from_model(test_mesh(), None);
        viewer.status = ModelLoadingStatus::Loading;
        viewer.rx = Some(rx);
        viewer.load_ticket = Some(ticket);
        drop(viewer);

        release_tx
            .send(())
            .expect("running parse should be waiting for release");
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        loop {
            if parse_finished.load(Ordering::Acquire) {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "running parse did not finish after viewer drop"
            );
            std::thread::sleep(Duration::from_millis(2));
        }

        // A sentinel accepted after the parse proves its successful result
        // returned through the executor after the only receiver was dropped.
        let (_sentinel_ticket, sentinel_rx) = jobs.submit(Duration::MAX, || ());
        sentinel_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("executor should finish parse and sentinel")
            .expect("sentinel should run");
    }

    #[test]
    fn primary_drag_orbits_and_disables_auto_rotation() {
        let ctx = egui::Context::default();
        crate::ui_ext::configure_workbench_style(&ctx);
        let mut viewer = Model3dViewerState::from_model(test_mesh(), None);
        let canvas = render_interaction_frame(&ctx, &mut viewer, 0.0, Vec::new());
        let start = canvas.center();
        let end = start + Vec2::new(32.0, 20.0);

        render_interaction_frame(
            &ctx,
            &mut viewer,
            0.01,
            vec![
                egui::Event::PointerMoved(start),
                pointer_button_event(start, egui::PointerButton::Primary, true),
            ],
        );
        let yaw_before_drag = viewer.yaw;
        render_interaction_frame(
            &ctx,
            &mut viewer,
            0.02,
            vec![egui::Event::PointerMoved(end)],
        );
        render_interaction_frame(
            &ctx,
            &mut viewer,
            0.03,
            vec![pointer_button_event(
                end,
                egui::PointerButton::Primary,
                false,
            )],
        );

        assert!((viewer.pitch - 0.6).abs() < 0.02, "pitch={}", viewer.pitch);
        assert!(viewer.yaw > yaw_before_drag + 0.25, "yaw={}", viewer.yaw);
        assert!(
            !viewer.auto_rotate,
            "primary drag should pause auto-rotation"
        );
        let yaw_after_drag = viewer.yaw;
        render_interaction_frame(&ctx, &mut viewer, 0.04, Vec::new());
        assert_eq!(viewer.yaw, yaw_after_drag, "auto-rotation remains paused");
    }

    #[test]
    fn secondary_and_middle_drags_pan_without_orbiting() {
        for button in [egui::PointerButton::Secondary, egui::PointerButton::Middle] {
            let ctx = egui::Context::default();
            crate::ui_ext::configure_workbench_style(&ctx);
            let mut viewer = Model3dViewerState::from_model(test_mesh(), None);
            viewer.auto_rotate = false;
            let canvas = render_interaction_frame(&ctx, &mut viewer, 0.0, Vec::new());
            let start = canvas.center();
            let end = start + Vec2::new(24.0, -13.0);

            render_interaction_frame(
                &ctx,
                &mut viewer,
                0.01,
                vec![
                    egui::Event::PointerMoved(start),
                    pointer_button_event(start, button, true),
                ],
            );
            render_interaction_frame(
                &ctx,
                &mut viewer,
                0.02,
                vec![egui::Event::PointerMoved(end)],
            );
            render_interaction_frame(
                &ctx,
                &mut viewer,
                0.03,
                vec![pointer_button_event(end, button, false)],
            );

            assert_eq!(viewer.pan_offset, Vec2::new(24.0, -13.0), "{button:?}");
            assert_eq!(viewer.yaw, 0.6, "{button:?} drag must not orbit yaw");
            assert_eq!(viewer.pitch, 0.4, "{button:?} drag must not orbit pitch");
        }
    }

    #[test]
    fn hovered_scroll_zoom_clamps_to_documented_limits() {
        let ctx = egui::Context::default();
        crate::ui_ext::configure_workbench_style(&ctx);
        let mut viewer = Model3dViewerState::from_model(test_mesh(), None);
        viewer.auto_rotate = false;
        let canvas = render_interaction_frame(&ctx, &mut viewer, 0.0, Vec::new());
        let canvas_pointer = canvas.center();

        for index in 0..32 {
            render_interaction_frame(
                &ctx,
                &mut viewer,
                (index + 1) as f64 * 0.01,
                vec![
                    egui::Event::PointerMoved(canvas_pointer),
                    clip_ui::test_support::scroll(Vec2::new(0.0, 20.0)),
                ],
            );
        }
        assert_eq!(viewer.zoom, 20.0, "scroll-in should clamp at 20×");

        for index in 0..48 {
            render_interaction_frame(
                &ctx,
                &mut viewer,
                0.33 + index as f64 * 0.01,
                vec![
                    egui::Event::PointerMoved(canvas_pointer),
                    clip_ui::test_support::scroll(Vec2::new(0.0, -20.0)),
                ],
            );
        }
        assert_eq!(viewer.zoom, 0.1, "scroll-out should clamp at 0.1×");
    }

    #[test]
    fn toolbar_loading_and_error_copy_fit_compact_and_wide_hosts() {
        for (size_name, width) in [("compact", 420.0), ("wide", 1400.0)] {
            let mut marks = Model3dViewerState::from_model(test_mesh(), None);
            assert!(
                !render_text_at_width(&mut marks, width)
                    .iter()
                    .any(|(text, ..)| text.contains("Wireframe") || text.contains("Blender"))
            );
            let mut ready = Model3dViewerState::from_shared_model(inline_test_mesh(), None);
            let toolbar_text = render_text_at_width(&mut ready, width);
            for required in ["Auto-Rotate", "Wireframe", "Axis: Y-Up", "Reset View"] {
                let (text, bounds, elided, _) = toolbar_text
                    .iter()
                    .find(|(text, _, _, _)| text.contains(required))
                    .unwrap_or_else(|| panic!("{required:?} missing at {size_name} width {width}"));
                assert!(!elided, "{required:?} elided at {size_name} width {width}");
                assert!(
                    egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 720.0))
                        .contains_rect(*bounds),
                    "{required:?} ({text:?}) outside host at {size_name} width {width}: {bounds:?}"
                );
            }

            let mut loading = Model3dViewerState::from_model(test_mesh(), None);
            loading.status = ModelLoadingStatus::Loading;
            let loading_text = render_text_at_width(&mut loading, width);
            let (_, loading_bounds, loading_elided, _) = loading_text
                .iter()
                .find(|(text, _, _, _)| text.contains("Loading 3D model…"))
                .unwrap_or_else(|| panic!("loading copy missing at {size_name} width {width}"));
            assert!(
                !loading_elided,
                "loading copy elided at {size_name} width {width}"
            );
            assert!(
                egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 720.0))
                    .contains_rect(*loading_bounds),
                "loading copy outside host at {size_name} width {width}: {loading_bounds:?}"
            );

            let mut error = Model3dViewerState::from_model(test_mesh(), None);
            error.status = ModelLoadingStatus::Error(
                "Unsupported geometry format in this model file".to_owned(),
            );
            let error_text = render_text_at_width(&mut error, width);
            for required in ["Unable to load 3D model:", "Unsupported geometry format"] {
                let (_, bounds, elided, _) = error_text
                    .iter()
                    .find(|(text, _, _, _)| text.contains(required))
                    .unwrap_or_else(|| panic!("{required:?} missing at {size_name} width {width}"));
                assert!(!elided, "{required:?} elided at {size_name} width {width}");
                assert!(
                    egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 720.0))
                        .contains_rect(*bounds),
                    "{required:?} outside host at {size_name} width {width}: {bounds:?}"
                );
            }
        }
    }

    #[test]
    fn error_footer_shows_launch_failure_inside_compact_and_wide_hosts() {
        for (width, height) in [(588.0, 331.0), (736.0, 414.0)] {
            let mut viewer = Model3dViewerState::from_model(test_mesh(), None);
            viewer.status = ModelLoadingStatus::Error("Unsupported geometry".to_owned());
            viewer.status_toast.set(
                crate::ui_ext::StatusMessage::error("Blender launch failed"),
                crate::ui_ext::feedback_time(),
            );
            let text = render_text_at_size(&mut viewer, width, height);
            let host = egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(width, height));
            for required in [
                "Press Esc to close",
                "Blender launch failed",
                "Unable to load 3D model:",
            ] {
                let (_, bounds, elided, clip) = text
                    .iter()
                    .find(|(text, _, _, _)| text.contains(required))
                    .unwrap_or_else(|| panic!("missing {required:?} at {width}x{height}"));
                assert!(!elided, "elided {required:?}");
                assert!(
                    host.contains_rect(*bounds),
                    "{required:?} outside host: {bounds:?}"
                );
                assert!(
                    clip.contains_rect(*bounds),
                    "clipped {required:?}: {bounds:?}"
                );
            }
        }
    }

    #[test]
    fn ready_footer_fits_short_compact_and_wide_hosts() {
        let hint = "Drag: Orbit • Right/Mid: Pan • Scroll: Zoom • Esc: Close";
        for (size_name, width, height) in [("compact", 588.0, 331.0), ("wide", 736.0, 414.0)] {
            let mut ready = Model3dViewerState::from_model(test_mesh(), None);
            let texts = render_text_at_size(&mut ready, width, height);
            for required in [
                "Drag: Orbit",
                "Right/Mid: Pan",
                "Scroll: Zoom",
                "Esc: Close",
            ] {
                let (text, bounds, elided, clip_rect) = texts
                    .iter()
                    .find(|(text, _, _, _)| text.contains(required))
                    .unwrap_or_else(|| panic!("{required:?} missing at {size_name}"));
                assert!(!elided, "{required:?} elided at {size_name}: {text:?}");
                assert!(
                    egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, height))
                        .contains_rect(*bounds),
                    "{required:?} outside {size_name} host: {bounds:?}"
                );
                assert!(
                    clip_rect.contains_rect(*bounds),
                    "{required:?} clipped at {size_name}: bounds={bounds:?}, clip={clip_rect:?}"
                );
            }

            assert_eq!(
                hint,
                texts
                    .iter()
                    .find(|(text, _, _, _)| text == hint)
                    .map(|(text, _, _, _)| text.as_str())
                    .unwrap_or_else(|| panic!("complete hint missing at {size_name}"))
            );
            for required in ["Pitch", "Yaw", "Zoom"] {
                let (text, bounds, elided, clip_rect) = texts
                    .iter()
                    .find(|(text, _, _, _)| text.contains(required))
                    .unwrap_or_else(|| panic!("{required:?} readout missing at {size_name}"));
                assert!(
                    !elided,
                    "{required:?} readout elided at {size_name}: {text:?}"
                );
                assert!(
                    egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, height))
                        .contains_rect(*bounds),
                    "{required:?} readout outside {size_name} host: {bounds:?}"
                );
                assert!(
                    clip_rect.contains_rect(*bounds),
                    "{required:?} readout clipped at {size_name}: bounds={bounds:?}, clip={clip_rect:?}"
                );
            }
        }
    }

    #[test]
    fn loading_to_ready_transition_keeps_toolbar_and_canvas_aligned() {
        let mut loading = Model3dViewerState::from_model(test_mesh(), None);
        loading.status = ModelLoadingStatus::Loading;
        let mut ready = Model3dViewerState::from_model(test_mesh(), None);

        let loading_texts = render_text_at_size(&mut loading, 1200.0, 720.0);
        let ready_texts = render_text_at_size(&mut ready, 1200.0, 720.0);

        let find_rect = |texts: &[(String, egui::Rect, bool, egui::Rect)], label: &str| {
            texts
                .iter()
                .find(|(text, _, _, _)| text.contains(label))
                .map(|(_, rect, _, _)| *rect)
                .unwrap_or_else(|| panic!("{label:?} missing"))
        };

        let load_toolbar_y = find_rect(&loading_texts, "Reset View").min.y;
        let ready_toolbar_y = find_rect(&ready_texts, "Reset View").min.y;
        assert!(
            (load_toolbar_y - ready_toolbar_y).abs() < 1.0,
            "3D toolbar Y shifted on Loading->Ready: {load_toolbar_y} -> {ready_toolbar_y}"
        );

        let load_footer_y = find_rect(&loading_texts, "Drag: Orbit").min.y;
        let ready_footer_y = find_rect(&ready_texts, "Drag: Orbit").min.y;
        assert!(
            (load_footer_y - ready_footer_y).abs() < 1.0,
            "3D footer Y shifted on Loading->Ready: {load_footer_y} -> {ready_footer_y}"
        );
    }
}
