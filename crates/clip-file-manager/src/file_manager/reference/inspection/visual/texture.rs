use super::*;
const CHANNELS: [&str; 6] = ["RGBA", "RGB", "R", "G", "B", "A"];
const FACES: [&str; 7] = ["Cross", "+X", "−X", "+Y", "−Y", "+Z", "−Z"];
const CROSS: [(usize, usize); 6] = [(2, 1), (0, 1), (1, 0), (1, 2), (1, 1), (3, 1)];

#[derive(Default)]
pub(super) struct Selection {
    mip: usize,
    layer: usize,
    channel: usize,
    face: usize,
    handles: Vec<egui::TextureHandle>,
}
impl Selection {
    fn controls(&mut self, ui: &mut Ui, t: &Texture) {
        ui.horizontal_wrapped(|ui| {
            if t.mips.len() > 1 {
                ui.add(egui::Slider::new(&mut self.mip, 0..=t.mips.len() - 1).text("Mip"));
            }
            let m = &t.mips[self.mip];
            ui.monospace(format!("{} × {} · {}", m.width, m.height, t.format));
            if t.layers > 1 {
                ui.add(
                    egui::Slider::new(&mut self.layer, 0..=t.layers - 1).text(if t.frames {
                        "Frame"
                    } else {
                        "Layer"
                    }),
                );
            }
            for (i, name) in CHANNELS.iter().enumerate() {
                ui.selectable_value(&mut self.channel, i, *name);
            }
            if t.faces > 1 {
                ui.separator();
                for (i, name) in FACES.iter().enumerate() {
                    ui.selectable_value(&mut self.face, i, *name);
                }
            }
        });
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        t: &Texture,
        height: f32,
        c: WorkbenchColors,
        selected: Option<usize>,
    ) -> Option<usize> {
        if t.mips.is_empty() {
            return None;
        }
        let prev = (self.layer, self.mip, self.channel);
        // Row zero describes the encoding. Subsequent rows each select a mip.
        if t.mip_rows
            && let Some(row @ 1..) = selected
        {
            self.mip = (row - 1).min(t.mips.len() - 1);
        }
        let initial = self.mip;
        self.controls(ui, t);
        if self.handles.is_empty() || prev != (self.layer, self.mip, self.channel) {
            let start = self.layer * t.faces;
            self.handles = t.mips[self.mip].surfaces[start..start + t.faces]
                .iter()
                .map(|s| {
                    ui.ctx().load_texture(
                        "texture-face",
                        channel(s, self.channel),
                        egui::TextureOptions::NEAREST,
                    )
                })
                .collect();
        }
        let rect = area(ui, height);
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 3., c.recessed);
        if t.faces == 6 && self.face == 0 {
            let step = (rect.width() / 4.).min(rect.height() / 3.);
            let origin = rect.center() - vec2(2. * step, 1.5 * step);
            for (handle, (x, y)) in self.handles.iter().zip(CROSS) {
                let offset = vec2(x as f32 * step, y as f32 * step);
                draw(
                    &p,
                    Rect::from_min_size(origin + offset, vec2(step, step)),
                    handle,
                    c,
                );
            }
        } else {
            draw(&p, rect, &self.handles[self.face.saturating_sub(1)], c);
        }
        (t.mip_rows && initial != self.mip).then_some(self.mip + 1)
    }
}
fn channel(source: &image::RgbaImage, channel: usize) -> egui::ColorImage {
    let size = [source.width() as usize, source.height() as usize];
    let pixels = source
        .pixels()
        .map(|p| {
            let [r, g, b, a] = p.0;
            match channel {
                0 => Color32::from_rgba_unmultiplied(r, g, b, a),
                1 => Color32::from_rgb(r, g, b),
                ch => Color32::from_gray(p.0[ch - 2]),
            }
        })
        .collect();
    egui::ColorImage::new(size, pixels)
}
fn draw(p: &egui::Painter, rect: Rect, handle: &egui::TextureHandle, c: WorkbenchColors) {
    let size = handle.resolution_vec2();
    let r = Rect::from_center_size(rect.center(), size * (rect.size() / size).min_elem());
    let check = (r.size().max_elem() / 32.).max(7.);
    let painter = p.with_clip_rect(r);
    for y in 0..(r.height() / check).ceil() as usize {
        for x in (y % 2..(r.width() / check).ceil() as usize).step_by(2) {
            painter.rect_filled(
                Rect::from_min_size(r.min + vec2(x as f32, y as f32) * check, vec2(check, check)),
                0.,
                c.raised,
            );
        }
    }
    p.image(
        handle.id(),
        r,
        Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
        Color32::WHITE,
    );
}
pub(super) fn strip(ui: &Ui, rect: Rect, t: &Texture, c: WorkbenchColors) {
    let p = ui.painter_at(rect);
    let text = if let Some(first) = t.mips.first() {
        format!(
            "{} × {}  ·  {}  ·  {} mips  ·  {} {}  ·  {} faces",
            first.width,
            first.height,
            t.format,
            t.mips.len(),
            t.layers,
            if t.frames { "frames" } else { "layers" },
            t.faces
        )
    } else {
        format!("{}  ·  metadata only", t.format)
    };
    p.text(
        rect.min,
        Align2::LEFT_TOP,
        text,
        FontId::proportional(13.),
        c.text_primary,
    );
    let mut cursor = rect.left() + 1.;
    for (i, mip) in t.mips.iter().enumerate() {
        let width = (rect.height() - 22.).clamp(8., 72.) / (1usize << i) as f32;
        let width = width.max(3.);
        let height =
            (width * mip.height as f32 / mip.width as f32).clamp(2., rect.height().max(2.));
        let r = Rect::from_min_size(
            pos2(cursor, rect.bottom() - height - 1.),
            vec2(width, height),
        );
        p.rect_filled(r, 1., if i == 0 { c.accent } else { c.link });
        cursor += width + 3.;
    }
}

#[test]
fn independent_channels_keep_rgb_of_transparent_texels() {
    let image = image::RgbaImage::from_pixel(1, 1, image::Rgba([20, 55, 90, 0]));
    assert_eq!(
        channel(&image, 1).pixels()[0],
        Color32::from_rgb(20, 55, 90)
    );
    assert_eq!(channel(&image, 3).pixels()[0], Color32::from_gray(55));
    assert_eq!(channel(&image, 5).pixels()[0], Color32::BLACK);
}
