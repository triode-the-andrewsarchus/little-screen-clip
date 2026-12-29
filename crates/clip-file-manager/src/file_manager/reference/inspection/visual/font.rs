use super::*;
const SAMPLE: &str = "Aa Bb Cc 0123456789";

#[derive(Default)]
pub(super) struct Specimen {
    sample: String,
    atlas: Option<egui::TextureHandle>,
    codes: Vec<u32>,
}

impl Specimen {
    pub(super) fn show(&mut self, ui: &mut Ui, font: &BitmapFont, height: f32, c: WorkbenchColors) {
        let texture = self.atlas.get_or_insert_with(|| {
            self.codes = font.glyphs.keys().copied().collect();
            self.sample = if SAMPLE
                .chars()
                .any(|ch| font.glyphs.contains_key(&(ch as u32)))
            {
                SAMPLE.to_string()
            } else {
                self.codes
                    .iter()
                    .filter_map(|&id| char::from_u32(id))
                    .filter(|ch| !ch.is_control())
                    .take(16)
                    .collect()
            };
            let pixels = font
                .mask
                .iter()
                .map(|v| Color32::from_white_alpha(*v))
                .collect();
            let image = egui::ColorImage::new([font.width, font.height], pixels);
            ui.ctx()
                .load_texture("bitmap-glyphs", image, egui::TextureOptions::NEAREST)
        });
        ui.add(
            egui::TextEdit::singleline(&mut self.sample)
                .hint_text("Type a specimen")
                .char_limit(128),
        );
        let atlas = Atlas {
            font,
            texture: texture.id(),
            color: c.text_primary,
        };
        atlas.line(ui, &self.sample, (height * 0.28).clamp(20., 54.));
        atlas.grid(
            ui,
            &self.codes,
            (height * 0.72).max(42.),
            &mut self.sample,
            c,
        );
    }
}

struct Atlas<'a> {
    font: &'a BitmapFont,
    texture: egui::TextureId,
    color: Color32,
}
impl Atlas<'_> {
    fn paint(&self, p: &egui::Painter, g: &Glyph, r: Rect) {
        if !r.is_positive() {
            return;
        }
        let size = vec2(self.font.width as f32, self.font.height as f32);
        let min = vec2(g.x as f32, g.y as f32) / size;
        let uv = Rect::from_min_size(min.to_pos2(), vec2(g.width as f32, g.height as f32) / size);
        p.image(self.texture, r, uv, self.color);
    }

    fn line(&self, ui: &mut Ui, text: &str, height: f32) {
        let rect = area(ui, height);
        let p = ui.painter_at(rect);
        let scale = height / f32::from((self.font.ascent + self.font.descent).max(1));
        let mut x = rect.left();
        let y = rect.top() + f32::from(self.font.ascent) * scale;
        for ch in text.chars() {
            if x >= rect.right() {
                break;
            }
            let Some(g) = self.font.glyphs.get(&(ch as u32)) else {
                p.text(
                    pos2(x, rect.center().y),
                    Align2::LEFT_CENTER,
                    "□",
                    FontId::monospace(height / 2.),
                    self.color,
                );
                x += height / 2.;
                continue;
            };
            let origin = pos2(x + f32::from(g.left) * scale, y - f32::from(g.top) * scale);
            self.paint(
                &p,
                g,
                Rect::from_min_size(origin, vec2(g.width as f32, g.height as f32) * scale),
            );
            x += f32::from(g.advance) * scale;
        }
    }

    fn grid(&self, ui: &mut Ui, codes: &[u32], height: f32, text: &mut String, c: WorkbenchColors) {
        let columns = (ui.available_width() / 51.).floor().max(1.) as usize;
        egui::ScrollArea::vertical()
            .id_salt("glyph-grid")
            .max_height(height)
            .min_scrolled_height(0.)
            .show_rows(ui, 46., codes.len().div_ceil(columns), |ui, rows| {
                for row in rows {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.;
                        for &code in codes.iter().skip(row * columns).take(columns) {
                            let g = &self.font.glyphs[&code];
                            let (rect, response) =
                                ui.allocate_exact_size(vec2(46., 46.), egui::Sense::click());
                            let p = ui.painter_at(rect);
                            p.rect_filled(
                                rect,
                                2.,
                                if response.hovered() {
                                    c.hover
                                } else {
                                    c.recessed
                                },
                            );
                            let size = vec2(g.width as f32, g.height as f32);
                            let scale = 29. / size.max_elem().max(1.);
                            self.paint(
                                &p,
                                g,
                                Rect::from_center_size(rect.center() - vec2(0., 6.), size * scale),
                            );
                            p.text(
                                rect.center_bottom(),
                                Align2::CENTER_BOTTOM,
                                format!("{code:04X}"),
                                FontId::monospace(10.),
                                c.text_secondary,
                            );
                            if response
                                .on_hover_text(format!(
                                    "U+{code:04X} · {} × {} · advance {}",
                                    g.width, g.height, g.advance
                                ))
                                .clicked()
                                && let Some(ch) = char::from_u32(code)
                                && !ch.is_control()
                                && text.chars().count() < 128
                            {
                                text.push(ch);
                            }
                        }
                    });
                }
            });
    }
}
pub(super) fn strip(ui: &Ui, rect: Rect, font: &BitmapFont, c: WorkbenchColors) {
    let p = ui.painter_at(rect);
    let mut x = rect.left();
    let sample = SAMPLE
        .chars()
        .filter_map(|ch| font.glyphs.get(&(ch as u32)));
    for g in sample.chain(font.glyphs.values().take(24)).take(18) {
        if x >= rect.right() {
            break;
        }
        if g.width == 0 || g.height == 0 {
            continue;
        }
        let scale = (rect.height() * 0.78 / g.height as f32).min(4.);
        let step = g.width.max(g.height).div_ceil(32);
        let y0 = rect.center().y - g.height as f32 * scale / 2.;
        for row in (0..g.height).step_by(step) {
            let base = (g.y + row) * font.width + g.x;
            let mut start = None;
            for col in (0..g.width).step_by(step).chain([g.width]) {
                if col < g.width && font.mask[base + col] > 0 {
                    start.get_or_insert(col);
                } else if let Some(left) = start.take() {
                    let top = pos2(x + left as f32 * scale, y0 + row as f32 * scale);
                    let size = vec2((col - left) as f32, step as f32) * scale;
                    p.rect_filled(Rect::from_min_size(top, size), 0., c.text_primary);
                }
            }
        }
        x += g.width as f32 * scale + 5.;
    }
}
