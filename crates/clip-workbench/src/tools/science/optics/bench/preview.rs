mod inspection;
mod polarimeter;
mod quality;
use super::{
    Project,
    capture::solve::Map,
    imaging,
    plate::{Progress, Quality, expose},
    sampling::{Cache, Exposure, Radiance},
    trace::Part,
};
use crate::{
    BackgroundJobs,
    tools::{
        image_view::{Viewport, blink_requested, draw_divider},
        view,
    },
};
use egui::{Color32, ColorImage, Rect, Sense, TextureHandle, TextureOptions, Ui, vec2};
use image::{Rgb32FImage, RgbaImage};
use inspection::Inspection;
use little_clip_core::jobs::task::{AsyncSlot, Task};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

pub(super) struct Source<'a> {
    pub original: &'a TextureHandle,
    pub angular: Option<&'a Arc<clip_optics::lightfield::Stack>>,
    pub small: &'a Arc<RgbaImage>,
    pub full: &'a Arc<RgbaImage>,
    pub exposure: Option<&'a Exposure>,
    pub map: Option<&'a Arc<Map>>,
    pub small_map: Option<&'a Arc<Map>>,
}

impl Source<'_> {
    pub fn radiance(&self) -> Radiance<'_> {
        Radiance::new(self.full, self.map.map(Arc::as_ref), self.exposure)
    }

    // A live calibrated preview is already linear. Negation is
    // nonlinear and must start from the original intensities.
    fn planes(&self, quality: Quality, scene: &[Part]) -> (&Arc<RgbaImage>, Option<Arc<Map>>) {
        if quality == Quality::Live
            && let Some(map) = self.small_map
            && !scene.iter().any(|p| !p.muted && p.negative)
        {
            (self.small, Some(map.clone()))
        } else {
            (self.full, self.map.cloned())
        }
    }
}

const SETTLE: Duration = Duration::from_millis(120);

#[derive(PartialEq)]
struct Key {
    options: quality::Options,
    target: Quality,
    scene: Vec<Part>,
    imaging: imaging::Settings,
    source: egui::TextureId,
    single: Option<f64>,
}

pub(super) fn export_plate_rgba(pixels: &RgbaImage, flip: bool) -> RgbaImage {
    if !flip {
        return pixels.clone();
    }
    image::imageops::flip_vertical(pixels)
}

fn plate_tiff(linear: &Rgb32FImage, flip: bool) -> Result<Vec<u8>, String> {
    if flip {
        super::data::tiff(&image::imageops::flip_vertical(linear))
    } else {
        super::data::tiff(linear)
    }
}

pub(super) fn zoom_controls(ui: &mut Ui, label: &str, viewport: &mut Viewport, fit_scale: f32) {
    if ui
        .button(label)
        .on_hover_text("Scroll to zoom · Drag to pan · Double-click to fit")
        .clicked()
    {
        viewport.fit();
    }
    if ui
        .button("1:1")
        .on_hover_text("Zoom to native source pixel size")
        .clicked()
    {
        viewport.native_pixels(fit_scale, ui.ctx().pixels_per_point());
    }
    let zoom_pct = (fit_scale * viewport.zoom * ui.ctx().pixels_per_point() * 100.).round();
    ui.weak(format!("{zoom_pct:.0}%"));
}

impl Key {
    fn render(
        &self,
        ctx: &egui::Context,
        cache: Arc<Cache>,
        quality: Quality,
        map: Option<Arc<Map>>,
        depth: Option<Arc<image::GrayImage>>,
        pass: &Pass,
    ) -> Task<Option<Frame>> {
        let ctx = ctx.clone();
        let scene = self.scene.clone();
        let nm = self.single;
        let settings = self.imaging;
        let progress = pass.progress.clone();
        let options = self.options;
        let previous = pass.previous.clone();
        let final_pass = quality == self.target;
        Task::start_unbounded(BackgroundJobs::global(), move |cancel| {
            let input = cache.input(map.as_deref(), depth.as_deref());
            let mut exposure = if settings.active {
                imaging::expose(&scene, &settings, input, nm, quality, cancel, &progress)?
            } else {
                expose(&scene, nm, input, quality, cancel, &progress)?
            };
            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                return None;
            }
            progress.begin("Preparing texture", 0);
            let delta = if let Some(old) = previous {
                Some(options.overlay(&ctx, &old, &exposure.linear, cancel)?)
            } else {
                None
            };
            if final_pass {
                options.finish(
                    &mut exposure,
                    settings.active && settings.camera.active,
                    cancel,
                )?;
            }
            let image = display_image(&ctx, &exposure.pixels);
            let texture = ctx.load_texture("Optical bench plate", image, TextureOptions::LINEAR);
            ctx.request_repaint();
            Some(Frame {
                delta,
                cache,
                texture,
                pixels: Arc::new(exposure.pixels),
                linear: Arc::new(exposure.linear),
                height_ratio: exposure.height_ratio,
                fraction: exposure.fraction,
                depth,
            })
        })
    }
}

// Keep the export at the requested resolution on GPUs with a smaller texture limit.
fn display_image(ctx: &egui::Context, pixels: &RgbaImage) -> ColorImage {
    let max = ctx.input(|i| i.max_texture_side) as u32;
    let edge = pixels.width().max(pixels.height());
    let small;
    let shown = if edge > max {
        let (w, h) = Quality::Limit(max).dimensions(pixels.dimensions().into());
        small = image::imageops::thumbnail(pixels, w, h);
        &small
    } else {
        pixels
    };
    ColorImage::from_rgba_unmultiplied([shown.width() as usize, shown.height() as usize], shown)
}

struct Frame {
    delta: Option<quality::Delta>,
    cache: Arc<Cache>,
    depth: Option<Arc<image::GrayImage>>,
    texture: TextureHandle,
    pixels: Arc<RgbaImage>,
    linear: Arc<Rgb32FImage>,
    height_ratio: f32,
    fraction: f32,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Compare {
    #[default]
    Pair,
    Blink,
    Slider,
}

struct Pass {
    previous: Option<Arc<Rgb32FImage>>,
    quality: Quality,
    progress: Arc<Progress>,
}

pub(super) struct Preview {
    options: quality::Options,
    intermediate: bool,
    depth: imaging::Depth,
    estimating: bool,
    target: Quality,
    mode: Compare,
    flip: bool,
    viewport: Viewport,
    last_fit_scale: f32,
    pub row: Option<f64>,
    pinned_row: Option<f64>,
    inspection: Option<Inspection>,
    polarimeter: Option<Box<polarimeter::Panel>>,
    hover_pixel: Option<(u32, u32, [u8; 3])>,
    key: Option<Key>,
    due: Option<Instant>,
    live_needed: bool,
    task: Option<AsyncSlot<Pass, Option<Frame>>>,
    last: Option<Frame>,
    cache: Option<Arc<Cache>>,
    error: Option<String>,
}

impl Default for Preview {
    fn default() -> Self {
        Self {
            depth: Default::default(),
            estimating: false,
            options: Default::default(),
            intermediate: false,
            target: Quality::Limit(960),
            mode: Compare::default(),
            flip: false,
            viewport: Viewport::default(),
            last_fit_scale: 1.,
            row: None,
            pinned_row: None,
            inspection: None,
            polarimeter: None,
            hover_pixel: None,
            key: None,
            due: None,
            live_needed: false,
            task: None,
            last: None,
            cache: None,
            error: None,
        }
    }
}

impl Preview {
    pub fn clear(&mut self) {
        *self = Self {
            options: self.options,
            target: self.target,
            mode: self.mode,
            flip: self.flip,
            pinned_row: self.pinned_row,
            depth: std::mem::take(&mut self.depth),
            ..Self::default()
        };
    }
    fn change(&mut self, key: Key, now: Instant) {
        if let Some(previous) = self.key.as_mut() {
            let resized = previous.target != key.target;
            previous.target = key.target;
            if *previous == key {
                if resized {
                    self.inspection = None;
                    // The existing frame is already a valid preview of this scene.
                    self.task = None;
                    self.error = None;
                    self.live_needed = false;
                    self.intermediate = true;
                    self.due = Some(now);
                }
                return;
            }
        }
        self.inspection = None;
        // Let a short live pass finish even when input is faster than rendering.
        // Only the newest position is kept for the next pass.
        let new_photo = self.key.as_ref().is_none_or(|k| k.source != key.source);
        if new_photo {
            self.viewport.fit();
            self.last = None;
            self.cache = None;
        }
        if new_photo
            || self
                .task
                .as_ref()
                .is_some_and(|job| job.key.quality != Quality::Live)
        {
            self.task = None;
        }
        self.live_needed = true;
        self.intermediate = true;
        self.due = Some(now + SETTLE);
        self.error = None;
        self.key = Some(key);
    }

    fn update(&mut self, ui: &Ui, key: Key, art: &Source<'_>) {
        let now = Instant::now();
        self.change(key, now);
        if let Some((_, result)) = AsyncSlot::take_ready(&mut self.task) {
            match result {
                Ok(frame) => self.last = frame,
                Err(error) => self.error = Some(error.to_string()),
            }
        }
        if self.task.is_some() {
            // Fallback if the worker's wakeup arrives just before result delivery.
            ui.ctx().request_repaint_after(Duration::from_millis(10));
            return;
        }
        let Some(deadline) = self.due else { return };
        let depth = if let Some(key) = &self.key
            && key.imaging.active
            && key.imaging.depth
        {
            match self.depth.get(ui.ctx(), key.source, art.full) {
                Ok(Some(d)) => Some(d),
                Ok(None) => {
                    self.estimating = true;
                    return;
                }
                Err(reason) => {
                    self.error = Some(reason);
                    self.estimating = false;
                    self.due = None;
                    return;
                }
            }
        } else {
            None
        };
        self.estimating = false;
        let quality = if self.live_needed {
            self.live_needed = false;
            Quality::Live
        } else if now >= deadline {
            let target = self.options.target(self.target);
            if self.intermediate
                && let Some(coarse) = self.options.intermediate(target)
            {
                self.intermediate = false;
                coarse
            } else {
                self.due = None;
                target
            }
        } else {
            ui.ctx().request_repaint_after(deadline - now);
            return;
        };
        if let Some(key) = &self.key {
            self.error = None;
            let progress = Arc::new(Progress::default());
            let (source, map) = art.planes(quality, &key.scene);
            let angular = art.angular.filter(|_| key.imaging.active);
            let fast = art.exposure.is_some() && quality == Quality::Live;
            let cache = self
                .cache
                .take()
                .filter(|c| c.matches(source, angular, fast))
                .unwrap_or_else(|| {
                    let mut samples = Cache::new(source.clone());
                    samples.angular = angular.cloned();
                    samples.exposure = art.exposure.cloned();
                    samples.fast = fast;
                    Arc::new(samples)
                });
            self.cache = Some(cache.clone());
            let previous = if quality == key.target && key.options.diagnose {
                self.last.as_ref().map(|frame| frame.linear.clone())
            } else {
                None
            };
            let pass = Pass {
                quality,
                progress,
                previous,
            };
            let task = key.render(ui.ctx(), cache, quality, map, depth, &pass);
            self.task = Some(AsyncSlot::new(pass, task));
            ui.ctx().request_repaint_after(Duration::from_millis(10));
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        project: &Project,
        art: Source<'_>,
        height: f32,
        save: &mut super::super::ToolExport,
    ) -> bool {
        let mut imaging = project.imaging;
        let bottom = ui.cursor().top() + height;
        if let Some(stack) = art.angular {
            if imaging.active {
                let [u, v] = stack.array().count;
                ui.label(format!("{u} × {v} angular views · outside coverage is dark. Left shows the refocus preview."));
                if imaging.depth {
                    ui.weak("Parallax comes from the light field. Depth displacement is off for this source.");
                    imaging.depth = false;
                }
            } else {
                ui.weak("Section uses the refocused Stokes plane. Switch to Full field for directional rays.");
            }
        }
        self.update(
            ui,
            Key {
                options: self.options,
                target: self.options.target(self.target),
                scene: project.traced_scene().into_owned(),
                imaging,
                source: art.original.id(),
                single: (!project.rgb).then_some(project.nm),
            },
            &art,
        );
        let (blink, clear_ghost) = self.controls(ui, &art, save);
        let min_height = if ui.available_width() < 530. {
            155.
        } else {
            45.
        };
        self.canvas(
            ui,
            &art,
            (bottom - ui.cursor().top()).max(min_height),
            blink,
        );
        if let (Some(probe), Some(key), Some(frame)) = (&mut self.inspection, &self.key, &self.last)
        {
            probe.poll(ui.ctx(), key, &art, frame);
        }
        clear_ghost
    }

    fn controls(
        &mut self,
        ui: &mut Ui,
        art: &Source<'_>,
        save: &mut super::super::ToolExport,
    ) -> (bool, bool) {
        let mut clear_ghost = false;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.mode, Compare::Pair, "Pair");
            ui.selectable_value(&mut self.mode, Compare::Slider, "Slider");
            ui.selectable_value(&mut self.mode, Compare::Blink, "Blink");
            ui.separator();
            ui.checkbox(&mut self.flip, "Flip plate").on_hover_text(
                "Invert only the receiving plate vertically (real images invert across focus)",
            );
            zoom_controls(ui, "Fit photos", &mut self.viewport, self.last_fit_scale);
            if self.pinned_row.is_some()
                && ui
                    .button("Unpin row")
                    .on_hover_text("Clear pinned ray-trace row")
                    .clicked()
            {
                self.pinned_row = None;
            }
            if let Some(key) = &self.key
                && key.imaging.active
                && key.imaging.stray.active
            {
                let s = key.imaging.stray;
                if s.only.is_some() {
                    if ui
                        .button(
                            egui::RichText::new(format!("Isolated ghost · {:.0}× ×", s.boost))
                                .color(ui.visuals().warn_fg_color),
                        )
                        .on_hover_text("Click to exit ghost isolation and restore composite")
                        .clicked()
                    {
                        clear_ghost = true;
                    }
                } else {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        format!("Ghosts · {:.0}×", s.boost),
                    );
                }
            }
        });
        let blink = self.mode == Compare::Blink && blink_requested(ui);
        ui.horizontal_wrapped(|ui| {
            self.output_size(ui, art.radiance().size());
            let camera = self
                .key
                .as_ref()
                .is_some_and(|k| k.imaging.active && k.imaging.camera.active);
            self.options.controls(ui, camera);
            self.polarimeter_button(ui, art);
            self.export(ui, save);
            ui.separator();
            let source = art.map.map_or("Source", |m| m.source_name());
            match self.mode {
                Compare::Pair => ui
                    .weak("Click source to pin row · Click plate to trace")
                    .on_hover_text(format!("{source} and Receiving plate side-by-side.")),
                Compare::Slider => ui.weak(format!(
                    "{source} on left · Drag wipe · Click plate to trace"
                )),
                Compare::Blink => ui.colored_label(
                    if blink {
                        ui.visuals().hyperlink_color
                    } else {
                        ui.visuals().weak_text_color()
                    },
                    "Hold Space for source · Click plate to trace",
                ),
            };
            self.status(ui);
        });
        (blink, clear_ghost)
    }

    fn export(&self, ui: &mut Ui, save: &mut super::super::ToolExport) {
        const PNG: &str = "optical-plate.png";
        const TIFF: &str = "optical-plate-linear.tiff";
        if let Some(frame) = self.ready_frame() {
            let pixels = frame.pixels.clone();
            let linear = frame.linear.clone();
            let flip = self.flip;
            save.png_export(ui, PNG, move |_| Ok(export_plate_rgba(&pixels, flip)));
            save.bytes_export(ui, TIFF, move |_| plate_tiff(&linear, flip));
        } else {
            ui.add_enabled(false, egui::Button::new("Save PNG…"));
            ui.add_enabled(false, egui::Button::new("Save TIFF…"));
        }
        save.export_status(ui, &[PNG, TIFF]);
    }

    pub(super) fn observer_frame(&self) -> Option<(Arc<RgbaImage>, bool)> {
        self.ready_frame().map(|f| (f.pixels.clone(), self.flip))
    }

    fn ready_frame(&self) -> Option<&Frame> {
        if self.task.is_some()
            || self.due.is_some()
            || self.error.is_some()
            || self.key.as_ref()?.target != self.options.target(self.target)
            || self.key.as_ref()?.options != self.options
        {
            return None;
        }
        self.last.as_ref()
    }

    fn output_size(&mut self, ui: &mut Ui, photo: [u32; 2]) {
        let [w, h] = photo;
        let label = |target: Quality| {
            let (width, height) = target.dimensions(photo);
            let size = format!("{width} × {height}");
            if (width, height) == (w, h) {
                format!("Source · {size}")
            } else {
                size
            }
        };
        let previous = self.target;
        egui::ComboBox::from_id_salt("plate_resolution")
            .selected_text(format!("Plate · {}", label(self.target)))
            .show_ui(ui, |ui| {
                ui.strong("Plate resolution");
                for px in [640, 960, 1280, 1920, 2560, 3840] {
                    if px < w.max(h) {
                        let target = Quality::Limit(px);
                        ui.selectable_value(&mut self.target, target, label(target));
                    }
                }
                ui.selectable_value(&mut self.target, Quality::Full, label(Quality::Full));
            })
            .response
            .on_hover_text(
                "Resolution after editing stops. The simulated sensor can crop or bin the plate.",
            );
        if self.target != previous {
            self.inspection = None;
            ui.ctx().request_repaint();
        }
    }

    fn status(&self, ui: &mut Ui) {
        if let Some(err) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, err);
        } else if self.estimating {
            ui.weak("Estimating depth…");
        } else if let Some(task) = &self.task {
            let pass = match task.key.quality {
                Quality::Live => "Preview",
                Quality::Draft(_) => "Coarse",
                _ => "Render",
            };
            let (stage, done, total) = task.key.progress.read();
            if total > 0 {
                let height = ui.spacing().interact_size.y;
                let (rect, _) = ui.allocate_exact_size(vec2(250., height), egui::Sense::hover());
                let track = rect.with_min_y(rect.bottom() - 4.);
                ui.painter()
                    .rect_filled(track, 2., ui.visuals().extreme_bg_color);
                let fraction = done as f32 / total as f32;
                ui.painter().rect_filled(
                    track.with_max_x(track.left() + fraction * track.width()),
                    2.,
                    ui.visuals().selection.bg_fill,
                );
                ui.painter().text(
                    rect.left_top(),
                    egui::Align2::LEFT_TOP,
                    format!("{pass} · {stage} {done} / {total}"),
                    egui::TextStyle::Body.resolve(ui.style()),
                    ui.visuals().text_color(),
                );
            } else {
                ui.weak(if stage.is_empty() {
                    "Preparing render…"
                } else {
                    stage
                });
            }
        } else if self.due.is_some() {
            ui.weak("Live preview");
        } else if let Some(last) = &self.last {
            let (w, h) = last.pixels.dimensions();
            if self
                .key
                .as_ref()
                .is_some_and(|key| key.imaging.active && key.imaging.camera.active)
            {
                ui.weak(format!("PNG {w} × {h}"));
            }
            if let Some(delta) = &last.delta {
                ui.colored_label(
                    Color32::from_rgb(255, 143, 56),
                    format!("{:.2}% above Δ", delta.percent),
                );
            }
            if last.fraction == 0. {
                ui.weak("No rays reached the plate");
            } else {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(format!(
                            "{:.1}% of rays received",
                            100. * last.fraction
                        ))
                        .weak(),
                    )
                    .extend(),
                );
            }
        }
    }

    fn trace_rows(
        &mut self,
        ui: &Ui,
        response: &egui::Response,
        p: &egui::Painter,
        source: Option<(Rect, Rect)>,
        plate: Option<(Rect, Rect)>,
    ) {
        let hovered_row = response.hover_pos().and_then(|pointer| {
            if let Some((image, clip)) = source.filter(|(_, clip)| clip.contains(pointer)) {
                pointer_row_in(p, pointer, image, clip, false)
            } else if let Some((image, clip)) = plate.filter(|(_, clip)| clip.contains(pointer)) {
                pointer_row_in(p, pointer, image, clip, self.flip)
            } else {
                None
            }
        });
        if response.clicked() && hovered_row.is_some() {
            if p.ctx().input(|i| i.modifiers.shift) && self.pinned_row.is_some() {
                self.pinned_row = None;
            } else {
                self.pinned_row = hovered_row;
            }
        }
        if let Some(pinned) = self.pinned_row {
            let accent_color = crate::tools::science::accent(ui);
            if let Some((source, left)) = source {
                paint_row_line(p, source, left, pinned, false, accent_color);
            }
            if let Some((plate, right)) = plate
                && self.last.is_some()
            {
                paint_row_line(p, plate, right, pinned, self.flip, accent_color);
            }
        }
        let next_row = hovered_row.or(self.pinned_row);
        if self.row != next_row {
            self.row = next_row;
            p.ctx().request_repaint();
        }
    }
    fn canvas(&mut self, ui: &mut Ui, art: &Source<'_>, height: f32, blink: bool) {
        let (outer, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
        let p = ui.painter_at(outer);
        let pair = self.mode == Compare::Pair;
        let slider = self.mode == Compare::Slider;
        // Both planes have the same physical width. Fit their union and use
        // the same scale and pan even when the output is taller or shorter.
        let ratio = self.last.as_ref().map_or(1., |f| f.height_ratio);
        let size = vec2(
            art.radiance().size()[0] as f32,
            art.radiance().size()[1] as f32 * ratio.max(1.),
        );
        let (mut left, mut right) = if pair {
            let panes = pair_rects(outer, size, ui.spacing().item_spacing.x);
            p.rect_filled(panes.1, 5., view::plot_bg(ui));
            panes
        } else {
            (outer, outer)
        };
        p.rect_filled(left, 5., view::plot_bg(ui));
        let active = if response.hover_pos().is_some_and(|at| right.contains(at)) {
            right
        } else {
            left
        };
        if size.x > 0. && size.y > 0. {
            self.last_fit_scale = (active.size() / size).min_elem();
        }
        let (bounds, handle) = self.viewport.navigate(ui, active, &response, size, slider);
        let bounds = bounds.translate(left.center() - active.center());
        let (source, plate) = plane_rects(bounds, ratio);
        let plate = plate.translate(right.center() - left.center());
        if slider {
            left.max.x = handle.center().x;
            right.min.x = handle.center().x;
        }
        let uv = Rect::from_min_size(egui::Pos2::ZERO, vec2(1., 1.));
        if pair || slider || blink {
            p.with_clip_rect(left)
                .image(art.original.id(), source, uv, Color32::WHITE);
        }
        if !blink && let Some(frame) = &self.last {
            let mut uv = uv;
            if self.flip {
                std::mem::swap(&mut uv.min.y, &mut uv.max.y);
            }
            p.with_clip_rect(right)
                .image(frame.texture.id(), plate, uv, Color32::WHITE);
            if self.options.diagnose
                && let Some(delta) = &frame.delta
            {
                p.with_clip_rect(right)
                    .image(delta.texture.id(), plate, uv, Color32::WHITE);
            }
        }
        if slider {
            draw_divider(&p, bounds.intersect(outer), handle);
        }
        if pair {
            let paint_badge = |clip: Rect, label: &str| {
                if clip.width() > 90. && clip.height() > 40. {
                    let font = egui::FontId::proportional(11.);
                    let text_col = ui.visuals().text_color();
                    let g = p.layout_no_wrap(label.to_owned(), font, text_col);
                    let badge = Rect::from_min_size(
                        clip.left_top() + vec2(6., 6.),
                        g.size() + vec2(10., 4.),
                    );
                    p.rect_filled(badge, 4., view::plot_bg(ui).gamma_multiply(0.85));
                    p.galley(badge.min + vec2(5., 2.), g, text_col);
                }
            };
            paint_badge(left, art.map.map_or("Source", |m| m.source_name()));
            paint_badge(right, "Plate");
        }

        let source_view = (pair || slider || blink).then_some((source, left));
        let plate_view = (!blink).then_some((plate, right));
        self.trace_rows(ui, &response, &p, source_view, plate_view);
        self.hover_pixel = if !blink
            && let Some(frame) = &self.last
            && response.hovered()
            && let Some(ptr) = p.ctx().pointer_hover_pos()
            && right.intersect(plate).contains(ptr)
            && plate.width() > 0.
            && plate.height() > 0.
        {
            plate_pixel(&frame.pixels, plate, ptr, self.flip)
        } else {
            None
        };
        self.inspect_pixel(&response);
        self.markers(&p, source_view, plate_view);
    }
}

// A second monitor may be portrait or a single column in a tiling layout.
// Split the less constrained dimension so both pictures fit at the larger scale.
fn pair_rects(outer: Rect, size: egui::Vec2, gap: f32) -> (Rect, Rect) {
    let axis = usize::from(outer.width() * size.y < outer.height() * size.x);
    let mut first = outer;
    let mut second = outer;
    first.max[axis] = outer.center()[axis] - gap * 0.5;
    second.min[axis] = outer.center()[axis] + gap * 0.5;
    (first, second)
}

fn plate_pixel(
    image: &RgbaImage,
    rect: Rect,
    pointer: egui::Pos2,
    flip: bool,
) -> Option<(u32, u32, [u8; 3])> {
    let (w, h) = image.dimensions();
    let uv = (pointer - rect.min) / rect.size();
    let x = ((uv.x * w as f32) as u32).min(w.checked_sub(1)?);
    let last = h.checked_sub(1)?;
    let y = ((uv.y * h as f32) as u32).min(last);
    let y = if flip { last - y } else { y };
    let [r, g, b, _] = image.get_pixel(x, y).0;
    Some((x, y, [r, g, b]))
}

fn pointer_row_in(
    p: &egui::Painter,
    pointer: egui::Pos2,
    image: Rect,
    clip: Rect,
    flip: bool,
) -> Option<f64> {
    let visible = image.intersect(clip);
    if !visible.contains(pointer) || image.height() <= 0. {
        return None;
    }
    p.hline(visible.x_range(), pointer.y, (3., Color32::BLACK));
    p.hline(visible.x_range(), pointer.y, (1., Color32::WHITE));
    let t = ((pointer.y - image.center().y) * 2. / image.height()) as f64;
    Some(if flip { -t } else { t })
}

fn paint_row_line(
    p: &egui::Painter,
    image: Rect,
    clip: Rect,
    row: f64,
    flip: bool,
    color: Color32,
) {
    let visible = image.intersect(clip);
    let t = if flip { -row } else { row };
    let y = image.center().y + (t as f32) * 0.5 * image.height();
    if y >= visible.top() && y <= visible.bottom() {
        p.hline(visible.x_range(), y, (2., Color32::BLACK));
        p.hline(visible.x_range(), y, (1.2, color));
    }
}

fn plane_rects(bounds: Rect, ratio: f32) -> (Rect, Rect) {
    let source = bounds.size() / vec2(1., ratio.max(1.));
    (
        Rect::from_center_size(bounds.center(), source),
        Rect::from_center_size(bounds.center(), source * vec2(1., ratio)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pair_uses_more_of_a_tall_preview_window() {
        let image = vec2(1536., 1152.);
        let tall = Rect::from_min_size(egui::Pos2::ZERO, vec2(1000., 1400.));
        let (top, bottom) = pair_rects(tall, image, 8.);
        assert_eq!(top.size(), vec2(1000., 696.));
        assert_eq!(bottom.top() - top.bottom(), 8.);
        let wide = Rect::from_min_size(egui::Pos2::ZERO, vec2(1800., 600.));
        let (left, right) = pair_rects(wide, image, 8.);
        assert_eq!(left.size(), vec2(896., 600.));
        assert_eq!(right.left() - left.right(), 8.);
    }

    #[test]
    fn comparing_different_plate_heights_preserves_scale_and_center() {
        let bounds = Rect::from_min_size(egui::pos2(-30., 20.), vec2(360., 200.));
        for ratio in [0.5, 1., 2.] {
            let (source, plate) = plane_rects(bounds, ratio);
            assert_eq!(source.union(plate), bounds);
            assert_eq!(source.center(), plate.center());
            assert_eq!(source.width(), plate.width());
            assert_eq!(source.height() * ratio, plate.height());
        }
    }

    #[test]
    fn linear_tiff_keeps_hdr_and_signed_sensor_color_after_a_vertical_flip() {
        let image = Rgb32FImage::from_fn(3, 2, |x, y| {
            image::Rgb([x as f32 + 1.5, y as f32 * 0.000001, -0.125])
        });
        for flip in [true, false] {
            let encoded = plate_tiff(&image, flip).unwrap();
            let read = image::load_from_memory(&encoded).unwrap().into_rgb32f();
            assert_eq!(read.dimensions(), image.dimensions());
            for (x, y, pixel) in image.enumerate_pixels() {
                assert_eq!(*pixel, read[(x, if flip { 1 - y } else { y })]);
            }
        }
    }

    #[test]
    fn export_plate_rgba_preserves_dimensions_and_respects_flip() {
        let mut pixels = RgbaImage::new(3, 2);
        pixels.put_pixel(0, 0, image::Rgba([10, 20, 30, 255]));
        pixels.put_pixel(0, 1, image::Rgba([40, 50, 60, 255]));

        let rect = Rect::from_min_size(egui::Pos2::ZERO, vec2(30., 20.));
        assert_eq!(
            plate_pixel(&pixels, rect, rect.left_top(), true),
            Some((0, 1, [40, 50, 60]))
        );
        assert_eq!(
            plate_pixel(&pixels, rect, rect.right_bottom(), true),
            Some((2, 0, [0; 3]))
        );
        let plain = export_plate_rgba(&pixels, false);
        assert_eq!(plain.dimensions(), (3, 2));
        assert_eq!(plain.get_pixel(0, 0).0, [10, 20, 30, 255]);

        let flipped = export_plate_rgba(&pixels, true);
        assert_eq!(flipped.dimensions(), (3, 2));
        assert_eq!(flipped.get_pixel(0, 0).0, [40, 50, 60, 255]);
        assert_eq!(flipped.get_pixel(0, 1).0, [10, 20, 30, 255]);
    }
}
