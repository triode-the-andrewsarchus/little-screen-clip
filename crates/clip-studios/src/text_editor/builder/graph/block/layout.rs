//! Page spacing is a property of the diagram, independent of a selected group.
use super::*;

// BlockDiag and ActDiag both use an eight-pixel cell and spans of 8 × 5 cells.
const STANDARD: [u32; 2] = [64, 40];
const SHADOWS: [(&str, &str); 3] = [("none", "None"), ("blur", "Soft"), ("solid", "Solid")];

#[derive(Clone, Copy, PartialEq, Eq)]
struct Settings {
    gaps: [u32; 2],
    shadow: &'static str,
}

pub(super) struct Layout {
    original: Settings,
    draft: Settings,
}

impl Layout {
    pub(super) fn read(doc: &Document, s: &str) -> Self {
        let get = |key| doc.property(s, 0, key).map(|r| value(s, r));
        let gap = |key, default| get(key).and_then(|v| v.parse().ok()).unwrap_or(default);
        let style = get("shadow_style").unwrap_or("blur");
        let original = Settings {
            gaps: [
                gap("span_width", STANDARD[0]),
                gap("span_height", STANDARD[1]),
            ],
            shadow: SHADOWS
                .into_iter()
                .map(|(id, _)| id)
                .find(|id| id.eq_ignore_ascii_case(style))
                .unwrap_or("blur"),
        };
        Self {
            original,
            draft: original,
        }
    }

    fn apply(&self, doc: &Document, s: &str) -> String {
        let mut changes = Vec::new();
        let mut new = Vec::new();
        let mut set = |key: &str, text: String| {
            if let Some(token) = doc.property(s, 0, key) {
                changes.push((content(s, token), text));
            } else {
                new.push(format!("{key} = {text};"));
            }
        };
        for (axis, key) in ["span_width", "span_height"].into_iter().enumerate() {
            if self.original.gaps[axis] != self.draft.gaps[axis] {
                set(key, self.draft.gaps[axis].to_string());
            }
        }
        if self.original.shadow != self.draft.shadow {
            set("shadow_style", self.draft.shadow.into());
        }
        if !new.is_empty() {
            let page = &doc.sections[0];
            let sep = if s[page.body.clone()].contains('\n') {
                "\n"
            } else {
                " "
            };
            changes.push(page.insertion(s, &new.join(sep)));
        }
        patches(s, changes)
    }
}

impl Regions {
    pub(in crate::text_editor::builder::graph) fn layout_menu(
        &mut self,
        ui: &mut Ui,
        p: &AppPalette,
        s: &str,
    ) -> Option<String> {
        let button = ui
            .add(ButtonRole::Secondary.button("Spacing  ▾", p).compact())
            .on_hover_text("Adjust the space between nodes and their shadows");
        if button.clicked() {
            self.layout.draft = self.layout.original;
        }
        let popup = egui::Popup::menu(&button)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                self.layout.draft.controls(ui);
                ui.separator();
                if action(
                    ui,
                    p,
                    "Apply layout",
                    self.layout.original != self.layout.draft,
                ) {
                    ui.close();
                    return Some(self.layout.apply(&self.doc, s));
                }
                None
            });
        popup.and_then(|r| r.inner)
    }
}

impl Settings {
    fn controls(&mut self, ui: &mut Ui) {
        ui.strong("Space between nodes");
        ui.horizontal(|ui| {
            for (name, gaps) in [
                ("Standard", STANDARD),
                ("Roomy", [96, 100]),
                ("Wide", [160, 72]),
            ] {
                ui.selectable_value(&mut self.gaps, gaps, name);
            }
        });
        ui.horizontal(|ui| {
            for (name, value) in ["Columns", "Rows"].into_iter().zip(&mut self.gaps) {
                ui.label(name);
                ui.add(
                    egui::DragValue::new(value)
                        .suffix(" px")
                        .range(8..=1024)
                        .clamp_existing_to_range(false),
                );
            }
        });
        ui.horizontal(|ui| {
            ui.label("Shadows");
            for (id, text) in SHADOWS {
                ui.selectable_value(&mut self.shadow, id, text);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clip_diagrams::diagram::render_fixture;

    #[test]
    fn editing_only_the_active_page_settings_preserves_source_spelling() {
        let source = concat!(
            "blockdiag {\r\n",
            "\tspan_width = 40;\r\n",
            "\tspan_width = \"64\"; // columns\r\n",
            "\tgroup g { label = \"Δ\"; a; b; }\r\n",
            "\ta -> b;\r\n",
            "}"
        );
        let doc = Document::read(source).unwrap();
        let mut layout = Layout::read(&doc, source);
        assert_eq!(layout.original.gaps, STANDARD);
        assert_eq!(layout.apply(&doc, source), source);
        layout.draft.gaps = [96, 100];
        layout.draft.shadow = "none";
        let next = layout.apply(&doc, source);
        let original = source
            .strip_suffix('}')
            .unwrap()
            .replace("\"64\"", "\"96\"");
        assert_eq!(
            next,
            format!("{original}\tspan_height = 100;\r\n\tshadow_style = none;\r\n}}")
        );
        let parsed = Layout::read(&Document::read(&next).unwrap(), &next);
        assert!(parsed.original == layout.draft);
    }

    #[test]
    fn both_renderers_honor_one_spacing_edit_including_trailing_assignments() {
        for (format, source) in [
            (Format::Blockdiag, "blockdiag { a -> b; }"),
            (Format::Actdiag, "actdiag { a -> b; lane t { a; b; } }"),
        ] {
            let doc = Document::read(source).unwrap();
            let mut layout = Layout::read(&doc, source);
            layout.draft.gaps = [160, 110];
            layout.draft.shadow = "solid";
            let next = layout.apply(&doc, source);
            assert!(next.ends_with("span_width = 160; span_height = 110; shadow_style = solid; }"));
            let first = render_fixture(format, source, None).unwrap();
            let after = render_fixture(format, &next, None).unwrap();
            assert!(
                after.width > first.width && after.height > first.height,
                "{next}"
            );
        }
    }
}
