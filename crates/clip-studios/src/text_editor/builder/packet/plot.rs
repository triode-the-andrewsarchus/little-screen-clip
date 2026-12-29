use super::*;
use bit_grid::{Grid, Hit, Shape};

mod ink;
mod table;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Drag {
    Resize(usize),
    Move(usize),
    Draft,
}

/// Pending geometry is drawn without parsing or committing on each frame.
struct Preview {
    ranges: Vec<Range<usize>>,
    draft: Option<Range<usize>>,
    width: usize,
}

impl Packet {
    fn preview(&self) -> Preview {
        let mut ranges = Vec::with_capacity(self.doc.fields.len());
        let mut draft = None;
        let mut next = 0;
        for (i, f) in self.doc.fields.iter().enumerate() {
            let width = if i != self.index {
                f.bits.len()
            } else {
                match self.mode {
                    Mode::Edit => self.form.width,
                    Mode::Split => f.bits.len() - self.form.width,
                    _ => f.bits.len(),
                }
            };
            ranges.push(next..next + width);
            next += width;
            if i == self.index && matches!(self.mode, Mode::Split | Mode::After) {
                draft = Some(next..next + self.form.width);
                next += self.form.width;
            }
        }
        if self.mode == Mode::Append {
            draft = Some(next..next + self.form.width);
            next += self.form.width;
        }
        if let Some(Drag::Resize(at)) = self.drag {
            ranges[self.index].end = at;
            ranges[self.index + 1].start = at;
        }
        Preview {
            ranges,
            draft,
            width: next,
        }
    }

    pub(super) fn plot(&mut self, ui: &mut Ui, p: &AppPalette, view: &View) -> Option<Edit> {
        let reveal = std::mem::take(&mut self.reveal);
        let extra = if ui.available_width() < 600. { 16. } else { 2. };
        let size = vec2(
            ui.available_width().max(138.),
            (drawing::height(ui, view) - extra).max(108.),
        );
        if view.matrix {
            return self.table(ui, p, size, reveal);
        }
        egui::ScrollArea::both()
            .id_salt("packet_map")
            .auto_shrink([false, false])
            .max_height(size.y)
            .show(ui, |ui| {
                let initial = self.preview();
                let shape = Shape {
                    lanes: initial.width.div_ceil(self.doc.layout.columns).max(1),
                    columns: self.doc.layout.columns,
                    low_left: !self.doc.layout.reverse,
                    low_first: true,
                    minimum: vec2(14., 72.),
                };
                let (grid, response) = Grid::allocate(ui, shape, size, view);
                if reveal
                    && let Some(bits) = initial.draft.as_ref().or(initial.ranges.get(self.index))
                    && let Some(rect) = grid.fragment(bits.start / grid.columns, bits.clone())
                {
                    ui.scroll_to_rect(rect.expand(10.), None);
                }
                let edit = self.interact(ui, &grid, &response, &initial);
                let hover = self.feedback(ui, &grid, response.clone(), &initial);
                let shown = if self.drag.is_some() {
                    self.preview()
                } else {
                    initial
                };
                self.paint(&ui.painter_at(response.rect), p, &grid, &shown, hover);
                edit
            })
            .inner
    }

    fn interact(
        &mut self,
        ui: &Ui,
        grid: &Grid,
        response: &Response,
        initial: &Preview,
    ) -> Option<Edit> {
        if let Some(pos) = drawing::press(ui, response) {
            self.start(grid, initial, pos, response.double_clicked());
        }
        if self.drag.is_none() {
            return self.keys(ui, response, None);
        }
        if let Some(pos) = drawing::drag_position(ui, response) {
            self.follow(grid, pos);
        }
        if ui.input(clip_ui::ui_ext::drag_held) {
            drawing::scroll_edges(ui, response);
            return None;
        }
        ui.ctx().request_repaint();
        match self.drag.take()? {
            Drag::Resize(end) if end != self.doc.fields[self.index].bits.end => {
                Some(Edit::Boundary(end))
            }
            Drag::Move(to) if to != self.index => Some(Edit::Move(to)),
            Drag::Draft => {
                self.focus_name = true;
                None
            }
            _ => None,
        }
    }

    fn start(&mut self, grid: &Grid, initial: &Preview, pos: Pos2, double: bool) {
        let Some(bit) = grid.at(pos) else { return };
        if initial.adjusting(self, bit) {
            self.drag = Some(Drag::Draft);
            return;
        }
        if bit >= initial.width && self.can_add() {
            self.begin(Mode::Append);
            self.drag = Some(Drag::Draft);
            return;
        }
        let Some(hit) = grid.hit(&initial.ranges, |v| v, pos, double || self.pending()) else {
            return;
        };
        let i = hit.index();
        self.select(i);
        self.focus_name = double;
        self.drag = Some(match hit {
            Hit::Move(i) => Drag::Move(i),
            Hit::Resize(i) => Drag::Resize(self.doc.fields[i].bits.end),
        });
    }

    fn follow(&mut self, grid: &Grid, pos: Pos2) {
        let at = grid.closest(pos);
        let i = self.index;
        match self.drag {
            Some(Drag::Resize(_)) => {
                let min = self.doc.fields[i].bits.start + 1;
                let max = self.doc.fields[i + 1].bits.end - 1;
                self.drag = Some(Drag::Resize(at.clamp(min, max)));
            }
            Some(Drag::Move(_)) => {
                let to = grid
                    .at(pos)
                    .and_then(|bit| self.doc.field_at(bit))
                    .unwrap_or(i);
                self.drag = Some(Drag::Move(to));
            }
            Some(Drag::Draft) => {
                let width = match self.mode {
                    Mode::Split => self.doc.fields[i].bits.end.saturating_sub(at),
                    Mode::After => at.saturating_sub(self.doc.fields[i].bits.end),
                    _ => at.saturating_sub(self.doc.width),
                };
                self.form.width = width.clamp(1, self.limit());
            }
            None => (),
        }
    }

    fn feedback(&self, ui: &Ui, grid: &Grid, response: Response, preview: &Preview) -> Option<Hit> {
        if let Some(drag) = self.drag {
            ui.ctx().set_cursor_icon(if matches!(drag, Drag::Move(_)) {
                CursorIcon::Grabbing
            } else {
                CursorIcon::ResizeHorizontal
            });
            return None;
        }
        let pos = response.hover_pos()?;
        let bit = grid.at(pos)?;
        if preview.adjusting(self, bit) || bit >= preview.width && self.can_add() {
            response
                .on_hover_cursor(CursorIcon::Crosshair)
                .on_hover_text("Set the new field boundary");
            return None;
        }
        let hit = grid.hit(&preview.ranges, |v| v, pos, self.pending())?;
        let field = &self.doc.fields[hit.index()];
        let tip = match hit {
            Hit::Resize(i) => format!(
                "Share bits between {} and {}",
                short(field.name(), 30),
                short(self.doc.fields[i + 1].name(), 30)
            ),
            Hit::Move(i) => format!(
                "{}    ·    {}    ·    Bit {}",
                short(field.name(), 56),
                units(preview.ranges[i].len(), "bit"),
                address(&preview.ranges[i])
            ),
        };
        let icon = if matches!(hit, Hit::Resize(_)) {
            CursorIcon::ResizeHorizontal
        } else {
            CursorIcon::Grab
        };
        response.on_hover_cursor(icon).on_hover_text(tip);
        Some(hit)
    }

    fn keys(&mut self, ui: &Ui, response: &Response, rows: Option<&[usize]>) -> Option<Edit> {
        let key = drawing::focus_key(
            ui,
            response,
            &[
                Key::Enter,
                Key::F2,
                Key::Home,
                Key::End,
                Key::Insert,
                Key::Delete,
                Key::Plus,
                Key::Equals,
                Key::Minus,
            ],
        )?;
        match key {
            Key::Enter | Key::F2 => self.focus_name = true,
            Key::Insert if self.can_add() => self.begin(Mode::Append),
            Key::Delete if self.mode == Mode::Edit => return Some(Edit::Remove),
            Key::Plus | Key::Equals | Key::Minus => {
                let delta = if key == Key::Minus { -1 } else { 1 };
                let width = self
                    .form
                    .width
                    .saturating_add_signed(delta)
                    .clamp(1, self.limit());
                if !self.pending() && self.mode == Mode::Edit {
                    return Some(Edit::Width(width));
                }
                self.form.width = width;
            }
            _ if !self.doc.fields.is_empty() => self.navigate(key, rows),
            _ => (),
        }
        None
    }

    fn navigate(&mut self, key: Key, rows: Option<&[usize]>) {
        let index = self.index;
        let next = if let Some(rows) = rows {
            if rows.is_empty() {
                return;
            }
            let current = rows.iter().position(|&i| i == index).unwrap_or(0);
            let last = rows.len() - 1;
            rows[match key {
                Key::Home => 0,
                Key::End => last,
                Key::ArrowLeft | Key::ArrowUp => current.saturating_sub(1),
                _ => (current + 1).min(last),
            }]
        } else {
            self.neighbor(key)
        };
        self.select(next);
        self.reveal = true;
    }

    fn neighbor(&self, key: Key) -> usize {
        let index = self.index;
        let last = self.doc.fields.len() - 1;
        let field = &self.doc.fields[index];
        let columns = self.doc.layout.columns;
        match key {
            Key::Home => 0,
            Key::End => last,
            Key::ArrowUp => self
                .doc
                .field_at(field.bits.start.saturating_sub(columns))
                .unwrap_or(0),
            Key::ArrowDown => {
                let rows = field.bits.len().div_ceil(columns);
                self.doc
                    .field_at(field.bits.start + columns * rows)
                    .unwrap_or(last)
            }
            _ if (key == Key::ArrowLeft) != self.doc.layout.reverse => index.saturating_sub(1),
            _ => (index + 1).min(last),
        }
    }
}

impl Preview {
    fn adjusting(&self, packet: &Packet, bit: usize) -> bool {
        let Some(range) = &self.draft else {
            return false;
        };
        match packet.mode {
            Mode::Split => packet.doc.fields[packet.index].bits.contains(&bit),
            Mode::Append => bit >= range.start,
            _ => range.contains(&bit),
        }
    }
}
