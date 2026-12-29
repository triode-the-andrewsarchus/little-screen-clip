use super::*;
use clip_ui::buttons::{ButtonRole::Destructive, toggle};
mod c4;
mod plantuml;

impl Surface for Diagram {
    fn owns_escape(&self) -> bool {
        self.board.connect.is_some()
    }
    fn cancel(&mut self) {
        if let Some(book) = &mut self.book {
            book.cancel();
        }
        self.board.cancel()
    }
    fn selected(&self) -> Option<Pick> {
        self.book
            .as_ref()
            .and_then(workspace::Book::current)
            .unwrap_or(self.board.selected)
    }
    fn show(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, view: &mut View) -> Option<String> {
        ui.add_space(6.);
        if let Some(book) = &mut self.book {
            let previous = book.current();
            if let Some(proposal) = book.tabs(ui, s, view) {
                return Some(proposal);
            }
            if book.current().is_some() {
                self.board.cancel();
                let draft = book.show(ui, s, p, view, &self.elements, &mut self.relation);
                if previous != book.current() {
                    self.note = None;
                }
                if let Some([a, b]) = book.join.take() {
                    return self.join(s, a, b, view);
                }
                return draft;
            }
        }
        self.model(ui, p, s, view)
    }
    fn properties(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        if let Some(book) = &mut self.book
            && book.current().is_some()
        {
            if let Some(note) = &self.note {
                ui.colored_label(ui.visuals().warn_fg_color, note);
            }
            return book.properties(ui, panel, &self.elements, &self.links);
        }
        if self.native.is_some() {
            ui.spacing_mut().item_spacing.y = 3.;
        }
        let Some(selection) = self.selected() else {
            self.outline(ui, panel.source);
            return None;
        };
        // Once preview is hidden the inspector runs along the bottom.
        // Keep identity, editable metadata and actions visible together.
        let mut inspect = |columns: &mut [Ui]| {
            let last = columns.len() - 1;
            let heading = &mut columns[0];
            let changed = match selection {
                Pick::Port(port) => self.element_heading(heading, panel, port.node),
                Pick::Link(i) => self.relation_heading(heading, panel, i),
            };
            let data = self.metadata(&mut columns[1.min(last)], panel, selection);
            let actions = &mut columns[last];
            let edit = match selection {
                Pick::Port(port) => self.element_actions(actions, panel, port.node),
                Pick::Link(i) => self.relation_actions(actions, panel, i),
            };
            changed.or(data).or(edit)
        };
        if ui.available_width() >= 974. {
            ui.spacing_mut().item_spacing.y = 2.;
            ui.columns(3, inspect)
        } else {
            inspect(std::slice::from_mut(ui))
        }
    }
}

impl Diagram {
    fn model(&mut self, ui: &mut Ui, p: &AppPalette, s: &str, view: &mut View) -> Option<String> {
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
            // A fitted canvas already includes the changed relationship. Centering
            // it again can switch to manual zoom and hide the rest on Undo.
            self.board.reveal = view.manual;
        }
        self.color_cards(s, p);
        let mut edit = self.header(ui, p, s, view);
        ui.add_space(4.);
        let h = drawing::height(ui, view);
        self.board.editable_ends = [true; 2];
        match self.board.graph(ui, view, h, p) {
            Some(Gesture::Select(pick)) => {
                self.select(s, pick);
                self.draft.focus_name = !view.matrix
                    && pick.is_some()
                    && ui.input(|i| {
                        i.pointer
                            .button_double_clicked(egui::PointerButton::Primary)
                    });
            }
            Some(Gesture::Join(a, b)) => edit = self.join(s, a.node, b.node, view),
            Some(Gesture::Reconnect(i, side, port)) => {
                self.ends[side] = port.node;
                edit = self.retarget(s, view, i);
            }
            Some(Gesture::Move(i, _, target)) if self.board.moving => {
                edit = self.move_card(s, view, i, target)
            }
            _ => {}
        }
        self.model_hint(ui, view);
        edit
    }

    fn model_hint(&self, ui: &mut Ui, view: &View) {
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
        } else if matches!(self.board.selected, Some(Pick::Link(_)))
            && !view.matrix
            && !self.board.moving
        {
            ui.small("Drag either ring to reconnect the relationship · Esc cancels");
        } else if self.board.connect.is_some() {
            ui.small("Click another element to connect   ·   Escape cancels");
        } else if self.board.moving {
            ui.small("Drop an element in a boundary or outside it to change membership   ·   Escape cancels");
        } else if !view.matrix {
            ui.small(
                "Drag between elements to connect  ·  Double-click to rename  ·  Scroll to zoom",
            );
        }
    }

    pub(super) fn select(&mut self, s: &str, pick: Option<Pick>) {
        self.note = None;
        self.cancel();
        self.board.selected = pick;
        match pick {
            Some(Pick::Port(port)) => {
                let i = port.node;
                let item = &self.elements[i];
                self.draft = item.fields.draft(s, &item.name, item.parent);
                if let Some(data) = &mut self.native {
                    data.alias = item.key();
                }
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
                self.ends = [e.from, e.to];
            }
            None => {
                self.draft = Draft::default();
                if self.native.is_some() {
                    self.parent = None;
                }
            }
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
            .selected_text(short(friendly(self.kind), 12))
            .width(125.)
            .height(415.)
            .show_ui(ui, |ui| {
                if self.language == C4 && ui.ctx().content_rect().width() >= 640. {
                    c4::palette(ui, &self.palette, &mut self.kind);
                } else {
                    for &kind in &self.palette {
                        ui.selectable_value(&mut self.kind, kind, friendly(kind));
                    }
                }
            });
        if previous != self.kind {
            if previous.ends_with("Instance") || self.kind.ends_with("Instance") {
                self.name.clear();
            }
            let preferred =
                std::iter::successors(self.selected_node(), |&i| self.elements[i].parent)
                    .find(|&i| self.accepts(Some(i), self.kind));
            self.target(preferred.or(self.parent));
        }
        let parents = self.destinations(self.kind, None);
        if !parents.is_empty() && parents.as_slice() != [None] {
            ui.label("in");
            choose_parent(ui, "new_parent", &self.elements, &mut self.parent, &parents);
        }
        parents
    }

    fn creation_value(&mut self, ui: &mut Ui) -> bool {
        if self.kind.ends_with("Instance") {
            let refs = self.references(self.kind);
            if self.name.is_empty()
                && let Some(&i) = refs.first()
            {
                self.name = self.elements[i].key();
            }
            instance_picker(ui, "new_instance", &self.elements, &refs, &mut self.name);
            false
        } else {
            text_field(ui, &mut self.name, "Element name", &mut false, 134., 80)
        }
    }

    fn add_controls(
        &mut self,
        ui: &mut Ui,
        p: &AppPalette,
        s: &str,
        view: &mut View,
    ) -> Option<String> {
        let mut result = None;
        ui.horizontal_wrapped(|ui| {
            if self.native.is_some() {
                ui.spacing_mut().item_spacing.x = 5.;
                ui.label("New");
            }
            let parents = self.element_kind(ui);
            let enter = self.creation_value(ui);
            let valid = self.can_create() && parents.contains(&self.parent);
            let alone = action(ui, p, "Add", valid) || valid && enter;
            let from = self.selected_node().filter(|&i| self.addressable(i));
            let can_connect =
                valid && from.is_some() && self.can_join() && self.can_connect(self.kind);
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
            if self.native.is_some() && !view.matrix {
                ui.separator();
                ui.horizontal(|ui| view.controls(ui, p));
            }
            if parents.is_empty() {
                ui.weak(match self.kind {
                    "container" => "Add a system first",
                    "component" => "Add a container first",
                    "deploymentNode" => "Add an environment first",
                    _ => "Add a deployment node first",
                });
            }
        });
        result
    }

    fn header(&mut self, ui: &mut Ui, p: &AppPalette, s: &str, view: &mut View) -> Option<String> {
        let mut result = self.add_controls(ui, p, s, view);
        let groups = self.elements.iter().any(|e| e.body.is_some());
        ui.horizontal_wrapped(|ui| {
            if let Some(data) = &mut self.native {
                ui.spacing_mut().item_spacing.x = 4.;
                result = data.heading(ui, s, p).or(result.take());
                result = data.output.menu(ui, s, p, Target::Layout).or(result.take());
                ui.separator();
            }
            ui.label("Link");
            style_picker(ui, self.language, None, &mut self.style);
            let width = if self.native.is_some() { 98. } else { 139. };
            if plant::semantic(self.style) {
                ui.label(self.style);
            } else {
                field(ui, &mut self.relation, "Relationship", width);
            }
            ui.separator();
            if groups
                && !view.matrix
                && toggle(ui, &mut view.moving, "Move")
                    .on_hover_text("Drag cards into and out of groups")
                    .changed()
            {
                self.cancel();
            }
            if toggle(ui, &mut view.matrix, "Matrix").changed() {
                self.cancel();
            }
            if !view.matrix && self.native.is_none() {
                view.controls(ui, p);
            }
        });
        self.board.moving = groups && view.moving && !view.matrix;
        result
    }

    fn outline(&mut self, ui: &mut Ui, s: &str) {
        if self.native.is_some() && self.elements.is_empty() {
            ui.strong("Start a C4 model");
            ui.label(
                "Choose a type in New and press Add. The preview needs at least one statement.",
            );
            ui.label("A new boundary or deployment node starts with a member you can edit.");
            return;
        }
        outline_heading(ui, "element", self.elements.len(), self.links.len());
        let mut choose = None;
        let mut outline: Vec<_> = self.elements.iter().enumerate().collect();
        outline.sort_by_key(|(_, n)| n.header.start);
        let wide = ui.available_width() >= 830.;
        let list = |ui: &mut Ui| {
            for (i, n) in outline {
                let depth = std::iter::successors(n.parent, |&j| self.elements[j].parent).count();
                let title = short(&n.name, 20);
                let label = if wide {
                    format!("{title}   ·   {}", friendly(&n.kind))
                } else {
                    title
                };
                let item = |ui: &mut Ui| {
                    if !wide {
                        ui.add_space(13. * depth.min(6) as f32);
                    }
                    if ui
                        .selectable_label(false, label)
                        .on_hover_text(&n.name)
                        .clicked()
                    {
                        choose = Some(i);
                    }
                    if !wide {
                        ui.weak(friendly(&n.kind));
                    }
                };
                if wide {
                    item(ui);
                } else {
                    ui.horizontal(item);
                }
            }
        };
        if wide {
            ui.horizontal_wrapped(list);
        } else {
            list(ui);
        }
        if let Some(i) = choose {
            self.select(s, Some(Pick::from(i)));
            self.board.reveal = true;
        }
    }
}

fn instance_picker(ui: &mut Ui, salt: &str, nodes: &[Element], refs: &[usize], id: &mut String) {
    let current = refs.iter().find(|&&i| nodes[i].id.as_ref() == Some(id));
    let title = current.map_or("Choose target", |&i| &nodes[i].name);
    egui::ComboBox::from_id_salt(salt)
        .width(130.)
        .selected_text(short(title, 14))
        .show_ui(ui, |ui| {
            if refs.is_empty() {
                ui.weak("Create the base element in the model first.");
            }
            for &i in refs {
                let item = &nodes[i];
                ui.selectable_value(
                    id,
                    item.key(),
                    format!("{}   ·   {}", short(&item.name, 20), item.key()),
                );
            }
        });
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
        .selected_text(short(name(*target), 10))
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
        UseCases => &[
            ("-->", "Directed"),
            ("<<include>>", "Include"),
            ("<<extend>>", "Extend"),
            ("..>", "Dependency"),
            ("--", "Association"),
            ("--|>", "Inherits"),
            ("<-->", "Two-way"),
        ],
        Components => &[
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
        .height(278.)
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
    fn element_heading(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        i: usize,
    ) -> Option<String> {
        let n = &self.elements[i];
        if let Some(data) = &mut self.native {
            return data.properties(ui, panel, n, &self.palette);
        }
        if self.language != Workspace {
            return self.plant_heading(ui, panel, i);
        }
        ui.horizontal_wrapped(|ui| {
            ui.strong(friendly(&n.kind));
            if let Some(id) = &n.id {
                ui.monospace(short(id, 19));
            }
            panel.line(ui, n.header.clone());
        });
        if let Some(span) = &n.fields.reference {
            let mut target = panel.source[span.clone()].to_owned();
            let refs = self.references(&n.kind);
            ui.horizontal_wrapped(|ui| {
                ui.label("Instance of");
                instance_picker(ui, "existing_instance", &self.elements, &refs, &mut target);
            });
            if target != panel.source[span.clone()] {
                panel.view.focus = Some(n.key());
                return Some(replace(panel.source, span.clone(), &target));
            }
        }
        None
    }

    fn metadata(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>, pick: Pick) -> Option<String> {
        let s = panel.source;
        let (fields, name, rename, parent, connect) = match pick {
            Pick::Port(port) => {
                let i = port.node;
                let n = &self.elements[i];
                let connect = !panel.view.matrix
                    && !self.board.moving
                    && self.addressable(i)
                    && self.can_join();
                (
                    &n.fields,
                    &n.name,
                    n.label.is_some(),
                    n.parent,
                    connect.then_some((&mut self.board, i)),
                )
            }
            Pick::Link(i) => {
                let e = &self.links[i];
                (&e.fields, &e.name, true, None, None)
            }
        };
        let draft = fields.draft(s, name, parent);
        if !draw_fields(
            ui,
            panel.palette,
            fields,
            &mut self.draft,
            &draft,
            rename,
            connect,
        ) {
            return None;
        }
        match pick {
            Pick::Port(port) => {
                panel.view.focus = Some(self.elements[port.node].key());
                Some(self.change_element(s, port.node))
            }
            Pick::Link(i) => {
                panel.view.focus = Some(format!("#{i}"));
                Some(self.change_link(s, i))
            }
        }
    }

    fn element_actions(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        i: usize,
    ) -> Option<String> {
        let edit = self.placement(ui, panel, i);
        if let Some(result) = self.node_actions(ui, panel, i) {
            return Some(result);
        }
        if edit.is_some() {
            panel.view.focus = Some(self.elements[i].key());
        }
        if self.native.is_some() {
            ui.horizontal_wrapped(|ui| self.related(ui, panel.source, i));
        } else {
            self.related(ui, panel.source, i);
        }
        edit
    }

    fn node_actions(&mut self, ui: &mut Ui, panel: &Inspector<'_>, i: usize) -> Option<String> {
        if self.native.is_none() || self.elements[i].body.is_none() {
            return self.remove_action(ui, panel, i.into());
        }
        if !ui
            .add(
                ButtonRole::Secondary
                    .button("Dissolve boundary", panel.palette)
                    .compact(),
            )
            .on_hover_text("Keep the members and remove the enclosing boundary")
            .clicked()
        {
            return None;
        }
        let edit = self.dissolve(panel.source, i);
        if edit.is_none() {
            self.note = Some(
                "Use Source to dissolve a referenced boundary or one with inline comments.".into(),
            );
        }
        edit
    }

    fn remove_action(&self, ui: &mut Ui, panel: &Inspector<'_>, pick: Pick) -> Option<String> {
        let rows = self.removable(panel.source, pick)?;
        let label = match pick {
            Pick::Link(_) => "Remove link",
            Pick::Port(_) => "Remove element",
        };
        let mut response = ui.add(Destructive.button(label, panel.palette).compact());
        if rows.len() > 1 {
            response = response
                .on_hover_text("Also removes this item's style directives and keeps all comments");
        }
        response.clicked().then(|| {
            patches(
                panel.source,
                rows.into_iter().map(|r| (r, String::new())).collect(),
            )
        })
    }

    fn placement(&mut self, ui: &mut Ui, panel: &Inspector<'_>, i: usize) -> Option<String> {
        let n = &self.elements[i];
        let mut edit = None;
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
                match self.move_to(panel.source, i) {
                    Ok(change) => edit = Some(change),
                    Err(msg) => self.note = Some(msg.to_owned()),
                }
            }
        }
        edit
    }

    fn related(&mut self, ui: &mut Ui, s: &str, i: usize) {
        ui.separator();
        let mut selected = None;
        for (j, n) in self.elements.iter().enumerate() {
            let caption = if n.parent == Some(i) {
                "Contains"
            } else if self.native.is_none() && self.elements[i].parent == Some(j) {
                "Select parent"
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
                (e.direction(s, false), e.to)
            } else if e.to == i {
                (e.direction(s, true), e.from)
            } else {
                continue;
            };
            let name = short(&self.elements[other].name, 17);
            let caption = format!("{dir}  {name}   {}", short(&e.name, 18));
            let visible = if self.native.is_some() {
                format!("{dir}  {name}")
            } else {
                caption.clone()
            };
            if ui
                .selectable_label(false, visible)
                .on_hover_text(caption)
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

    fn relation_heading(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        i: usize,
    ) -> Option<String> {
        let s = panel.source;
        let mut edit = self.endpoints(ui, panel, i);
        let e = &self.links[i];
        let a = short(&self.elements[e.from].name, 16);
        let b = short(&self.elements[e.to].name, 16);
        ui.horizontal_wrapped(|ui| {
            if let Some(data) = &mut self.native {
                ui.strong("Relationship");
                let target = Target::Link(self.elements[e.from].key(), self.elements[e.to].key());
                edit = data
                    .output
                    .menu(ui, s, panel.palette, target)
                    .or(edit.take());
            } else {
                ui.strong(format!("{a} → {b}"));
            }
            panel.line(ui, e.header.clone());
        });
        if let Some(change) = self.steps(ui, panel, i) {
            return Some(change);
        }
        if edit.is_some() {
            panel.view.focus = Some(format!("#{i}"));
        }
        edit
    }

    fn relation_actions(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        i: usize,
    ) -> Option<String> {
        let s = panel.source;
        let e = &self.links[i];
        let mut edit = None;
        let mut removed = false;
        let mut reverse = false;
        ui.horizontal_wrapped(|ui| {
            let op = e.style(s, self.language);
            let mut choice = "";
            if op == "RelIndex" {
                ui.weak("Indexed");
            } else if style_picker(ui, self.language, Some(op), &mut choice) {
                edit = Some(e.restyle(s, choice, self.language));
            }
            reverse = action(ui, panel.palette, "Reverse", e.from != e.to);
            if let Some(result) = self.remove_action(ui, panel, Pick::Link(i)) {
                removed = true;
                edit = Some(result);
            }
        });
        if reverse {
            edit = self.redirect(s, i, [e.to, e.from]);
            if edit.is_none() {
                self.note = Some("The reverse relationship already exists.".into());
            }
        }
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
    connect: Option<(&mut Board, usize)>,
) -> bool {
    if !rename && fields.description.is_none() && fields.technology.is_none() {
        ui.label(&old.name);
        return false;
    }
    let mut enter = false;
    let mut focus = std::mem::take(&mut draft.focus_name) && rename;
    egui::Grid::new("architecture_fields")
        .num_columns(2)
        .spacing(vec2(8., ui.spacing().item_spacing.y.min(4.)))
        .show(ui, |ui| {
            for (key, value, enabled) in [
                ("Name", &mut draft.name, rename),
                (
                    if fields.type_field {
                        "Type"
                    } else {
                        "Technology"
                    },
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
                enter |= text_field(ui, value, "", &mut focus, 176., 160);
                ui.end_row();
            }
        });
    let valid = draft.valid(old);
    let changed = draft.changed(old);
    let submit = ui
        .horizontal_wrapped(|ui| {
            let apply = action(ui, p, "Apply", valid && changed);
            if let Some((board, i)) = connect {
                board.connect_button(ui, i.into());
            }
            apply
        })
        .inner;
    if !valid {
        ui.weak("Use plain text or edit in Source.");
    }
    submit || enter && valid && changed
}
