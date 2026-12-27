use super::*;
use edits::valid_address;

impl Schema {
    pub fn show(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
    ) -> Option<String> {
        if let Some(port) = view.field_focus.take()
            && let Some(g) = self.document.groups.get(port.node)
            && port.row.is_none_or(|i| i < g.fields.len())
        {
            self.select(Some(Pick::Port(port)));
            self.board.reveal = true;
        }
        ui.add_space(6.);
        let previous = self.board.selected;
        let mut edit = self.toolbar(ui, s, p, view);
        ui.add_space(4.);
        let height = (ui.available_height() - if view.docked { 30. } else { 184. }).max(130.);
        if let Some(event) = self.board.show(ui, view, height, p) {
            self.notice = None;
            match event {
                Gesture::Select(pick) => self.select(pick),
                Gesture::Join(from, to) => match self.join(s, from, to) {
                    Ok(next) => edit = Some(next),
                    Err(msg) => self.notice = Some(msg.into()),
                },
                Gesture::Move(..) => {}
            }
        }
        if self.board.selected != previous {
            self.load_selection(s);
        }
        if let Some(msg) = self.notice.as_ref().or(self.document.warning.as_ref()) {
            ui.colored_label(ui.visuals().warn_fg_color, msg);
        } else {
            ui.small(self.language.help());
        }
        edit
    }
    fn toolbar(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, view: &mut View) -> Option<String> {
        let mut edit = None;
        let noun = self.language.noun();
        ui.horizontal_wrapped(|ui| {
            if self.language == Plant {
                egui::ComboBox::from_id_salt("uml_kind")
                    .width(96.)
                    .selected_text(self.draft.group_kind)
                    .show_ui(ui, |ui| {
                        for kind in ["class", "interface", "enum", "object"] {
                            ui.selectable_value(&mut self.draft.group_kind, kind, kind);
                        }
                    });
            }
            field(ui, &mut self.draft.name, &format!("New {noun}"), 145.);
            let valid = self.document.groups.len() < 64
                && simple_identifier(self.draft.name.trim())
                && self.document.index(self.draft.name.trim()).is_none();
            if action(ui, p, &format!("Add {noun}"), valid) {
                edit = Some(self.add(s));
                view.field_focus = Some(self.document.groups.len().into());
            }
            if self.language != Network {
                ui.separator();
                if let Some(value) = self
                    .language
                    .style_menu(ui, "new_relation", self.draft.style)
                {
                    self.draft.style = value;
                }
            }
            ui.separator();
            view.controls(ui, p);
        });
        edit
    }
    fn load_selection(&mut self, s: &str) {
        let Some(Pick::Port(port)) = self.board.selected else {
            return;
        };
        self.draft.rename = self
            .member(port)
            .and_then(|field| field.identifier.as_ref())
            .map_or_else(String::new, |span| s[span.clone()].to_owned());
    }
    fn select(&mut self, pick: Option<Pick>) {
        self.board.selected = pick;
        self.board.connect = None;
        self.notice = None;
        self.draft.address.clear();
        self.draft.label.clear();
        match pick {
            Some(Pick::Port(port)) => {
                self.draft.address = self
                    .member(port)
                    .map_or(&self.document.groups[port.node].description, |field| {
                        &field.kind
                    })
                    .clone();
                if self.document.groups[port.node].address.is_none() && port.row.is_none() {
                    self.draft.address.clear();
                }
            }
            Some(Pick::Link(i)) => self.draft.label = self.document.links[i].label.clone(),
            _ => {}
        }
    }

    pub fn properties(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
        reveal: &mut Option<Range<usize>>,
    ) -> Option<String> {
        let key = self.board.selected;
        match key {
            Some(Pick::Link(i)) => self.relationship(ui, s, p, reveal, i),
            Some(Pick::Port(port)) => {
                let next = self.group(ui, s, p, reveal, port);
                if let Some(value) = next {
                    view.field_focus = Some(port.node.into());
                    return Some(value);
                }
                None
            }
            None => {
                self.outline(ui);
                self.load_selection(s);
                None
            }
        }
    }

    fn outline(&mut self, ui: &mut Ui) {
        let doc = &self.document;
        outline_heading(ui, "card", doc.groups.len(), doc.links.len());
        let mut pick = None;
        for (i, group) in doc.groups.iter().enumerate() {
            ui.horizontal(|ui| {
                if ui.selectable_label(false, short(&group.name, 27)).clicked() {
                    pick = Some(Pick::Port(i.into()));
                }
                ui.weak(units(group.fields.len(), "row"));
            });
        }
        if !doc.links.is_empty() {
            ui.separator();
            ui.strong("Connections");
        }
        for (i, e) in doc.links.iter().enumerate() {
            let name = format!(
                "{}   {}   {}",
                self.endpoint(e.from),
                e.style,
                self.endpoint(e.to)
            );
            if ui
                .selectable_label(false, short(&name, 45))
                .on_hover_text(name)
                .clicked()
            {
                pick = Some(Pick::Link(i));
            }
        }
        if let Some(pick) = pick {
            self.select(Some(pick));
            self.board.reveal = true;
        }
    }

    fn group(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        reveal: &mut Option<Range<usize>>,
        port: Port,
    ) -> Option<String> {
        let i = port.node;
        let g = &self.document.groups[i];
        let mut back = false;
        ui.horizontal_wrapped(|ui| {
            back = ui.selectable_label(false, "Outline").clicked();
            ui.strong(short(&g.name, 24));
            show_source(ui, p, s, g.header.clone(), reveal);
        });
        if back {
            self.select(None);
            return None;
        }
        if self.language != Db || port.row.is_some() {
            ui.horizontal_wrapped(|ui| {
                if self.language != Network || port.row.is_some() {
                    self.board.connect_button(ui, port);
                }
                if matches!(self.language, Entities | Er | Classes | Plant) {
                    field(ui, &mut self.draft.label, "New link label", 134.);
                }
            });
        }
        if (port.row.is_some() || self.language == Network)
            && let Some(edit) = self.field_details(ui, s, p, reveal, port)
        {
            return Some(edit);
        }
        ui.separator();
        if matches!(self.document.groups[i].insertion, Insertion::Locked) {
            ui.small("This table has positional records. Edit the columns and sample values together in Source.");
            return None;
        }
        self.add_controls(ui, s, p, i)
    }

    fn add_controls(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, i: usize) -> Option<String> {
        let name = self.language.field();
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("New {}", name.to_lowercase()));
            field(ui, &mut self.draft.member, &format!("{name} name"), 142.);
        });
        ui.horizontal_wrapped(|ui| {
            if self.language == Network {
                field(ui, &mut self.draft.host_address, "Address (optional)", 160.);
            } else {
                egui::ComboBox::from_id_salt("new_type")
                    .width(104.)
                    .selected_text(if self.draft.kind.is_empty() {
                        "No type"
                    } else {
                        &self.draft.kind
                    })
                    .show_ui(ui, |ui| {
                        for &ty in self.language.types() {
                            ui.selectable_value(
                                &mut self.draft.kind,
                                ty.into(),
                                if ty.is_empty() { "No type" } else { ty },
                            );
                        }
                    });
            }
            if self.language.class() {
                egui::ComboBox::from_id_salt("visibility")
                    .width(54.)
                    .selected_text(self.draft.visibility)
                    .show_ui(ui, |ui| {
                        for v in ["+", "-", "#", "~"] {
                            ui.selectable_value(&mut self.draft.visibility, v, v);
                        }
                    });
                ui.checkbox(&mut self.draft.method, "Method");
            } else if self.language != Network {
                ui.checkbox(&mut self.draft.primary, "PK")
                    .on_hover_text("Primary key");
                if self.language == Db {
                    ui.checkbox(&mut self.draft.required, "Required");
                }
            }
            if action(
                ui,
                p,
                &format!("Add {}", name.to_lowercase()),
                self.may_add_member(i),
            ) {
                edit = self.add_member(s, i, self.draft.member.trim());
            }
        });
        edit
    }

    fn field_details(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        reveal: &mut Option<Range<usize>>,
        port: Port,
    ) -> Option<String> {
        let mut edit = None;
        let g = &self.document.groups[port.node];
        let selected = port.row.map(|i| &g.fields[i]);
        if let Some(field) = selected {
            ui.horizontal_wrapped(|ui| {
                ui.strong(short(&field.name, 24));
                ui.small(&field.badges);
                show_source(ui, p, s, field.source.clone(), reveal);
            });
            if let Some(range) = &field.identifier {
                let name = &mut self.draft.rename;
                if rename_member(ui, p, name, &s[range.clone()]) {
                    return Some(replace(s, range.clone(), name));
                }
            }
            if field.inherited {
                ui.small("Defined in a shared partial. Use Line to inspect its definition.");
                return None;
            }
        }
        let mut change = None;
        let removable = selected
            .and_then(|m| m.remove.clone())
            .filter(|_| (!self.linked(port) || self.language == Network) && g.fields.len() > 1);
        ui.horizontal_wrapped(|ui| {
            if self.language == Network {
                let current = selected.map_or(&g.description, |f| &f.kind);
                change = address_control(ui, p, current, &mut self.draft.address);
            } else if let Some(field) = selected
                && (field.typed.is_some() || self.language == Entities)
            {
                change = type_control(ui, field, self.language);
            }
            if let Some(span) = removable {
                let name = if self.language == Network {
                    "Detach"
                } else {
                    "Remove"
                };
                if ui
                    .add(ButtonRole::Destructive.button(name, p).compact())
                    .clicked()
                {
                    edit = Some(replace(s, span, ""));
                }
            }
        });
        if let Some(value) = change {
            return self.change_type(s, port, &value);
        }
        edit
    }

    fn relationship(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        reveal: &mut Option<Range<usize>>,
        i: usize,
    ) -> Option<String> {
        let mut edit = None;
        let e = &self.document.links[i];
        let mut back = false;
        ui.horizontal_wrapped(|ui| {
            back = ui.selectable_label(false, "Outline").clicked();
            ui.strong(if self.language == Network {
                "Shared host"
            } else {
                "Relationship"
            });
            show_source(ui, p, s, e.source.clone(), reveal);
        });
        if back {
            self.select(None);
            return None;
        }
        ui.monospace(format!(
            "{}  {}  {}",
            self.endpoint(e.from),
            e.style,
            self.endpoint(e.to)
        ));
        if let Some(op) = &e.token
            && let Some(value) = self.language.style_menu(ui, "edit_relation", &e.style)
        {
            edit = Some(replace(s, op.clone(), value));
        }
        let mut apply_label = false;
        if e.caption.is_some() {
            ui.horizontal_wrapped(|ui| {
                field(ui, &mut self.draft.label, "Link label", 142.);
                if action(
                    ui,
                    p,
                    "Apply",
                    plain(&self.draft.label) && self.draft.label != e.label,
                ) {
                    apply_label = true;
                }
            });
        }
        if apply_label {
            return self.change_caption(s, i);
        }
        if let Some(span) = &e.remove {
            if ui
                .add(ButtonRole::Destructive.button("Remove link", p).compact())
                .clicked()
            {
                edit = Some(replace(s, span.clone(), ""));
            }
        } else if self.language == Network {
            ui.small("Select a host row to edit its address or detach it from one network.");
        } else {
            ui.small("This link shares a declaration. Use Source for structural changes.");
        }
        edit
    }
}

fn address_control(ui: &mut Ui, p: &AppPalette, old: &str, draft: &mut String) -> Option<String> {
    field(ui, draft, "Address", 146.);
    let valid = valid_address(draft) && !draft.is_empty() && draft != old;
    action(ui, p, "Apply", valid).then(|| draft.clone())
}

fn type_control(ui: &mut Ui, field: &Member, language: Language) -> Option<String> {
    let mut change = None;
    egui::ComboBox::from_id_salt("field_type")
        .selected_text(if field.kind.is_empty() {
            "Type"
        } else {
            &field.kind
        })
        .width(122.)
        .show_ui(ui, |ui| {
            for &ty in language.types() {
                if ui.selectable_label(field.kind == ty, ty).clicked() {
                    change = Some(ty.to_owned());
                }
            }
        });
    change
}

fn rename_member(ui: &mut Ui, p: &AppPalette, name: &mut String, old: &str) -> bool {
    ui.horizontal_wrapped(|ui| {
        field(ui, name, "Rename", 145.);
        action(ui, p, "Rename", simple_identifier(name) && name != old)
    })
    .inner
}
