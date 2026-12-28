//! Local creation targets. Section labels and their actions travel together
//! when only a slice of a long section can be seen.
use super::*;
use ButtonRole::Secondary;
use egui::CursorIcon;

impl Layout {
    pub(super) fn header(&self, i: usize, clip: Rect) -> Rect {
        let section = self.sections[i];
        let rect = Rect::from_min_size(section.min, vec2(section.width(), HEADER - 7.));
        let visible = rect.intersect(clip);
        if visible.width() >= 166. {
            Rect::from_min_max(
                pos2(visible.left(), rect.top()),
                pos2(visible.right(), rect.bottom()),
            )
        } else {
            rect
        }
    }

    pub(super) fn anchor(&self, pick: Pick, clip: Rect) -> Rect {
        let rect = match pick {
            Pick::Link(i) => self.header(i, clip),
            _ => self.focus_rect(pick),
        }
        .intersect(clip);
        if rect.is_positive() {
            rect
        } else {
            Rect::from_center_size(clip.center(), Vec2::ZERO)
        }
    }

    fn add_item(&self, board: &Board, i: usize, clip: Rect) -> Rect {
        let r = self.header(i, clip);
        if self.stacked {
            let y = HEADER + CARD * board.groups[i].items.len() as f32;
            Rect::from_min_size(r.min + vec2(8., y), vec2(r.width() - 16., 29.))
        } else {
            Rect::from_min_size(r.right_top() + vec2(-78., 5.), vec2(72., 28.))
        }
    }

    fn add_event(&self, i: usize) -> Rect {
        let card = self.cards[i];
        let y = 34. + self.events[i].len() as f32 * EVENT;
        Rect::from_min_size(
            card.left_bottom() + vec2(14., y),
            vec2(card.width() - 14., 29.),
        )
    }
}

impl Board {
    pub(super) fn insert_buttons(&mut self, ui: &mut Ui, layout: &Layout, p: &AppPalette) {
        let mut pressed = None;
        let clip = ui.clip_rect();
        let mut button = |entry: Entry, rect: Rect, label: &str| {
            if clip.intersects(rect) && entry.allowed(self) {
                let response = ui.place(rect, Secondary.button(label, p).compact());
                if response.clicked() {
                    pressed = Some((entry, response.rect));
                }
            }
        };
        let item = match self.kind {
            Kind::Kanban => "+ Add card",
            Kind::Journey => "+ Step",
            Kind::Timeline => "+ Period",
        };
        for (i, section) in self.groups.iter().enumerate() {
            if !layout.sections[i].intersects(clip) {
                continue;
            }
            button(Entry::Item(i), layout.add_item(self, i, clip), item);
            if self.kind == Kind::Timeline {
                for j in section.items.clone() {
                    button(Entry::Event(j), layout.add_event(j), "+ Add event");
                }
            }
        }
        if let Some((entry, rect)) = pressed {
            self.begin(entry, rect);
        }
    }

    pub(super) fn affordance(
        &self,
        response: egui::Response,
        hover: Option<Drag>,
        target: Option<Place>,
    ) {
        let icon = match self.drag.or(hover) {
            Some(Drag::Score(..)) => CursorIcon::ResizeVertical,
            Some(_) if self.drag.is_some() && target.is_none() => CursorIcon::NotAllowed,
            Some(_) if self.drag.is_some() => CursorIcon::Grabbing,
            Some(_) => CursorIcon::Grab,
            None => CursorIcon::Default,
        };
        let response = response.on_hover_cursor(icon);
        if self.drag.is_some() || self.form.is_some() {
            return;
        }
        let Some(point) = hover else {
            return;
        };
        let Some(label) = self.label(point.pick()) else {
            return;
        };
        response.on_hover_ui_at_pointer(|ui| {
            ui.set_max_width(286.);
            ui.strong(short(&label.text, 240));
            match point {
                Drag::Item(i) => self.item_details(ui, i),
                Drag::Score(_, n, _) => {
                    ui.label(format!("Click or drag to set score to {n}"));
                }
                _ => {}
            }
        });
    }

    fn item_details(&self, ui: &mut Ui, i: usize) {
        match &self.items[i].body {
            Details::Card(data) => {
                for text in [&data.assigned, &data.ticket, &data.priority] {
                    if !text.is_empty() {
                        ui.label(short(text, 90));
                    }
                }
            }
            Details::Step(step) => {
                ui.label(format!("Score {} of 5", step.score));
                for actor in step.actors.iter().take(6) {
                    ui.label(short(actor, 90));
                }
            }
            Details::Period(list) => {
                ui.label(units(list.len(), "event"));
            }
        }
    }
}

/// Keyboard traversal follows the same rows and columns the layout paints.
/// Across sections, preserve the row if possible, including event rows.
impl Board {
    pub(super) fn key(&mut self, ui: &Ui, response: &egui::Response, layout: &Layout) -> bool {
        use egui::Key;
        if self.drag.is_some() || self.form.is_some() {
            return false;
        }
        let Some(key) = drawing::focus_key(ui, response, &[Key::F2, Key::Enter, Key::Insert])
        else {
            return false;
        };
        let next = match key {
            Key::ArrowLeft => self.across(-1),
            Key::ArrowRight => self.across(1),
            Key::ArrowUp => self.vertical(false),
            Key::ArrowDown => self.vertical(true),
            _ => {
                let entry = match (key, self.kind, self.selected) {
                    (Key::Insert, Kind::Timeline, Pick::Port(port)) => Entry::Event(port.node),
                    (Key::Insert, _, _) => Entry::Item(self.current()),
                    _ => Entry::Rename(self.selected),
                };
                self.begin(entry, layout.anchor(self.selected, ui.clip_rect()));
                return true;
            }
        };
        if let Some(to) = next {
            self.select(to);
            self.reveal = true;
            ui.ctx().request_repaint();
        }
        true
    }

    fn across(&self, direction: isize) -> Option<Pick> {
        let group = self.current();
        let adjacent = group
            .checked_add_signed(direction)
            .filter(|&g| g < self.groups.len());
        let Pick::Port(port) = self.selected else {
            return adjacent.map(Pick::Link);
        };
        let lane = &self.groups[group].items;
        let within = port
            .node
            .checked_add_signed(direction)
            .filter(|i| lane.contains(i));
        let node = if let Some(i) = within
            && self.kind != Kind::Kanban
        {
            i
        } else {
            let dest = &self.groups[adjacent?].items;
            if dest.is_empty() {
                return adjacent.map(Pick::Link);
            }
            match self.kind {
                Kind::Kanban => (dest.start + port.node - lane.start).min(dest.end - 1),
                _ if direction < 0 => dest.end - 1,
                _ => dest.start,
            }
        };
        let count = self.items[node].events().len();
        let row = port
            .row
            .and_then(|j| count.checked_sub(1).map(|end| j.min(end)));
        Some(Pick::Port(Port { node, row }))
    }

    fn vertical(&self, down: bool) -> Option<Pick> {
        let group = self.current();
        let items = &self.groups[group].items;
        let Pick::Port(Port { node, row }) = self.selected else {
            return (down && !items.is_empty()).then_some(Pick::from(items.start));
        };
        if self.kind == Kind::Kanban {
            if down {
                return (node + 1 < items.end).then_some(Pick::from(node + 1));
            }
            if node > items.start {
                return Some(Pick::from(node - 1));
            }
        }
        if down {
            let j = row.map_or(0, |i| i + 1);
            return (j < self.items[node].events().len()).then_some(event(node, j));
        }
        Some(match row {
            None => Pick::Link(group),
            Some(0) => Pick::from(node),
            Some(j) => event(node, j - 1),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_keeps_relative_card_or_event_row_and_visits_empty_sections() {
        let mut b = Board::read("kanban\n  Alpha\n    a\n    b\n  Beta\n    c\n  Gamma\n").unwrap();
        b.select(b.vertical(true).unwrap());
        assert_eq!(b.selected, Pick::from(1));
        b.select(b.across(1).unwrap());
        assert_eq!(b.selected, Pick::from(2));
        assert_eq!(b.vertical(false), Some(Pick::Link(1)));
        assert_eq!(b.across(1), Some(Pick::Link(2)));
        let mut t = Board::read("timeline\n  May : Launch : Fix\n  June : Test\n  July\n").unwrap();
        t.select(event(0, 1));
        t.select(t.across(1).unwrap());
        assert_eq!(t.selected, event(1, 0));
        assert_eq!(t.across(1), Some(Pick::from(2)));
        assert_eq!(t.vertical(false), Some(Pick::from(1)));
        assert_eq!(t.vertical(true), None);
    }
}
