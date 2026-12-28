//! A physical view can be inspected or moved without copying its pixels.
//! One bounded contact print is prepared outside egui for the current array.
use super::*;
use egui::{
    Align2, Color32, ColorImage, FontId, Rect, Sense, Stroke, StrokeKind, TextureHandle,
    TextureOptions, pos2, vec2,
};
use little_clip_core::jobs::task::AsyncSlot;
use std::{sync::atomic::Ordering, time::Duration};

#[derive(Default)]
pub(super) struct Sheet {
    pub(super) revision: Option<u64>,
    texture: Option<TextureHandle>,
    pending: Option<AsyncSlot<u64, Result<TextureHandle, String>>>,
    from: Option<usize>,
    #[cfg(test)]
    pub(super) area: Option<Rect>,
    error: Option<String>,
}

impl Sheet {
    fn tile_border(
        &self,
        ui: &Ui,
        paint: &egui::Painter,
        tile: Rect,
        i: usize,
        selected: usize,
        hover: Option<usize>,
    ) {
        let drag_source = self.from == Some(i);
        let drop_target = self.from.is_some() && hover == Some(i);
        if drag_source {
            paint.rect_filled(tile, 0., super::super::accent(ui).gamma_multiply(0.22));
        } else if drop_target {
            paint.rect_filled(tile, 0., Color32::from_white_alpha(28));
        }
        let stroke = if drag_source {
            Stroke::new(2.5, super::super::accent(ui))
        } else if i == selected {
            Stroke::new(2., Color32::GOLD)
        } else if hover == Some(i) {
            Stroke::new(2., Color32::WHITE)
        } else {
            Stroke::new(1., Color32::from_gray(55))
        };
        paint.rect_stroke(tile, 0., stroke, StrokeKind::Inside);
    }

    fn prepare(&mut self, ctx: &Context, views: &Views) {
        if let Some((revision, result)) = AsyncSlot::take_ready(&mut self.pending)
            && revision == views.revision
        {
            self.revision = Some(revision);
            match result.map_err(|e| e.to_string()).and_then(|r| r) {
                Ok(tex) => self.texture = Some(tex),
                Err(e) => self.error = Some(e),
            }
        }
        if self.revision == Some(views.revision) {
            return;
        }
        self.texture = None;
        self.error = None;
        ctx.request_repaint_after(Duration::from_millis(25));
        if self
            .pending
            .as_ref()
            .is_some_and(|p| p.key == views.revision)
        {
            return;
        }
        let [cols, rows] = views.array.count;
        let images = views.slots.clone();
        self.pending = Some(data::preview(ctx, views.revision, move |ctx, _, cancel| {
            let [w, h] = images
                .iter()
                .flatten()
                .next()
                .map_or([4, 3], |f| f.size())
                .map(|v| v as usize);
            let scale = (1600. / (cols * w) as f64)
                .min(1200. / (rows * h) as f64)
                .min(1.);
            let [tw, th] = [w, h].map(|v| ((scale * v as f64).round() as usize).max(1));
            let mut sheet = ColorImage::filled([cols * tw, rows * th], Color32::from_gray(25));
            for (i, view) in images.iter().enumerate() {
                let Some(frame) = view else {
                    continue;
                };
                for y in 0..th {
                    if cancel.load(Ordering::Relaxed) {
                        return Err("Cancelled".into());
                    }
                    let v = (2 * y + 1) * h / (2 * th);
                    for x in 0..tw {
                        let u = (2 * x + 1) * w / (2 * tw);
                        let [r, g, b] =
                            frame.at(v * w + u)[0].map(egui::ecolor::gamma_u8_from_linear_f32);
                        sheet[(i % cols * tw + x, i / cols * th + y)] = Color32::from_rgb(r, g, b);
                    }
                }
            }
            Ok(ctx.load_texture("angular overview", sheet, TextureOptions::LINEAR))
        }));
    }
}

impl Lab {
    pub(super) fn overview(&mut self, ui: &mut Ui) {
        let sheet = &mut self.sheet_view;
        let views = &self.views;
        sheet.prepare(ui.ctx(), views);
        let [w, h] = views.array.count;
        let filled = views.slots.iter().flatten().count();
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{filled} / {} views", w * h));
            ui.weak("Select a position to load it. Drag between positions to swap.");
        });
        if let Some(e) = &sheet.error {
            ui.colored_label(ui.visuals().warn_fg_color, e);
        }
        let Some(tex) = &sheet.texture else {
            ui.spinner();
            return;
        };
        let [x, y] = views.array.position(self.selected);
        let unit = if views.array.plane == Plane::Slopes {
            "slope"
        } else {
            "mm"
        };
        ui.label(format!(
            "View {} · ({x:+.4}, {y:+.4}) {unit}",
            self.selected + 1
        ));
        let size = tex.resolution_vec2();
        let (area, hit) = ui.allocate_exact_size(
            ui.available_size().max(vec2(1., 1.)),
            Sense::click_and_drag(),
        );
        let scale = (area.size() / size).min_elem();
        let picture = Rect::from_center_size(area.center(), size * scale);
        #[cfg(test)]
        {
            sheet.area = Some(picture);
        }
        let paint = ui.painter_at(area);
        paint.rect_filled(area, 5., view::plot_bg(ui));
        paint.image(
            tex.id(),
            picture,
            Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
            Color32::WHITE,
        );
        let step = picture.size() / vec2(w as f32, h as f32);
        let index = |pos: egui::Pos2| {
            let q = (pos - picture.min) / step;
            picture
                .contains(pos)
                .then(|| (q.y as usize).min(h - 1) * w + (q.x as usize).min(w - 1))
        };
        let hover = hit.hover_pos().and_then(index);
        for (i, slot) in views.slots.iter().enumerate().take(w * h) {
            let at = picture.min + step * vec2((i % w) as f32, (i / w) as f32);
            let tile = Rect::from_min_size(at, step);
            sheet.tile_border(ui, &paint, tile, i, self.selected, hover);
            if step.min_elem() > 26. {
                let label = if slot.is_some() {
                    (i + 1).to_string()
                } else {
                    "+".into()
                };
                let p = tile.min + vec2(4., 4.);
                paint.rect_filled(
                    Rect::from_min_size(p, vec2(26., 17.)),
                    2.,
                    Color32::from_black_alpha(168),
                );
                paint.text(
                    p + vec2(13., 8.),
                    Align2::CENTER_CENTER,
                    label,
                    FontId::monospace(12.),
                    Color32::WHITE,
                );
            }
        }
        if !self.loader.busy() {
            self.arrange(ui, &hit, index);
        }
    }

    fn arrange(
        &mut self,
        ui: &Ui,
        hit: &egui::Response,
        index: impl Fn(egui::Pos2) -> Option<usize>,
    ) {
        if hit.drag_started() {
            self.sheet_view.from = ui.input(|i| i.pointer.press_origin()).and_then(&index);
        }
        let to = hit.interact_pointer_pos().and_then(index);
        if hit.clicked()
            && let Some(i) = to
        {
            self.selected = i;
        }
        if hit.drag_stopped()
            && let (Some(a), Some(b)) = (self.sheet_view.from.take(), to)
            && a != b
            && a < self.views.slots.len()
        {
            let previous = self.snapshot();
            self.views.slots.swap(a, b);
            self.selected = b;
            self.changed(previous, None);
        }
    }
}
