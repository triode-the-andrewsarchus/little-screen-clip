//! Keep creation and rename over the active topic. All edits return through
//! the same proposal path as the inspector and keyboard.
use super::*;
use egui::Color32;

impl Tree {
    pub(super) fn toolbar(&mut self, ui: &mut Ui, p: &AppPalette, view: &mut View) {
        if ui.is_enabled()
            && self.editor.is_none()
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::F))
        {
            self.details = false;
            self.find = true;
            self.reveal = false;
        }
        let compact = ui.available_width() < 600.;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            self.topic_actions(ui, p, compact);
            let i = self.selected;
            let full = self.root != 0;
            let label = if full {
                "Whole map"
            } else if compact {
                "Focus"
            } else {
                "Focus branch"
            };
            if ui
                .add_enabled(full || i != 0, Secondary.button(label, p).compact())
                .on_hover_text(
                    "Isolate a branch to work on it   ·   F   ·   Esc for the entire map",
                )
                .clicked()
            {
                let root = if full { self.root } else { i };
                self.isolate(root);
            }
            let nodes = &self.topics[self.root..self.topics[self.root].end];
            let expand = nodes.iter().any(|t| t.folded);
            let label = if expand {
                "Expand all"
            } else if compact {
                "Fold"
            } else {
                "Fold branches"
            };
            let can_fold = expand || nodes.iter().skip(1).any(|node| !node.children.is_empty());
            if ui
                .add_enabled(can_fold, Secondary.button(label, p).compact())
                .on_hover_text("Collapse to first-level topics or show all descendants")
                .clicked()
            {
                self.fold_branches(!expand);
            }
            view.controls(ui, p);
        });
    }

    fn topic_actions(&mut self, ui: &mut Ui, p: &AppPalette, compact: bool) {
        let can_add = self.topics.len() < LIMIT;
        let i = self.selected;
        let topic = &self.topics[i];
        let mut intent = None;
        for (kind, icon, name, tip, ok) in [
            (
                Intent::Child,
                Icon::Plus,
                "New topic",
                "Add a child to the selected topic   ·   Tab",
                can_add,
            ),
            (
                Intent::Sibling,
                Icon::ArrowDown,
                "Sibling",
                "Add a sibling after this branch   ·   Enter",
                i != 0 && can_add,
            ),
            (
                Intent::Rename,
                Icon::Pencil,
                "Rename",
                "Rename the selected topic   ·   F2",
                topic.text.is_some(),
            ),
        ] {
            let role = if kind == Intent::Child {
                Primary
            } else {
                Secondary
            };
            let label = if compact && kind == Intent::Rename {
                ""
            } else {
                name
            };
            if ui
                .add_enabled(ok, role.button_with_icon(Some(icon), label, p).compact())
                .on_hover_text(tip)
                .clicked()
            {
                intent = Some(kind);
            }
        }
        if let Some(action) = intent {
            self.open(action);
        }
    }
    pub(super) fn popup(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
        anchor: Rect,
    ) -> Option<String> {
        let mut draft = self.editor.take()?;
        let mut open = true;
        let result = drawing::edit_popup(ui, anchor, &mut open).show(|ui| {
            ui.set_width(if matches!(draft.intent, Intent::Child | Intent::Sibling) {
                336.
            } else {
                264.
            });
            let topic = &self.topics[self.selected];
            let count = topic.end - self.selected;
            if let Some(note) = &self.note {
                ui.colored_label(ui.visuals().warn_fg_color, note);
            }
            draft.show(ui, p, topic, count)
        });
        match result?.inner {
            Action::Apply(again) => {
                let change = match draft.intent {
                    Intent::Child | Intent::Sibling => Change::Add {
                        sibling: draft.intent == Intent::Sibling,
                        name: &draft.name,
                        form: draft.form,
                        again,
                    },
                    Intent::Rename => Change::Rename(&draft.name),
                    Intent::Remove => Change::Remove,
                };
                let proposal = self.submit(s, view, change);
                if self.note.is_some() {
                    draft.focus = true;
                    self.editor = Some(draft);
                }
                proposal
            }
            Action::Pending if open => {
                self.editor = Some(draft);
                None
            }
            _ => {
                self.note = None;
                self.reveal = true;
                None
            }
        }
    }
}

enum Action {
    Pending,
    Apply(bool),
    Cancel,
}

impl Draft {
    fn confirm(ui: &mut Ui, p: &AppPalette, count: usize) -> Action {
        if count > 1 {
            ui.label(format!("This removes the entire branch of {count} topics."));
        }
        ui.horizontal(|ui| {
            if ui.add(Destructive.button("Remove", p).compact()).clicked() {
                Action::Apply(false)
            } else if ui.add(Secondary.button("Cancel", p).compact()).clicked() {
                Action::Cancel
            } else {
                Action::Pending
            }
        })
        .inner
    }
    fn show(&mut self, ui: &mut Ui, p: &AppPalette, topic: &Topic, count: usize) -> Action {
        let title = short(&topic.name, 28);
        let heading = match self.intent {
            Intent::Child => format!("Child of {title}"),
            Intent::Sibling => format!("Sibling after {title}"),
            Intent::Rename => "Rename topic".to_owned(),
            Intent::Remove => format!("Remove {title}?"),
        };
        ui.strong(heading);
        if self.intent == Intent::Remove {
            return Self::confirm(ui, p, count);
        }
        let add = self.intent != Intent::Rename;
        // The user may release Shift before the next paint pass.
        let again=add && ui.input(|input| input.events.iter().any(|event|
            matches!(event,egui::Event::Key{key:Key::Enter,pressed:true,modifiers,..} if modifiers.shift)
        ));
        let enter = text_field(
            ui,
            &mut self.name,
            "Topic name",
            &mut self.focus,
            ui.available_width(),
            180,
        );
        if add && let Some(form) = tiles(ui, p, self.form, None) {
            self.form = form;
            self.focus = true;
        }
        let valid = !self.name.trim().is_empty();
        ui.horizontal(|ui| {
            let label = if add { "Add" } else { "Rename" };
            let apply = ui
                .add_enabled(valid, Primary.button(label, p).compact())
                .clicked();
            if add
                && ui
                    .add_enabled(valid, Secondary.button("Add another", p).compact())
                    .on_hover_text("Add this topic, then start a sibling   ·   Shift+Enter")
                    .clicked()
            {
                return Action::Apply(true);
            }
            if ui.add(Secondary.button("Cancel", p).compact()).clicked() {
                return Action::Cancel;
            }
            if valid && (apply || enter) {
                return Action::Apply(again && enter);
            }
            Action::Pending
        })
        .inner
    }
}

pub(super) fn shape_menu(ui: &mut Ui, p: &AppPalette, topic: &Topic) -> Option<usize> {
    let trigger = ui.add(
        Secondary
            .button(format!("{}  ▾", FORMS[topic.form].0), p)
            .compact(),
    );
    egui::Popup::menu(&trigger)
        .width(336.)
        .show(|ui| tiles(ui, p, topic.form, Some(topic)))?
        .inner
        .filter(|&i| i != topic.form)
}

fn tiles(ui: &mut Ui, p: &AppPalette, form: usize, topic: Option<&Topic>) -> Option<usize> {
    let mut choice = None;
    for (row, entries) in FORMS.chunks(4).enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            for (column, (name, ..)) in entries.iter().enumerate() {
                let i = row * 4 + column;
                let enabled = topic.is_none_or(|topic| topic.can_shape(i));
                let tile = ui
                    .add_enabled_ui(enabled, |ui| {
                        drawing::tile(ui, p, name, i == form, |painter, r, ink| {
                            let line = Stroke::new(1.65, ink);
                            if i == 0 {
                                painter.hline(r.x_range(), r.center().y + 6., line);
                                painter.text(
                                    r.center() - vec2(0., 3.),
                                    Align2::CENTER_CENTER,
                                    "Aa",
                                    FontId::proportional(14.),
                                    ink,
                                );
                            } else {
                                layout::glyph(painter, r, i, Color32::TRANSPARENT, line);
                            }
                        })
                    })
                    .inner;
                if tile
                    .on_disabled_hover_text(
                        "Keep a compatible shape to preserve the ID and authored label.",
                    )
                    .clicked()
                {
                    choice = Some(i);
                }
            }
        });
    }
    choice
}
