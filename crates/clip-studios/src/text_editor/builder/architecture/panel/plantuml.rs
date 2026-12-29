//! Role and local styling controls for authored PlantUML declarations.
use super::*;

impl Diagram {
    pub(super) fn plant_heading(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        i: usize,
    ) -> Option<String> {
        let n = &self.elements[i];
        let style = n.fields.decoration.as_ref();
        let mut next = n.kind.as_str();
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            if self.language == C4 || style.is_some_and(|d| d.role.is_some()) {
                egui::ComboBox::from_id_salt("plant_role")
                    .width(132.)
                    .height(390.)
                    .selected_text(short(friendly(&n.kind), 15))
                    .show_ui(ui, |ui| {
                        for &kind in self
                            .palette
                            .iter()
                            .filter(|kind| compatible(self.language, n, kind))
                        {
                            ui.selectable_value(&mut next, kind, friendly(kind));
                        }
                    });
            } else {
                ui.strong(friendly(&n.kind));
            }
            if let Some(id) = &n.id {
                ui.monospace(short(id, 10)).on_hover_text(id);
            }
            if let Some(style) = style {
                edit = ui
                    .menu_button("Style", |ui| {
                        style.properties(ui, panel, n, &mut self.draft.stereotype)
                    })
                    .inner
                    .flatten();
            }
            panel.line(ui, n.header.clone());
        });
        if next != n.kind {
            edit = if self.language == C4 {
                Some(replace(
                    panel.source,
                    n.header.start..n.header.start + n.kind.len(),
                    next,
                ))
            } else {
                style?.change_role(panel.source, n, next)
            };
        }
        if edit.is_some() {
            panel.view.focus = Some(n.key());
        }
        edit
    }
}

fn compatible(language: Language, n: &Element, kind: &str) -> bool {
    if language == C4 {
        return c4::family(&n.kind) == c4::family(kind);
    }
    if n.body.is_some() {
        matches!(
            kind,
            "package" | "rectangle" | "cloud" | "folder" | "frame" | "node"
        )
    } else {
        !matches!(kind, "package" | "rectangle" | "folder" | "frame")
    }
}

impl plant::Decoration {
    fn properties(
        &self,
        ui: &mut Ui,
        panel: &Inspector<'_>,
        n: &Element,
        draft: &mut String,
    ) -> Option<String> {
        let s = panel.source;
        ui.strong("Stereotype");
        let apply = ui
            .horizontal(|ui| {
                let entered = text_field(ui, draft, "Name", &mut false, 150., 52);
                let valid =
                    draft != self.stereotype(s) && (draft.is_empty() || edit::literal(draft));
                action(ui, panel.palette, "Apply", valid) || entered && valid
            })
            .inner;
        if apply {
            ui.close();
            return Some(self.apply_stereotype(s, n, draft));
        }
        ui.separator();
        ui.strong("Fill color");
        if let Some(color) =
            clip_ui::ui_ext::swatches(ui, self.color(s), crate::text_editor::PAINTS)
        {
            ui.close();
            return Some(self.apply_color(s, n, &color));
        }
        if self.color.is_some() && ui.selectable_label(false, "Use diagram color").clicked() {
            ui.close();
            return Some(self.apply_color(s, n, ""));
        }
        None
    }
}
