use super::*;
use clip_ui::buttons::{ButtonRole::Destructive, toggle};
use edit::{alone, literal};

impl Surface for Diagram {
    fn cancel(&mut self) {
        self.board.cancel()
    }
    fn selected(&self) -> Option<Pick> {
        self.board.selected
    }
    fn show(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, view: &mut View) -> Option<String> {
        if let Some(key) = view.focus.take() {
            let link = key
                .strip_prefix('#')
                .and_then(|v| v.parse::<usize>().ok())
                .filter(|&i| i < self.links.len());
            let pick = link.map(Pick::Link).or_else(|| {
                self.elements
                    .iter()
                    .position(|n| n.key() == key)
                    .map(Pick::from)
            });
            self.select(s, pick);
            self.board.reveal = true;
        }
        ui.add_space(6.);
        let mut edit = self.header(ui, p, s, view);
        ui.add_space(4.);
        let h = drawing::height(ui, view);
        match self.board.graph(ui, view, h, p) {
            Some(Gesture::Select(pick)) => self.select(s, pick),
            Some(Gesture::Join(a, b)) => edit = self.join(s, a.node, b.node, view),
            _ => {}
        }
        if let Some(note) = &self.note {
            ui.colored_label(ui.visuals().warn_fg_color, note);
        } else if self.omitted > 0 {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!(
                    "{} shown only in Source or Rendered",
                    units(self.omitted, "statement")
                ),
            );
        } else if !view.matrix {
            ui.small("Drag between elements to connect  ·  Click a heading to inspect a group  ·  Scroll to zoom");
        }
        edit
    }
    fn properties(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        match self.selected() {
            Some(Pick::Port(port)) => self.element_editor(ui, panel, port.node),
            Some(Pick::Link(i)) => self.relation_editor(ui, panel, i),
            None => {
                self.outline(ui, panel.source);
                None
            }
        }
    }
}

impl Diagram {
    pub(super) fn select(&mut self, s: &str, pick: Option<Pick>) {
        self.note = None;
        self.cancel();
        self.board.selected = pick;
        match pick {
            Some(Pick::Port(port)) => {
                let i = port.node;
                let item = &self.elements[i];
                self.draft = item.fields.draft(s, &item.name, item.parent);
                let parent = if self.accepts(Some(i), self.kind) {
                    Some(i)
                } else {
                    item.parent
                };
                self.target(parent);
            }
            Some(Pick::Link(i)) => {
                let e = &self.links[i];
                self.draft = e.fields.draft(s, &e.name, None);
            }
            None => self.draft = Draft::default(),
        }
    }
    fn selected_node(&self) -> Option<usize> {
        match self.selected() {
            Some(Pick::Port(port)) => Some(port.node),
            _ => None,
        }
    }

    fn element_kind(&mut self, ui: &mut Ui) -> Vec<Option<usize>> {
        let previous = self.kind;
        egui::ComboBox::from_id_salt("new_arch_element")
            .selected_text(friendly(self.kind))
            .width(125.)
            .show_ui(ui, |ui| {
                for &kind in &self.palette {
                    ui.selectable_value(&mut self.kind, kind, friendly(kind));
                }
            });
        if previous != self.kind {
            self.target(self.selected_node().or(self.parent));
        }
        let parents = self.destinations(self.kind, None);
        if !parents.is_empty() && parents.as_slice() != [None] {
            ui.label("in");
            choose_parent(ui, "new_parent", &self.elements, &mut self.parent, &parents);
        }
        parents
    }

    fn header(&mut self, ui: &mut Ui, p: &AppPalette, s: &str, view: &mut View) -> Option<String> {
        let mut result = None;
        ui.horizontal_wrapped(|ui| {
            let parents = self.element_kind(ui);
            field(ui, &mut self.name, "Element name", 134.);
            let valid =
                literal(&self.name) && self.elements.len() < 64 && parents.contains(&self.parent);
            let alone = action(ui, p, "Add", valid);
            let from = self.selected_node().filter(|&i| self.addressable(i));
            let can_connect =
                valid && from.is_some() && self.can_join() && edit::endpoint(self.kind);
            let linked = ui
                .add_enabled(
                    can_connect,
                    ButtonRole::Secondary.button("Add linked", p).compact(),
                )
                .on_disabled_hover_text("Select an element and name its new neighbor")
                .clicked();
            if alone || linked {
                let (id, draft) = self.add(s, if linked { from } else { None });
                view.focus = Some(id);
                result = Some(draft);
            }
            if parents.is_empty() {
                ui.weak(if self.kind == "container" {
                    "Add a system first"
                } else {
                    "Add a container first"
                });
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Link");
            style_picker(ui, self.language, None, &mut self.style);
            field(ui, &mut self.relation, "Relationship", 139.);
            ui.separator();
            if toggle(ui, &mut view.matrix, "Matrix").changed() {
                self.cancel();
            }
            if !view.matrix {
                view.controls(ui, p);
            }
        });
        result
    }

    fn outline(&mut self, ui: &mut Ui, s: &str) {
        outline_heading(ui, "element", self.elements.len(), self.links.len());
        let mut choose = None;
        for (i, n) in self.elements.iter().enumerate() {
            let depth = std::iter::successors(n.parent, |&j| self.elements[j].parent).count();
            ui.horizontal(|ui| {
                ui.add_space(13. * depth.min(6) as f32);
                if ui
                    .selectable_label(false, short(&n.name, 20))
                    .on_hover_text(&n.name)
                    .clicked()
                {
                    choose = Some(i);
                }
                ui.weak(friendly(&n.kind));
            });
        }
        if let Some(i) = choose {
            self.select(s, Some(Pick::from(i)));
            self.board.reveal = true;
        }
    }
}

fn choose_parent(
    ui: &mut Ui,
    salt: &str,
    nodes: &[Element],
    target: &mut Option<usize>,
    choices: &[Option<usize>],
) {
    let name = |i: Option<usize>| i.map_or("Top level", |k| nodes[k].name.as_str());
    egui::ComboBox::from_id_salt(salt)
        .width(110.)
        .selected_text(short(name(*target), 16))
        .show_ui(ui, |ui| {
            for &i in choices {
                let mut label = name(i).to_owned();
                if let Some(id) = i.and_then(|k| nodes[k].id.as_ref()) {
                    label.push_str(&format!("   ·   {id}"));
                }
                ui.selectable_value(target, i, label);
            }
        });
}

fn styles(language: Language) -> &'static [(&'static str, &'static str)] {
    match language {
        Components | UseCases => &[
            ("-->", "Directed"),
            ("..>", "Dependency"),
            ("--", "Association"),
            ("--|>", "Inherits"),
            ("<-->", "Two-way"),
        ],
        C4 => &[
            ("Rel", "Directed"),
            ("BiRel", "Two-way"),
            ("Rel_R", "Right"),
            ("Rel_D", "Down"),
            ("Rel_L", "Left"),
            ("Rel_U", "Up"),
        ],
        Workspace => &[],
    }
}

fn style_picker(
    ui: &mut Ui,
    language: Language,
    existing: Option<&str>,
    style: &mut &'static str,
) -> bool {
    let choices = styles(language);
    if choices.is_empty() {
        return false;
    }
    let current = existing.unwrap_or(*style);
    let display = choices
        .iter()
        .find(|(k, _)| *k == current)
        .map_or(current, |(_, v)| *v);
    let mut result = None;
    egui::ComboBox::from_id_salt(("relation_style", existing.is_some()))
        .width(102.)
        .selected_text(display)
        .show_ui(ui, |ui| {
            for &(key, name) in choices {
                if ui.selectable_label(key == current, name).clicked() && key != current {
                    result = Some(key);
                }
            }
        });
    if let Some(key) = result {
        *style = key;
    }
    result.is_some()
}

impl Diagram {
    fn element_editor(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        i: usize,
    ) -> Option<String> {
        let s = panel.source;
        let n = &self.elements[i];
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            ui.strong(friendly(&n.kind));
            if let Some(id) = &n.id {
                ui.monospace(short(id, 19));
            }
            panel.line(ui, n.header.clone());
        });
        let draft = n.fields.draft(s, &n.name, n.parent);
        if draw_fields(
            ui,
            panel.palette,
            &n.fields,
            &mut self.draft,
            &draft,
            n.label.is_some(),
        ) {
            edit = Some(self.change_element(s, i));
        }
        let targets = self.destinations(&n.kind, Some(i));
        if targets.iter().any(|&t| t != n.parent) {
            let target = n.parent;
            let do_move = ui
                .horizontal_wrapped(|ui| {
                    ui.label("Inside");
                    choose_parent(
                        ui,
                        "move_to",
                        &self.elements,
                        &mut self.draft.parent,
                        &targets,
                    );
                    action(ui, panel.palette, "Move", self.draft.parent != target)
                })
                .inner;
            if do_move {
                match self.move_to(s, i) {
                    Ok(change) => edit = Some(change),
                    Err(msg) => self.note = Some(msg.to_owned()),
                }
            }
        }
        if let Some(range) = self.removable(s, i)
            && ui
                .add(
                    Destructive
                        .button("Remove element", panel.palette)
                        .compact(),
                )
                .clicked()
        {
            return Some(replace(s, range, ""));
        }
        if edit.is_some() {
            panel.view.focus = Some(n.key());
        }
        self.related(ui, s, i);
        edit
    }

    fn related(&mut self, ui: &mut Ui, s: &str, i: usize) {
        ui.separator();
        let mut selected = None;
        for (j, n) in self.elements.iter().enumerate() {
            let caption = if n.parent == Some(i) {
                "Contains"
            } else if self.elements[i].parent == Some(j) {
                "Inside"
            } else {
                continue;
            };
            if ui
                .selectable_label(false, format!("{caption}    {}", short(&n.name, 23)))
                .clicked()
            {
                selected = Some(Pick::from(j));
            }
        }
        for (j, e) in self.links.iter().enumerate() {
            let (dir, other) = if e.from == i {
                ("→", e.to)
            } else if e.to == i {
                ("←", e.from)
            } else {
                continue;
            };
            let name = short(&self.elements[other].name, 17);
            if ui
                .selectable_label(false, format!("{dir}  {name}   {}", short(&e.name, 18)))
                .clicked()
            {
                selected = Some(Pick::Link(j));
            }
        }
        if let Some(pick) = selected {
            self.select(s, Some(pick));
            self.board.reveal = true;
        }
    }

    fn relation_editor(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        i: usize,
    ) -> Option<String> {
        let s = panel.source;
        let e = &self.links[i];
        let a = short(&self.elements[e.from].name, 16);
        let b = short(&self.elements[e.to].name, 16);
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{a} → {b}"));
            panel.line(ui, e.header.clone());
        });
        let draft = e.fields.draft(s, &e.name, None);
        let mut edit = None;
        let mut removed = false;
        if draw_fields(ui, panel.palette, &e.fields, &mut self.draft, &draft, true) {
            edit = Some(self.change_link(s, i));
        }
        ui.horizontal_wrapped(|ui| {
            let op = &s[e.operator.clone()];
            let mut choice = "";
            if style_picker(ui, self.language, Some(op), &mut choice) {
                edit = Some(replace(s, e.operator.clone(), choice));
            }
            if action(ui, panel.palette, "Reverse", e.from != e.to) {
                edit = Some(swap(s, e.ends.clone()));
            }
            if e.body.is_none()
                && let Some(line) = alone(s, &e.header, &e.body)
                && ui
                    .add(Destructive.button("Remove link", panel.palette).compact())
                    .clicked()
            {
                removed = true;
                edit = Some(replace(s, line, ""));
            }
        });
        if edit.is_some() && !removed {
            panel.view.focus = Some(format!("#{i}"));
        }
        edit
    }
}

fn draw_fields(
    ui: &mut Ui,
    p: &AppPalette,
    fields: &Fields,
    draft: &mut Draft,
    old: &Draft,
    rename: bool,
) -> bool {
    if !rename && fields.description.is_none() && fields.technology.is_none() {
        ui.label(&old.name);
        return false;
    }
    let mut enter = false;
    egui::Grid::new("architecture_fields")
        .num_columns(2)
        .spacing(vec2(8., 4.))
        .show(ui, |ui| {
            for (key, value, enabled) in [
                ("Name", &mut draft.name, rename),
                (
                    "Technology",
                    &mut draft.technology,
                    fields.technology.is_some(),
                ),
                (
                    "Description",
                    &mut draft.description,
                    fields.description.is_some(),
                ),
            ] {
                if !enabled {
                    continue;
                }
                ui.label(key);
                let response = ui.add(
                    egui::TextEdit::singleline(value)
                        .desired_width(176.)
                        .char_limit(160),
                );
                enter |= response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.end_row();
            }
        });
    let valid = draft.valid(old);
    let changed = draft.changed(old);
    let submit = action(ui, p, "Apply", valid && changed);
    if !valid {
        ui.weak("Use plain text or edit in Source.");
    }
    submit || enter && valid && changed
}
