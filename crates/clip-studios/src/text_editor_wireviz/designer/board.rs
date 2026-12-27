use super::*;
use clip_harness::layout::{Block, HEADER, ROW, Trace};
use egui::{FontId, Painter, StrokeKind};
use little_clip_render::diagram::DrawingLayout;
mod blocks;
mod gestures;
#[cfg(test)]
mod tests;
mod wires;
pub(super) use gestures::Moving;

#[derive(Default, Clone, Copy)]
struct Hit {
    header: Option<usize>,
    port: Option<Endpoint>,
    trace: Option<Endpoint>,
}

impl Hit {
    fn test(d: &Drawing, at: Pos2, scale: f32) -> Self {
        let reach = 6. / scale;
        for (i, b) in d.blocks.iter().enumerate().rev() {
            if !b.rect.expand2(vec2(reach, 0.)).contains(at) {
                continue;
            }
            let y = at.y - b.rect.top() - HEADER;
            if y < 0. || b.folded {
                return Self {
                    header: Some(i),
                    ..Default::default()
                };
            }
            let port = b.ports.get((y / ROW) as usize).map(|p| p.endpoint);
            return Self {
                port,
                ..Default::default()
            };
        }
        let mut nearest = Self::default();
        let mut dist = reach * reach;
        for t in &d.traces {
            if !Rect::from_points(&t.points).expand(reach + 7.).contains(at) {
                continue;
            }
            for ab in t.stroke().windows(2) {
                let next = clip_ui::ui_ext::segment_hit(at, ab[0], ab[1]).1;
                if next <= dist {
                    dist = next;
                    nearest.trace = t
                        .endpoints
                        .iter()
                        .copied()
                        .find(|p| matches!(p, Endpoint::Cable { .. }))
                        .or(Some(t.endpoints[0]));
                }
            }
        }
        nearest
    }
    fn endpoint(self) -> Option<Endpoint> {
        self.port.or(self.trace)
    }
}

#[derive(Clone, Copy)]
pub(super) enum Focus {
    Part(Endpoint),
    Net,
}

fn fits(b: &Block, e: Endpoint) -> bool {
    b.body == e || b.ports.iter().any(|p| p.endpoint == e)
}

impl Designer {
    fn frame(&mut self, rect: Rect, m: &Model, connected: &HashSet<Endpoint>, fresh: bool) {
        let d = self.overlay.as_ref().unwrap_or(&m.drawing);
        let focus = self.focus.take();
        if self.camera.fitted && focus.is_none() {
            return;
        }
        let mut b = match focus {
            None => d.bounds,
            Some(Focus::Part(e)) => d
                .blocks
                .iter()
                .find(|b| fits(b, e))
                .map(|b| b.rect)
                .unwrap_or(d.bounds),
            Some(Focus::Net) => net_bounds(d, connected),
        };
        if !b.is_finite() {
            b = d.bounds;
        }
        let b = b.expand(12.);
        if focus.is_some() {
            self.camera.fitted = false;
        }
        self.camera.fit_if_ready(
            DrawingLayout {
                origin: [b.min.x.into(), b.min.y.into()],
                size: [b.width().into(), b.height().into()],
            },
            rect,
            fresh,
        );
        self.camera.scale = self
            .camera
            .scale
            .min(if focus.is_some() { 2.2 } else { 1.55 });
    }
}

fn net_bounds(d: &Drawing, connected: &HashSet<Endpoint>) -> Rect {
    let mut bounds = Rect::NOTHING;
    for t in &d.traces {
        if t.endpoints.iter().any(|e| connected.contains(e)) {
            bounds = bounds.union(Rect::from_points(&t.points));
        }
    }
    for b in &d.blocks {
        if b.ports.iter().any(|p| connected.contains(&p.endpoint)) {
            bounds = bounds.union(b.rect);
        }
    }
    bounds
}

impl WireEditor {
    pub(super) fn board(&mut self, ui: &mut Ui, m: &Model, palette: &AppPalette) {
        self.board_tools(ui, m, palette);
        let h = m.editable.harness();
        let (rect, response) = ui.allocate_exact_size(
            ui.available_size().max(vec2(1., 1.)),
            Sense::click_and_drag(),
        );
        if !self.designer.folded.is_empty() && self.designer.overlay.is_none() {
            self.designer.overlay = Some(Drawing::new(h, &m.build, &self.designer.folded));
        }
        if response.double_clicked_by(egui::PointerButton::Middle) {
            self.designer.camera.fitted = false;
        }
        self.designer
            .frame(rect, m, &self.connected, !self.model_stale);
        let camera = &mut self.designer.camera;
        camera.input(ui, &response, rect);
        let pointer = ui.ctx().pointer_hover_pos().filter(|pt| {
            rect.contains(*pt) && ui.is_enabled() && !egui::Popup::is_any_open(ui.ctx())
        });
        let d = self.designer.overlay.as_ref().unwrap_or(&m.drawing);
        let hit = pointer
            .filter(|_| self.designer.placing.is_none())
            .map(|pt| {
                let [x, y] = camera.world(pt, rect);
                Hit::test(d, pos2(x as f32, y as f32), camera.scale as f32)
            })
            .unwrap_or_default();
        let hovered = hit
            .endpoint()
            .filter(|e| {
                self.drag.is_none() && self.designer.moving.is_none() && !self.connected.contains(e)
            })
            .map(|e| m.report.trace(e))
            .unwrap_or_default();
        let paint = Board {
            rect,
            p: ui.painter_at(rect),
            camera,
            visual: ui.visuals(),
            trace: &self.connected,
            hovered: &hovered,
            selected: self.selected,
            hit,
            blocked: self
                .designer
                .moving
                .and_then(|v| v.conflict.map(|_| v.index)),
        };
        paint.draw(ui, m, d);
        self.board_gestures(ui, m, &response, hit, pointer);
    }
    fn board_tools(&mut self, ui: &mut Ui, m: &Model, palette: &AppPalette) {
        use clip_ui::ui_ext::{ZoomAction, zoom_control_bar};
        let h = m.editable.harness();
        ui.horizontal_wrapped(|ui| {
            let camera = &mut self.designer.camera;
            match zoom_control_bar(ui, camera.zoom_percent().round() as u32, palette) {
                Some(ZoomAction::ZoomIn) => camera.scale = (camera.scale * 1.25).min(16.),
                Some(ZoomAction::ZoomOut) => camera.scale = (camera.scale / 1.25).max(0.001),
                Some(ZoomAction::Fit) => camera.fitted = false,
                None => (),
            }
            let button = |label: &str| ButtonRole::Secondary.button(label.to_owned(), palette);
            if ui
                .add_enabled(self.connected.len() > 1, button("Fit net"))
                .on_hover_text("Frame the selected circuit")
                .clicked()
            {
                self.designer.focus = Some(Focus::Net);
            }
            if ui
                .add(button("Auto layout"))
                .on_hover_text("Clear manual positions in one undoable edit")
                .clicked()
            {
                self.save_build(|b| {
                    for d in b.items.values_mut() {
                        d.position = None;
                    }
                });
                self.designer.camera.fitted = false;
            }
            if ui
                .add(button("Align"))
                .on_hover_text("Snap all blocks to the board grid")
                .clicked()
            {
                self.save_build(|b| {
                    for v in &m.drawing.blocks {
                        b.items.get_mut(&v.name).unwrap().position =
                            Some(gestures::snap(v.rect.min));
                    }
                });
            }
            if ui
                .add(button(if self.designer.folded.is_empty() {
                    "Bundle"
                } else {
                    "Expand"
                }))
                .on_hover_text("Collapse or expand cable cores")
                .clicked()
            {
                if self.designer.folded.is_empty() {
                    self.designer
                        .folded
                        .extend(h.cables.iter().map(|c| c.name.clone()));
                } else {
                    self.designer.folded.clear();
                }
                self.designer.overlay = None;
                self.designer.camera.fitted = false;
            }
        });
    }
}

struct Board<'a> {
    rect: Rect,
    p: Painter,
    camera: &'a Camera,
    visual: &'a egui::Visuals,
    trace: &'a HashSet<Endpoint>,
    hovered: &'a HashSet<Endpoint>,
    selected: Option<Endpoint>,
    hit: Hit,
    blocked: Option<usize>,
}

fn rgb([r, g, b]: [u8; 3]) -> Color32 {
    Color32::from_rgb(r, g, b)
}

impl Board<'_> {
    fn pos(&self, p: Pos2) -> Pos2 {
        self.camera.screen([p.x.into(), p.y.into()], self.rect)
    }
    fn draw(&self, ui: &Ui, m: &Model, d: &Drawing) {
        self.background();
        for active in [false, true] {
            for line in &d.traces {
                if line
                    .endpoints
                    .iter()
                    .any(|e| self.trace.contains(e) || self.hovered.contains(e))
                    == active
                {
                    self.wire(line);
                }
            }
        }
        for (i, b) in d.blocks.iter().enumerate() {
            self.block(ui, m, i, b);
        }
    }
    fn background(&self) {
        self.p
            .rect_filled(self.rect, 5., self.visual.extreme_bg_color);
        let scale = self.camera.scale as f32;
        let pitch = (scale * 16.) * 2f32.powf((14. / (scale * 16.)).log2().ceil().max(0.));
        let origin = self.pos(Pos2::ZERO);
        let start = self.rect.min
            + vec2(
                (origin.x - self.rect.left()).rem_euclid(pitch),
                (origin.y - self.rect.top()).rem_euclid(pitch),
            );
        for x in 0..(self.rect.width() / pitch).ceil() as usize {
            for y in 0..(self.rect.height() / pitch).ceil() as usize {
                self.p.circle_filled(
                    start + vec2(x as f32, y as f32) * pitch,
                    0.85,
                    self.visual.weak_text_color().gamma_multiply(0.23),
                );
            }
        }
    }
}
