use super::*;
use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Sense, StrokeKind, pos2, vec2};

const UV: Rect = Rect {
    min: Pos2::ZERO,
    max: pos2(1., 1.),
};
const TITLES: [&str; 4] = [
    "Target",
    "Prediction",
    "Plate phase",
    "Error · red excess, blue deficit",
];
const ACCENT: Color32 = Color32::from_rgb(84, 216, 194);

fn screen(rect: Rect, [x, y]: [f64; 2]) -> Pos2 {
    rect.center() + rect.size() * vec2(x as f32, y as f32)
}

fn normalized(rect: Rect, pt: Pos2) -> [f64; 2] {
    let d = (pt - rect.center()) / rect.size();
    [d.x, d.y].map(|z| f64::from(z.clamp(-0.5, 0.5)))
}

impl Painting {
    fn show(&self, p: &Painter, area: Rect) {
        for stroke in &self.canvas.strokes {
            let ink = if stroke.ink == Ink::Restore {
                Color32::BLACK
            } else {
                Color32::WHITE
            };
            let r = stroke.radius_mm as f32 * area.width();
            let mut last = None;
            for &at in &stroke.points {
                let point = screen(area, at);
                if let Some(from) = last {
                    p.line_segment([from, point], (2. * r, ink));
                }
                p.circle_filled(point, r, ink);
                last = Some(point);
            }
        }
    }

    fn draw(&mut self, area: Rect, r: &egui::Response) {
        let pitch = 1. / f64::from(area.width());
        if r.drag_started()
            && let Some(origin) = r.ctx.input(|i| i.pointer.press_origin())
        {
            self.redo.clear();
            self.editor
                .begin(&mut self.canvas, normalized(area, origin), pitch);
        }
        if let Some(point) = r.interact_pointer_pos() {
            let at = normalized(area, point);
            if r.clicked() {
                self.redo.clear();
                self.editor.begin(&mut self.canvas, at, pitch);
            }
            if r.dragged() || r.drag_stopped() {
                self.editor.update(&mut self.canvas, at, pitch);
            }
        }
        if r.drag_stopped() || r.clicked() {
            self.editor.finish();
        }
    }
}

impl Session {
    fn sketch(&self, p: &Painter, area: Rect) {
        let p = p.with_clip_rect(area.intersect(p.clip_rect()));
        let width = self.goal.width as f32 * area.width();
        let radius = self.goal.radius as f32 * area.width();
        let center = screen(area, self.goal.center);
        match self.goal.pattern {
            Pattern::Ring => {
                p.circle_stroke(center, radius, (2.35 * width, Color32::WHITE));
            }
            Pattern::Array => {
                for i in -1..=1 {
                    for j in -1..=1 {
                        p.circle_filled(
                            center + vec2(i as f32, j as f32) * radius,
                            1.18 * width,
                            Color32::WHITE,
                        );
                    }
                }
            }
            Pattern::Paint => self.paint.show(&p, area),
            Pattern::Photo => {
                if let Some(art) = &self.target.art {
                    let size = art.original.resolution_vec2();
                    let side = area.width() * (1. - 2. * self.border());
                    let shape =
                        Rect::from_center_size(area.center(), size * (side / size.max_elem()));
                    p.image(art.original.id(), shape, UV, Color32::WHITE);
                }
            }
        };
    }
    fn border(&self) -> f32 {
        if self.goal.loose {
            self.goal.inset as f32
        } else {
            0.
        }
    }

    fn gesture(&mut self, area: Rect, r: &egui::Response) {
        if !(r.clicked() || r.dragged() || r.drag_stopped()) {
            return;
        }
        match self.goal.pattern {
            Pattern::Photo => return,
            Pattern::Paint => self.paint.draw(area, r),
            _ => {
                if let Some(pos) = r.interact_pointer_pos() {
                    self.goal.center = normalized(area, pos);
                }
            }
        }
        self.changed();
        r.ctx.request_repaint();
    }

    fn cell(&mut self, ui: &mut Ui, i: usize, area: Rect) {
        let title = Rect::from_min_size(area.min - vec2(0., 25.), vec2(area.width(), 24.));
        let label = if i == 3 && area.width() < 224. {
            "Signed error"
        } else {
            TITLES[i]
        };
        let title_text = if self.focus.is_some() {
            format!("‹  {label}")
        } else {
            label.to_string()
        };
        if ui
            .put(title, egui::Button::new(title_text).frame(false))
            .on_hover_text(if i == 3 {
                "Red excess, blue deficit. Click for detail."
            } else {
                "Toggle detail view"
            })
            .clicked()
        {
            self.focus = if self.focus.is_some() { None } else { Some(i) };
        }
        let r = ui.interact(
            area,
            ui.scope_id().with(("phase-trial", i)),
            if i == 0 {
                Sense::click_and_drag()
            } else {
                Sense::hover()
            },
        );
        if i == 0 {
            self.gesture(area, &r);
        }
        let paint = ui.painter();
        paint.rect_filled(area, 2., Color32::BLACK);
        if let Some(out) = &self.result {
            paint.image(out.images[i].id(), area, UV, Color32::WHITE);
            if let Some(pos) = r.hover_pos() {
                r.on_hover_text(out.probe(i, normalized(area, pos)));
            }
        } else if i == 0 {
            self.sketch(paint, area);
        } else {
            let label = if self.job.busy() {
                "Calculating…"
            } else {
                "Calculate plate"
            };
            paint.text(
                area.center(),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(13.),
                Color32::GRAY,
            );
        }
        if i != 2 && self.goal.loose {
            let inset = area.width() * self.border();
            paint.rect_stroke(area.shrink(inset), 0., (1., ACCENT), StrokeKind::Outside);
        }
    }

    pub fn canvas(&mut self, ui: &mut Ui, height: f32) {
        let size = vec2(ui.available_width(), height.min(ui.available_height())).max(vec2(1., 1.));
        let (space, _) = ui.allocate_exact_size(size, Sense::hover());
        let count = if self.focus.is_some() { 1. } else { 2. };
        let width = ((space.width() + 10.) / count - 10.)
            .min(space.height() / count - 31.)
            .max(1.);
        let cell = vec2(width + 10., width + 31.);
        let start = space.center() - cell * count * 0.5 + vec2(5., 25.);
        let focus = self.focus;
        for i in 0..4 {
            if focus.is_some_and(|k| k != i) {
                continue;
            }
            let offset = if focus.is_none() {
                vec2((i % 2) as f32, (i / 2) as f32) * cell
            } else {
                egui::Vec2::ZERO
            };
            self.cell(
                ui,
                i,
                Rect::from_min_size(start + offset, vec2(width, width)),
            );
        }
    }
}

impl Outcome {
    fn probe(&self, i: usize, xy: [f64; 2]) -> String {
        let n = self.output.side();
        let [x, y] = xy.map(|u| (((u + 0.5) * n as f64) as usize).min(n - 1));
        let k = y * n + x;
        if i == 2 {
            let code = self.codes.full.as_raw()[4 * k];
            return format!(
                "({x}, {y}) · code {code} · {:.2}°",
                360. * f64::from(code) / 256.
            );
        }
        let [a, b] = self.output.xy(k);
        let power = self.power[k];
        let text = self.target[k].map_or_else(
            || "Free border".into(),
            |t| format!("Target {t:.4e} · Δ {:+.4e}", power - t),
        );
        format!("{a:.4}, {b:.4} mm\nFraction of power {power:.4e}\n{text}")
    }
}
