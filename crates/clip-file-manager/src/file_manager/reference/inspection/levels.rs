//! Visual selection and the searchable resource table share row indices.
use super::{Align2, Color32, FontId, Rect, Report, Ui, WorkbenchColors, pos2, vec2};
use clip_file_formats::inspection::levels::{Levels, Plan, Texture};
use egui::{TextureHandle, Vec2};

#[derive(Default)]
pub(super) struct State {
    generation: u64,
    active: usize,
    pan: Vec2,
    zoom: f32,
    gallery: Vec<TextureHandle>,
}

impl State {
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        doc: &Report,
        levels: &Levels,
        height: f32,
        c: WorkbenchColors,
        selected: usize,
    ) -> Option<usize> {
        if levels.generation != self.generation {
            *self = Self {
                generation: levels.generation,
                zoom: 1.,
                gallery: levels.textures.iter().map(|t| upload(ui, t)).collect(),
                ..Default::default()
            };
        }
        let texture = levels.textures.iter().position(|t| t.row == selected);
        let map = levels.maps.iter().find(|m| m.row == selected);
        let mut go = self.tools(ui, doc, levels, selected, map, texture.is_some());
        let gallery_height = if self.gallery.is_empty() {
            0.
        } else {
            (height * 0.28).clamp(40., 76.)
        };
        let (rect, response) = ui.allocate_exact_size(
            vec2(
                ui.available_width(),
                (height - gallery_height - 8.).max(24.),
            ),
            egui::Sense::drag(),
        );
        self.navigate(rect, &response, ui, selected);
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 4., c.recessed);
        if let Some(index) = texture {
            let handle = &self.gallery[index];
            let size = handle.resolution_vec2();
            let fitted = Rect::from_center_size(
                rect.center() + self.pan,
                size * (rect.size() / size).min_elem() * self.zoom,
            );
            painter.image(
                handle.id(),
                fitted,
                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                Color32::WHITE,
            );
        } else if let Some(plan) = map {
            draw(ui, rect, plan, c, self.pan, self.zoom, 32768);
        } else {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                if doc.limited {
                    "Preview unavailable · resource skipped or beyond preview limits"
                } else {
                    "No supported image or plan for this resource"
                },
                FontId::proportional(13.),
                c.text_secondary,
            );
        }
        if !self.gallery.is_empty() {
            egui::ScrollArea::horizontal()
                .id_salt("textures")
                .max_height(gallery_height)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (t, h) in levels.textures.iter().zip(&self.gallery) {
                            let thumb = egui::Image::new(h)
                                .fit_to_exact_size(Vec2::splat(gallery_height - 14.));
                            if ui
                                .add(egui::Button::image(thumb).selected(t.row == selected))
                                .on_hover_text(&doc.rows[t.row].name)
                                .clicked()
                            {
                                go = Some(t.row);
                            }
                        }
                    });
                });
        }
        go
    }

    fn navigate(&mut self, rect: Rect, response: &egui::Response, ui: &Ui, selected: usize) {
        if selected != self.active {
            self.active = selected;
            self.reset();
        }
        self.pan += response.drag_delta();
        if response.hovered() {
            let prev = self.zoom;
            self.zoom =
                (prev * (ui.input(|i| i.smooth_scroll_delta.y) * 0.003).exp()).clamp(1., 128.);
            let cursor = response.hover_pos().unwrap_or(rect.center()) - rect.center();
            self.pan = cursor - (cursor - self.pan) * (self.zoom / prev);
        }
    }
    fn tools(
        &mut self,
        ui: &mut Ui,
        doc: &Report,
        levels: &Levels,
        selected: usize,
        map: Option<&Plan>,
        has_texture: bool,
    ) -> Option<usize> {
        let mut go = None;
        ui.horizontal_wrapped(|ui| {
            if !levels.maps.is_empty() {
                egui::ComboBox::from_id_salt("level")
                    .selected_text(map.map_or("Show map", |p| &doc.rows[p.row].name))
                    .show_ui(ui, |ui| {
                        for m in &levels.maps {
                            if ui
                                .selectable_label(m.row == selected, &doc.rows[m.row].name)
                                .clicked()
                            {
                                go = Some(m.row);
                            }
                        }
                    });
            }
            if has_texture || map.is_some() {
                if ui.button("Fit").clicked() {
                    self.reset();
                }
                ui.weak("Drag to pan · scroll to zoom");
            }
        });
        go
    }
    fn reset(&mut self) {
        self.pan = Vec2::ZERO;
        self.zoom = 1.;
    }
}

fn upload(ui: &Ui, texture: &Texture) -> TextureHandle {
    let image = &texture.image;
    let rgba = egui::ColorImage::from_rgba_premultiplied(
        [image.width as usize, image.height as usize],
        &image.premultiplied_rgba,
    );
    ui.ctx()
        .load_texture("level-texture", rgba, egui::TextureOptions::NEAREST)
}

fn draw(ui: &Ui, rect: Rect, plan: &Plan, c: WorkbenchColors, pan: Vec2, zoom: f32, limit: usize) {
    let p = ui.painter_at(rect);
    let center = (Vec2::from(plan.min) + Vec2::from(plan.max)) / 2.;
    let size = (Vec2::from(plan.max) - Vec2::from(plan.min)).max(Vec2::splat(0.001));
    let scale = (rect.size() / size).min_elem() * 0.92 * zoom;
    let map = |point| rect.center() + pan + (Vec2::from(point) - center) * vec2(scale, -scale);
    let step = plan.edges.len().div_ceil(limit).max(1);
    for edge in plan.edges.iter().step_by(step) {
        let [a, b] = edge.map(map);
        if Rect::from_two_pos(a, b).intersects(rect) {
            p.line_segment([a, b], (1.2, c.accent));
        }
    }
}

pub(super) fn strip(ui: &Ui, rect: Rect, levels: &Levels, c: WorkbenchColors) {
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 3., c.recessed);
    let mut right = rect;
    if let Some(plan) = levels.maps.first() {
        let mut left = rect;
        left.max.x -= rect.width() * 0.45;
        draw(ui, left, plan, c, Vec2::ZERO, 1., 2048);
        right.min.x = left.max.x + 4.;
    }
    let label = format!(
        "Plans {} · Textures {}",
        levels.maps.len(),
        levels.textures.len()
    );
    p.text(
        right.left_top(),
        Align2::LEFT_TOP,
        label,
        FontId::proportional(12.),
        c.text_primary,
    );
    let side = (right.height() - 20.).min(right.width() / 3. - 3.).max(0.);
    if side < 4. {
        return;
    }
    for (i, t) in levels.textures.iter().take(3).enumerate() {
        let at = right.min + vec2(i as f32 * (side + 3.), 18.);
        swatch(&p, Rect::from_min_size(at, Vec2::splat(side)), t);
    }
}

// Small fixed-cost swatches avoid allocating permanent GPU textures for directory rows.
fn swatch(p: &egui::Painter, r: Rect, t: &Texture) {
    let image = &t.image;
    let mut mesh = egui::Mesh::default();
    let cell = r.size() / 16.;
    for y in 0..16 {
        for x in 0..16 {
            let offset =
                ((y * image.height / 16 * image.width + x * image.width / 16) * 4) as usize;
            let px = &image.premultiplied_rgba[offset..];
            let color = Color32::from_rgba_premultiplied(px[0], px[1], px[2], px[3]);
            let at = r.min + cell * vec2(x as f32, y as f32);
            mesh.add_colored_rect(Rect::from_min_size(at, cell), color);
        }
    }
    p.add(mesh);
}
