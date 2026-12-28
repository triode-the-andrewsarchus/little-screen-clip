//! A single draft for content and typography. Font changes take effect with
//! the same Apply/Cancel action as typing, including the fit check.
use super::*;
use clip_ui::buttons::{ButtonRole, choice};
use little_clip_core::diagram::drawing::{TextAlign, VerticalAlign};

// Native family IDs and default line metrics in excalidraw-render. Imported
// line spacing survives unless the user explicitly changes the typeface.
const FACES: &[(i32, &str, f64)] = &[
    (5, "Excalifont", 1.25),
    (6, "Nunito", 1.35),
    (3, "Cascadia Code", 1.2),
    (7, "Lilita One", 1.15),
    (8, "Comic Shanns", 1.25),
    (1, "Virgil", 1.25),
    (2, "Helvetica", 1.15),
    (9, "Liberation Sans", 1.15),
];

pub(super) enum Submit {
    Idle,
    Commit { fit: bool },
    Cancel,
    Remove,
}

impl TextDraft {
    pub(super) fn controls(
        &mut self,
        ui: &mut egui::Ui,
        palette: &AppPalette,
        focus: &mut bool,
        bound: bool,
        arrow: bool,
    ) -> Submit {
        ui.separator();
        if bound {
            crate::ui_ext::section_header_with_action(ui, "Text", palette, |ui| {
                ui.checkbox(&mut self.wrap, "Wrap")
                    .on_hover_text("Break lines inside this shape. Line breaks you type are kept.");
            });
        } else {
            crate::ui_ext::section_header(ui, "Text", palette);
        }
        let id = ui.make_persistent_id(("drawing_text", self.target.id()));
        let shortcut = ui.memory(|m| m.has_focus(id))
            && ui.is_enabled()
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter));
        let mut output = egui::TextEdit::multiline(&mut self.value)
            .id(id)
            .desired_width(f32::INFINITY)
            .desired_rows(4)
            .show(ui);
        if std::mem::take(focus) {
            clip_ui::ui_ext::focus_text(ui.ctx(), &mut output, self.value.chars().count());
            output.response.scroll_to_me(None);
        }
        let valid = self.value.chars().count() <= 4096;
        if !valid {
            ui.colored_label(
                ui.visuals().error_fg_color,
                "Text is limited to 4096 characters",
            );
        }
        let mut result = submit(ui, palette, bound, valid, shortcut);
        if matches!(result, Submit::Commit { .. }) {
            // The next Undo belongs to the drawing, even if the accepted
            // edit has not come back from the measurement worker yet.
            output.response.surrender_focus();
        }
        ui.add_space(4.);
        font_controls(ui, &mut self.font);
        if !arrow {
            alignment(ui, &mut self.font, bound);
        }
        if (arrow || bound)
            && matches!(self.target, TextTarget::Existing(_))
            && ui
                .add(
                    ButtonRole::Secondary
                        .button("Remove label", palette)
                        .compact(),
                )
                .on_hover_text("Remove only this text and keep the object")
                .clicked()
        {
            result = Submit::Remove;
        }
        ui.add_space(6.);
        result
    }
}

fn submit(
    ui: &mut egui::Ui,
    palette: &AppPalette,
    bound: bool,
    valid: bool,
    shortcut: bool,
) -> Submit {
    let mut submit = Submit::Idle;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.;
        if ui
            .add_enabled(valid, ButtonRole::Primary.button("Apply text", palette))
            .on_hover_text("Apply text and font settings (Ctrl+Enter)")
            .clicked()
            || shortcut && valid
        {
            submit = Submit::Commit { fit: false };
        }
        if ui
            .add(ButtonRole::Secondary.button("Cancel", palette))
            .clicked()
        {
            submit = Submit::Cancel;
        }
        if bound
            && ui
                .add_enabled(valid, ButtonRole::Secondary.button("Fit", palette))
                .on_hover_text("Center the label and shrink it only if needed. Turn on Wrap to fit longer labels across several lines.")
                .clicked()
        {
            submit = Submit::Commit { fit: true };
        }
    });
    submit
}

fn font_controls(ui: &mut egui::Ui, font: &mut TextStyle) {
    ui.horizontal_wrapped(|ui| {
        let name = FACES
            .iter()
            .find(|(id, _, _)| *id == font.family)
            .map_or("Font", |(_, name, _)| *name);
        egui::ComboBox::from_id_salt("drawing_font")
            .selected_text(name)
            .width((ui.available_width() - 74.).clamp(84., 145.))
            .show_ui(ui, |ui| {
                for &(family, name, height) in FACES {
                    if ui
                        .selectable_value(&mut font.family, family, name)
                        .changed()
                    {
                        font.line_height = height;
                    }
                }
            });
        ui.add(
            egui::DragValue::new(&mut font.size)
                .range(1.0..=512.)
                .speed(0.5)
                .suffix(" px"),
        )
        .on_hover_text("Drag to change the font size or click to type");
    });
    ui.horizontal_wrapped(|ui| {
        for n in [16, 20, 24, 32, 48] {
            choice(ui, &mut font.size, f64::from(n), n.to_string())
                .on_hover_text(format!("{n} px"));
        }
    });
}
fn alignment(ui: &mut egui::Ui, font: &mut TextStyle, bound: bool) {
    ui.horizontal_wrapped(|ui| {
        for (value, name) in [
            (TextAlign::Left, "Left"),
            (TextAlign::Center, "Center"),
            (TextAlign::Right, "Right"),
        ] {
            choice(ui, &mut font.align, value, name);
        }
    });
    if bound {
        ui.horizontal_wrapped(|ui| {
            for (value, name) in [
                (VerticalAlign::Top, "Top"),
                (VerticalAlign::Middle, "Middle"),
                (VerticalAlign::Bottom, "Bottom"),
            ] {
                choice(ui, &mut font.vertical, value, name);
            }
        });
    }
}
