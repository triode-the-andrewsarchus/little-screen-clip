use super::{
    capture::solve::Map,
    plate::{Quality, expose},
    trace::Part,
};
use crate::{BackgroundJobs, tools::view};
use egui::{ColorImage, Rect, Sense, TextureHandle, TextureOptions, Ui, vec2};
use image::RgbaImage;
use little_clip_core::jobs::task::{AsyncSlot, Task};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

pub(super) struct Source<'a> {
    pub original: &'a TextureHandle,
    pub small: &'a Arc<RgbaImage>,
    pub full: &'a Arc<RgbaImage>,
    pub map: Option<&'a Arc<Map>>,
}
const SETTLE: Duration = Duration::from_millis(120);

#[derive(PartialEq)]
struct Key {
    scene: Vec<Part>,
    source: egui::TextureId,
    single: Option<f64>,
}

impl Key {
    fn render(
        &self,
        ctx: &egui::Context,
        image: &Arc<RgbaImage>,
        quality: Quality,
        map: Option<Arc<Map>>,
    ) -> Task<Option<Frame>> {
        let ctx = ctx.clone();
        let photo = image.clone();
        let scene = self.scene.clone();
        let nm = self.single;
        Task::start_unbounded(BackgroundJobs::global(), move |cancel| {
            let exposure = expose(&scene, nm, &photo, map.as_deref(), quality, cancel)?;
            let size = [
                exposure.pixels.width() as usize,
                exposure.pixels.height() as usize,
            ];
            let image = ColorImage::from_rgba_unmultiplied(size, &exposure.pixels);
            let texture = ctx.load_texture("Optical bench plate", image, TextureOptions::LINEAR);
            ctx.request_repaint();
            Some(Frame {
                texture,
                height_ratio: exposure.height_ratio,
                fraction: exposure.fraction,
            })
        })
    }
}

struct Frame {
    texture: TextureHandle,
    height_ratio: f32,
    fraction: f32,
}

#[derive(Default)]
pub(super) struct Preview {
    pub row: Option<f64>,
    key: Option<Key>,
    due: Option<Instant>,
    live_needed: bool,
    task: Option<AsyncSlot<Quality, Option<Frame>>>,
    last: Option<Frame>,
    error: Option<String>,
}

impl Preview {
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    fn change(&mut self, key: Key, now: Instant) {
        if self.key.as_ref() == Some(&key) {
            return;
        }
        // Let a short live pass finish even when input is faster than rendering.
        // Only the newest position is kept for the next pass.
        let new_photo = self.key.as_ref().is_none_or(|k| k.source != key.source);
        if new_photo {
            self.last = None;
        }
        if new_photo
            || self
                .task
                .as_ref()
                .is_some_and(|job| job.key == Quality::Full)
        {
            self.task = None;
        }
        self.live_needed = true;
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
        let (quality, source) = if self.live_needed {
            self.live_needed = false;
            (Quality::Live, art.small)
        } else if now >= deadline {
            self.due = None;
            (Quality::Full, art.full)
        } else {
            ui.ctx().request_repaint_after(deadline - now);
            return;
        };
        if let Some(key) = &self.key {
            self.error = None;
            self.task = Some(AsyncSlot::new(
                quality,
                key.render(ui.ctx(), source, quality, art.map.cloned()),
            ));
            ui.ctx().request_repaint_after(Duration::from_millis(10));
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        scene: &[Part],
        single: Option<f64>,
        art: Source<'_>,
        height: f32,
    ) {
        self.update(
            ui,
            Key {
                scene: scene.to_vec(),
                source: art.original.id(),
                single,
            },
            &art,
        );
        ui.columns(2, |columns| {
            columns[0].horizontal_wrapped(|ui| {
                ui.strong(if art.map.is_some() {
                    "Measured source"
                } else {
                    "Source photo"
                });
                ui.weak("Hover to trace a row");
            });
            columns[1].horizontal_wrapped(|ui| {
                ui.strong("Receiving plate");
                if self.due.is_some() || self.task.is_some() {
                    ui.weak(if self.due.is_some() {
                        "Live preview"
                    } else {
                        "Refining…"
                    });
                } else if let Some(err) = &self.error {
                    ui.colored_label(ui.visuals().error_fg_color, err);
                } else if let Some(last) = &self.last {
                    if last.fraction == 0. {
                        ui.weak("No rays reached the plate");
                    } else {
                        ui.weak(format!("{:.1}% of rays received", 100. * last.fraction));
                    }
                }
            });
            let source = frame(&mut columns[0], Some((art.original, 1.)), height);
            let hovered = columns[0].rect_contains_pointer(source);
            let row = ui_pointer_row(&columns[0], source, hovered);
            if self.row != row {
                self.row = row;
                columns[0].ctx().request_repaint();
            }
            frame(
                &mut columns[1],
                self.last.as_ref().map(|r| (&r.texture, r.height_ratio)),
                height,
            );
        });
    }
}
fn frame(ui: &mut Ui, texture: Option<(&TextureHandle, f32)>, height: f32) -> Rect {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    ui.painter().rect_filled(rect, 5., view::plot_bg(ui));
    if let Some((tex, height_ratio)) = texture {
        // Both planes span the same physical width. Changing the plate height
        // crops or expands the field instead of stretching the projected photo.
        let size = tex.size_vec2() * vec2(1., height_ratio);
        let scale = (rect.width() / size.x).min(rect.height() / size.y);
        let image = Rect::from_center_size(rect.center(), size * scale);
        egui::Image::new(tex).paint_at(ui, image);
        return image;
    }
    rect
}

fn ui_pointer_row(ui: &Ui, image: Rect, hovered: bool) -> Option<f64> {
    let pointer = ui.ctx().pointer_hover_pos().filter(|_| hovered)?;
    ui.painter()
        .hline(image.x_range(), pointer.y, (3., egui::Color32::BLACK));
    ui.painter()
        .hline(image.x_range(), pointer.y, (1., egui::Color32::WHITE));
    Some(((pointer.y - image.center().y) * 2. / image.height()) as f64)
}
