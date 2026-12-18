//! Compare input and detector on one native grid. The original pixels are
//! uploaded only where the viewport and comparison divider expose them.
use super::super::super::{capture, preview, tiles::Tiles, view};
use super::{render::Print, *};
use crate::tools::image_view::{Viewport, blink_requested, draw_divider};
use egui::{Rect, Sense, TextureHandle, pos2, vec2};

pub(super) struct Layer {
    pub pixels: Arc<RgbaImage>,
    overview: TextureHandle,
    tiles: Tiles,
}

impl Layer {
    pub fn new(ctx: &egui::Context, pixels: RgbaImage) -> Self {
        let [w, h] = [pixels.width(), pixels.height()];
        let small;
        let image = if w.max(h) > 1280 {
            let (x, y) = source::fitted([w, h], 1280);
            small = image::imageops::thumbnail(&pixels, x, y);
            &small
        } else {
            &pixels
        };
        Self {
            overview: capture::texture(ctx, image),
            pixels: Arc::new(pixels),
            tiles: Default::default(),
        }
    }

    fn draw(&mut self, p: &egui::Painter, area: Rect) {
        p.image(
            self.overview.id(),
            area,
            Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
            egui::Color32::WHITE,
        );
        let [w, h] = [self.pixels.width(), self.pixels.height()];
        let scale = area.width() * p.ctx().pixels_per_point() / w as f32;
        if scale < 0.65 || w.max(h) <= 1280 {
            self.tiles.hide();
            return;
        }
        let image = self.pixels.clone();
        self.tiles.draw(p, [w, h], area, move |[x, y], [dx, dy]| {
            image::imageops::crop_imm(image.as_ref(), x, y, dx, dy).to_image()
        });
    }
}

#[derive(Default)]
pub(super) struct Viewer {
    viewport: Viewport,
    pub split: bool,
    scale: f32,
    pick: Option<[u32; 2]>,
}

impl Viewer {
    pub fn show(&mut self, ui: &mut Ui, result: &mut Print, height: f32) {
        let top = ui.cursor().top();
        ui.horizontal_wrapped(|ui| {
            preview::zoom_controls(ui, "Fit", &mut self.viewport, self.scale);
            ui.toggle_value(&mut self.split, "Split input");
            ui.weak("Hold Space for input");
            if result.after.tiles.pending() || result.before.tiles.pending() {
                ui.spinner();
                ui.label("Loading native pixels");
            }
        });
        let [w, h] = [result.rgb.width(), result.rgb.height()];
        let size = vec2(w as f32, h as f32);
        let available = vec2(
            ui.available_width().max(1.),
            (height - (ui.cursor().top() - top) - 61.).max(80.),
        );
        let (rect, response) = ui.allocate_exact_size(available, Sense::click_and_drag());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 4., view::plot_bg(ui));
        self.scale = (rect.size() / size).min_elem();
        let (area, divider) = self
            .viewport
            .navigate(ui, rect, &response, size, self.split);
        let blink = blink_requested(ui);
        let mut left = rect;
        let mut right = rect;
        left.max.x = divider.center().x;
        right.min.x = divider.center().x;
        if blink {
            result.before.draw(&p, area);
        } else if self.split {
            result.before.draw(&p.with_clip_rect(left), area);
            result.after.draw(&p.with_clip_rect(right), area);
            draw_divider(&p, rect, divider);
        } else {
            result.after.draw(&p, area);
        }
        if let Some(pos) = response.hover_pos().filter(|&p| area.contains(p)) {
            let at = (pos - area.min) / area.size() * size;
            self.pick = Some([(at.x as u32).min(w - 1), (at.y as u32).min(h - 1)]);
        }
        if let Some([x, y]) = self.pick {
            let [r, g, b] = result.rgb[(x, y)].0;
            ui.monospace(format!(
                "Detector ({x}, {y}) · linear RGB {r:.5}  {g:.5}  {b:.5}"
            ));
            if let Some(map) = &result.map {
                let [i, q, u, v] = map.pixels[(y * w + x) as usize].state(None);
                ui.monospace(format!(
                    "Before analyzer · I {i:.4}  Q {q:+.4}  U {u:+.4}  V {v:+.4}"
                ));
            }
        } else {
            ui.weak("Point to a pixel for its linear detector reading.");
        }
    }
}
