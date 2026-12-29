use super::*;
pub(super) use bit_grid::Hit as Drag;
use bit_grid::{Grid, Shape};
use egui::CursorIcon;

impl Grid {
    fn register(&self, paint: &Painter, p: &AppPalette, editor: &Editor, hover: Option<&Drag>) {
        let colors = WorkbenchColors::from_palette(p);
        paint.rect_filled(paint.clip_rect(), 5., colors.recessed);
        for lane in 0..self.lanes {
            let band = self.band(lane);
            if !band.expand(36.).intersects(paint.clip_rect()) {
                continue;
            }
            let first = lane * self.columns;
            self.ruler(paint, &colors, band, first, Some(editor.data.offset));
            for (i, field) in editor.data.fields.iter().enumerate() {
                let Some(rect) = self.fragment(lane, editor.range(i, field)) else {
                    continue;
                };
                if !paint.clip_rect().intersects(rect) {
                    continue;
                }
                let highlight =
                    i == editor.index || matches!(editor.drag,Some(Drag::Move(to)) if to==i);
                show_field(paint, &colors, field, rect, highlight);
            }
        }
        let Some(Drag::Resize(index)) = hover else {
            return;
        };
        let bit = editor.data.fields[*index].bits.end;
        self.grip(paint, bit, colors.accent);
    }
}

fn show_field(paint: &Painter, c: &WorkbenchColors, field: &Field, rect: Rect, active: bool) {
    let color = match field.kind {
        2 => c.danger,
        3 => c.success.lerp_to_gamma(c.warning, 0.42),
        4 => c.accent.lerp_to_gamma(c.success, 0.4),
        5 => c.warning,
        6 => c.success,
        7 => c.link,
        _ => c.text_secondary,
    };
    paint.rect_filled(
        rect.shrink(1.),
        2.,
        color.gamma_multiply(if active { 0.30 } else { 0.17 }),
    );
    let stroke = if active {
        Stroke::new(2.2, c.accent)
    } else {
        Stroke::new(1.1, color)
    };
    paint.rect_stroke(rect.shrink(0.5), 2., stroke, StrokeKind::Inside);
    if rect.width() < 18. {
        return;
    }
    let name = if field.name.is_empty() {
        "Reserved"
    } else {
        &field.name
    };
    let text = short(name, ((rect.width() - 6.) / 7.5).floor() as usize);
    let clip = paint.with_clip_rect(rect.shrink(2.));
    clip.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::monospace(14.),
        c.text_primary,
    );
    let detail = short(&field.attribute, ((rect.width() - 8.) / 6.8) as usize);
    paint.with_clip_rect(rect.expand2(vec2(0., 24.))).text(
        rect.center_bottom() + vec2(0., 14.),
        Align2::CENTER_CENTER,
        detail,
        FontId::proportional(12.),
        c.text_secondary,
    );
}

impl Editor {
    fn range(&self, index: usize, field: &Field) -> Range<usize> {
        let mut range = field.bits.clone();
        if let Some(Drag::Resize(at)) = self.drag {
            if index == self.index {
                range.end = at;
            }
            if index == self.index + 1 {
                range.start = at;
            }
        }
        range
    }

    fn interaction(&mut self, ui: &Ui, response: &egui::Response, grid: &Grid) -> Option<Action> {
        if let Some(pos) = drawing::press(ui, response)
            && let Some(hit) = grid.hit(&self.data.fields, |f| &f.bits, pos, self.split)
        {
            let i = hit.index();
            self.select(i);
            self.focus_name = response.double_clicked();
            if self.split {
                let bit = grid.closest(pos);
                let at = bit.saturating_sub(self.data.fields[i].bits.start);
                return Some(Action::Split(at, self.next.clone()));
            }
            if let Drag::Resize(i) = hit {
                self.drag = Some(Drag::Resize(self.data.fields[i].bits.end));
            } else {
                self.drag = Some(hit);
            }
        }
        if let Some(pos) = drawing::drag_position(ui, response) {
            self.follow(grid, pos);
        }
        if self.drag.is_some() && !ui.input(clip_ui::ui_ext::drag_held) {
            let field = &self.data.fields[self.index];
            let change = match self.drag.take()? {
                Drag::Resize(bit) if bit != field.bits.end => Some(Action::Boundary(bit)),
                Drag::Move(to) if to != self.index => Some(Action::MoveTo(to)),
                _ => None,
            };
            ui.ctx().request_repaint();
            return change;
        }
        if self.drag.is_some() {
            drawing::scroll_edges(ui, response);
        }
        None
    }

    fn follow(&mut self, grid: &Grid, pos: Pos2) {
        match &mut self.drag {
            Some(Drag::Resize(at)) => {
                let min = self.data.fields[self.index].bits.start + 1;
                let max = self.data.fields[self.index + 1].bits.end - 1;
                *at = grid.closest(pos).clamp(min, max);
            }
            Some(Drag::Move(to)) => {
                *to = match grid.hit(&self.data.fields, |f| &f.bits, pos, true) {
                    Some(Drag::Move(target)) => target,
                    _ => self.index,
                };
            }
            _ => (),
        }
    }

    pub(super) fn map(&mut self, ui: &mut Ui, p: &AppPalette, view: &View) -> Option<Action> {
        let size = vec2(
            ui.available_width().max(180.),
            drawing::height(ui, view) - 12.,
        );
        egui::ScrollArea::both()
            .id_salt("wave_register")
            .max_height(size.y)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let shape = Shape {
                    columns: self.data.width.div_ceil(self.data.lanes),
                    lanes: self.data.lanes,
                    low_left: self.data.low_left,
                    low_first: self.data.low_first,
                    minimum: vec2(18., 100.),
                };
                let (grid, response) = Grid::allocate(ui, shape, size, view);
                let edit = self.interaction(ui, &response, &grid);
                let hover = response
                    .hover_pos()
                    .and_then(|pos| grid.hit(&self.data.fields, |f| &f.bits, pos, self.split));
                let paint = ui.painter_at(response.rect);
                grid.register(&paint, p, self, hover.as_ref());
                if let Some(hit) = hover {
                    let cursor = match hit {
                        Drag::Resize(_) => CursorIcon::ResizeHorizontal,
                        _ if self.split => CursorIcon::Crosshair,
                        _ => CursorIcon::Grab,
                    };
                    let i = hit.index();
                    let field = &self.data.fields[i];
                    let tip = format!(
                        "{}  ·  {}",
                        short(&field.name, 48),
                        units(field.bits.len(), "bit")
                    );
                    response.on_hover_cursor(cursor).on_hover_text(tip);
                }
                edit
            })
            .inner
    }
}
