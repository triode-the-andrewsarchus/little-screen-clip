use super::*;
use clip_harness::layout::{Block, HEADER, ROW, Trace};
use egui::{Align2, FontId, Painter, StrokeKind};
use little_clip_render::diagram::DrawingLayout;
use std::collections::HashMap;

#[derive(Default)]
struct Hit {
    header: Option<usize>,
    port: Option<Endpoint>,
    trace: Option<Endpoint>,
    anchors: HashMap<Endpoint, Pos2>,
}
impl WireEditor {
    pub(super) fn board(&mut self, ui: &mut Ui, m: &Model) {
        self.board_tools(ui, m);
        let h = m.editable.harness();
        let (rect, response) = ui.allocate_exact_size(
            ui.available_size().max(vec2(1., 1.)),
            Sense::click_and_drag(),
        );
        if !self.designer.folded.is_empty() && self.designer.overlay.is_none() {
            self.designer.overlay = Some(Drawing::new(h, &m.build, &self.designer.folded));
        }
        let layout = self.designer.overlay.as_ref().unwrap_or(&m.drawing);
        let camera = &mut self.designer.camera;
        let b = layout.bounds.expand(12.);
        if response.double_clicked_by(egui::PointerButton::Middle) {
            camera.fitted = false;
        }
        if !camera.fitted {
            camera.fit_if_ready(
                DrawingLayout {
                    origin: [b.min.x.into(), b.min.y.into()],
                    size: [b.width().into(), b.height().into()],
                },
                rect,
                !self.model_stale,
            );
            camera.scale = camera.scale.min(1.55);
        }
        camera.input(ui, &response, rect);
        let pointer = ui.ctx().pointer_hover_pos().filter(|p| {
            rect.contains(*p) && ui.is_enabled() && !egui::Popup::is_any_open(ui.ctx())
        });
        let paint = Board {
            rect,
            p: ui.painter_at(rect),
            camera,
            visual: ui.visuals(),
            trace: &self.connected,
            selected: self.selected,
            pointer,
        };
        let hit = paint.draw(layout);
        self.board_gestures(ui, h, &response, &hit, pointer);
        self.move_block(ui, rect, m, hit.header, pointer);
    }
    fn board_gestures(
        &mut self,
        ui: &mut Ui,
        h: &Harness,
        response: &egui::Response,
        hit: &Hit,
        pointer: Option<Pos2>,
    ) {
        if let Some(target) = hit.port.or(hit.trace) {
            response
                .clone()
                .on_hover_text_at_pointer(canvas::endpoint_name(h, target));
        }
        if let Some(e) = hit.trace
            && hit.port.is_none()
            && response.clicked()
        {
            self.pick(e);
            self.designer.rail = Rail::Inspect;
        }
        if hit.port.is_some() && ui.input(|i| i.pointer.primary_pressed()) {
            self.designer.rail = Rail::Inspect;
        }
        self.terminal_input(ui, response, hit.port);
        if let Some(drag) = &self.drag
            && let Some(start) = hit.anchors.get(&drag.from)
            && let Some(pt) = pointer
        {
            ui.painter_at(response.rect)
                .line_segment([*start, pt], (2.5, ui.visuals().selection.bg_fill));
        }
    }
    fn board_tools(&mut self, ui: &mut Ui, m: &Model) {
        let h = m.editable.harness();
        ui.horizontal_wrapped(|ui| {
            if ui.button("Fit").clicked() {
                self.designer.camera.fitted = false;
            }
            if ui
                .button("Auto layout")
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
                .button("Align")
                .on_hover_text("Snap every block to a 16-unit grid")
                .clicked()
            {
                self.save_build(|b| {
                    for v in &m.drawing.blocks {
                        b.items.get_mut(&v.name).unwrap().position = Some(snap(v.rect.min));
                    }
                });
            }
            if ui
                .button(if self.designer.folded.is_empty() {
                    "Bundle"
                } else {
                    "Expand"
                })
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
            ui.weak(format!(
                "{:.0}% · wheel to zoom · middle-drag to pan",
                self.designer.camera.zoom_percent()
            ));
        });
    }
    fn move_block(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        m: &Model,
        header: Option<usize>,
        at: Option<Pos2>,
    ) {
        let pos = at.map(|p| {
            let [x, y] = self.designer.camera.world(p, rect);
            pos2(x as f32, y as f32)
        });
        if ui.input(|i| i.key_pressed(egui::Key::Escape) || i.pointer.secondary_clicked()) {
            self.designer.cancel();
            return;
        }
        if let (Some(index), Some(p)) = (header, pos)
            && ui.input(|i| i.pointer.primary_pressed())
        {
            let block = &self.designer.overlay.as_ref().unwrap_or(&m.drawing).blocks[index];
            let e = block.body;
            self.pick(e);
            self.designer.moving = Some((index, p));
        }
        let Some((i, start)) = self.designer.moving else {
            return;
        };
        if let Some(p) = pos
            && p.distance(start) > 3.
        {
            let h = m.editable.harness();
            let folded = &self.designer.folded;
            let overlay = self
                .designer
                .overlay
                .get_or_insert_with(|| Drawing::new(h, &m.build, folded));
            let initial = m.drawing.blocks[i].rect.min;
            let [x, y] = snap(initial + (p - start));
            let block = &mut overlay.blocks[i];
            block.rect = Rect::from_min_size(pos2(x as f32, y as f32), block.rect.size());
            overlay.route(h);
        }
        if ui.input(|i| i.pointer.primary_released() || !i.pointer.primary_down()) {
            self.designer.moving = None;
            if let Some(p) = pos
                && p.distance(start) > 3.
            {
                let v = &m.drawing.blocks[i];
                self.save_build(|b| {
                    b.items.get_mut(&v.name).unwrap().position =
                        Some(snap(v.rect.min + (p - start)))
                });
            }
            self.designer.overlay = None;
        }
    }
}
fn snap(pt: Pos2) -> [i32; 2] {
    [pt.x, pt.y].map(|v| ((v / 16.).round() * 16.).clamp(-100000., 100000.) as i32)
}

struct Board<'a> {
    rect: Rect,
    p: Painter,
    camera: &'a Camera,
    visual: &'a egui::Visuals,
    trace: &'a HashSet<Endpoint>,
    selected: Option<Endpoint>,
    pointer: Option<Pos2>,
}
impl Board<'_> {
    fn pos(&self, p: Pos2) -> Pos2 {
        self.camera.screen([p.x.into(), p.y.into()], self.rect)
    }
    fn draw(&self, d: &Drawing) -> Hit {
        let mut hit = Hit::default();
        self.p
            .rect_filled(self.rect, 5., self.visual.extreme_bg_color);
        let pitch = (self.camera.scale as f32 * 24.).clamp(15., 64.);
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
                    0.9,
                    self.visual.weak_text_color().gamma_multiply(0.21),
                );
            }
        }
        for active in [false, true] {
            for line in &d.traces {
                if line.endpoints.iter().any(|e| self.trace.contains(e)) == active {
                    self.line(line, active, &mut hit);
                }
            }
        }
        for (i, block) in d.blocks.iter().enumerate() {
            self.block(i, block, &mut hit);
        }
        hit
    }
    fn line(&self, t: &Trace, active: bool, hit: &mut Hit) {
        let accent = self.visual.selection.bg_fill;
        let color = t
            .bands
            .first()
            .map(|[r, g, b]| Color32::from_rgb(*r, *g, *b))
            .unwrap_or(if t.mating {
                self.visual.weak_text_color()
            } else {
                accent
            });
        let points = t.points.iter().map(|&p| self.pos(p)).collect::<Vec<_>>();
        for pair in points.windows(2) {
            if self
                .pointer
                .is_some_and(|p| Rect::from_two_pos(pair[0], pair[1]).expand(5.).contains(p))
            {
                hit.trace = t
                    .endpoints
                    .iter()
                    .copied()
                    .find(|p| matches!(p, Endpoint::Cable { .. }))
                    .or(Some(t.endpoints[0]));
            }
        }
        if t.mating {
            self.p
                .extend(egui::Shape::dashed_line(&points, (1.5, color), 6., 4.));
            return;
        }
        let edge = if active {
            accent
        } else {
            self.visual.weak_text_color()
        };
        self.p.add(egui::Shape::line(
            points.clone(),
            (if active { 6. } else { 3.8 }, edge),
        ));
        self.p.add(egui::Shape::line(
            points.clone(),
            (if active { 3.5 } else { 2.4 }, color),
        ));
        if let Some([r, g, b]) = t.bands.get(1) {
            self.p.extend(egui::Shape::dashed_line(
                &points,
                (1.6, Color32::from_rgb(*r, *g, *b)),
                5.,
                6.,
            ));
        }
    }
    fn block(&self, i: usize, b: &Block, hit: &mut Hit) {
        let rect = self.camera.screen_rect(b.rect, self.rect);
        if !self.rect.intersects(rect) {
            return;
        }
        let s = self.camera.scale as f32;
        let accent = self.visual.selection.bg_fill;
        let fg = self.visual.strong_text_color();
        let selected = self.selected == Some(b.body)
            || b.ports.iter().any(|t| Some(t.endpoint) == self.selected);
        let cable = matches!(b.body, Endpoint::Cable { .. });
        let tint = if cable {
            accent
        } else {
            self.visual.text_color()
        };
        self.p.rect(
            rect,
            5.,
            self.visual.panel_fill,
            (
                if selected { 2. } else { 1. },
                if selected {
                    accent
                } else {
                    self.visual.widgets.noninteractive.bg_stroke.color
                },
            ),
            StrokeKind::Inside,
        );
        let p = self.p.with_clip_rect(rect.shrink(2.));
        let header = Rect::from_min_size(rect.min, vec2(rect.width(), HEADER * s));
        p.rect_filled(
            header,
            4.,
            tint.gamma_multiply(if cable { 0.15 } else { 0.07 }),
        );
        if self.pointer.is_some_and(|pt| header.contains(pt)) {
            hit.header = Some(i);
            hit.trace = None;
        }
        let label = |at: Pos2, value: &str, size: f32, ink| {
            p.text(
                at,
                Align2::LEFT_CENTER,
                value,
                FontId::proportional((size * s).clamp(5., 50.)),
                ink,
            );
        };
        label(header.min + vec2(10., 13.) * s, &b.name, 14., fg);
        if s < 0.32 {
            return;
        }
        label(
            header.min + vec2(10., 31.) * s,
            &b.subtitle,
            11.5,
            self.visual.weak_text_color(),
        );
        if b.folded {
            label(
                header.left_bottom() + vec2(10., 13.) * s,
                "Bundled",
                12.,
                accent,
            );
            return;
        }
        self.ports(b, hit, &p, &label, tint);
    }
    fn ports(
        &self,
        b: &Block,
        hit: &mut Hit,
        p: &Painter,
        label: &impl Fn(Pos2, &str, f32, Color32),
        tint: Color32,
    ) {
        let s = self.camera.scale as f32;
        let rect = self.camera.screen_rect(b.rect, self.rect);
        let accent = self.visual.selection.bg_fill;
        let fg = self.visual.strong_text_color();
        let cable = matches!(b.body, Endpoint::Cable { .. });
        for (j, port) in b.ports.iter().enumerate() {
            let e = port.endpoint;
            let c = self.pos(b.center(j));
            let row = Rect::from_center_size(c, vec2(rect.width(), ROW * s));
            if !row.intersects(self.rect) {
                continue;
            }
            let hover = self
                .pointer
                .is_some_and(|pt| row.expand2(vec2(6., 0.)).contains(pt));
            let active = self.trace.contains(&e);
            let radius = (s * 3.6).clamp(1., 8.);
            if hover {
                hit.port = Some(e);
                hit.trace = None;
            }
            if active || hover {
                p.rect_filled(
                    row,
                    1.,
                    accent.gamma_multiply(if Some(e) == self.selected { 0.32 } else { 0.16 }),
                );
            } else if j % 2 == 1 {
                p.rect_filled(row, 0., self.visual.faint_bg_color);
            }
            let color = port
                .bands
                .first()
                .map(|[r, g, b]| Color32::from_rgb(*r, *g, *b))
                .unwrap_or(tint);
            if cable {
                p.rect_filled(
                    Rect::from_center_size(
                        row.left_center() + vec2(14. * s, 0.),
                        vec2(5., 15.) * s,
                    ),
                    1.,
                    color,
                );
            }
            label(
                row.left_center() + vec2(if cable { 23. } else { 12. } * s, 0.),
                &port.label,
                12.5,
                if active { accent } else { fg },
            );
            for pt in [row.left_center(), row.right_center()] {
                self.p
                    .circle(pt, radius, if hover { accent } else { color }, (1., fg));
            }
            hit.anchors.insert(
                e,
                if self.pointer.is_some_and(|pt| pt.x < c.x) {
                    row.left_center()
                } else {
                    row.right_center()
                },
            );
        }
    }
}
