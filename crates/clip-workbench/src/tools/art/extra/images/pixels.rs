use super::super::super::palette::artwork::Mapping;
use super::*;
use crate::tools::view::{number_size, value_slider};
use egui::{Rect, Sense, pos2};
use image::imageops;
use little_clip_ops::creative_fx::DitherMethod;

#[derive(Clone, PartialEq)]
struct Settings {
    mode: usize,
    edge: u32,
    quantize: bool,
    method: DitherMethod,
    tile: [u32; 2],
    frame: u32,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: 0,
            edge: 96,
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
            if w == 0 || h == 0 || w > src.width() || h > src.height() {
                return Err("Choose a tile that fits within the image.".into());
            }
            let cols = src.width() / w;
            if opt.frame / cols >= src.height() / h {
                return Err("Frame is outside the sprite sheet.".into());
            }
            let x = (opt.frame % cols) * w;
            let y = (opt.frame / cols) * h;
            return Ok(imageops::crop_imm(src, x, y, w, h).to_image());
        }
        let scale = opt.edge as f64 / f64::from(src.width().max(src.height()));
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
        crate::tools::layout::split(ui, h, 310., |ui, main| {
            self.controls(ui, a);
            let key = Render {
                source: Source(a.full.clone()),
                options: self.settings.clone(),
                colors: a.seeds.clone(),
                ctx: ui.ctx().clone(),
            };
            let ready = self
                .preview
                .get(main, false, key.clone(), Render::preview)
                .cloned()
                .or_else(|| {
                    self.preview
                        .updating()
                        .filter(|(old, _)| old.source == key.source)
                        .map(|(_, v)| v.clone())
                });
            main.horizontal_wrapped(|ui| {
                choices(
                    ui,
                    &mut self.repeat,
                    &["Single", "Tile 3 × 3", "Tile 5 × 5"],
                );
                ui.separator();
                ui.checkbox(&mut self.grid, "Pixel grid");
                if !self.play {
                    history(ui, &mut self.undo, &mut self.settings);
                }
            });
            let (mut rect, _) = main.allocate_exact_size(
                vec2(
                    main.available_width(),
                    (main.available_height() - 6.).max(175.),
                ),
                Sense::hover(),
            );
            main.painter()
                .rect_filled(rect, 6., main.visuals().extreme_bg_color);
            if key.options.mode == 1 && self.settings == key.options {
                let mut sheet = rect;
                sheet.max.x = rect.center().x - 5.;
                rect.min.x = rect.center().x + 5.;
                self.select_tile(main, sheet, a);
            }
            if let Some(texture) = ready {
                self.draw(main, rect, &texture);
                self.export(ui, files, key, texture.resolution());
            }
        });
    }
    fn controls(&mut self, ui: &mut Ui, a: &Artwork) {
        ui.horizontal(|ui| choices(ui, &mut self.settings.mode, &["Pixelate", "Sprite sheet"]));
        if self.settings.mode == 1 {
            self.frames(ui, a);
            return;
        }
        self.play = false;
        let opt = &mut self.settings;
        ui.horizontal(|ui| {
            ui.label("Long edge");
            ui.spacing_mut().slider_width = (ui.available_width() - 90.).max(55.);
            value_slider(ui, "888 px", &mut opt.edge, 96, |val| {
                egui::Slider::new(val, 4..=512)
                    .suffix(" px")
                    .logarithmic(true)
            });
        });
        ui.horizontal_wrapped(|ui| {
            for n in [16, 32, 64, 96, 128, 256] {
                ui.selectable_value(&mut opt.edge, n, n.to_string());
            }
        });
        ui.separator();
        ui.checkbox(&mut opt.quantize, "Use extracted palette");
        if opt.quantize {
            let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.), Sense::hover());
            let count = a.seeds.len().max(1) as f32;
            let x = |i: usize| bar.left() + bar.width() * i as f32 / count;
            for (i, &c) in a.seeds.iter().enumerate() {
                let r = Rect::from_x_y_ranges(x(i)..=x(i + 1), bar.y_range());
                ui.painter().rect_filled(r, 0., color(c));
                if ui
                    .interact(r, ui.scope_id().with(("color", i)), Sense::click())
                    .on_hover_text(format!("Copy {}", hex(color(c))))
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    ui.ctx().copy_text(hex(color(c)));
                }
            }
            ui.strong("Dithering");
            egui::ComboBox::from_id_salt("dither")
                .width(ui.available_width())
                .selected_text(opt.method.label())
                .show_ui(ui, |ui| {
                    for &m in DitherMethod::all() {
                        ui.selectable_value(&mut opt.method, m, m.label());
                    }
                });
        }
    }
    fn export(&mut self, ui: &mut Ui, files: &mut Files, key: Render, [w, h]: [usize; 2]) {
        ui.separator();
        ui.heading(if key.options.mode == 1 {
            "Export frame"
        } else {
            "Export image"
        });
        ui.horizontal(|ui| {
            ui.label("Scale");
            ui.spacing_mut().slider_width = (ui.available_width() - 75.).max(50.);
            ui.add(egui::Slider::new(&mut self.scale, 1..=8).suffix("×"));
        });
        let scale = self.scale;
        ui.monospace(format!(
            "{w} × {h}  →  {} × {} px",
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
        if self.play {
            ui.weak("Pause to save this frame.");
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
                        .min_size(number_size(ui, "888 px"))
                        .range(1..=max.min(512))
                        .suffix(" px"),
                );
            }
            let [w, h] = opt.tile;
            let (cols, rows) = (a.full.width() / w, a.full.height() / h);
            let count = cols * rows;
            opt.frame = opt.frame.min(count - 1);
            ui.end_row();
            ui.weak(format!("{cols} × {rows}  ·  {count} frames"));
            ui.end_row();
            if ui
                .add_enabled(opt.frame > 0, egui::Button::new("Prev"))
                .clicked()
            {
                opt.frame -= 1;
                self.play = false;
            }
            let mut number = opt.frame + 1;
            if ui
                .add(
                    egui::DragValue::new(&mut number)
                        .min_size(number_size(ui, &format!("Frame {count}")))
                        .range(1..=count)
                        .prefix("Frame "),
                )
                .changed()
            {
                opt.frame = number - 1;
                self.play = false;
            }
            if ui
                .add_enabled(opt.frame + 1 < count, egui::Button::new("Next"))
                .clicked()
            {
                opt.frame += 1;
                self.play = false;
            }
            ui.end_row();
            let action = if self.play { "Pause" } else { "Play" };
            ui.toggle_value(&mut self.play, action);
            ui.add(
                egui::DragValue::new(&mut self.fps)
                    .min_size(number_size(ui, "88.8 fps"))
                    .range(1.0..=30.)
                    .suffix(" fps"),
            );
            if self.play {
                let now = ui.input(|i| i.time);
                if !self.preview.is_pending() && now - self.last >= 1. / f64::from(self.fps) {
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
        let scale = (rect.size() / texture.resolution_vec2()).min_elem() / n as f32;
        let size = texture.resolution_vec2() * scale;
        let base = rect.center() - size * (n as f32 * 0.5);
        let uv = Rect::from_min_max(pos2(0., 0.), pos2(1., 1.));
        for x in 0..n {
            for y in 0..n {
                let r = Rect::from_min_size(base + vec2(x as f32, y as f32) * size, size);
                ui.painter().image(texture.id(), r, uv, Color32::WHITE);
                if self.grid && scale >= 3. {
                    let stroke = (1., Color32::from_black_alpha(90));
                    for x in 1..texture.resolution()[0] {
                        ui.painter()
                            .vline(r.left() + x as f32 * scale, r.y_range(), stroke);
                    }
                    for y in 1..texture.resolution()[1] {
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
    let mut request = Render {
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
    request.options.frame = 6;
    assert!(request.run(&AtomicBool::new(false)).is_err());
    request.options.tile = [0, 2];
    assert!(request.run(&AtomicBool::new(false)).is_err());
}
