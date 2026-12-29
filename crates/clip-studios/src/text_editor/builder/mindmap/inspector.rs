//! The outline has its own scroll position. Keep search available while
//! browsing a large map and reserve the separate Topic tab for properties.
use super::*;
use clip_ui::buttons::selection_button;

impl Tree {
    pub(super) fn inspector(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        let p = panel.palette;
        self.tabs(ui, panel);
        self.searching = false;
        if !self.details {
            self.outline(ui, p);
            return None;
        }
        let i = self.selected;
        let topic = &self.topics[i];
        let mut command = None;
        if topic.text.is_some() {
            let submit = ui
                .horizontal(|ui| {
                    let mut focus = false;
                    let enter = text_field(
                        ui,
                        &mut self.rename,
                        "Topic name",
                        &mut focus,
                        (ui.available_width() - 88.).max(65.),
                        180,
                    );
                    let changed = self.rename.trim() != topic.name;
                    let clicked = ui
                        .add_enabled(changed, Primary.button("Rename", p).compact())
                        .clicked();
                    changed && (enter || clicked)
                })
                .inner;
            if submit {
                let name = self.rename.clone();
                return self.submit(panel.source, panel.view, Change::Rename(&name));
            }
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.strong(short(&topic.name, 25));
                ui.small("Edit rich text in Source");
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Shape");
            command = panel::shape_menu(ui, p, topic).map(Change::Shape);
            if !topic.id.is_empty() {
                ui.monospace(format!("ID {}", short(&topic.id, 18)));
            }
        });
        if topic.icon.is_some() || topic.class.is_some() {
            ui.horizontal_wrapped(|ui| {
                if let Some(icon) = &topic.icon {
                    ui.small(format!("Icon  {}", short(icon, 20)));
                }
                if let Some(class) = &topic.class {
                    ui.small(format!("Class  {}", short(class, 20)));
                }
            });
        }
        if let Some(parent) = self.parent_choice(ui) {
            command = Some(Change::Move { from: i, parent });
        }
        if let Some(action) = self.actions(ui, p) {
            command = Some(action);
        }
        self.submit(panel.source, panel.view, command?)
    }

    fn tabs(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) {
        let p = panel.palette;
        ui.horizontal_wrapped(|ui| {
            for (details, icon, name) in [
                (false, Icon::NodeTree, "Outline"),
                (true, Icon::Pencil, "Topic"),
            ] {
                if ui
                    .add(selection_button(
                        Some(icon),
                        name,
                        self.details == details,
                        p,
                    ))
                    .clicked()
                {
                    self.details = details;
                    self.follow = true;
                }
            }
            panel.line(ui, self.topics[self.selected].body.clone());
        });
    }
    fn actions(&mut self, ui: &mut Ui, p: &AppPalette) -> Option<Change<'static>> {
        let mut command = None;
        let i = self.selected;
        ui.horizontal_wrapped(|ui| {
            for (label, later, tip) in [("Earlier", false, "Ctrl+Up"), ("Later", true, "Ctrl+Down")]
            {
                if self.neighbor(later).is_some()
                    && ui
                        .add(Secondary.button(label, p).compact())
                        .on_hover_text(format!("Move branch   ·   {tip}"))
                        .clicked()
                {
                    command = Some(Change::Reorder(later));
                }
            }
            if let Some(parent) = self.topics[i].parent
                && parent != 0
                && ui
                    .add(Secondary.button("Outdent", p).compact())
                    .on_hover_text("Move up one level   ·   Shift+Tab")
                    .clicked()
            {
                command = Some(Change::Promote);
            }
        });
        ui.horizontal_wrapped(|ui| {
            let topic = &self.topics[i];
            if !topic.children.is_empty() {
                let label = if topic.folded { "Expand" } else { "Fold" };
                if ui
                    .add(Secondary.button(label, p).compact())
                    .on_hover_text("Space")
                    .clicked()
                {
                    self.fold(i);
                }
            }
            if i != 0
                && ui
                    .add(Destructive.button("Remove…", p).compact())
                    .on_hover_text("Delete")
                    .clicked()
            {
                self.open(Intent::Remove);
            }
        });
        command
    }

    fn parent_choice(&self, ui: &mut Ui) -> Option<usize> {
        let i = self.selected;
        let parent = self.topics[i].parent?;
        let mut dest = parent;
        ui.horizontal_wrapped(|ui| {
            ui.label("Parent");
            egui::ComboBox::from_id_salt("map_parent")
                .selected_text(short(&self.topics[parent].name, 20))
                .show_ui(ui, |ui| {
                    for (j, n) in self.topics.iter().enumerate() {
                        if j == parent || self.target(i, j).is_ok() {
                            ui.selectable_value(
                                &mut dest,
                                j,
                                format!("{}  ·  {}", j + 1, short(&n.name, 24)),
                            );
                        }
                    }
                });
        });
        (dest != parent).then_some(dest)
    }

    pub(super) fn results(&self) -> Vec<usize> {
        let needle = self.filter.trim().to_lowercase();
        if !needle.is_empty() {
            return self
                .topics
                .iter()
                .enumerate()
                .filter_map(|(i, topic)| {
                    (topic.name.to_lowercase().contains(&needle)
                        || topic.id.to_lowercase().contains(&needle))
                    .then_some(i)
                })
                .collect();
        }
        let mut i = self.root;
        let mut visible = Vec::new();
        while i < self.topics[self.root].end {
            visible.push(i);
            i = if self.topics[i].folded {
                self.topics[i].end
            } else {
                i + 1
            };
        }
        visible
    }

    fn search(&mut self, ui: &mut Ui, p: &AppPalette) -> bool {
        ui.horizontal(|ui| {
            let field = ui.next_auto_id();
            let before = self.filter.clone();
            if !before.is_empty() && ui.memory(|m| m.has_focus(field)) {
                self.next_result(ui);
            }
            let enter = text_field(
                ui,
                &mut self.filter,
                "Find a topic   ·   Ctrl+F",
                &mut self.find,
                (ui.available_width() - 78.).max(90.),
                120,
            );
            self.searching = ui.memory(|m| m.has_focus(field));
            if self.filter.is_empty() {
                ui.small(units(self.topics.len(), "topic"));
            } else if ui.add(Secondary.button("Clear", p).compact()).clicked() {
                self.filter.clear();
                self.follow = true;
            }
            if self.filter != before {
                self.result_index = 0;
                self.follow = true;
            }
            enter
        })
        .inner
    }

    fn next_result(&mut self, ui: &Ui) {
        let key = |key| ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key));
        if key(Key::ArrowDown) {
            self.result_index += 1;
        } else if key(Key::ArrowUp) {
            self.result_index = self.result_index.saturating_sub(1);
        } else {
            return;
        }
        self.follow = true;
    }

    fn outline(&mut self, ui: &mut Ui, p: &AppPalette) {
        let enter = self.search(ui, p);
        let items = self.results();
        if items.is_empty() {
            ui.small("No topics or IDs match.");
            return;
        }
        self.result_index = self.result_index.min(items.len() - 1);
        let filtered = !self.filter.is_empty();
        let selected = if filtered {
            self.result_index
        } else {
            items.iter().position(|&i| i == self.selected).unwrap_or(0)
        };
        let mut pick = enter.then_some(items[selected]);
        let mut fold = None;
        let height = (ui.clip_rect().bottom() - ui.next_widget_position().y - 5.).max(96.);
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt(("map_outline", self.root, filtered))
            .max_height(height)
            .auto_shrink([false, true]);
        // Render visible rows only. Adjacent branches stay in sight when
        // keyboard navigation moves to an item outside the current window.
        const ROW: f32 = 24.;
        ui.spacing_mut().item_spacing = vec2(4., 1.);
        ui.spacing_mut().interact_size.y = ROW;
        ui.spacing_mut().button_padding.y = 2.;
        if std::mem::take(&mut self.follow) {
            let top = selected.saturating_sub(2) as f32 * (ROW + ui.spacing().item_spacing.y);
            scroll = scroll.vertical_scroll_offset(top);
        }
        scroll.show_rows(ui, ROW, items.len(), |ui, rows| {
            for index in rows {
                let i = items[index];
                let (row, toggle) = self.outline_row(ui, p, i, index == selected);
                if row.clicked() {
                    pick = Some(i);
                }
                if toggle {
                    fold = Some(i);
                }
            }
        });
        if let Some(i) = fold {
            self.fold(i);
        }
        if let Some(i) = pick {
            self.filter.clear();
            self.jump(i);
            self.follow = filtered;
        }
    }

    fn outline_row(
        &self,
        ui: &mut Ui,
        p: &AppPalette,
        i: usize,
        active: bool,
    ) -> (egui::Response, bool) {
        let node = &self.topics[i];
        let mut fold = false;
        ui.horizontal(|ui| {
            if self.filter.is_empty() {
                let depth = node.depth.saturating_sub(self.topics[self.root].depth);
                ui.add_space(depth.min(7) as f32 * 13.);
                if node.children.is_empty() {
                    ui.add_space(20.);
                } else {
                    let text = if node.folded { "▸" } else { "▾" };
                    if ui
                        .add_sized([20., 23.], egui::Button::new(text).frame(false))
                        .on_hover_text(if node.folded { "Expand" } else { "Fold" })
                        .clicked()
                    {
                        fold = true;
                    }
                }
            }
            let (dot, _) = ui.allocate_exact_size(vec2(9., 12.), Sense::hover());
            ui.painter()
                .circle_filled(dot.center(), 3.6, drawing::series(p, node.ink));
            let label = self.row_label(node);
            let count = if node.children.is_empty() || !self.filter.is_empty() {
                String::new()
            } else {
                node.children.len().to_string()
            };
            let button = egui::Button::selectable(active, label)
                .right_text(egui::RichText::new(count).small())
                .truncate();
            let row = ui
                .add_sized([ui.available_width(), 24.], button)
                .on_hover_text(short(&node.name, 180));

            (row, fold)
        })
        .inner
    }

    fn row_label(&self, node: &Topic) -> String {
        let title = short(&node.name, 45);
        if !self.filter.is_empty()
            && let Some(parent) = node.parent
        {
            return format!("{title}    ·    {}", short(&self.topics[parent].name, 25));
        }
        title
    }
}
