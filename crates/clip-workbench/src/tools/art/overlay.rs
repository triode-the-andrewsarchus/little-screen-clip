use super::{Tool, measure::*};
use egui::{
    Color32, ColorImage, Context, Key, Pos2, Rect, StrokeKind, TextureHandle, Ui, Vec2, ViewportId,
    pos2, vec2,
};
use std::sync::Arc;

const ACCENT: Color32 = Color32::from_rgb(95, 211, 255);
const DARK: Color32 = Color32::from_rgb(20, 25, 31);

pub(super) struct Overlay {
    image: Arc<ColorImage>,
    texture: TextureHandle,
    tool: Tool,
    composition: super::guides::Guides,
    frame: Option<Rect>,
    start: Option<Pixel>,
    cursor: Pixel,
    pub result: Option<Option<Region>>,
}

impl Overlay {
    pub fn new(
        ctx: &Context,
        image: Arc<ColorImage>,
        tool: Tool,
        composition: super::guides::Guides,
    ) -> Self {
        let texture = ctx.load_texture("art_capture", image.clone(), egui::TextureOptions::NEAREST);
        Self {
            texture,
            composition,
            frame: None,
            cursor: Pixel(image.size[0] / 2, image.size[1] / 2),
            image,
            tool,
            start: None,
            result: None,
        }
    }
    fn anchor(&self) -> Option<Pixel> {
        self.start.filter(|_| self.tool != Tool::Palette)
    }
    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx();
        if self.result.is_some() {
            return;
        }
        if ctx.input(|i| {
            i.viewport().close_requested()
                || i.key_pressed(Key::Escape)
                || i.pointer.secondary_clicked()
        }) {
            self.finish(ctx, None);
            return;
        }
        let screen = ui.max_rect();
        let size = self.texture.size_vec2();
        let area =
            Rect::from_center_size(screen.center(), size * (screen.size() / size).min_elem());
        let p = ui.painter();
        p.rect_filled(screen, 0., DARK);
        p.image(
            self.texture.id(),
            area,
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
            Color32::WHITE,
        );
        if self.tool == Tool::Guides {
            let response = ui.interact(
                area,
                ui.scope_id().with("guide_frame"),
                egui::Sense::click_and_drag(),
            );
            if response.double_clicked() {
                self.frame = None;
            }
            if response.dragged()
                && let Some((a, b)) =
                    ui.input(|i| i.pointer.press_origin().zip(i.pointer.interact_pos()))
            {
                let frame = Rect::from_two_pos(a, b).intersect(area);
                if frame.width() > 10. && frame.height() > 10. {
                    self.frame = Some(frame);
                }
            }
            self.composition.paint(ui, self.frame.unwrap_or(area));
            egui::Area::new(egui::Id::unique("composition_controls"))
                .fixed_pos(area.min + vec2(12., 12.))
                .show(ctx, |ui| {
                    egui::Frame::group(ui.style())
                        .fill(ui.visuals().panel_fill)
                        .show(ui, |ui| {
                            self.composition.controls(ui);
                        });
                });
            return;
        }
        ctx.set_cursor_icon(egui::CursorIcon::None);
        self.input(ctx, area);
        let at = |Pixel(x, y)| {
            area.min + (vec2(x as f32, y as f32) + Vec2::splat(0.5)) * area.size() / size
        };
        let cursor = at(self.cursor);
        let rect = self
            .anchor()
            .map(|start| Rect::from_two_pos(at(start), cursor).expand2(area.size() / size * 0.5));
        let painter = p.with_clip_rect(area);
        guides(&painter, area, cursor);
        if let Some(rect) = rect {
            painter.rect_stroke(rect, 0., (3., Color32::BLACK), StrokeKind::Outside);
            painter.rect_stroke(rect, 0., (1.5, ACCENT), StrokeKind::Outside);
            if self.tool == Tool::Ruler {
                ticks(&painter, rect, area.width() / size.x);
                if let Some(start) = self.start {
                    painter.line_segment([at(start), cursor], (1., ACCENT));
                }
            }
        }
        self.loupe(p, screen, cursor);
    }
    fn finish(&mut self, ctx: &Context, region: Option<Region>) {
        self.result = Some(region);
        ctx.request_repaint_of(ViewportId::ROOT);
    }
    fn input(&mut self, ctx: &Context, area: Rect) {
        let [w, h] = self.image.size;
        let mut done = false;
        ctx.input(|i| {
            for event in &i.events {
                match event {
                    egui::Event::PointerMoved(pos) => self.cursor = Pixel::at(*pos, area, [w, h]),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        ..
                    } if area.contains(*pos) => {
                        self.cursor = Pixel::at(*pos, area, [w, h]);
                        self.start = Some(self.cursor);
                    }
                    _ => {}
                }
            }
            let step = if i.modifiers.shift { 10 } else { 1 };
            for (key, dx, dy) in [
                (Key::ArrowUp, 0, -1),
                (Key::ArrowDown, 0, 1),
                (Key::ArrowLeft, -1, 0),
                (Key::ArrowRight, 1, 0),
            ] {
                if i.key_pressed(key) {
                    self.cursor.0 = self.cursor.0.saturating_add_signed(dx * step).min(w - 1);
                    self.cursor.1 = self.cursor.1.saturating_add_signed(dy * step).min(h - 1);
                }
            }
            done = i.pointer.primary_released() && self.start.is_some();
            if i.key_pressed(Key::Enter) {
                if self.start.is_some() || self.tool != Tool::Ruler {
                    done = true;
                } else {
                    self.start = Some(self.cursor);
                }
            }
        });
        if done {
            self.finish(
                ctx,
                Some(Region(self.anchor().unwrap_or(self.cursor), self.cursor)),
            );
        }
    }
    fn loupe(&self, p: &egui::Painter, screen: Rect, point: Pos2) {
        let Pixel(x, y) = self.cursor;
        let color = self.cursor.color(&self.image);
        let label = match self.anchor() {
            Some(a) => {
                let region = Region(a, self.cursor);
                let mut label = region.describe();
                if self.tool == Tool::Ruler {
                    label += &format!("\n{:.2} px apart", region.distance());
                }
                label
            }
            None => format!("{x}, {y} px"),
        };
        let prompt = match (self.tool, self.start) {
            (_, Some(_)) if !p.ctx().input(|i| i.pointer.primary_down()) => "Enter to finish",
            (_, Some(_)) => "Release to finish",
            (Tool::Palette, None) => "Pick node color",
            (Tool::Ruler, None) => "Drag to measure",
            (_, None) => "Click or drag",
        };
        let size = vec2(301., 135.);
        let start = self.start.unwrap_or(self.cursor);
        let axis = |v: f32, end: f32, len: f32, prefer_before: bool| {
            if v + len + 24. <= end && (!prefer_before || v < len + 24.) {
                v + 20.
            } else {
                v - len - 20.
            }
        };
        let panel = Rect::from_min_size(
            pos2(
                axis(point.x, screen.right(), size.x, start.0 > x),
                axis(point.y, screen.bottom(), size.y, start.1 > y),
            ),
            size,
        );
        p.rect_filled(panel, 8., DARK);
        p.rect_stroke(panel, 8., (1., ACCENT), StrokeKind::Inside);
        let grid = panel.min + vec2(12., 12.);
        for row in 0..11 {
            for col in 0..11 {
                let cell = Rect::from_min_size(
                    grid + vec2(col as f32, row as f32) * 10.,
                    Vec2::splat(10.),
                );
                let sample = Pixel((x + col).wrapping_sub(5), (y + row).wrapping_sub(5));
                if sample.0 < self.image.size[0] && sample.1 < self.image.size[1] {
                    p.rect_filled(cell, 0., sample.color(&self.image));
                }
            }
        }
        let center = Rect::from_min_size(grid + Vec2::splat(50.), Vec2::splat(10.));
        p.rect_stroke(center, 0., (3., Color32::BLACK), StrokeKind::Outside);
        p.rect_stroke(center, 0., (1.5, Color32::WHITE), StrokeKind::Outside);
        let text = |dy, s: &str, tint| {
            p.text(
                panel.min + vec2(135., dy),
                egui::Align2::LEFT_TOP,
                s,
                egui::FontId::monospace(14.),
                tint,
            )
        };
        text(10., prompt, ACCENT);
        text(36., &label, Color32::WHITE);
        if self.tool != Tool::Ruler {
            text(65., &hex(color), Color32::WHITE);
            p.rect_filled(
                Rect::from_min_size(panel.min + vec2(220., 64.), vec2(61., 22.)),
                4.,
                color,
            );
        }
        text(103., "Esc to cancel", Color32::LIGHT_GRAY);
    }
}

fn guides(p: &egui::Painter, area: Rect, at: Pos2) {
    for end in [
        pos2(area.left(), at.y),
        pos2(area.right(), at.y),
        pos2(at.x, area.top()),
        pos2(at.x, area.bottom()),
    ] {
        if end.distance(at) > 4. {
            let start = at + (end - at).normalized() * 4.;
            p.line_segment([start, end], (3., Color32::from_black_alpha(155)));
            p.line_segment([start, end], (1., Color32::WHITE));
        }
    }
}
fn ticks(p: &egui::Painter, rect: Rect, scale: f32) {
    let step = if scale < 0.4 { 50. } else { 10. } * scale;
    for (along, outward, length) in [
        (Vec2::X, -Vec2::Y, rect.width()),
        (Vec2::Y, -Vec2::X, rect.height()),
    ] {
        for n in 0..=(length / step) as usize {
            let from = rect.min + along * step * n as f32;
            let to = from + outward * if n % 5 == 0 { 12. } else { 6. };
            p.line_segment([from, to], (3., Color32::BLACK));
            p.line_segment([from, to], (1.5, ACCENT));
        }
    }
}
