use super::*;
use clip_ui::buttons::toggle;
use edit::Props;

mod attributes;

type Choice = (&'static str, &'static str);
pub(super) const SHAPES: &[Choice] = &[
    ("Box", "box"),
    ("Decision", "diamond"),
    ("Oval", "oval"),
    ("Storage", "cyl"),
    ("Process", "hex"),
    ("Input", "slant"),
    ("Group", "group"),
];
pub(super) const ARROWS: &[Choice] = &[
    ("→   Forward", "->"),
    ("←   Reverse", "<-"),
    ("↔   Both", "<->"),
    ("—   Plain", "-"),
    ("⇢   Dashed", "-->"),
    ("Dotted arrow", "--->"),
    ("Wavy arrow", "~>"),
    ("End dot", "-*"),
    ("End diamond", "-<>"),
    ("One to many", "+-<"),
    ("Zero or many", "-o<"),
];

fn choices(ui: &mut Ui, salt: &str, items: &[Choice], key: &str) -> Option<usize> {
    let mut result = None;
    let current = items
        .iter()
        .find(|(_, v)| *v == key)
        .map_or(key, |(name, _)| *name);
    egui::ComboBox::from_id_salt(salt)
        .selected_text(current)
        .width(118.)
        .show_ui(ui, |ui| {
            for (j, &(title, value)) in items.iter().enumerate() {
                if ui
                    .selectable_label(key == value, title)
                    .on_hover_text(value)
                    .clicked()
                    && key != value
                {
                    result = Some(j);
                }
            }
        });
    result
}

impl Editor {
    fn modes(&mut self, ui: &mut Ui, p: &AppPalette, view: &mut View) {
        let old = (view.matrix, self.input.tool);
        let mut mode = old;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut mode, (false, Tool::Move), "Move");
            ui.selectable_value(&mut mode, (false, Tool::Connect), "Connect");
            ui.selectable_value(&mut mode, (false, Tool::Order), "Order");
            ui.selectable_value(&mut mode, (true, Tool::Move), "Matrix");
            if !view.matrix {
                ui.separator();
                toggle(ui, &mut view.snap, "Snap")
                    .on_hover_text("Snap to 8 px. Hold Shift to invert.");
                view.controls(ui, p);
            }
        });
        if mode != old {
            self.input.cancel();
            (view.matrix, self.input.tool) = mode;
            if (old.1 == Tool::Connect) != (mode.1 == Tool::Connect) {
                self.name.clear();
            }
        }
    }

    pub(super) fn header(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
    ) -> Option<String> {
        ui.add_space(5.);
        self.modes(ui, p, view);
        ui.horizontal_wrapped(|ui| {
            if self.input.tool == Tool::Connect || view.matrix {
                if let Some(i) = choices(ui, "new_line", ARROWS, ARROWS[self.operator].1) {
                    self.operator = i;
                }
                field(ui, &mut self.name, "Optional link label", 180.);
                if self.input.start.is_some()
                    && ui
                        .add(ButtonRole::Secondary.button("Cancel link", p).compact())
                        .clicked()
                {
                    self.input.cancel();
                }
                return None;
            }
            self.add_controls(ui, s, p, view)
        })
        .inner
    }
    fn add_controls(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
    ) -> Option<String> {
        if let Some(i) = choices(ui, "new_shape", SHAPES, SHAPES[self.shape].1) {
            self.shape = i;
        }
        field(ui, &mut self.name, "New label", 150.);
        let valid = !self.name.trim().is_empty() && self.nodes.len() < 64;
        if action(ui, p, "Add", valid) {
            return self.add(s, view, None);
        }
        let selected = self.selected.map(|i| &self.scene.items[i]);
        let group = selected.filter(|item| item.body.is_some() && !item.trace());
        if ui
            .add_enabled(
                valid && group.is_some(),
                ButtonRole::Secondary.button("Add inside", p).compact(),
            )
            .on_disabled_hover_text("Select a group and enter a label")
            .clicked()
        {
            return self.add(s, view, group);
        }
        if let Some(from) = selected.and_then(Item::address)
            && ui
                .add_enabled(
                    valid,
                    ButtonRole::Secondary.button("Add after", p).compact(),
                )
                .clicked()
        {
            let next = self.add(s, view, None)?;
            return Some(insert(
                &next,
                next.len(),
                &format!("{from} -> {}", view.focus.as_ref()?),
            ));
        }
        None
    }

    pub(super) fn help(&self, ui: &mut Ui, view: &View) {
        if let Some(note) = self.input.note {
            ui.colored_label(ui.visuals().warn_fg_color, note);
        } else if !view.matrix {
            ui.small(match self.input.tool {
                Tool::Move=>"Drag to move · Resize from the corner · Drag blank space to pan · Scroll to zoom",
                Tool::Order=>"Drag one node onto another in the same group to exchange their layout order",
                Tool::Connect if self.input.start.is_some()=>"Pick the destination · Esc to cancel",
                Tool::Connect=>"Drag from one node to another or click each in turn",
            });
        }
    }

    fn link_title(&self, s: &str, item: &Item, a: &str, b: &str) -> String {
        let name = |path: &str| {
            self.nodes
                .iter()
                .map(|&i| &self.scene.items[i])
                .find(|node| node.address() == Some(path))
                .map(|node| node.label_text(s))
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| path.into())
        };
        let arrow = match &s[item.mark.clone()] {
            "->" | "-->" | "--->" | "~>" => "→",
            "<-" | "<--" => "←",
            "<->" | "<-->" => "↔",
            "-" => "—",
            op => op,
        };
        let mut title = format!("{}  {arrow}  {}", name(a), name(b));
        let label = item.label_text(s);
        if !label.is_empty() {
            title.push_str(&format!("   ·   {label}"));
        }
        title
    }

    fn outline(&mut self, ui: &mut Ui, s: &str) -> Option<String> {
        ui.strong("Diagram layout");
        let props = Props {
            s,
            style: &self.scene.sheet,
            root: true,
        };
        let edit = props.layout(ui);
        ui.separator();
        outline_heading(ui, "node", self.nodes.len(), self.links.len());
        let mut pick = None;
        for &i in &self.nodes {
            let item = &self.scene.items[i];
            if let Kind::Node { path, shape } = &item.kind {
                ui.horizontal_wrapped(|ui| {
                    let level = path.matches('.').count();
                    if level > 0 {
                        ui.add_space(level.min(5) as f32 * 14.);
                    }
                    let label = item.label_text(s);
                    let title = if label.is_empty() { "Unnamed" } else { &label };
                    if ui
                        .selectable_label(false, short(title, 23))
                        .on_hover_text(path)
                        .clicked()
                    {
                        pick = Some(i);
                    }
                    ui.weak(if item.implicit() {
                        "implicit"
                    } else if shape.is_empty() {
                        "box"
                    } else {
                        &s[shape.clone()]
                    });
                });
            }
        }
        if !self.links.is_empty() {
            ui.separator();
            ui.strong("Connections");
            for &(i, j) in &self.links {
                let item = &self.scene.items[i];
                if let Kind::Link { pairs, .. } = &item.kind {
                    let [a, b] = &pairs[j];
                    let label = self.link_title(s, item, &a.path, &b.path);
                    if ui
                        .selectable_label(false, short(&label, 36))
                        .on_hover_text(&s[item.statement.clone()])
                        .clicked()
                    {
                        pick = Some(i);
                    }
                }
            }
        }
        if self.scene.omitted > 0 {
            ui.weak(format!(
                "{} shown only in the drawing and Source.",
                units(self.scene.omitted, "statement")
            ));
        }
        if let Some(i) = pick {
            self.select(s, Some(i));
        }
        edit
    }

    pub(in crate::text_editor::builder::graph) fn properties(
        &mut self,
        ui: &mut Ui,
        panel: &mut drawing::Inspector<'_>,
    ) -> Option<String> {
        let Some(i) = self.selected else {
            return self.outline(ui, panel.source);
        };
        let s = panel.source;
        let item = &self.scene.items[i];
        let all = ui
            .horizontal_wrapped(|ui| {
                let all = ui
                    .add(
                        ButtonRole::Secondary
                            .button("‹  All objects", panel.palette)
                            .compact(),
                    )
                    .clicked();
                panel.line(
                    ui,
                    if item.implicit() {
                        item.mark.clone()
                    } else {
                        item.statement.clone()
                    },
                );
                all
            })
            .inner;
        if all {
            self.select(s, None);
            return None;
        }
        if item.implicit() {
            ui.strong(item.label_text(s));
            ui.label(
                "This node comes from a link. Add a declaration to edit its shape and placement.",
            );
            let inline = &s[item.mark.clone()];
            if action(
                ui,
                panel.palette,
                "Make explicit",
                item.address().is_some() && !inline.starts_with('|') && !inline.contains('.'),
            ) {
                return self.declare(s, item, panel.view);
            }
            return None;
        }
        let edit = self.details(ui, panel, i);
        let item = &self.scene.items[i];
        ui.separator();
        let remove = self.can_remove(s, item);
        let title = if item.trace() {
            "Remove connection"
        } else {
            "Remove node"
        };
        if ui
            .add_enabled(
                remove,
                ButtonRole::Secondary.button(title, panel.palette).compact(),
            )
            .on_disabled_hover_text(
                "Use Source for shared links, referenced nodes or non-empty groups",
            )
            .clicked()
        {
            return Some(replace(s, edit::whole_line(s, item), ""));
        }
        if edit.is_some() {
            panel.view.focus = Some(i.to_string());
        }
        edit
    }
}
