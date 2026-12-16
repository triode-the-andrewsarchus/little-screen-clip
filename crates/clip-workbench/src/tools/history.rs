use egui::{Key, Modifiers, Ui, util::undoer::Undoer};

pub(super) fn history<T: Clone + PartialEq>(
    ui: &mut Ui,
    undo: &mut Undoer<T>,
    data: &mut T,
) -> bool {
    let mut changed = false;
    if !ui.input(|i| i.pointer.any_down()) {
        undo.feed_state(ui.input(|i| i.time), data);
        if ui.input(|i| i.pointer.primary_released()) && !ui.ctx().text_edit_focused() {
            undo.add_undo(data);
        } else if undo.is_in_flux() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs(1));
        }
    }
    let (back, next) = shortcuts(ui, undo.has_undo(data), undo.has_redo(data));
    if (ui
        .add_enabled(undo.has_undo(data), egui::Button::new("Undo"))
        .on_hover_text("Ctrl+Z")
        .clicked()
        || back)
        && let Some(prev) = undo.undo(data)
    {
        *data = prev.clone();
        changed = true;
    }
    if (ui
        .add_enabled(undo.has_redo(data), egui::Button::new("Redo"))
        .on_hover_text("Ctrl+Y or Ctrl+Shift+Z")
        .clicked()
        || next)
        && let Some(next) = undo.redo(data)
    {
        *data = next.clone();
        changed = true;
    }
    changed
}

pub(super) fn shortcuts(ui: &Ui, can_undo: bool, can_redo: bool) -> (bool, bool) {
    let ready = !ui.ctx().text_edit_focused() && !egui::Popup::is_any_open(ui.ctx());
    let next = ready
        && can_redo
        && ui.input_mut(|i| {
            i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)
                || i.consume_key(Modifiers::COMMAND, Key::Y)
        });
    let back = ready
        && can_undo
        && ui.input_mut(|i| !i.modifiers.shift && i.consume_key(Modifiers::COMMAND, Key::Z));
    (back, next)
}
