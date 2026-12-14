use super::super::super::palette::artwork::Mapping;
use super::*;
use egui::{Rect, Sense, pos2};
use image::imageops;
use little_clip_ops::creative_fx::DitherMethod;

#[derive(Clone, PartialEq)]
struct Settings {
    mode: usize,
    short: u32,
    quantize: bool,
    method: DitherMethod,
    tile: [u32; 2],
    frame: u32,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: 0,
            short: 96,
            quantize: true,
            method: DitherMethod::Bayer4x4,
            tile: [32, 32],
            frame: 0,
        }
    }
}
#[derive(Clone)]
struct Render {
    source: Source,
    options: Settings,
    colors: Vec<Rgb>,
    ctx: Context,
}
impl PartialEq for Render {
    fn eq(&self, b: &Self) -> bool {
        self.source == b.source && self.options == b.options && self.colors == b.colors
    }
}
impl Render {
    fn run(&self, cancel: &AtomicBool) -> Result<RgbaImage, String> {
        let src = &*self.source.0;
        let opt = &self.options;
        if opt.mode == 1 {
            let [w, h] = opt.tile;
            let cols = src.width() / w;
            let x = (opt.frame % cols) * w;
            let y = (opt.frame / cols) * h;
            return Ok(imageops::crop_imm(src, x, y, w, h).to_image());
        }
        let scale = opt.short as f64 / f64::from(src.width().max(src.height()));
        let size = |v: u32| (scale * f64::from(v)).round().max(1.) as u32;
        let out = imageops::resize(
            src,
            size(src.width()),
            size(src.height()),
            imageops::FilterType::Nearest,
        );
        if !opt.quantize || self.colors.is_empty() {
            return Ok(out);
        }
        Mapping {
            colors: self.colors.clone(),
            method: opt.method,
        }
        .apply(&out, cancel)
    }
    fn preview(self, cancel: &AtomicBool) -> Result<TextureHandle, String> {
        Ok(texture(&self.ctx, &self.run(cancel)?))
    }
}
pub(super) struct Studio {
    settings: Settings,
    undo: Undoer<Settings>,
    repeat: usize,
    grid: bool,
    play: bool,
    fps: f32,
    scale: u32,
    last: f64,
    preview: Cache<Render, TextureHandle>,
}
impl Default for Studio {
    fn default() -> Self {
        Self {
            settings: Settings::default(),
            undo: Undoer::default(),
            repeat: 0,
            grid: false,
            play: false,
            fps: 8.,
            scale: 1,
            last: 0.,
            preview: Cache::default(),
        }
    }
}
impl Studio {
    pub(super) fn show(&mut self, ui: &mut Ui, a: &Artwork, h: f32, files: &mut Files) {
        ui.horizontal_wrapped(|ui| {
            choices(ui, &mut self.settings.mode, &["Pixelate", "Sprite sheet"]);
            ui.separator();
            choices(
                ui,
                &mut self.repeat,
                &["Single", "Tile 3 × 3", "Tile 5 × 5"],
            );
            ui.checkbox(&mut self.grid, "Pixel grid");
            if !self.play {
                history(ui, &mut self.undo, &mut self.settings);
            }
        });
        if self.settings.mode == 1 {
            self.frames(ui, a);
        } else {
            self.play = false;
            ui.horizontal_wrapped(|ui| {
                ui.add(egui::Slider::new(&mut self.settings.short, 4..=512).text("Long edge · px"));
                ui.checkbox(&mut self.settings.quantize, "Extracted palette");
                if self.settings.quantize {
                    for &m in DitherMethod::all() {
                        ui.selectable_value(&mut self.settings.method, m, m.label());
                    }
                }
            });
        }
        let key = Render {
            source: Source(a.full.clone()),
            options: self.settings.clone(),
            colors: a.seeds.clone(),
            ctx: ui.ctx().clone(),
        };
        let ready = self
            .preview
            .get(ui, false, key.clone(), Render::preview)
            .cloned()
            .or_else(|| self.preview.updating().map(|(_, v)| v.clone()));
        let (mut rect, _) = ui.allocate_exact_size(
            vec2(ui.available_width(), (h - 140.).clamp(160., 790.)),
            Sense::hover(),
        );
        ui.painter()
            .rect_filled(rect, 6., ui.visuals().extreme_bg_color);
        if self.settings.mode == 1 {
            let mut sheet = rect;
            sheet.max.x = rect.center().x - 5.;
            rect.min.x = rect.center().x + 5.;
            self.select_tile(ui, sheet, a);
        }
        if let Some(texture) = ready {
            self.draw(ui, rect, &texture);
            ui.horizontal_wrapped(|ui| {
                let [w, h] = texture.size();
                ui.add(egui::Slider::new(&mut self.scale, 1..=8).text("Export scale"));
                let scale = self.scale;
                ui.label(format!(
                    "{} × {} px",
                    w * scale as usize,
                    h * scale as usize
                ));
                ui.add_enabled_ui(
                    !self.play && self.preview.updating().is_none() && key.options == self.settings,
                    |ui| {
                        files.png_export(ui, "sprite.png", move |cancel| {
                            let img = key.run(cancel)?;
                            Ok(imageops::resize(
                                &img,
                                img.width() * scale,
                                img.height() * scale,
                                imageops::FilterType::Nearest,
                            ))
                        })
                    },
                );
            });
        }
    }
    fn select_tile(&mut self, ui: &mut Ui, area: Rect, a: &Artwork) {
        let source = vec2(a.full.width() as f32, a.full.height() as f32);
        let scale = (area.size() / source).min_elem();
        let r = Rect::from_center_size(area.center(), source * scale);
        ui.painter().image(
            a.original.id(),
            r,
            Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
            Color32::WHITE,
        );
        let pick = ui
            .interact(r, ui.scope_id().with("sheet"), Sense::click_and_drag())
            .on_hover_cursor(egui::CursorIcon::Crosshair);
        let [w, h] = self.settings.tile;
        let cols = a.full.width() / w;
        let rows = a.full.height() / h;
        let tile = vec2(w as f32, h as f32) * scale;
        if (pick.clicked() || pick.dragged())
            && let Some(pos) = pick.interact_pointer_pos()
        {
            let p = (pos - r.min) / tile;
            self.settings.frame = (p.y as u32).min(rows - 1) * cols + (p.x as u32).min(cols - 1);
            self.play = false;
        }
        let i = self.settings.frame;
        let top = r.min + vec2((i % cols) as f32, (i / cols) as f32) * tile;
        let frame = Rect::from_min_size(top, tile);
        ui.painter()
            .rect_stroke(frame, 0., (3., Color32::BLACK), egui::StrokeKind::Middle);
        ui.painter()
            .rect_stroke(frame, 0., (1.5, Color32::WHITE), egui::StrokeKind::Middle);
    }
    fn frames(&mut self, ui: &mut Ui, a: &Artwork) {
        ui.horizontal_wrapped(|ui| {
            let opt = &mut self.settings;
            for ((v, max), label) in opt
                .tile
                .iter_mut()
                .zip([a.full.width(), a.full.height()])
                .zip(["Width", "Height"])
            {
                *v = (*v).clamp(1, max.min(512));
                ui.label(label);
                ui.add(
                    egui::DragValue::new(v)
                        .range(1..=max.min(512))
                        .suffix(" px"),
                );
            }
            let [w, h] = opt.tile;
            let (cols, rows) = (a.full.width() / w, a.full.height() / h);
            let count = cols * rows;
            opt.frame = opt.frame.min(count - 1);
            ui.label(format!("{cols} × {rows} frames"));
            ui.add(
                egui::DragValue::new(&mut opt.frame)
                    .range(0..=count - 1)
                    .prefix("Frame "),
            );
            ui.toggle_value(&mut self.play, "Play");
            ui.add(
                egui::DragValue::new(&mut self.fps)
                    .range(1.0..=30.)
                    .suffix(" fps"),
            );
            if self.play {
                let now = ui.input(|i| i.time);
                if now - self.last >= 1. / f64::from(self.fps) {
                    self.last = now;
                    opt.frame = (opt.frame + 1) % count;
                }
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(16));
            }
            if !a.full.width().is_multiple_of(w) || !a.full.height().is_multiple_of(h) {
                ui.weak("Partial tiles omitted");
            }
        });
    }
    fn draw(&self, ui: &mut Ui, rect: Rect, texture: &TextureHandle) {
        let n = 1 + self.repeat * 2;
        let scale = (rect.size() / texture.size_vec2()).min_elem() / n as f32;
        let size = texture.size_vec2() * scale;
        let base = rect.center() - size * (n as f32 * 0.5);
        let uv = Rect::from_min_max(pos2(0., 0.), pos2(1., 1.));
        for x in 0..n {
            for y in 0..n {
                let r = Rect::from_min_size(base + vec2(x as f32, y as f32) * size, size);
                ui.painter().image(texture.id(), r, uv, Color32::WHITE);
                if self.grid && scale >= 4. {
                    let stroke = (1., Color32::from_black_alpha(90));
                    for x in 1..texture.size()[0] {
                        ui.painter()
                            .vline(r.left() + x as f32 * scale, r.y_range(), stroke);
                    }
                    for y in 1..texture.size()[1] {
                        ui.painter()
                            .hline(r.x_range(), r.top() + y as f32 * scale, stroke);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[test]
fn frame_selection_is_row_major() {
    let source = RgbaImage::from_fn(6, 4, |x, y| image::Rgba([x as u8, y as u8, 0, 255]));
    let request = Render {
        source: Source(Arc::new(source)),
        options: Settings {
            mode: 1,
            tile: [2, 2],
            frame: 4,
            ..Default::default()
        },
        colors: vec![],
        ctx: Context::default(),
    };
    let frame = request.run(&AtomicBool::new(false)).unwrap();
    assert_eq!(frame.dimensions(), (2, 2));
    assert_eq!(frame.get_pixel(0, 0).0, [2, 2, 0, 255]);
}
