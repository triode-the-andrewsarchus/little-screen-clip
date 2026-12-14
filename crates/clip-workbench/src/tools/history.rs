use egui::{Key, Modifiers, Ui, util::undoer::Undoer};

pub(super) fn history<T: Clone + PartialEq>(
    ui: &mut Ui,
    undo: &mut Undoer<T>,
    data: &mut T,
) -> bool {
    let mut changed = false;
    let ready = !ui.ctx().text_edit_focused();
    if !ui.input(|i| i.pointer.any_down()) {
        undo.feed_state(ui.input(|i| i.time), data);
        undo.add_undo(data);
    }
    let next = ready
        && ui.input_mut(|i| {
            i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)
                || i.consume_key(Modifiers::COMMAND, Key::Y)
        });
    let back = ready && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z));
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
        .on_hover_text("Ctrl+Y")
        .clicked()
        || next)
        && let Some(next) = undo.redo(data)
    {
        *data = next.clone();
        changed = true;
    }
    changed
}
