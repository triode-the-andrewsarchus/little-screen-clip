//! The board has its own temporary arrangement. Mermaid also has a
//! direction directive which belongs to the saved document.
use super::*;

impl Schema {
    pub(super) fn toolbar(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
    ) -> Option<String> {
        let mut edit = None;
        if ui.is_enabled() && ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::F)) {
            self.begin(Mode::Find);
        }
        let width = ui.available_width();
        let compact = width < 660.;
        let narrow = width < 600.;
        ui.horizontal_wrapped(|ui| {
            if narrow {
                ui.spacing_mut().item_spacing.x = 3.;
            }
            self.add_tools(ui, p, width);
            if !narrow {
                ui.separator();
            }
            if toggle(ui, &mut self.layout.moving, "Move")
                .on_hover_text("Move cards in this view · Escape finishes")
                .changed()
            {
                self.choosing = None;
                view.matrix = false;
                self.board.cancel();
            }
            if toggle(ui, &mut view.matrix, "Matrix")
                .on_hover_text("Connections by source row and destination column")
                .changed()
            {
                self.choosing = None;
                self.layout.moving = false;
                self.board.cancel();
            }
            edit = self.layout_menu(ui, s, view);
            let find = selection_button(
                Some(Icon::Search),
                if compact { "" } else { "Find" },
                self.mode == Mode::Find,
                p,
            );
            if ui
                .add(find)
                .on_hover_text("Search cards, members and connections · Ctrl+F")
                .clicked()
            {
                if self.mode == Mode::Find {
                    self.cancel();
                } else {
                    self.begin(Mode::Find);
                }
            }
            if !view.matrix {
                if !narrow {
                    ui.separator();
                }
                view.controls(ui, p);
            }
        });
        edit
    }
    fn add_tools(&mut self, ui: &mut Ui, p: &AppPalette, width: f32) {
        let card = match self.language {
            Db => "Table",
            Er | Entities => "Entity",
            Network => "Network",
            _ => "Class",
        };
        let link = if self.language == Network {
            "Share"
        } else {
            "Link"
        };
        for (mode, icon, name) in [
            (Mode::AddCard, Icon::Plus, card),
            (Mode::AddLink, Icon::Link, link),
        ] {
            let active = self.mode == mode;
            let compact = width < 480. || (width < 548. && mode == Mode::AddLink);
            let button = selection_button(Some(icon), if compact { "" } else { name }, active, p);
            if ui
                .add(button)
                .on_hover_text(format!("Add {}", name.to_lowercase()))
                .clicked()
            {
                if active {
                    self.cancel();
                } else {
                    self.begin(mode);
                }
            }
        }
    }

    fn layout_menu(&mut self, ui: &mut Ui, s: &str, view: &mut View) -> Option<String> {
        let mut edit = None;
        egui::ComboBox::from_id_salt("schema_layout")
            .width(86.)
            .selected_text("Layout")
            .show_ui(ui, |ui| {
                ui.weak("This view");
                for (name, axis) in [
                    ("Reset layout", None),
                    ("Horizontal", Some(false)),
                    ("Vertical", Some(true)),
                ] {
                    let selected = self.layout.vertical == axis && self.layout.positions.is_empty();
                    if ui.selectable_label(selected, name).clicked() {
                        self.layout = Arrangement {
                            vertical: axis,
                            ..Default::default()
                        };
                        self.rebuild();
                        view.reset();
                        view.matrix = false;
                    }
                }
                if matches!(self.language, Classes | Er) {
                    ui.separator();
                    edit = self.direction_menu(ui, s);
                }
            });
        edit
    }

    fn direction_menu(&self, ui: &mut Ui, s: &str) -> Option<String> {
        let old = self.document.direction.as_ref().map(|r| &s[r.clone()]);
        ui.weak("Mermaid source");
        for (name, dir) in [
            ("Left to right", "LR"),
            ("Right to left", "RL"),
            ("Top to bottom", "TB"),
            ("Bottom to top", "BT"),
        ] {
            if ui.selectable_label(old == Some(dir), name).clicked() && old != Some(dir) {
                if let Some(slot) = &self.document.direction {
                    return Some(replace(s, slot.clone(), dir));
                }
                let (_, header) = mermaid_header(s)?;
                return Some(insert(s, header.end, &format!("    direction {dir}")));
            }
        }
        None
    }

    pub(super) fn arrange(&mut self, i: usize, delta: Vec2, view: &mut View) {
        let Some(rect) = self.board.card_rect(i) else {
            return;
        };
        let target = rect.translate(delta);
        for j in 0..self.document.groups.len() {
            if i != j
                && self
                    .board
                    .card_rect(j)
                    .is_some_and(|b| b.expand(14.).intersects(target))
            {
                self.notice = Some("Leave a little space between cards.".into());
                return;
            }
        }
        for (j, g) in self.document.groups.iter().enumerate() {
            if let Some(b) = self.board.card_rect(j) {
                self.layout.positions.insert(g.key.clone(), b.center());
            }
        }
        self.layout
            .positions
            .insert(self.document.groups[i].key.clone(), target.center());
        self.rebuild();
        view.manual = true;
    }
}
impl Schema {
    /// A new card or a taller list must not obscure a neighboring one.
    /// Resolve manually placed cards first and keep the other axis fixed.
    pub(in super::super) fn clear_overlaps(&mut self) {
        let positions = &mut self.layout.positions;
        let mut boxes: Vec<Rect> = Vec::new();
        let mut order: Vec<_> = self.document.groups.iter().enumerate().collect();
        order.sort_by_key(|(_, g)| !positions.contains_key(&g.key));
        for (i, g) in order {
            let Some(rect) = self.board.card_rect(i) else {
                continue;
            };
            let center = positions.entry(g.key.clone()).or_insert(rect.center());
            let mut area = Rect::from_center_size(*center, rect.size()).expand(12.);
            while let Some(hit) = boxes.iter().find(|b| b.intersects(area)) {
                area = area.translate(vec2(0., hit.bottom() - area.top() + 12.));
            }
            *center = area.center();
            boxes.push(area);
        }
    }
}
