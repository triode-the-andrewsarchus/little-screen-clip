//! Shared selection for the weighted map and the complete source outline.
use super::*;
use egui::PointerButton::Primary;
use layout::{Divider, Layout};

mod ink;
mod layout;
#[cfg(test)]
mod tests;

const ROW: f32 = 34.;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    Item(usize),
    Cut(usize),
}

pub(super) enum Drag {
    Move {
        at: Pos2,
        destination: Option<Drop>,
    },
    Resize {
        start: Pos2,
        cut: Divider,
        amount: u64,
        values: Vec<u64>,
    },
}

impl Treemap {
    pub(super) fn plot(&mut self, ui: &mut Ui, p: &AppPalette, view: &View) -> Option<Edit> {
        if !view.matrix {
            let (r, response) = drawing::canvas(ui, view);
            return self.interact(ui, p, response, Layout::pack(self, r), false);
        }
        let height = drawing::height(ui, view);
        let rows = self.doc.descendants(self.cursor.root).len() - 1;
        egui::ScrollArea::vertical()
            .id_salt("treemap_outline")
            .auto_shrink([false, false])
            .max_height(height)
            .show(ui, |ui| {
                let size = vec2(ui.available_width(), (rows as f32 * ROW).max(height));
                let (r, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
                let list = Layout::list(self, r);
                if std::mem::take(&mut self.reveal_row)
                    && let Some(row) = list.tiles.iter().find(|t| t.id == self.cursor.selected)
                {
                    ui.scroll_to_rect(row.rect, None);
                }
                if self.drag.is_some() {
                    drawing::scroll_edges(ui, &response);
                }
                self.interact(ui, p, response, list, true)
            })
            .inner
    }

    fn interact(
        &mut self,
        ui: &mut Ui,
        p: &AppPalette,
        response: Response,
        mut layout: Layout,
        list: bool,
    ) -> Option<Edit> {
        let root = self.cursor.root;
        if let Some(pos) = drawing::press(ui, &response)
            && let Some(hit) = layout.hit(pos)
        {
            self.begin(hit, &layout, pos, &response);
        }
        let mut edit = self.pointer(ui, &layout, &response);
        if self.drag.is_none() && edit.is_none() {
            edit = self.keys(ui, &response);
        }
        if root != self.cursor.root {
            ui.ctx().request_repaint();
            return edit;
        }
        if matches!(self.drag, Some(Drag::Resize { .. })) {
            layout = Layout::pack(self, response.rect);
        }
        let hit = response.hover_pos().and_then(|pt| layout.hit(pt));
        layout.paint(&ui.painter_at(response.rect), p, self, hit, list);
        self.feedback(ui, response, &layout, hit);
        edit
    }

    fn begin(&mut self, hit: Hit, layout: &Layout, pos: Pos2, response: &Response) {
        let dragging = response.drag_started_by(Primary);
        match hit {
            Hit::Item(i) => {
                self.select(i);
                if response.double_clicked() {
                    self.enter();
                } else if dragging {
                    self.drag = Some(Drag::Move {
                        at: pos,
                        destination: None,
                    });
                }
            }
            Hit::Cut(k) if dragging => {
                let cut = layout.cuts[k].clone();
                self.note = None;
                self.drag = Some(Drag::Resize {
                    start: pos,
                    amount: cut.initial,
                    cut,
                    values: self.doc.weights.clone(),
                });
            }
            Hit::Cut(_) => (),
        }
    }

    fn enter(&mut self) {
        let i = self.cursor.selected;
        if self.doc.nodes[i].group() {
            self.open(i);
        } else {
            self.fields.focus_amount = true;
        }
    }

    fn pointer(&mut self, ui: &Ui, layout: &Layout, response: &Response) -> Option<Edit> {
        let drag = self.drag.as_mut()?;
        if let Some(pos) = drawing::drag_position(ui, response) {
            match drag {
                Drag::Move { at, destination } => {
                    *at = pos;
                    *destination = layout
                        .at(pos)
                        .and_then(|id| self.doc.destination(self.cursor.selected, id));
                }
                Drag::Resize {
                    start,
                    cut,
                    amount,
                    values,
                } => {
                    let target = cut.target(pos - *start, ui.input(|i| i.modifiers.shift));
                    if target != *amount {
                        *values = cut.preview(&self.doc, target);
                        *amount = target;
                    }
                }
            }
        }
        if ui.input(clip_ui::ui_ext::drag_held) {
            return None;
        }
        ui.ctx().request_repaint();
        match self.drag.take()? {
            Drag::Move { destination, .. } => destination.map(Edit::Move),
            Drag::Resize { values, .. } => {
                (values != self.doc.weights).then_some(Edit::Resize(values))
            }
        }
    }

    fn keys(&mut self, ui: &Ui, response: &Response) -> Option<Edit> {
        let key = drawing::focus_key(
            ui,
            response,
            &[
                Key::Home,
                Key::End,
                Key::Backspace,
                Key::F2,
                Key::Enter,
                Key::Plus,
                Key::Equals,
                Key::Minus,
            ],
        )?;
        match key {
            Key::Backspace => self.up(),
            Key::F2 => self.fields.focus_name = true,
            Key::Enter => self.enter(),
            Key::Plus | Key::Equals | Key::Minus => {
                let value = self.doc.weights[self.cursor.selected];
                let step = weights::step(
                    self.doc.weights[self.cursor.root],
                    ui.input(|i| i.modifiers.shift),
                );
                let next = if key == Key::Minus {
                    value.saturating_sub(step)
                } else {
                    value + step
                };
                return Some(Edit::Weight(next));
            }
            _ => self.navigate(key),
        }
        ui.ctx().request_repaint();
        None
    }

    fn navigate(&mut self, key: Key) {
        let root = self.cursor.root;
        let i = self.cursor.selected;
        let node = &self.doc.nodes[i];
        let last = self.doc.nodes[root].end - 1;
        if last == root {
            return;
        }
        let target = match key {
            Key::Home => root + 1,
            Key::End => last,
            Key::ArrowRight => node.children.first().copied().unwrap_or(i),
            Key::ArrowLeft if node.parent > root => node.parent,
            Key::ArrowLeft => {
                self.up();
                return;
            }
            Key::ArrowUp => i.saturating_sub(1).max(root + 1),
            _ => (i + 1).min(last),
        };
        self.select(target);
    }

    fn feedback(&self, ui: &Ui, response: Response, layout: &Layout, hit: Option<Hit>) {
        match (&self.drag, hit) {
            (Some(Drag::Move { .. }), _) => ui.ctx().set_cursor_icon(CursorIcon::Grabbing),
            (Some(Drag::Resize { cut, .. }), _) => ui.ctx().set_cursor_icon(cut.icon()),
            (_, Some(Hit::Cut(k))) => {
                let cut = &layout.cuts[k];
                response.on_hover_cursor(cut.icon()).on_hover_text_at_pointer(
                    format!("Drag to redistribute {} between these branches. Hold Shift for finer steps.", weights::show(cut.total)));
            }
            (_, Some(Hit::Item(i))) => {
                let node = &self.doc.nodes[i];
                let detail = if node.group() {
                    "Double-click to open"
                } else {
                    "Double-click to edit the value"
                };
                let value = self.doc.weights[i];
                let percent = share(value, self.doc.weights[self.cursor.root]);
                let tip = format!(
                    "{}  ·  {}  ·  {percent}\n{detail}. Drag to move.",
                    node.name,
                    weights::show(value)
                );
                response
                    .on_hover_cursor(CursorIcon::Grab)
                    .on_hover_text_at_pointer(tip);
            }
            _ => (),
        }
    }
}

impl Divider {
    fn icon(&self) -> CursorIcon {
        if self.vertical {
            CursorIcon::ResizeHorizontal
        } else {
            CursorIcon::ResizeVertical
        }
    }
}

fn share(part: u64, whole: u64) -> String {
    if whole == 0 {
        return "—".into();
    }
    let pct = (part as f64 * 1000. / whole as f64).round() / 10.;
    if pct == 0. && part != 0 {
        "<0.1%".into()
    } else {
        format!("{pct}%")
    }
}
