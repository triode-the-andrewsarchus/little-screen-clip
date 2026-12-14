use super::*;
use egui::{Pos2, Rect, Sense, Vec2, pos2, vec2};

pub(super) struct View {
    mode: usize,
    zoom: f32,
    center: Vec2,
    split: f32,
    pub(super) gain: u8,
}
impl Default for View {
    fn default() -> Self {
        Self {
            mode: 0,
            zoom: 1.,
            center: Vec2::splat(0.5),
            split: 0.5,
            gain: 4,
        }
    }
}
impl View {
    pub(super) fn diff(&self) -> bool {
        self.mode == 4
    }
    pub(super) fn controls(&mut self, ui: &mut Ui, modes: &[&str]) {
        ui.horizontal_wrapped(|ui| {
            choices(ui, &mut self.mode, modes);
            if self.diff() {
                ui.add(
                    egui::Slider::new(&mut self.gain, 1..=32)
                        .suffix("×")
                        .text("Gain"),
                );
            }
            ui.separator();
            if ui.button("Fit").clicked() {
                self.zoom = 1.;
                self.center = Vec2::splat(0.5);
            }
            ui.add(
                egui::Slider::new(&mut self.zoom, 1.0..=64.)
                    .logarithmic(true)
                    .suffix("×"),
            );
            if self.mode == 3 {
                ui.strong("Hold Space for original");
            }
        });
    }
    pub(super) fn original(&mut self, ui: &mut Ui, art: &Artwork, height: f32) {
        let mode = std::mem::replace(&mut self.mode, 1);
        self.canvas(ui, art, None, None, (height - 34.).max(100.), None);
        self.mode = mode;
    }
    fn navigate(
        &mut self,
        ui: &mut Ui,
        outer: Rect,
        response: &egui::Response,
        a: &Artwork,
    ) -> (Rect, Rect) {
        let source = vec2(a.full.width() as f32, a.full.height() as f32);
        let size = source * (outer.size() / source).min_elem();
        if response.hovered()
            && let Some(pointer) = response.hover_pos()
        {
            let scroll = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y));
            let next = (self.zoom * (scroll * 0.006).exp()).clamp(1., 64.);
            self.center += (pointer - outer.center()) / size * (1. / self.zoom - 1. / next);
            self.zoom = next;
        }
        let scaled = size * self.zoom;
        let image = |c: Vec2| Rect::from_min_size(outer.center() - c * scaled, scaled);
        let old = image(self.center);
        let divider = egui::lerp(old.intersect(outer).x_range(), self.split);
        let split = self.mode == 0;
        let handle =
            Rect::from_center_size(pos2(divider, outer.center().y), vec2(22., outer.height()));
        let dragging = if split {
            let grab = ui
                .interact(handle, ui.scope_id().with("divider"), Sense::drag())
                .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
            if grab.dragged()
                && let Some(pos) = grab.interact_pointer_pos()
            {
                self.split = egui::remap_clamp(pos.x, old.intersect(outer).x_range(), 0.0..=1.0);
            }
            grab.dragged()
        } else {
            false
        };
        if response.dragged() && !dragging {
            self.center -= response.drag_delta() / scaled;
        }
        if response.double_clicked() {
            self.zoom = 1.;
            self.center = Vec2::splat(0.5);
        }
        let edge = (outer.size() * 0.5 / scaled).min(Vec2::splat(0.5));
        self.center = self.center.clamp(edge, Vec2::splat(1.) - edge);
        (image(self.center), handle)
    }
    pub(super) fn canvas(
        &mut self,
        ui: &mut Ui,
        a: &Artwork,
        b: Option<&RgbaImage>,
        target: Option<&TextureHandle>,
        height: f32,
        filter: Option<&Filter>,
    ) {
        let (outer, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
        let response = response.on_hover_cursor(egui::CursorIcon::Crosshair);
        let p = ui.painter_at(outer);
        p.rect_filled(outer, 5., ui.visuals().extreme_bg_color);
        let (r, handle) = self.navigate(ui, outer, &response, a);
        let split = self.mode == 0;
        let divider = handle.center().x;
        let uv = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
        let blink = self.mode == 3
            && !ui.ctx().text_edit_focused()
            && !egui::Popup::is_any_open(ui.ctx())
            && ui.input(|i| i.focused && i.key_down(egui::Key::Space));
        if split || self.mode == 1 || blink {
            let mut clip = outer;
            if split {
                clip.max.x = divider;
            }
            p.with_clip_rect(clip)
                .image(a.original.id(), r, uv, Color32::WHITE);
        }
        if self.mode != 1 && !blink {
            let mut clip = outer;
            if split {
                clip.min.x = divider;
            }
            if let Some(texture) = target {
                p.with_clip_rect(clip)
                    .image(texture.id(), r, uv, Color32::WHITE);
            } else {
                p.text(
                    clip.center(),
                    egui::Align2::CENTER_CENTER,
                    "Rendering…",
                    egui::FontId::proportional(15.),
                    ui.visuals().text_color(),
                );
            }
        }
        if split {
            let line = [pos2(divider, outer.top()), pos2(divider, outer.bottom())];
            p.line_segment(line, (3., Color32::BLACK));
            p.line_segment(line, (1., Color32::WHITE));
            p.circle_filled(handle.center(), 10., Color32::WHITE);
            p.text(
                handle.center(),
                egui::Align2::CENTER_CENTER,
                "↔",
                egui::FontId::proportional(16.),
                Color32::BLACK,
            );
        }
        inspect(ui, response.hover_pos(), r, a, b, filter, split);
    }
}

fn inspect(
    ui: &mut Ui,
    pointer: Option<Pos2>,
    r: Rect,
    a: &Artwork,
    b: Option<&RgbaImage>,
    filter: Option<&Filter>,
    split: bool,
) {
    if let Some(pos) = pointer.filter(|p| r.contains(*p)) {
        let uv = (pos - r.min) / r.size();
        let sample = |img: &RgbaImage| {
            let x = ((uv.x * img.width() as f32) as u32).min(img.width() - 1);
            let y = ((uv.y * img.height() as f32) as u32).min(img.height() - 1);
            (x, y, img.get_pixel(x, y).0)
        };
        let (x, y, a) = sample(&a.full);
        let other = if let Some(b) = b {
            sample(b).2
        } else if let Some(Filter::Vision(kind, pct)) = filter {
            simulate(a, *kind, *pct)
        } else {
            a
        };
        let code = |[r, g, b, a]: [u8; 4]| format!("#{r:02X}{g:02X}{b:02X}{a:02X}");
        let change = if b.is_some() || filter.is_some() {
            format!("    →   {}", code(other))
        } else {
            String::new()
        };
        ui.monospace(format!("x {x}   y {y}     {}{change}", code(a)));
    } else {
        ui.weak(if !split {
            "Scroll to zoom · drag to pan · double-click to fit"
        } else if filter.is_none() {
            "Original on the left · relit on the right · drag the divider"
        } else if b.is_some() {
            "A on the left · B on the right · hover to inspect original pixels"
        } else {
            "Original on the left · simulation on the right · hover to inspect pixels"
        });
    }
}
