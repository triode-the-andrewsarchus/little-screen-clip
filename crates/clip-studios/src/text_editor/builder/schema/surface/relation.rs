//! Two explicit endpoints are useful for a crowded drawing, an inline
//! foreign key, and a matrix cell that only identifies the parent tables.
use super::*;

const ER_ENDS: [(&str, &str, &str); 4] = [
    ("1", "||", "||"),
    ("0..1", "|o", "o|"),
    ("1..*", "}|", "|{"),
    ("0..*", "}o", "o{"),
];
const ENTITY_ENDS: [(&str, &str, &str); 4] = [
    ("1", "1", "1"),
    ("0..1", "?", "?"),
    ("1..*", "+", "+"),
    ("0..*", "*", "*"),
];

impl Language {
    fn cardinality(self, ui: &mut Ui, side: usize, style: &mut String) {
        let sep = if style.contains("..") { ".." } else { "--" };
        let Some((a, b)) = style.split_once(sep) else {
            return;
        };
        let values = if self == Er { ER_ENDS } else { ENTITY_ENDS };
        let current = values
            .iter()
            .position(|&(_, left, right)| if side == 0 { left == a } else { right == b });
        let Some(mut choice) = current else { return };
        egui::ComboBox::from_id_salt("count")
            .width(70.)
            .selected_text(values[choice].0)
            .show_ui(ui, |ui| {
                for (i, v) in values.iter().enumerate() {
                    ui.selectable_value(&mut choice, i, v.0);
                }
            })
            .response
            .on_hover_text("How many instances can participate at this end?");
        if current != Some(choice) {
            let (_, left, right) = values[choice];
            *style = if side == 0 {
                format!("{left}{sep}{b}")
            } else {
                format!("{a}{sep}{right}")
            };
        }
    }
}

impl Schema {
    pub(super) fn relationship(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        i: Option<usize>,
    ) -> Option<String> {
        let e = i.map(|j| &self.document.links[j]);
        let name = if self.language == Network {
            "Shared host"
        } else if i.is_none() {
            "New connection"
        } else {
            "Relationship"
        };
        let span = e.map(|v| v.source.clone());
        if self.heading(ui, panel, name, span) {
            return None;
        }
        let editable = i.is_none_or(|j| self.document.links[j].token.is_some());
        if !editable {
            return self.locked_link(ui, panel, i?);
        }
        let mut submit = false;
        let mut split = |cols: &mut [Ui]| {
            let last = cols.len() - 1;
            submit |= self.endpoints(&mut cols[0], panel, i);
            submit |= self.relationship_options(&mut cols[last], panel, i);
        };
        if ui.available_width() > 750. {
            ui.columns(2, split);
        } else {
            split(std::slice::from_mut(ui));
        }
        if self.mode == Mode::Inspect && i.is_none() {
            return None;
        }
        self.commit_link(ui, panel, i, submit)
    }

    fn locked_link(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>, i: usize) -> Option<String> {
        let e = &self.document.links[i];
        let ends = [e.from, e.to];
        let movable = e.targets[1].is_some();
        for p in ends {
            if ui.selectable_label(false, self.endpoint(p)).clicked() {
                self.select(panel.source, Some(Pick::Port(p)));
                self.board.reveal = true;
                return None;
            }
        }
        if movable {
            ui.horizontal(|ui| {
                ui.weak("Parent");
                self.endpoint_menu(ui, 1, 216.);
            });
            if action(ui, panel.palette, "Apply", self.draft != self.original) {
                let next = self.submit(self.revise_link(panel.source, i))?;
                panel.view.focus = Some(i.to_string());
                return Some(next);
            }
        } else if self.language == Network {
            ui.weak("Select a host above to change its address or detach it from one network.");
        } else {
            ui.weak(
                "This reference shares a definition or composite key. Edit the full key in Source.",
            );
        }
        None
    }

    fn endpoints(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>, i: Option<usize>) -> bool {
        let mut enter = false;
        let narrow = ui.available_width() < 264.;
        let reserve = if narrow { 62. } else { 100. };
        let width = (ui.available_width() - reserve).clamp(118., 320.);
        for (side, caption) in ["From", "To"].into_iter().enumerate() {
            let editable = i.is_none_or(|j| self.document.links[j].targets[side].is_some());
            ui.push_id(side, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if narrow {
                        self.picker(ui, panel, side, editable, caption);
                    } else {
                        ui.add_sized([34., 24.], egui::Label::new(caption));
                    }
                    let secondary = if self.language.class() && width < 164. {
                        52.
                    } else {
                        70.
                    };
                    ui.add_enabled_ui(editable, |ui| {
                        if self.language.needs_field(side) {
                            self.endpoint_menu(ui, side, width * 0.44);
                            self.field_menu(ui, side, width * 0.50);
                        } else {
                            self.endpoint_menu(ui, side, (width - secondary - 10.).max(55.));
                        }
                    });
                    // An inline class owns its box and name. The role in
                    // the gap between boxes is independently editable.
                    enter |= self.end_option(ui, side, secondary);
                    if !narrow {
                        self.picker(ui, panel, side, editable, "");
                    }
                });
            });
        }
        enter
    }

    fn end_option(&mut self, ui: &mut Ui, side: usize, width: f32) -> bool {
        if self.language.class() {
            let hint = if self.language == Nomnoml {
                "Label"
            } else {
                "0..*"
            };
            return text_field(
                ui,
                &mut self.draft.values[side],
                hint,
                &mut false,
                width - 9.,
                60,
            );
        }
        if matches!(self.language, Er | Entities) {
            self.language.cardinality(ui, side, &mut self.draft.style);
        }
        false
    }

    fn picker(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        side: usize,
        editable: bool,
        caption: &str,
    ) {
        let active = self.choosing == Some(side);
        let icon = caption.is_empty().then_some(Icon::Crosshair);
        let button = selection_button(icon, caption, active, panel.palette);
        let tip = if !editable {
            "Declared by this field"
        } else {
            "Pick this end on the drawing"
        };
        if ui
            .add_enabled(editable, button)
            .on_hover_text(tip)
            .clicked()
        {
            panel.view.matrix = false;
            self.layout.moving = false;
            self.choosing = (!active).then_some(side);
        }
    }

    fn endpoint_menu(&mut self, ui: &mut Ui, side: usize, width: f32) {
        let current = self.draft.targets[side].map(|p| p.node);
        let name = current.map_or("Choose…", |n| &self.document.groups[n].name);
        let mut selected = current;
        egui::ComboBox::from_id_salt("card")
            .width(width)
            .truncate()
            .selected_text(short(name, ((width - 35.) / 7.5).max(2.) as usize))
            .show_ui(ui, |ui| {
                for (index, g) in self.document.groups.iter().enumerate() {
                    ui.selectable_value(&mut selected, Some(index), short(&g.name, 36))
                        .on_hover_text(&g.key);
                }
            })
            .response
            .on_hover_text(name);
        if let Some(i) = selected
            && current != selected
        {
            self.pick_target(side, i.into());
        }
    }

    fn field_menu(&mut self, ui: &mut Ui, side: usize, width: f32) {
        let label = if self.language == Db {
            "Column"
        } else {
            "Host"
        };
        let Some(p) = self.draft.targets[side] else {
            ui.weak(label);
            return;
        };
        let current = p.row;
        let mut selected = current;
        let name = self.member(p).map_or(label, |m| &m.name);
        egui::ComboBox::from_id_salt("field")
            .width(width)
            .truncate()
            .selected_text(short(name, ((width - 35.) / 7.5).max(2.) as usize))
            .show_ui(ui, |ui| {
                for (i, m) in self.document.groups[p.node].fields.iter().enumerate() {
                    ui.selectable_value(
                        &mut selected,
                        Some(i),
                        format!("{}  {}", m.display_name(), m.kind),
                    );
                }
            })
            .response
            .on_hover_text(name);
        if let Some(j) = selected
            && selected != current
        {
            self.pick_target(side, row(p.node, j));
        }
    }

    fn relationship_options(
        &mut self,
        ui: &mut Ui,
        panel: &Inspector<'_>,
        i: Option<usize>,
    ) -> bool {
        if self.language == Network {
            ui.weak("The same host appears on both networks.");
            return false;
        }
        let d = &mut self.draft;
        ui.horizontal_wrapped(|ui| {
            let style = &mut d.style;
            if self.language == Er {
                let mut identifying = style.contains("--");
                if ui
                    .checkbox(&mut identifying, "Identifying")
                    .on_hover_text("Draw a solid relationship line")
                    .changed()
                {
                    *style = if identifying {
                        style.replace("..", "--")
                    } else {
                        style.replace("--", "..")
                    };
                }
            } else if self.language != Entities
                && let Some(op) = self.language.style_menu(ui, "link_style", style)
            {
                *style = op.into();
            }
            let can_swap =
                i.is_none_or(|k| self.document.links[k].targets.iter().all(Option::is_some));
            let swap = ButtonRole::Secondary
                .button_with_icon(Some(Icon::Swap), "Swap", panel.palette)
                .compact();
            if ui
                .add_enabled(can_swap, swap)
                .on_hover_text("Swap the two targets, keeping the relationship direction")
                .clicked()
            {
                d.targets.swap(0, 1);
            }
        });
        if matches!(self.language, Er | Entities | Classes | Plant) {
            return ui
                .horizontal(|ui| {
                    ui.weak(if self.language == Er { "Role" } else { "Label" });
                    let width = (ui.available_width() - 14.).clamp(100., 264.);
                    text_field(
                        ui,
                        &mut d.label,
                        if self.language == Er {
                            "has"
                        } else {
                            "Optional label"
                        },
                        &mut self.focus,
                        width,
                        128,
                    )
                })
                .inner;
        }
        self.focus = false;
        false
    }

    fn commit_link(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        i: Option<usize>,
        enter: bool,
    ) -> Option<String> {
        let p = panel.palette;
        let s = panel.source;
        let mut remove = false;
        let changed = i.is_none() || self.draft != self.original;
        let submit = ui
            .horizontal_wrapped(|ui| {
                let apply = action(
                    ui,
                    p,
                    if i.is_some() { "Apply" } else { "Add link" },
                    changed,
                );
                if let Some(index) = i {
                    if self.document.links[index].remove.is_some() {
                        remove = ui
                            .add(ButtonRole::Destructive.button("Remove link", p).compact())
                            .clicked();
                    }
                    if changed && ui.selectable_label(false, "Cancel").clicked() {
                        self.choosing = None;
                        self.cancel();
                    }
                }
                apply
            })
            .inner;
        if remove {
            return self.delete(s, panel.view);
        }
        if changed && (submit || enter) {
            return self.apply_link(panel, i);
        }
        if self.drag_style != self.draft.style
            && ui
                .selectable_label(false, "Use this style for new links")
                .clicked()
        {
            self.drag_style.clone_from(&self.draft.style);
        }
        None
    }

    fn apply_link(&mut self, panel: &mut Inspector<'_>, i: Option<usize>) -> Option<String> {
        let s = panel.source;
        if let Some(index) = i {
            let next = self.submit(self.revise_link(s, index))?;
            panel.view.focus = Some(index.to_string());
            return Some(next);
        }
        let next = self.submit(self.new_link(s))?;
        if self.language == Network {
            panel.view.field_focus = self.draft.targets[1];
        } else {
            panel.view.focus = Some("+".into());
        }
        Some(next)
    }
}
