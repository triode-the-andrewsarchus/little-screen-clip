use super::*;
use clip_ui::buttons::choice;
use clip_ui::icons::Icon;
use link::Bend;

impl Layout {
    pub(in crate::text_editor::builder) fn properties(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        reveal: &mut Option<Span>,
        line: Option<(&str, usize)>,
    ) -> Option<String> {
        let Some(pick) = self.selected else {
            self.outline(ui);
            return None;
        };
        let (label, source) = match pick {
            Pick::Port(port) => (
                self.shapes[port.node].kind.title(),
                self.shapes[port.node].source.clone(),
            ),
            Pick::Link(i) => ("Connection", self.links[i].source.clone()),
        };
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            ui.strong(label);
            if let Some((document, offset)) = line {
                show_source(
                    ui,
                    p,
                    document,
                    offset + source.start..offset + source.end,
                    reveal,
                );
            } else {
                ui.small("Compressed page");
            }
            if ui
                .add(ButtonRole::Secondary.button("Outline", p).compact())
                .clicked()
            {
                self.select(None);
            }
        });
        self.selected?;
        if self.label(pick).slot.is_some() {
            ui.horizontal_wrapped(|ui| {
                let input = ui.add(
                    egui::TextEdit::singleline(&mut self.tools.label)
                        .desired_width(176.)
                        .hint_text("Label"),
                );
                let valid = self.label(pick).value != self.tools.label;
                if action(ui, p, "Apply", valid)
                    || valid && input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
                {
                    edit = self.rename(s, pick, &self.tools.label);
                }
            });
        } else {
            ui.small("Edit formatted labels in Source.");
        }
        let detail = match pick {
            Pick::Port(port) => self.node_ui(ui, s, p, port.node),
            Pick::Link(i) => self.link_ui(ui, s, p, i),
        };
        let can_remove = !self.removable(pick).is_empty();
        if ui
            .add_enabled(
                can_remove,
                ButtonRole::Destructive
                    .button_with_icon(Some(Icon::Trash), "Remove", p)
                    .compact(),
            )
            .on_disabled_hover_text(
                "Keep at least one shape and resolve other references before removing this item.",
            )
            .clicked()
        {
            return self.remove(s, pick);
        }
        detail.or(edit)
    }

    fn outline(&mut self, ui: &mut Ui) {
        outline_heading(ui, "shape", self.shapes.len(), self.links.len());
        let mut next = None;
        for (i, shape) in self.shapes.iter().enumerate() {
            if ui
                .selectable_label(
                    false,
                    format!("{}   ·   {}", shape.kind.title(), short(shape.name(), 29)),
                )
                .clicked()
            {
                next = Some(Pick::Port(i.into()));
            }
        }
        for (i, line) in self.links.iter().enumerate() {
            let end = |j: Option<usize>| {
                j.map(|k| short(self.shapes[k].name(), 15))
                    .unwrap_or_else(|| "…".into())
            };
            if ui
                .selectable_label(
                    false,
                    format!(
                        "{}  →  {}   {}",
                        end(line.from),
                        end(line.to),
                        short(&line.caption.value, 16)
                    ),
                )
                .clicked()
            {
                next = Some(Pick::Link(i));
            }
        }
        if let Some(hit) = next {
            self.select(Some(hit));
        }
    }

    fn node_ui(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, i: usize) -> Option<String> {
        let shape = &self.shapes[i];
        let mut edit = None;
        if !shape.container {
            let mut bounds = self.tools.bounds;
            let mut size = bounds.size();
            ui.horizontal_wrapped(|ui| {
                for (label, v) in [
                    ("X", &mut bounds.min.x),
                    ("Y", &mut bounds.min.y),
                    ("W", &mut size.x),
                    ("H", &mut size.y),
                ] {
                    let range = if matches!(label, "X" | "Y") {
                        -16384.0..=16384.0
                    } else {
                        1.0..=8192.0
                    };
                    ui.add(
                        egui::DragValue::new(v)
                            .prefix(format!("{label} "))
                            .range(range)
                            .fixed_decimals(0),
                    );
                }
                bounds.max = bounds.min + size;
                if bounds != shape.rect() && action(ui, p, "Set bounds", true) {
                    edit = self.move_shape(s, i, bounds);
                }
            });
            self.tools.bounds = bounds;
        }

        let current = shape.paint.fill.as_deref().unwrap_or("");
        ui.horizontal_wrapped(|ui| {
            ui.label("Fill");
            if let Some(next) = clip_ui::ui_ext::swatches(ui, current, super::super::super::FILLS)
                && let Some(patch) = shape.paint.fill(s, &next)
            {
                edit = Some(patches(s, vec![patch]));
            }
        });
        let patch = match &shape.paint.source {
            Style::Mx(style) if !shape.container => change_shape(ui, style, shape.kind),
            Style::Ux(panel) if shape.kind == Kind::Class => {
                let tools = &mut self.tools;
                ui.horizontal_wrapped(|ui| {
                    choice(ui, &mut tools.method, false, "Field");
                    choice(ui, &mut tools.method, true, "Method");
                    field(ui, &mut tools.member, "Member", 133.);
                    if action(ui, p, "Add", !tools.member.trim().is_empty()) {
                        panel.member(s, tools.method, &tools.member)
                    } else {
                        None
                    }
                })
                .inner
            }
            _ => None,
        };
        patch.map(|e| patches(s, vec![e])).or(edit)
    }

    fn link_ui(&self, ui: &mut Ui, s: &str, p: &AppPalette, i: usize) -> Option<String> {
        let line = &self.links[i];
        let end = |idx: Option<usize>| {
            idx.map(|k| short(self.shapes[k].name(), 15))
                .unwrap_or_else(|| "Free".into())
        };
        ui.label(format!("{}   →   {}", end(line.from), end(line.to)));
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            let n = line.bend_count();
            ui.small(units(n, "bend"));
            if n > 0
                && let Some(index) = self.tools.bend
            {
                if ui
                    .add(ButtonRole::Secondary.button("Remove bend", p).compact())
                    .clicked()
                {
                    edit = line.bend(s, index, Bend::Remove);
                }
            } else if n > 0 {
                ui.small("Select a point to remove a bend");
            } else {
                ui.small("Drag the line to add a bend");
            }
        });
        let patch = match &line.style {
            Some(Style::Mx(style)) => wire_style(ui, style, line.dashed),
            Some(Style::Ux(panel)) => {
                let current = panel.value("lt").unwrap_or_default();
                ui.horizontal_wrapped(|ui| {
                    let mut patch = None;
                    for (lt, label) in [
                        ("-", "Line"),
                        ("->", "Arrow"),
                        ("->>", "Inherit"),
                        (".>", "Depend"),
                        ("<<<<-", "Part"),
                    ] {
                        if ui.selectable_label(lt == current, label).clicked() {
                            patch = panel.set(s, "lt", lt);
                        }
                    }
                    patch
                })
                .inner
            }
            _ => None,
        };
        patch.map(|e| patches(s, vec![e])).or(edit)
    }
}

fn change_shape(ui: &mut Ui, style: &Text, kind: Kind) -> Option<Patch> {
    let mut next = kind;
    ui.horizontal_wrapped(|ui| {
        ui.label("Shape");
        egui::ComboBox::from_id_salt("shape")
            .selected_text(kind.title())
            .show_ui(ui, |ui| {
                for k in kind::palette(Format::Drawio) {
                    ui.selectable_value(&mut next, *k, k.title());
                }
            });
    });
    if next == kind {
        None
    } else {
        style::mx_shape(style, next)
    }
}

fn wire_style(ui: &mut Ui, style: &Text, mut dashed: bool) -> Option<Patch> {
    let mut patch = None;
    let current = style::mx(&style.value, "endArrow").unwrap_or("classic");
    ui.horizontal_wrapped(|ui| {
        for (label, token) in [
            ("Line", "none"),
            ("Arrow", "block"),
            ("Open", "open"),
            ("Diamond", "diamond"),
        ] {
            if ui.selectable_label(current == token, label).clicked() {
                patch = style::mx_set(style, "endArrow", token);
            }
        }
        if ui.checkbox(&mut dashed, "Dashed").changed() {
            patch = style::mx_set(style, "dashed", if dashed { "1" } else { "0" });
        }
    });
    patch
}
