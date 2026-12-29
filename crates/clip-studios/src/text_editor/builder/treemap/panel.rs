use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Create {
    Item,
    Group,
    Split,
}

impl Treemap {
    pub(super) fn toolbar(&mut self, ui: &mut Ui, p: &AppPalette, list: &mut bool) -> Option<Edit> {
        ui.add_space(5.);
        let limit = if ui.available_width() < 500. { 14 } else { 24 };
        let mut op = None;
        ui.horizontal_wrapped(|ui| {
            op = self
                .heading
                .show(ui, &self.doc.source, p, limit)
                .map(Edit::Title);
            ui.separator();
            for kind in [Create::Item, Create::Group] {
                if let Some(add) = self.create_popup(ui, p, kind) {
                    op = Some(add);
                }
            }
            toggle(ui, list, "Outline").on_hover_text("List all entries, including zero values");
        });
        op
    }

    pub(super) fn breadcrumbs(&mut self, ui: &mut Ui, p: &AppPalette) {
        let root = self.cursor.root;
        let ancestors = self.doc.path(root);
        let tail = if ui.available_width() < 610. { 1 } else { 2 };
        let hidden_end = ancestors.len().saturating_sub(tail).max(1);
        let mut next = None;
        ui.horizontal_wrapped(|ui| {
            if root != 0
                && ui
                    .add(
                        Secondary
                            .button_with_icon(Some(Icon::ArrowLeft), "", p)
                            .compact(),
                    )
                    .on_hover_text("Up one level (Backspace)")
                    .clicked()
            {
                next = Some(self.doc.nodes[root].parent);
            }
            for (index, &i) in ancestors.iter().enumerate() {
                if (1..hidden_end).contains(&index) {
                    if index == 1 {
                        next = self
                            .ancestor_menu(ui, p, &ancestors[1..hidden_end])
                            .or(next);
                    }
                    continue;
                }
                if i != 0 {
                    ui.weak("›");
                }
                let name = &self.doc.nodes[i].name;
                let button = selection_button(None, short(name, 16), i == root, p);
                if ui.add(button).on_hover_text(name).clicked() {
                    next = Some(i);
                }
            }
            ui.separator();
            let count = self.doc.nodes[self.doc.descendants(root)]
                .iter()
                .filter(|n| !n.group())
                .count();
            ui.strong(format!("{} total", weights::show(self.weights()[root])));
            ui.small(if count == 1 {
                "1 item".into()
            } else {
                format!("{count} items")
            });
        });
        if let Some(id) = next {
            self.open(id);
        }
        ui.add_space(3.);
    }

    fn ancestor_menu(&self, ui: &mut Ui, p: &AppPalette, hidden: &[usize]) -> Option<usize> {
        let button = ui
            .add(Secondary.button("…", p).compact())
            .on_hover_text("Other parents");
        egui::Popup::menu(&button)
            .show(|ui| {
                egui::ScrollArea::vertical()
                    .max_height(240.)
                    .show(ui, |ui| {
                        hidden.iter().copied().find(|&i| {
                            let name = &self.doc.nodes[i].name;
                            ui.selectable_label(false, short(name, 32))
                                .on_hover_text(name)
                                .clicked()
                        })
                    })
                    .inner
            })?
            .inner
    }

    fn create_popup(&mut self, ui: &mut Ui, p: &AppPalette, kind: Create) -> Option<Edit> {
        let original = self.doc.weights[self.cursor.selected];
        let (icon, caption, initial) = match kind {
            Create::Item => (Icon::Plus, "Item", weights::UNIT),
            Create::Group => (Icon::Plus, "Group", weights::UNIT),
            Create::Split => (Icon::Scissors, "Split", original / 2),
        };
        let available = self.doc.nodes.len() <= source::LIMIT && initial > 0;
        let response = ui.add_enabled(
            available,
            Secondary.button_with_icon(Some(icon), caption, p).compact(),
        );
        if response.clicked() {
            self.create = Form {
                amount: weights::show(initial),
                ..Default::default()
            };
        }
        egui::Popup::menu(&response)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_min_width(226.);
                let target = if kind == Create::Split {
                    self.cursor.selected
                } else {
                    self.cursor.root
                };
                let destination = short(&self.doc.nodes[target].name, 24);
                let title = if kind == Create::Split {
                    format!("Split {destination}")
                } else {
                    format!("Add {} in {destination}", caption.to_lowercase())
                };
                ui.strong(title);
                self.create.entry(ui, p, kind, original, response.clicked())
            })?
            .inner
    }

    pub(super) fn inspector(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<Edit> {
        let i = self.cursor.selected;
        if let Some(plot::Drag::Resize { cut, amount, .. }) = &self.drag {
            ui.strong(format!("Redistribute {}", weights::show(cut.total)));
            for (range, previous, next) in cut.sides(*amount) {
                let mut index = range.start;
                let mut names = vec![];
                while index < range.end {
                    names.push(self.doc.nodes[index].name.as_str());
                    index = self.doc.nodes[index].end;
                }
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(self.ink(panel.palette, range.start), "●");
                    ui.label(short(&names.join(" + "), 27));
                    ui.strong(format!(
                        "{} → {}",
                        weights::show(previous),
                        weights::show(next)
                    ));
                });
            }
            ui.small("Release to apply or press Esc to cancel.");
            return None;
        }
        if i == 0 {
            ui.label("Add an item or group above the map.");
            return None;
        }
        let n = &self.doc.nodes[i];
        let p = panel.palette;
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(self.ink(p, i), "●");
            ui.strong(if n.group() { "Group" } else { "Item" });
            ui.label(short(&n.name, 15)).on_hover_text(&n.name);
            panel.line(ui, n.label.clone());
        });
        if self.drag.is_some() {
            ui.label(format!("Value    {}", weights::show(self.weights()[i])));
            ui.small("Release to apply or press Esc to cancel.");
            return None;
        }
        let mut op = self.fields.edit(ui, p, n, self.doc.weights[i]);
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if self.doc.nodes[i].group() {
                if ui
                    .add(
                        Secondary
                            .button_with_icon(Some(Icon::Folder), "Open", p)
                            .compact(),
                    )
                    .clicked()
                {
                    self.open(i);
                }
            } else if let Some(split) = self.create_popup(ui, p, Create::Split) {
                op = Some(split);
            }
            op = self.move_menu(ui, p).or(op.take());
            op = self.style_menu(ui, p).or(op.take());
        });
        ui.horizontal_wrapped(|ui| {
            op = self.sequence(ui, p).or(op.take());
            op = self.remove_button(ui, p).or(op.take());
        });
        op
    }

    fn style_menu(&self, ui: &mut Ui, p: &AppPalette) -> Option<Edit> {
        let active = self.doc.class(self.cursor.selected);
        if active.is_none() && self.doc.classes.is_empty() {
            return None;
        }
        let name = short(active.unwrap_or("Style"), 11);
        let button = Secondary
            .button_with_icon(Some(Icon::Palette), name, p)
            .compact();
        let response = ui
            .add(button)
            .on_hover_text("Apply a class declared in Source");
        egui::Popup::menu(&response)
            .show(|ui| {
                ui.strong("Style");
                if ui.selectable_label(active.is_none(), "Default").clicked() {
                    return Some(Edit::Style(None));
                }
                for (name, tint) in &self.doc.classes {
                    let chosen = ui
                        .horizontal(|ui| {
                            if let Some(ink) = tint {
                                ui.colored_label(*ink, "●");
                            }
                            ui.selectable_label(active == Some(name), short(name, 28))
                                .clicked()
                        })
                        .inner;
                    if chosen && active != Some(name) {
                        return Some(Edit::Style(Some(name.clone())));
                    }
                }
                None
            })?
            .inner
    }

    fn move_menu(&self, ui: &mut Ui, p: &AppPalette) -> Option<Edit> {
        let i = self.cursor.selected;
        let response = ui.add(Secondary.button("Move to…", p).compact());
        egui::Popup::menu(&response)
            .show(|ui| {
                ui.strong("Destination");
                egui::ScrollArea::vertical()
                    .max_height(240.)
                    .show(ui, |ui| {
                        for (j, n) in self.doc.nodes.iter().enumerate() {
                            if !n.group() || self.doc.descendants(i).contains(&j) {
                                continue;
                            }
                            let current = j == self.doc.nodes[i].parent;
                            let caption =
                                format!("{}{}", "   ".repeat(n.depth.min(6)), short(&n.name, 32));
                            if ui.selectable_label(current, caption).clicked() && !current {
                                return Some(Edit::Move(Drop::Into(j)));
                            }
                        }
                        None
                    })
                    .inner
            })?
            .inner
    }

    fn sequence(&self, ui: &mut Ui, p: &AppPalette) -> Option<Edit> {
        let i = self.cursor.selected;
        let siblings = &self.doc.nodes[self.doc.nodes[i].parent].children;
        let at = siblings.iter().position(|&j| i == j)?;
        for (icon, hint, pos) in [
            (Icon::ArrowUp, "Earlier in Source", at.checked_sub(1)),
            (Icon::ArrowDown, "Later in Source", Some(at + 1)),
        ] {
            let neighbor = pos.and_then(|j| siblings.get(j));
            if ui
                .add_enabled(
                    neighbor.is_some(),
                    Secondary.button_with_icon(Some(icon), "", p).compact(),
                )
                .on_hover_text(hint)
                .clicked()
            {
                return Some(Edit::Move(Drop::Exchange(*neighbor?)));
            }
        }
        None
    }

    fn remove_button(&self, ui: &mut Ui, p: &AppPalette) -> Option<Edit> {
        let i = self.cursor.selected;
        let button = ui.add(
            Destructive
                .button_with_icon(Some(Icon::Trash), "Remove", p)
                .compact(),
        );
        if self.doc.nodes[i].children.is_empty() {
            return button.clicked().then_some(Edit::Remove);
        }
        egui::Popup::menu(&button)
            .show(|ui| {
                ui.strong(format!(
                    "Remove {} and all its contents?",
                    short(&self.doc.nodes[i].name, 24)
                ));
                ui.add(Destructive.button("Remove group", p).compact())
                    .clicked()
                    .then_some(Edit::Remove)
            })?
            .inner
    }

    pub(super) fn hint(&self, ui: &mut Ui, list: bool) {
        if let Some(note) = &self.note {
            ui.colored_label(ui.visuals().warn_fg_color, note);
            return;
        }
        let text = match self.drag {
            Some(plot::Drag::Resize { ref cut, amount, .. }) => format!(
                "{}  +  {}  =  {}      ·      Shift for finer steps      ·      Esc to cancel",
                weights::show(amount), weights::show(cut.total - amount), weights::show(cut.total)),
            Some(plot::Drag::Move { destination: Some(Drop::Into(parent)), .. }) =>
                format!("Move into {}    ·    Esc to cancel", short(&self.doc.nodes[parent].name, 32)),
            Some(plot::Drag::Move { destination: Some(Drop::Exchange(j)), .. }) =>
                format!("Exchange with {}    ·    Esc to cancel", short(&self.doc.nodes[j].name, 32)),
            Some(plot::Drag::Move { .. }) => "Drop on a group to move or on a sibling to exchange positions".into(),
            None if list => "Drag to move    ·    Double-click a group to open or a value to edit".into(),
            None => "Drag dividers to share a total    ·    Drag tiles to move    ·    Double-click to open or edit".into(),
        };
        ui.small(text);
    }
}

impl Draft {
    fn edit(
        &mut self,
        ui: &mut Ui,
        p: &AppPalette,
        node: &source::Node,
        current: u64,
    ) -> Option<Edit> {
        let mut op = None;
        let width = (ui.available_width() - 139.).clamp(72., 173.);
        ui.horizontal_wrapped(|ui| {
            ui.add_sized([42., 26.], egui::Label::new("Name"));
            let enter = text_field(ui, &mut self.name, "Name", &mut self.focus_name, width, 120);
            let valid = !self.name.trim().is_empty() && self.name.trim() != node.name;
            if action(ui, p, "Rename", valid) || enter && valid {
                op = Some(Edit::Rename(self.name.clone()));
            }
        });
        let amount = ui
            .horizontal_wrapped(|ui| {
                let label = if node.group() { "Total" } else { "Value" };
                ui.add_sized([42., 26.], egui::Label::new(label));
                let enter = text_field(
                    ui,
                    &mut self.amount,
                    label,
                    &mut self.focus_amount,
                    width,
                    24,
                );
                let amount = weights::read(&self.amount);
                let valid = amount.is_ok_and(|v| v != current)
                    && (!node.group() || !node.children.is_empty());
                let apply = if node.group() { "Scale" } else { "Set" };
                if action(ui, p, apply, valid) || enter && valid {
                    op = amount.ok().map(Edit::Weight);
                }
                amount
            })
            .inner;
        if let Err(note) = amount {
            ui.small(note);
        } else if node.group() {
            ui.small("Scale adjusts all items proportionally.");
        }
        op
    }
}

impl Form {
    fn entry(
        &mut self,
        ui: &mut Ui,
        p: &AppPalette,
        kind: Create,
        original: u64,
        mut focus: bool,
    ) -> Option<Edit> {
        let hint = if kind == Create::Group {
            "Group name"
        } else {
            "Item name"
        };
        let mut submit = text_field(ui, &mut self.name, hint, &mut focus, 225., 120);
        if kind == Create::Group {
            submit |= text_field(ui, &mut self.first, "First item", &mut false, 225., 120);
        }
        ui.horizontal(|ui| {
            ui.label("Value");
            submit |= text_field(ui, &mut self.amount, "Amount", &mut false, 132., 24);
        });
        let op = self.proposal(kind, original);
        if kind == Create::Split
            && let Some(Edit::Split(_, v)) = op
        {
            ui.small(format!(
                "{} stays in the original item",
                weights::show(original - v)
            ));
        }
        let label = if kind == Create::Split {
            "Split"
        } else {
            "Create"
        };
        if action(ui, p, label, op.is_some()) || submit && op.is_some() {
            ui.close();
            return op;
        }
        None
    }

    fn proposal(&self, kind: Create, original: u64) -> Option<Edit> {
        let value = weights::read(&self.amount).ok()?;
        if self.name.trim().is_empty() {
            return None;
        }
        let name = self.name.clone();
        match kind {
            Create::Split => (0 < value && value < original).then_some(Edit::Split(name, value)),
            Create::Group if self.first.trim().is_empty() => None,
            _ => Some(Edit::Add {
                name,
                first: (kind == Create::Group).then(|| self.first.clone()),
                value,
            }),
        }
    }
}
