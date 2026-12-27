//! Whole-object commands. All actions, including sidebar drops, use the same
//! composition and revision path as canvas gestures.
use super::*;
use clip_ui::{
    buttons::{ButtonRole, selection_button},
    icons::Icon,
};
use egui::{Key, Modifiers};
use std::collections::HashSet;

mod panel;

impl DrawingEditor {
    pub(super) fn accept_edit(&mut self, edit: Action, scene: &Scene) {
        if let Action::Change(change) = &edit
            && matches!(
                change.as_ref(),
                Change::Layers {
                    action: LayerAction::Duplicate(_),
                    ..
                }
            )
            && let Some(old) = self.model.as_ref()
        {
            self.selected = scene
                .items
                .iter()
                .skip(old.items.len())
                .filter(|i| i.container.is_none())
                .map(|i| i.id.clone())
                .collect();
            self.reset_selection();
        }
        self.accept_text(edit);
    }

    fn layer_action(&mut self, action: LayerAction, ctx: &egui::Context) {
        if !self.selected.is_empty() && !self.busy() {
            self.bend = None;
            self.gesture = None;
            self.queue(Change::Layers {
                ids: self.selected.clone(),
                action,
            });
            if let Some(id) = self.focus {
                ctx.memory_mut(|m| m.request_focus(id));
            }
        }
    }

    fn copy_offset(&self) -> LayerAction {
        LayerAction::Duplicate([22. / self.camera.scale.max(0.001); 2])
    }

    pub(super) fn selected_items(&self) -> impl Iterator<Item = &Item> {
        let ids: HashSet<_> = self.selected.iter().collect();
        self.model
            .iter()
            .flat_map(|s| s.items.iter())
            .filter(move |i| ids.contains(&i.id))
    }
    pub(super) fn arrangeable_count(&self) -> usize {
        let mut count = 0;
        for item in self.selected_items() {
            if item.can_align() {
                count += 1;
            } else if item.kind != Kind::Arrow || item.group.is_some() || item.in_frame {
                return 0;
            }
        }
        count
    }

    pub(super) fn layer_controls(&mut self, ui: &mut egui::Ui, palette: &AppPalette) {
        if ui
            .add(selection_button(
                Some(Icon::Layers),
                "Layers",
                self.layers_open,
                palette,
            ))
            .on_hover_text("Find, select and reorder objects")
            .clicked()
        {
            self.layers_open = !self.layers_open;
        }
        if self.selected.is_empty() {
            return;
        }
        ui.separator();
        let available = ui.available_width();
        ui.weak(format!("{} selected", self.selected.len()));
        if available < 490. {
            ui.menu_button("Actions", |ui| self.layer_actions(ui, palette));
        } else {
            self.layer_actions(ui, palette);
        }
    }

    fn layer_actions(&mut self, ui: &mut egui::Ui, palette: &AppPalette) {
        use LayerAction::*;
        let mut groups = HashSet::new();
        let mut singles = 0;
        for item in self.selected_items() {
            if !item.can_stack() {
                ui.weak("Frame order is fixed");
                return;
            }
            if let Some(id) = &item.group {
                groups.insert(id);
            } else {
                singles += 1;
            }
        }
        let can_group = groups.len() + singles > 1;
        let can_split = !groups.is_empty();
        let duplicate = self.copy_offset();
        let mut button = |icon, label: &str, hint: &str, action| {
            if ui
                .add_enabled(
                    !self.busy(),
                    ButtonRole::Secondary
                        .button_with_icon(icon, label, palette)
                        .compact(),
                )
                .on_hover_text(hint)
                .clicked()
            {
                self.layer_action(action, ui.ctx());
                if egui::containers::menu::is_in_menu(ui) {
                    ui.close();
                }
            }
        };
        button(
            Some(Icon::Copy),
            "Duplicate",
            "Copy with labels and internal connections (Ctrl+D)",
            duplicate,
        );
        if can_group {
            button(None, "Group", "Move together (Ctrl+G)", Group);
        }
        if can_split {
            button(
                None,
                "Ungroup",
                "Remove the outer group (Ctrl+Shift+G)",
                Ungroup,
            );
        }
        button(
            Some(Icon::ArrowUp),
            "Front",
            "Bring to front (Ctrl+])",
            Front,
        );
        button(Some(Icon::ArrowDown), "Back", "Send to back (Ctrl+[)", Back);
    }

    fn select_all(&mut self, ctx: &egui::Context) {
        self.choose_tool(None, false, ctx);
        let Some(model) = &self.model else {
            return;
        };
        let ids: Vec<_> = model
            .items
            .iter()
            .filter(|item| item.can_stack() && item.container.is_none())
            .map(|item| item.id.clone())
            .collect();
        match selection::roots(model, &ids) {
            Ok(ids) => self.selected = ids,
            Err(e) => self.edit_error = Some(e),
        }
    }

    pub(super) fn layer_keys(&mut self, ui: &mut egui::Ui, response: &egui::Response) {
        ui.memory_mut(|memory| {
            memory.set_focus_lock_filter(
                response.id,
                egui::EventFilter {
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    ..Default::default()
                },
            )
        });
        if self.gesture.is_some() {
            return;
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::A)) {
            self.select_all(ui.ctx());
            return;
        }
        if self.selected.is_empty() {
            return;
        }
        let command = ui.input_mut(|input| {
            [
                (
                    Modifiers::COMMAND | Modifiers::SHIFT,
                    Key::G,
                    LayerAction::Ungroup,
                ),
                (Modifiers::COMMAND, Key::G, LayerAction::Group),
                (Modifiers::COMMAND, Key::D, self.copy_offset()),
                (Modifiers::COMMAND, Key::OpenBracket, LayerAction::Back),
                (Modifiers::COMMAND, Key::CloseBracket, LayerAction::Front),
            ]
            .into_iter()
            .find(|(mods, key, _)| input.consume_key(*mods, *key))
        });
        if let Some((_, _, action)) = command {
            self.layer_action(action, ui.ctx());
            return;
        }
        let by = ui.input_mut(nudge);
        if by != [0.; 2] {
            self.queue(Change::Move {
                ids: self.selected.clone(),
                by,
            });
        }
    }
}
fn nudge(input: &mut egui::InputState) -> [f64; 2] {
    let mut steps = |key| {
        input.count_and_consume_key(Modifiers::SHIFT, key) as f64 * 10.
            + input.count_and_consume_key(Modifiers::NONE, key) as f64
    };
    [
        steps(Key::ArrowRight) - steps(Key::ArrowLeft),
        steps(Key::ArrowDown) - steps(Key::ArrowUp),
    ]
}
