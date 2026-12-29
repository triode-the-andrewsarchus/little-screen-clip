//! Edits remain local to a form until the user commits one proposal.
use super::*;
use ButtonRole::{Destructive, Secondary};
use egui::{Key, Modifiers};

pub(super) enum Form {
    Record {
        old: Option<usize>,
        draft: Record,
        attach: Option<(&'static str, usize)>,
    },
    Link {
        old: Option<usize>,
        draft: Relation,
    },
    Remove(Pick),
}

#[derive(Default)]
enum Decision {
    #[default]
    Pending,
    Cancel,
    Apply,
    NewElement(&'static str, usize),
}

impl Requirements {
    pub(super) fn open(&mut self, form: Form) {
        self.board.cancel();
        self.form = Some(form);
        self.focus = true;
    }

    pub(super) fn add_card(&mut self, element: bool, attach: Option<(&'static str, usize)>) {
        let label = match attach {
            Some(("verifies", _)) => "Test",
            Some(_) => "Design",
            None if element => ELEMENT,
            None => "Requirement",
        };
        let mut serial = 1;
        let name = loop {
            let name = format!("{label} {serial}");
            if !self.plan.nodes.iter().any(|n| n.record.name == name) {
                break name;
            }
            serial += 1;
        };
        let mut values = [const { String::new() }; 4];
        if !element {
            while self.plan.nodes[..self.plan.requirements]
                .iter()
                .any(|n| n.record.values[0] == format!("REQ-{serial:02}"))
            {
                serial += 1;
            }
            values[0] = format!("REQ-{serial:02}");
        } else if attach.is_some() {
            values[0] = label.to_owned();
        }
        self.open(Form::Record {
            old: None,
            attach,
            draft: Record {
                name,
                kind: if element { ELEMENT } else { TYPES[0].0 },
                values,
            },
        })
    }

    pub(super) fn edit(&mut self, pick: Pick) {
        self.board.selected = Some(pick);
        let form = match pick {
            Pick::Link(k) => Form::Link {
                old: Some(k),
                draft: self.plan.links[k].relation,
            },
            Pick::Port(port) => Form::Record {
                old: Some(port.node),
                draft: self.plan.nodes[port.node].record.clone(),
                attach: None,
            },
        };
        self.open(form);
    }

    pub(super) fn prompt(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
        area: Rect,
    ) -> Option<String> {
        let mut form = self.form.take()?;
        let mut open = true;
        let point = area.left_top() + vec2((area.width() - 410.).max(0.) / 2., 14.);
        let anchor = Rect::from_min_size(point, Vec2::ZERO);
        let row = match self.selected() {
            Some(Pick::Port(port)) => port.row,
            _ => None,
        };
        let decision = drawing::edit_popup(ui, anchor, &mut open)
            .show(|ui| {
                ui.set_width(386.);
                ui.spacing_mut().item_spacing.y = 7.;
                form.show(ui, p, &self.plan, row, &mut self.focus)
            })
            .map(|r| r.inner)
            .unwrap_or_default();
        if open {
            match decision {
                Decision::Pending => self.form = Some(form),
                Decision::Apply => return Some(form.apply(&self.plan, s, view)),
                Decision::NewElement(verb, to) => self.add_card(true, Some((verb, to))),
                Decision::Cancel => self.cancel(),
            }
        }
        None
    }
}

impl Form {
    fn apply(self, plan: &Plan, s: &str, view: &mut View) -> String {
        match self {
            Self::Record { old, draft, attach } => {
                view.field_focus = Some(
                    old.unwrap_or(if draft.element() {
                        plan.nodes.len()
                    } else {
                        plan.requirements
                    })
                    .into(),
                );
                match old {
                    Some(i) => plan.revise(s, i, &draft),
                    None => plan.create(s, &draft, attach),
                }
            }
            Self::Link { old, draft } => {
                view.focus = Some(old.unwrap_or(plan.links.len()).to_string());
                plan.relationship(s, old, draft)
            }
            Self::Remove(pick) => plan.remove(s, pick),
        }
    }

    fn show(
        &mut self,
        ui: &mut Ui,
        p: &AppPalette,
        plan: &Plan,
        row: Option<usize>,
        focus: &mut bool,
    ) -> Decision {
        match self {
            Self::Record { old, draft, attach } => {
                let title = if draft.element() {
                    "element"
                } else {
                    "requirement"
                };
                ui.strong(format!(
                    "{} {title}",
                    if old.is_some() { "Edit" } else { "New" }
                ));
                if let Some((verb, to)) = attach {
                    ui.label(format!("This element {verb} {}", short(plan.name(*to), 36)));
                }
                let entered = draft.form(ui, p, old.and(row), std::mem::take(focus));
                let problem = plan.validate(*old, draft).err();
                let invalid =
                    problem.is_some() || old.is_some_and(|i| plan.nodes[i].record == *draft);
                if let Some(message) = problem {
                    ui.colored_label(WorkbenchColors::from_palette(p).danger, message);
                }
                let label = if attach.is_some() {
                    "Add and link"
                } else if old.is_none() {
                    "Add"
                } else {
                    "Apply"
                };
                buttons(ui, p, label, !invalid, entered)
            }
            Self::Link { old, draft } => {
                // Matrix activation can deliver the opening Enter in this same pass.
                if std::mem::take(focus) {
                    ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
                }
                draft.form(ui, p, plan, *old)
            }
            Self::Remove(pick) => confirm(ui, p, plan, *pick),
        }
    }
}

fn buttons(ui: &mut Ui, p: &AppPalette, label: &str, valid: bool, entered: bool) -> Decision {
    ui.horizontal(|ui| {
        if action(ui, p, label, valid) || valid && entered {
            return Decision::Apply;
        }
        if ui.add(Secondary.button("Cancel", p).compact()).clicked() {
            return Decision::Cancel;
        }
        Decision::Pending
    })
    .inner
}

fn confirm(ui: &mut Ui, p: &AppPalette, plan: &Plan, pick: Pick) -> Decision {
    match pick {
        Pick::Link(k) => {
            ui.strong("Remove relationship?");
            ui.label(plan.caption(plan.links[k].relation));
        }
        Pick::Port(port) => {
            ui.strong(format!("Remove “{}”?", short(plan.name(port.node), 42)));
            let n = plan
                .links
                .iter()
                .filter(|l| l.relation.from == port.node || l.relation.to == port.node)
                .count();
            if n > 0 {
                ui.label(format!("This also removes {}.", units(n, "relationship")));
            }
        }
    }
    ui.horizontal(|ui| {
        if ui.add(Secondary.button("Cancel", p).compact()).clicked() {
            Decision::Cancel
        } else if ui.add(Destructive.button("Remove", p).compact()).clicked() {
            Decision::Apply
        } else {
            Decision::Pending
        }
    })
    .inner
}

impl Record {
    fn form(&mut self, ui: &mut Ui, p: &AppPalette, row: Option<usize>, focus: bool) -> bool {
        let submit = ui.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Enter));
        let mut name_focus = focus && row.is_none_or(|r| r > 1);
        let mut entered = text_field(
            ui,
            &mut self.name,
            "Unique name",
            &mut name_focus,
            ui.available_width(),
            160,
        );
        if !self.element() {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4., 4.);
                for (kind, _) in TYPES {
                    let name = kind.strip_suffix(" Requirement").unwrap_or(kind);
                    let name = if kind == "Requirement" {
                        "General"
                    } else {
                        name
                    };
                    if ui
                        .add(selection_button(None, name, self.kind == kind, p))
                        .clicked()
                    {
                        self.kind = kind;
                    }
                }
            });
        }
        egui::Grid::new("requirement_fields")
            .num_columns(2)
            .spacing(vec2(10., 7.))
            .show(ui, |ui| {
                for (i, (_, label)) in self.fields().iter().enumerate() {
                    ui.label(*label);
                    let mut activate = focus && row == Some(i);
                    match i {
                        1 if !self.element() => {
                            let mut text = egui::TextEdit::multiline(&mut self.values[1])
                                .desired_rows(3)
                                .desired_width(307.)
                                .char_limit(4096)
                                .hint_text("What must the system do?")
                                .show(ui);
                            if activate {
                                clip_ui::ui_ext::focus_text(
                                    ui.ctx(),
                                    &mut text,
                                    self.values[1].chars().count(),
                                );
                            }
                        }
                        2 => choices(ui, p, &mut self.values[i], &["Low", "Medium", "High"]),
                        3 => choices(
                            ui,
                            p,
                            &mut self.values[i],
                            &["Test", "Analysis", "Inspection", "Demonstration"],
                        ),
                        _ => {
                            entered |=
                                text_field(ui, &mut self.values[i], label, &mut activate, 307., 384)
                        }
                    }
                    ui.end_row();
                }
            });
        entered || submit
    }
}

fn choices(ui: &mut Ui, p: &AppPalette, value: &mut String, options: &[&str]) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.;
        for &name in options {
            let on = value == name;
            if ui
                .add(selection_button(None, name, on, p))
                .on_hover_text("Choose again to clear")
                .clicked()
            {
                *value = if on { String::new() } else { name.to_string() };
            }
        }
    });
}

fn endpoint(ui: &mut Ui, plan: &Plan, id: &str, node: &mut usize) {
    egui::ComboBox::from_id_salt(id)
        .width(151.)
        .selected_text(short(plan.name(*node), 16))
        .show_ui(ui, |ui| {
            for (i, n) in plan.nodes.iter().enumerate() {
                let label = format!(
                    "{}   ·   {}",
                    short(&n.record.name, 30),
                    short(&n.record.values[0], 16)
                );
                ui.selectable_value(node, i, label);
            }
        });
}

impl Relation {
    fn form(&mut self, ui: &mut Ui, p: &AppPalette, plan: &Plan, old: Option<usize>) -> Decision {
        ui.strong(if old.is_some() {
            "Edit relationship"
        } else {
            "New relationship"
        });
        ui.label(plan.caption(*self));
        ui.horizontal(|ui| {
            endpoint(ui, plan, "from", &mut self.from);
            if ui
                .add(Secondary.button("Swap", p).compact())
                .on_hover_text("Reverse direction")
                .clicked()
            {
                std::mem::swap(&mut self.from, &mut self.to);
            }
            endpoint(ui, plan, "to", &mut self.to);
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(5., 4.);
            for (name, hint) in VERBS {
                if ui
                    .add(selection_button(None, name, self.verb == name, p))
                    .on_hover_text(hint)
                    .clicked()
                {
                    self.verb = name;
                }
            }
        });
        let help = VERBS.iter().find(|v| v.0 == self.verb).unwrap().1;
        ui.small(help);
        let message = if self.from == self.to {
            Some("Choose two different cards.")
        } else if plan.duplicate(old, *self) {
            Some("This relationship is already present.")
        } else {
            None
        };
        if let Some(message) = message {
            ui.colored_label(WorkbenchColors::from_palette(p).danger, message);
        }
        let valid = message.is_none() && old.is_none_or(|k| plan.links[k].relation != *self);
        let enter = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
        let decision = buttons(
            ui,
            p,
            if old.is_none() { "Link" } else { "Apply" },
            valid,
            enter,
        );
        if old.is_none()
            && self.to < plan.requirements
            && ui
                .add(
                    Secondary
                        .button_with_icon(Some(Icon::Plus), "Use a new element", p)
                        .compact(),
                )
                .clicked()
        {
            return Decision::NewElement(self.verb, self.to);
        }
        decision
    }
}
