use super::*;
use tools::{Prompt, Tools};

impl Panel {
    fn append_ui(
        &self,
        ui: &mut Ui,
        p: &AppPalette,
        s: &str,
        tools: &mut Tools,
        class: bool,
    ) -> Option<String> {
        ui.horizontal_wrapped(|ui| {
            if class {
                choice(ui, &mut tools.method, false, "Field");
                choice(ui, &mut tools.method, true, "Method");
            } else {
                ui.label("Line");
            }
            let hint = if class { "Member" } else { "Note text" };
            let width = if class { 133. } else { 174. };
            let enter = text_field(ui, &mut tools.member, hint, &mut false, width, 256);
            let valid = uml::valid_line(&tools.member);
            if action(ui, p, "Add", valid) || enter && valid {
                let edit = if class {
                    self.member(s, tools.method, &tools.member)
                } else {
                    self.add_note_line(s, &tools.member)
                };
                edit.map(|e| patches(s, vec![e]))
            } else {
                None
            }
        })
        .inner
    }

    pub(super) fn member_ui(
        &self,
        ui: &mut Ui,
        p: &AppPalette,
        s: &str,
        tools: &mut Tools,
        class: bool,
    ) -> Option<String> {
        let mut change = self.append_ui(ui, p, s, tools, class);
        let rows: Vec<_> = self.rows().filter(|row| self.editable(row.index)).collect();
        if rows.is_empty() {
            return change;
        }
        let height = ui.spacing().interact_size.y;
        egui::ScrollArea::vertical()
            .max_height((height + 5.) * 4.)
            .show_rows(ui, height, rows.len(), |ui, range| {
                for row in &rows[range] {
                    let index = row.index;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.;
                        let compact = ui.available_width() < 258.;
                        let len = if compact { 12 } else { 24 };
                        let caption = short(row.text, len);
                        let width = (ui.available_width() - 122.).max(60.);
                        let label = ButtonRole::Secondary.button(caption, p).compact();
                        if ui
                            .add_sized(vec2(width, height), label)
                            .on_hover_text(format!("Edit {}", row.text))
                            .clicked()
                        {
                            tools.prompt = Some(Prompt::row(index, row.text.to_owned()));
                        }
                        for (icon, up, adjacent) in [
                            (Icon::ArrowUp, true, index - 1),
                            (Icon::ArrowDown, false, index + 1),
                        ] {
                            let title = if up { "Move up" } else { "Move down" };
                            if ui
                                .add_enabled(
                                    self.editable(adjacent),
                                    ButtonRole::Secondary
                                        .button_with_icon(Some(icon), "", p)
                                        .compact(),
                                )
                                .on_hover_text(title)
                                .clicked()
                            {
                                change = self.move_line(s, index, up);
                            }
                        }
                        if ui
                            .add(
                                ButtonRole::Secondary
                                    .button_with_icon(Some(Icon::Trash), "", p)
                                    .compact(),
                            )
                            .on_hover_text("Delete line")
                            .clicked()
                        {
                            change = self.delete_line(s, index).map(|e| patches(s, vec![e]));
                        }
                    });
                }
            });
        change
    }
}
