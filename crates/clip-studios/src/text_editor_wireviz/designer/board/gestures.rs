use super::*;
use egui::{Align2, CursorIcon, Key};

#[derive(Clone, Copy)]
pub(in super::super) struct Moving {
    pub(super) index: usize,
    press: Pos2,
    origin: Pos2,
    pending: Option<[i32; 2]>,
    pub(super) conflict: Option<usize>,
}

pub(super) fn snap(pt: Pos2) -> [i32; 2] {
    [pt.x, pt.y].map(|v| ((v / 16.).round() * 16.).clamp(-100000., 100000.) as i32)
}

impl WireEditor {
    pub(super) fn board_gestures(
        &mut self,
        ui: &mut Ui,
        m: &Model,
        response: &egui::Response,
        hit: Hit,
        at: Option<Pos2>,
    ) {
        let rect = response.rect;
        let h = m.editable.harness();
        let pos = at.map(|p| {
            let [x, y] = self.designer.camera.world(p, rect);
            pos2(x as f32, y as f32)
        });
        let active = self.designer.moving.is_some()
            || self.drag.is_some()
            || self.designer.placing.is_some();
        if (active && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)))
            || ui.input(|i| i.pointer.secondary_clicked())
        {
            self.designer.cancel();
            self.drag = None;
            return;
        }
        if let Some(part) = self.designer.placing.take() {
            self.place_part(ui, m, response, pos, part);
            return;
        }
        if self.designer.moving.is_some() {
            self.move_block(ui, m, rect, pos);
            return;
        }
        if self.drag.is_none() {
            self.board_pointer(ui, m, response, hit, pos);
        }
        self.terminal_input(ui, response, hit.port);
        if let (Some(drag), Some(pt)) = (&self.drag, at) {
            self.lead(ui, m, rect, pt, drag.from, hit.port);
        } else if let Some(e) = hit.endpoint() {
            let mut name = canvas::endpoint_name(h, e);
            if let Some(neighbors) = m.report.neighbors.get(&e) {
                for n in neighbors.iter().take(8) {
                    if let Some(label) = m.report.names.get(n) {
                        name.push_str(&format!("\n↔ {label}"));
                    }
                }
            }
            response.clone().on_hover_text_at_pointer(name);
        }
    }
    fn place_part(
        &mut self,
        ui: &mut Ui,
        m: &Model,
        response: &egui::Response,
        pos: Option<Pos2>,
        part: library::Placement,
    ) {
        let dropped = part.dragging && !ui.input(|i| i.pointer.primary_down());
        if let Some(pt) = pos {
            let board = response.rect;
            let size = clip_harness::layout::block_size(part.rows());
            let xy = snap(pt - vec2(size.x * 0.5, HEADER * 0.5));
            let rect = Rect::from_min_size(pos2(xy[0] as f32, xy[1] as f32), size);
            let conflict = m.drawing.conflict(rect, None);
            let (msg, color, cursor) = match conflict {
                Some(j) => (
                    format!("Leave room for {}", m.drawing.blocks[j].name),
                    ui.visuals().error_fg_color,
                    CursorIcon::NotAllowed,
                ),
                None => (
                    format!(
                        "{} {}   ·   Esc to cancel",
                        if part.dragging {
                            "Release to place"
                        } else {
                            "Place"
                        },
                        part.name
                    ),
                    ui.visuals().selection.bg_fill,
                    CursorIcon::Crosshair,
                ),
            };
            ui.ctx().set_cursor_icon(cursor);
            let body = self.designer.camera.screen_rect(rect, board);
            ghost(ui, board, body, &part, color);
            hint(ui, board, &msg, color);
            if conflict.is_none() && (dropped || !part.dragging && response.clicked()) {
                if !board.contains_rect(body) {
                    self.designer.camera.fitted = false;
                }
                self.queue(part.change(Some(xy)));
                return;
            }
        }
        if !dropped {
            self.designer.placing = Some(part);
        }
    }

    fn board_pointer(
        &mut self,
        ui: &Ui,
        m: &Model,
        response: &egui::Response,
        hit: Hit,
        pos: Option<Pos2>,
    ) {
        if let (Some(i), Some(pt)) = (hit.header, pos) {
            let block = &self.designer.overlay.as_ref().unwrap_or(&m.drawing).blocks[i];
            let label = format!("{} · {}\nDrag to position", block.name, block.subtitle);
            response
                .clone()
                .on_hover_cursor(CursorIcon::Grab)
                .on_hover_text_at_pointer(label);
            if ui.input(|i| i.pointer.primary_pressed()) {
                let e = block.body;
                let origin = block.rect.min;
                self.pick_part(e);
                self.designer.rail = Rail::Inspect;
                self.designer.moving = Some(Moving {
                    index: i,
                    press: pt,
                    origin,
                    pending: None,
                    conflict: None,
                });
            }
        } else if let Some(e) = hit.endpoint() {
            response.clone().on_hover_cursor(if hit.port.is_some() {
                CursorIcon::Crosshair
            } else {
                CursorIcon::PointingHand
            });
            if ui.input(|i| i.pointer.primary_pressed()) {
                self.designer.rail = Rail::Inspect;
                if hit.trace.is_some() {
                    self.pick(e);
                }
            }
        } else if response.clicked() {
            self.select(None);
            self.designer.draft = None;
            self.designer.confirm_remove = false;
        }
    }

    fn move_block(&mut self, ui: &Ui, m: &Model, rect: Rect, pos: Option<Pos2>) {
        let mut moving = self.designer.moving.unwrap();
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        let index = moving.index;
        let pending = pos
            .filter(|p| p.distance(moving.press) > 3.)
            .map(|p| snap(moving.origin + (p - moving.press)));
        if pending != moving.pending {
            moving.pending = pending;
            moving.conflict = None;
            let h = m.editable.harness();
            let folded = &self.designer.folded;
            let overlay = self
                .designer
                .overlay
                .get_or_insert_with(|| Drawing::new(h, &m.build, folded));
            let min = pending
                .map(|[x, y]| pos2(x as f32, y as f32))
                .unwrap_or(moving.origin);
            // Test full part heights even while cores are collapsed.
            let full = Rect::from_min_size(min, m.drawing.blocks[index].rect.size());
            moving.conflict = m.drawing.conflict(full, Some(index));
            let b = &mut overlay.blocks[index];
            b.rect = Rect::from_min_size(min, b.rect.size());
            overlay.route(h);
            self.designer.moving = Some(moving);
            ui.ctx().request_repaint();
        }
        if let Some(j) = moving.conflict {
            let msg = format!("Leave room for {}", m.drawing.blocks[j].name);
            hint(ui, rect, &msg, ui.visuals().error_fg_color);
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.designer.moving = None;
            if let Some(xy) = moving.pending
                && moving.conflict.is_none()
            {
                let name = &m.drawing.blocks[index].name;
                self.save_build(|b| b.items.get_mut(name).unwrap().position = Some(xy));
            }
            self.designer.overlay = None;
        }
    }

    fn lead(&self, ui: &Ui, m: &Model, rect: Rect, pt: Pos2, from: Endpoint, to: Option<Endpoint>) {
        let d = self.designer.overlay.as_ref().unwrap_or(&m.drawing);
        let Some((b, n)) = d.blocks.iter().find_map(|b| {
            b.ports
                .iter()
                .position(|p| p.endpoint == from)
                .map(|n| (b, n))
        }) else {
            return;
        };
        let center = b.center(n);
        let camera = &self.designer.camera;
        let mut start = camera.screen([center.x.into(), center.y.into()], rect);
        let width = camera.screen_rect(b.rect, rect).width();
        start.x += if pt.x < start.x {
            -width * 0.5
        } else {
            width * 0.5
        };
        let Some(to) = to.filter(|&e| from != e) else {
            ui.painter_at(rect)
                .line_segment([start, pt], (2.5, ui.visuals().selection.bg_fill));
            return;
        };
        let (action, color) = if wiring::compatible(from, to) {
            ("Terminate", ui.visuals().selection.bg_fill)
        } else if matches!(from, Endpoint::Pin { .. }) {
            ("Add jumper", ui.visuals().selection.bg_fill)
        } else {
            ("Choose a connector pin", ui.visuals().error_fg_color)
        };
        let p = ui.painter_at(rect);
        p.line_segment([start, pt], (3., color));
        p.circle(pt, 6., ui.visuals().extreme_bg_color, (2., color));
        hint(
            ui,
            rect,
            &format!(
                "{action}   {} → {}",
                m.report.names[&from], m.report.names[&to]
            ),
            color,
        );
    }
}
fn ghost(ui: &mut Ui, board: Rect, area: Rect, part: &library::Placement, color: Color32) {
    let p = ui.painter_at(board);
    let scale = area.width() / clip_harness::layout::WIDTH;
    let header = Rect::from_min_size(area.min, vec2(area.width(), HEADER * scale));
    p.rect(
        area,
        6.,
        ui.visuals().panel_fill.gamma_multiply(0.9),
        (2., color),
        StrokeKind::Inside,
    );
    p.rect_filled(header, 6., color.gamma_multiply(0.2));
    let mut label = header.left_center() + vec2(9. * scale, 0.);
    if let Some(def) = part.item.definition() {
        let icon = Rect::from_center_size(label + vec2(20. * scale, 0.), vec2(42., 40.) * scale);
        let mut ghost_ui = ui.new_child(egui::UiBuilder::new().max_rect(area));
        ghost_ui.shrink_clip_rect(board);
        faces::thumbnail(&ghost_ui, icon, def, part.item.gender());
        label.x += 46. * scale;
    }
    if header.height() >= 15. {
        p.with_clip_rect(header.intersect(board)).text(
            label,
            Align2::LEFT_CENTER,
            &part.name,
            FontId::proportional((15. * scale).clamp(10., 20.)),
            ui.visuals().text_color(),
        );
    }
    for i in 0..part.rows() {
        let y = header.bottom() + (i as f32 + 0.5) * ROW * scale;
        if y > board.bottom() {
            break;
        }
        p.line_segment(
            [pos2(area.left() + 6., y), pos2(area.right() - 6., y)],
            (1., color.gamma_multiply(0.4)),
        );
        p.circle_filled(pos2(area.left(), y), (3. * scale).clamp(1., 5.), color);
        p.circle_filled(pos2(area.right(), y), (3. * scale).clamp(1., 5.), color);
    }
}
fn hint(ui: &Ui, rect: Rect, text: &str, ink: Color32) {
    let p = ui.painter_at(rect);
    let g = p.layout_no_wrap(text.into(), FontId::proportional(14.), ink);
    let r = Align2::CENTER_BOTTOM.anchor_size(
        rect.center_bottom() - vec2(0., 11.),
        g.size() + vec2(24., 10.),
    );
    p.rect(
        r,
        5.,
        ui.visuals().panel_fill,
        (1., ink),
        StrokeKind::Inside,
    );
    p.galley(r.min + vec2(12., 5.), g, ink);
}
