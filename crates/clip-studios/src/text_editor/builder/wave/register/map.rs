use super::*;
use egui::CursorIcon;

pub(super) enum Drag {
    Resize(usize),
    Move(usize),
}

struct Grid {
    area: Rect,
    columns: usize,
    lanes: usize,
    step: f32,
    height: f32,
    low_left: bool,
    low_first: bool,
}

impl Grid {
    fn allocate(ui: &mut Ui, data: &Register, size: Vec2, view: &View) -> (Self, egui::Response) {
        let columns = data.width.div_ceil(data.lanes);
        let fit = (size.x - 32.) / columns as f32;
        let scale = if view.manual && view.steps == 0 {
            fit
        } else {
            fit.max(18.) * 1.25f32.powi(view.steps.into())
        };
        let step = scale.min(2_000_000. / columns as f32);
        let height = ((size.y - 24.) / data.lanes as f32).clamp(100., 150.);
        let extent = vec2(step * columns as f32, height * data.lanes as f32);
        let (rect, response) =
            ui.allocate_exact_size((extent + vec2(32., 24.)).max(size), Sense::click_and_drag());
        let area = Rect::from_center_size(rect.center(), extent);
        (
            Self {
                area,
                columns,
                lanes: data.lanes,
                step,
                height,
                low_left: data.low_left,
                low_first: data.low_first,
            },
            response,
        )
    }

    fn row(&self, index: usize) -> usize {
        if self.low_first {
            index
        } else {
            self.lanes - 1 - index
        }
    }

    fn x(&self, boundary: usize) -> f32 {
        if self.low_left {
            self.area.left() + boundary as f32 * self.step
        } else {
            self.area.right() - boundary as f32 * self.step
        }
    }

    fn band(&self, lane: usize) -> Rect {
        let y = self.area.top() + (self.row(lane) as f32 + 0.5) * self.height;
        Rect::from_x_y_ranges(
            self.area.x_range(),
            y - self.height * 0.27..=y + self.height * 0.27,
        )
    }

    fn logical(&self, pos: Pos2) -> (usize, f32) {
        let row = (((pos.y - self.area.top()) / self.height) as usize).min(self.lanes - 1);
        let dx = if self.low_left {
            pos.x - self.area.left()
        } else {
            self.area.right() - pos.x
        };
        (
            self.row(row),
            (dx / self.step).clamp(0., self.columns as f32),
        )
    }

    fn closest(&self, pos: Pos2) -> usize {
        let (lane, fraction) = self.logical(pos);
        lane * self.columns + fraction.round() as usize
    }

    fn hit(&self, data: &Register, pos: Pos2, split: bool) -> Option<Drag> {
        let (lane, x) = self.logical(pos);
        if !self.band(lane).contains(pos) {
            return None;
        }
        let bit = lane * self.columns + (x as usize).min(self.columns - 1);
        let index = data.fields.partition_point(|field| field.bits.end <= bit);
        let field = data.fields.get(index)?;
        if split {
            return Some(Drag::Move(index));
        }
        let boundary = self.closest(pos);
        if (x - x.round()).abs() * self.step < 6f32.min(self.step * 0.25) {
            if boundary == field.bits.start && index > 0 {
                return Some(Drag::Resize(index - 1));
            }
            if boundary == field.bits.end && index + 1 < data.fields.len() {
                return Some(Drag::Resize(index));
            }
        }
        Some(Drag::Move(index))
    }

    fn draw(&self, paint: &Painter, p: &AppPalette, editor: &Editor, hover: Option<&Drag>) {
        let colors = WorkbenchColors::from_palette(p);
        paint.rect_filled(paint.clip_rect(), 5., colors.recessed);
        for lane in 0..self.lanes {
            let band = self.band(lane);
            if !band.expand(36.).intersects(paint.clip_rect()) {
                continue;
            }
            let first = lane * self.columns;
            self.ruler(paint, &colors, band, first, editor.data.offset);
            for (i, field) in editor.data.fields.iter().enumerate() {
                let range = editor.range(i, field);
                let start = range.start.max(first);
                let end = range.end.min(first + self.columns);
                if start >= end {
                    continue;
                }
                let rect = Rect::from_two_pos(
                    pos2(self.x(start - first), band.top()),
                    pos2(self.x(end - first), band.bottom()),
                );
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
        let lane = bit / self.columns;
        let x = self.x(bit % self.columns);
        let band = self.band(lane);
        paint.vline(x, band.expand(4.).y_range(), Stroke::new(3., colors.accent));
        paint.circle_filled(pos2(x, band.center().y), 5., colors.accent);
    }

    fn ruler(&self, paint: &Painter, c: &WorkbenchColors, band: Rect, first: usize, offset: i64) {
        paint.rect_filled(band, 2., c.raised);
        paint.rect_stroke(band, 2., Stroke::new(1., c.border), StrokeKind::Inside);
        let stride = (34. / self.step).max(1.).log2().ceil().exp2() as usize;
        for bit in 0..self.columns {
            let x = self.x(bit);
            let center = (x + self.x(bit + 1)) * 0.5;
            if !paint.clip_rect().expand(18.).x_range().contains(center) {
                continue;
            }
            if (first + bit).is_multiple_of(stride) {
                paint.text(
                    pos2(center, band.top() - 14.),
                    Align2::CENTER_CENTER,
                    (offset + (first + bit) as i64).to_string(),
                    FontId::monospace(12.),
                    c.text_secondary,
                );
            }
            if self.step >= 4. {
                for a in [band.top(), band.bottom() - 7.] {
                    paint.vline(x, a..=a + 7., Stroke::new(1., c.border));
                }
            }
        }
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
            && let Some(hit) = grid.hit(&self.data, pos, self.split)
        {
            let i = match hit {
                Drag::Move(i) | Drag::Resize(i) => i,
            };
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
        if let Some(pos) = response.interact_pointer_pos() {
            self.follow(grid, pos);
        }
        if self.drag.is_some() && !ui.input(|i| i.pointer.primary_down()) {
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
                *to = match grid.hit(&self.data, pos, true) {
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
                let (grid, response) = Grid::allocate(ui, &self.data, size, view);
                let edit = self.interaction(ui, &response, &grid);
                let hover = response
                    .hover_pos()
                    .and_then(|pos| grid.hit(&self.data, pos, self.split));
                let paint = ui.painter_at(response.rect);
                grid.draw(&paint, p, self, hover.as_ref());
                if let Some(hit) = hover {
                    let cursor = match hit {
                        Drag::Resize(_) => CursorIcon::ResizeHorizontal,
                        _ if self.split => CursorIcon::Crosshair,
                        _ => CursorIcon::Grab,
                    };
                    let i = match hit {
                        Drag::Move(i) | Drag::Resize(i) => i,
                    };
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
