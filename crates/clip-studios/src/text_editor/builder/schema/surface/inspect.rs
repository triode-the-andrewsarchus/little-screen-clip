use super::*;

fn input(ui: &mut Ui, name: &str, value: &mut String, hint: &str, focus: &mut bool) -> bool {
    ui.horizontal(|ui| {
        let width = (ui.available_width() - 88.).clamp(94., 330.);
        ui.add_sized([68., 22.], egui::Label::new(name));
        text_field(ui, value, hint, focus, width, 256)
    })
    .inner
}

fn icon(ui: &mut Ui, p: &AppPalette, icon: Icon, hint: &str, enabled: bool) -> bool {
    ui.add_enabled(
        enabled,
        ButtonRole::Secondary
            .button_with_icon(Some(icon), "", p)
            .compact(),
    )
    .on_hover_text(hint)
    .clicked()
}

impl Schema {
    pub(super) fn heading(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        name: &str,
        span: Option<Range<usize>>,
    ) -> bool {
        let limit = ((ui.available_width() - 147.) / 7.7).clamp(8., 22.) as usize;
        ui.horizontal_wrapped(|ui| {
            let add = self.mode != Mode::Inspect;
            let back = ui
                .selectable_label(false, if add { "Cancel" } else { "Outline" })
                .clicked();
            ui.strong(short(name, limit)).on_hover_text(name);
            if let Some(span) = span {
                panel.line(ui, span);
            }
            if back {
                if add {
                    self.choosing = None;
                    self.cancel();
                } else {
                    self.select(panel.source, None);
                }
            }
            back
        })
        .inner
    }

    pub(super) fn create_card(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        let noun = self.language.noun();
        if self.heading(ui, panel, &format!("New {noun}"), None) {
            return None;
        }
        let enter = input(
            ui,
            "Name",
            &mut self.draft.name,
            "Identifier",
            &mut self.focus,
        );
        if self.language == Plant {
            ui.horizontal_wrapped(|ui| {
                for kind in ["class", "interface", "abstract", "enum", "object"] {
                    ui.selectable_value(&mut self.draft.group_kind, kind, kind);
                }
            });
        }
        if action(
            ui,
            panel.palette,
            &format!("Add {noun}"),
            !self.draft.name.trim().is_empty(),
        ) || enter
        {
            let edit = self.submit(self.new_group(panel.source))?;
            panel.view.focus = Some(format!(":{}", self.draft.name.trim()));
            return Some(edit);
        }
        ui.weak(match self.language {
            Db | Entities | Er => "An id field is added as the primary key.",
            Network => "Includes a gateway host. Add addresses by selecting the network or host.",
            _ => "Choose a name, then add properties, methods and connections.",
        });
        None
    }

    pub(super) fn card_panel(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        i: usize,
    ) -> Option<String> {
        let g = &self.document.groups[i];
        let (name, header) = (g.name.clone(), g.header.clone());
        if self.heading(ui, panel, &name, Some(header)) {
            return None;
        }
        self.card_tools(ui, panel.palette, i);
        if self.mode != Mode::Inspect {
            return None;
        }
        let g = &self.document.groups[i];
        let mut enter = false;
        if !g.references.is_empty() {
            enter = input(
                ui,
                "Name",
                &mut self.draft.name,
                "Identifier",
                &mut self.focus,
            );
        }
        if g.alias.is_some() {
            enter |= input(
                ui,
                "Display",
                &mut self.draft.alias,
                "Display name",
                &mut self.focus,
            );
        }
        if self.language == Network {
            enter |= input(
                ui,
                "Address",
                &mut self.draft.address,
                "Network range",
                &mut self.focus,
            );
        }
        if self.draft != self.original {
            if action(ui, panel.palette, "Apply", true) || enter {
                let next = self.submit(self.revise_group(panel.source, i))?;
                if self.document.groups[i].key == self.original.name {
                    panel.view.focus = Some(format!(":{}", self.draft.name.trim()));
                } else {
                    panel.view.field_focus = Some(i.into());
                }
                return Some(next);
            }
        } else if matches!(g.insertion, Insertion::Locked) {
            ui.weak("This declaration includes shared or positional data. Add fields in Source.");
        }
        self.connections(ui, panel.source, i.into());
        if self.document.groups[i].declaration.is_some()
            && self.draft == self.original
            && ui
                .add(
                    ButtonRole::Secondary
                        .button(format!("Remove {}…", self.language.noun()), panel.palette)
                        .compact(),
                )
                .clicked()
        {
            self.begin(Mode::RemoveCard(i));
        }
        None
    }

    pub(super) fn remove_card(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        i: usize,
    ) -> Option<String> {
        let name = self.document.groups[i].name.clone();
        if self.heading(ui, panel, &name, None) {
            return None;
        }
        let group = &self.document.groups[i];
        let span = group.declaration.clone()?;
        let noun = self.language.noun();
        let count = units(group.fields.len(), "row");
        ui.label(format!("Remove the {noun} {name} and its {count}?"));
        if ui
            .add(ButtonRole::Destructive.button(format!("Remove {noun}"), panel.palette))
            .clicked()
        {
            return Some(replace(panel.source, span, ""));
        }
        None
    }

    fn card_tools(&mut self, ui: &mut Ui, p: &AppPalette, i: usize) {
        let label = if self.language.class() {
            "Property"
        } else {
            self.language.field()
        };
        let editable = !matches!(self.document.groups[i].insertion, Insertion::Locked);
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(self.draft == self.original, |ui| {
                if editable {
                    if ui
                        .add(
                            ButtonRole::Secondary
                                .button_with_icon(Some(Icon::Plus), label, p)
                                .compact(),
                        )
                        .clicked()
                    {
                        self.start_member(i, false);
                    }
                    if self.language.class()
                        && ui
                            .add(
                                ButtonRole::Secondary
                                    .button_with_icon(Some(Icon::Plus), "Method", p)
                                    .compact(),
                            )
                            .clicked()
                    {
                        self.start_member(i, true);
                    }
                }
                self.connect_action(ui, p);
            });
        });
    }

    fn connect_action(&mut self, ui: &mut Ui, p: &AppPalette) {
        let share = if self.language == Network {
            "Share"
        } else {
            "Link"
        };
        let label = if ui.available_width() < 66. {
            ""
        } else {
            share
        };
        if ui
            .add(
                ButtonRole::Secondary
                    .button_with_icon(Some(Icon::Link), label, p)
                    .compact(),
            )
            .on_hover_text(share)
            .clicked()
        {
            self.begin(Mode::AddLink);
        }
    }

    pub(super) fn field_panel(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        i: usize,
        port: Option<Port>,
    ) -> Option<String> {
        let g = &self.document.groups[i];
        let m = port.and_then(|port| self.member(port));
        let name = match m {
            Some(m) => format!("{} · {}", g.name, m.name),
            None => format!("Add to {}", g.name),
        };
        let source = m.map(|f| f.source.clone());
        if self.heading(ui, panel, &name, source) {
            return None;
        }
        let locked = port
            .and_then(|p| self.member(p))
            .is_some_and(|m| m.identifier.is_none() && m.typed.is_none());
        if locked {
            self.lock_notice(ui, port?);
            return self.member_actions(ui, panel, port?);
        }
        let mut next = None;
        let mut inspect = |columns: &mut [Ui]| {
            let last = columns.len() - 1;
            let mut enter = self.main_fields(&mut columns[0], port);
            enter |= self.extra_fields(&mut columns[last]);
            next = self.field_commit(&mut columns[last], panel, i, port, enter);
        };
        if ui.available_width() > 750. {
            ui.columns(2, inspect);
        } else {
            inspect(std::slice::from_mut(ui));
        }
        next
    }

    fn lock_notice(&self, ui: &mut Ui, p: Port) {
        let inherited = self.member(p).is_some_and(|m| m.inherited);
        ui.weak(if inherited {
            "Defined in a shared partial. Use Line to inspect its definition."
        } else if self.language == Db {
            "Edit this field together with its sample data or indexes in Source."
        } else {
            "This declaration uses custom syntax. Use Line to view it in Source."
        });
    }

    fn field_commit(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        i: usize,
        port: Option<Port>,
        enter: bool,
    ) -> Option<String> {
        let p = panel.palette;
        let s = panel.source;
        let Some(port) = port else {
            let caption = if self.draft.reference.is_some() {
                "Add foreign key"
            } else if self.language == Network {
                "Add host"
            } else if self.draft.method {
                "Add method"
            } else {
                "Add field"
            };
            if action(ui, p, caption, !self.draft.member.trim().is_empty()) || enter {
                let next = self.submit(self.new_member(s, i))?;
                panel.view.focus = Some(format!(
                    "#{}:{}",
                    self.draft.member.trim(),
                    self.document.groups[i].key
                ));
                return Some(next);
            }
            return None;
        };
        if self.draft == self.original {
            return self.member_actions(ui, panel, port);
        }
        self.consequences(ui, port);
        let submit = ui
            .horizontal(|ui| {
                let apply = action(ui, p, "Apply", true);
                if ui.selectable_label(false, "Cancel").clicked() {
                    self.cancel();
                }
                apply
            })
            .inner;
        if submit || enter {
            let next = self.submit(self.revise_member(s, port))?;
            panel.view.field_focus = Some(port);
            return Some(next);
        }
        None
    }

    fn consequences(&self, ui: &mut Ui, port: Port) {
        if self.language == Db && self.draft.kind != self.original.kind {
            let count = self.column_family(port).len();
            if count > 1 {
                ui.weak(format!("Updates the type of all {count} linked columns."));
            }
        }
        if self.language == Network
            && self.draft.member != self.original.member
            && self.linked(port)
        {
            ui.weak("Renames this host on every network.");
        }
    }

    fn member_actions(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        port: Port,
    ) -> Option<String> {
        let p = panel.palette;
        let s = panel.source;
        let mut edit = None;
        let column = self.language == Db && self.member(port).is_some_and(|m| m.typed.is_some());
        ui.horizontal_wrapped(|ui| {
            for (direction, sign, hint) in [
                (Icon::ArrowUp, -1, "Move up"),
                (Icon::ArrowDown, 1, "Move down"),
            ] {
                if icon(
                    ui,
                    p,
                    direction,
                    hint,
                    self.movable_rows(port, sign).is_some(),
                ) {
                    edit = self.move_row(s, panel.view, port, sign);
                }
            }
            let editable = self.member(port).is_some_and(|m| m.identifier.is_some());
            if icon(ui, p, Icon::Copy, "Duplicate row", editable) {
                let mut draft = self.draft.clone();
                draft.member = format!("{}_copy", draft.member.trim_matches('"'));
                draft.flags.primary = false;
                draft.flags.increment = false;
                draft.flags.foreign = false;
                self.begin(Mode::AddMember(port.node));
                self.draft = draft;
            }
            if self.removable(port).is_some() {
                let remove = if self.language == Network {
                    "Detach"
                } else {
                    "Remove"
                };
                if ui
                    .add(ButtonRole::Destructive.button(remove, p).compact())
                    .clicked()
                {
                    edit = self.delete(s, panel.view);
                }
            }
            self.connect_action(ui, p);
        });
        ui.horizontal_wrapped(|ui| {
            let card = &self.document.groups[port.node];
            if ui
                .selectable_label(false, short(&card.name, 18))
                .on_hover_text("Inspect this card or add another row")
                .clicked()
            {
                self.select(s, Some(port.node.into()));
            }
            if column {
                self.column_links(ui, s, port);
            }
        });
        if !column {
            self.connections(ui, s, port);
        }
        edit
    }

    fn column_links(&mut self, ui: &mut Ui, s: &str, port: Port) {
        for (i, link) in self.document.links.iter().enumerate() {
            let Some(other) = link.other(port) else {
                continue;
            };
            let name = self.endpoint(other);
            let arrow = if link.from == port { "→" } else { "←" };
            let caption = format!("{arrow} {}", short(&name, 20));
            let tip = format!(
                "{} {} {}",
                self.endpoint(link.from),
                link.style,
                self.endpoint(link.to)
            );
            if ui
                .selectable_label(false, caption)
                .on_hover_text(tip)
                .clicked()
            {
                self.select(s, Some(Pick::Link(i)));
                self.board.reveal = true;
                break;
            }
        }
    }

    fn main_fields(&mut self, ui: &mut Ui, port: Option<Port>) -> bool {
        let locked = port
            .and_then(|p| self.member(p))
            .is_some_and(|m| m.identifier.is_none());
        let d = &mut self.draft;
        if self.language.class() && port.is_none() {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut d.method, false, "Property");
                ui.selectable_value(&mut d.method, true, "Method");
            });
        }
        let mut enter = ui
            .add_enabled_ui(!locked, |ui| {
                input(ui, "Name", &mut d.member, "Identifier", &mut self.focus)
            })
            .inner;
        if self.language == Network {
            enter |= input(
                ui,
                "Address",
                &mut d.host_address,
                "Address (optional)",
                &mut self.focus,
            );
        } else if let Some(reference) = d.reference {
            let ty = d.kind.clone();
            ui.small(format!("{ty}  ·  References {}", self.endpoint(reference)));
        } else {
            let label = if d.method { "Returns" } else { "Type" };
            enter |= ui
                .horizontal(|ui| {
                    let width = (ui.available_width() - 136.).clamp(76., 278.);
                    ui.add_sized([68., 22.], egui::Label::new(label));
                    let enter = text_field(ui, &mut d.kind, "Type", &mut self.focus, width, 128);
                    Self::type_menu(ui, self.language, &self.document.groups, &mut d.kind);
                    enter
                })
                .inner;
        }
        enter
    }
    fn type_menu(ui: &mut Ui, lang: Language, groups: &[Group], kind: &mut String) {
        egui::ComboBox::from_id_salt("types")
            .width(40.)
            .selected_text("…")
            .show_ui(ui, |ui| {
                for &ty in lang.types() {
                    ui.selectable_value(
                        kind,
                        ty.into(),
                        if ty.is_empty() { "No type" } else { ty },
                    );
                }
                if lang.class() {
                    ui.separator();
                    for g in groups {
                        ui.selectable_value(kind, g.key.clone(), short(&g.name, 24));
                    }
                }
            })
            .response
            .on_hover_text("Choose a common type or type a custom one");
    }

    fn extra_fields(&mut self, ui: &mut Ui) -> bool {
        let lang = self.language;
        let d = &mut self.draft;
        if lang.class() {
            let mut enter = false;
            if d.method {
                enter = input(
                    ui,
                    "Arguments",
                    &mut d.parameters,
                    "name: Type, …",
                    &mut self.focus,
                );
            }
            d.member_properties(ui, lang);
            return enter;
        }
        if lang == Network {
            return false;
        }
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut d.flags.primary, "PK")
                .on_hover_text("Primary key");
            if lang != Db {
                ui.checkbox(&mut d.flags.foreign, "FK")
                    .on_hover_text("Foreign key");
            }
            if lang != Entities {
                ui.checkbox(&mut d.flags.unique, "Unique");
            }
            if lang == Db {
                ui.checkbox(&mut d.flags.required, "Required")
                    .on_hover_text("Not null");
                if d.reference.is_none() {
                    ui.checkbox(&mut d.flags.increment, "Auto")
                        .on_hover_text("Auto-increment this column");
                }
            }
        });
        if lang == Db {
            return Self::column_details(ui, &mut d.column);
        }
        lang == Er
            && input(
                ui,
                "Comment",
                &mut d.note,
                "Optional comment",
                &mut self.focus,
            )
    }
}
impl Draft {
    fn member_properties(&mut self, ui: &mut Ui, lang: Language) {
        use signature::Modifier::*;
        const ACCESS: [(&str, &str); 5] = [
            ("+", "+ Public"),
            ("-", "- Private"),
            ("#", "# Protected"),
            ("~", "~ Package"),
            ("", "Default"),
        ];
        let current = ACCESS
            .iter()
            .find(|(value, _)| *value == self.visibility)
            .map_or("Default", |v| v.1);
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("visibility")
                .selected_text(current)
                .width(116.)
                .show_ui(ui, |ui| {
                    for (choice, label) in ACCESS {
                        ui.selectable_value(&mut self.visibility, choice, label);
                    }
                })
                .response
                .on_hover_text("Member visibility");
            if lang != Nomnoml {
                let selected = match self.modifier {
                    Normal => "Instance",
                    Static => "Static",
                    Abstract => "Abstract",
                };
                egui::ComboBox::from_id_salt("modifier")
                    .selected_text(selected)
                    .width(94.)
                    .show_ui(ui, |ui| {
                        for (choice, label) in [
                            (Normal, "Instance"),
                            (Static, "Static"),
                            (Abstract, "Abstract"),
                        ] {
                            ui.selectable_value(&mut self.modifier, choice, label);
                        }
                    })
                    .response
                    .on_hover_text("Member modifier");
            }
        });
    }
}
impl Schema {
    fn column_details(ui: &mut Ui, values: &mut columns::Values) -> bool {
        use columns::DefaultKind::*;
        let mut submit = false;
        let narrow = ui.available_width() < 265.;
        ui.horizontal_wrapped(|ui| {
            if !narrow {
                ui.add_sized([68., 22.], egui::Label::new("Default"));
            }
            let title = match values.kind {
                None => "No default",
                Text => "Text",
                Expression => "Formula",
                Value => "Value",
            };
            egui::ComboBox::from_id_salt("default_value")
                .selected_text(title)
                .width(94.)
                .show_ui(ui, |ui| {
                    for (choice, name, hint) in [
                        (None, "No default", "Remove the default setting"),
                        (Text, "Text", "Quote and escape a text literal"),
                        (Value, "Value", "Number, boolean, enum or null"),
                        (
                            Expression,
                            "Formula",
                            "Wrap an expression such as now() in backticks",
                        ),
                    ] {
                        ui.selectable_value(&mut values.kind, choice, name)
                            .on_hover_text(hint);
                    }
                });
            if values.kind != None {
                let hint = match values.kind {
                    Text => "Text value",
                    Expression => "now()",
                    _ => "0, true, …",
                };
                let width =
                    (ui.available_width() - if narrow { 118. } else { 198. }).clamp(78., 220.);
                submit = text_field(ui, &mut values.value, hint, &mut false, width, 256);
            }
        });
        submit |= input(ui, "Note", &mut values.note, "Optional note", &mut false);
        submit
    }
}
