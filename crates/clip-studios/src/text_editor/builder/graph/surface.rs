//! Editing, picking and the optional adjacency matrix share one graph.
use super::*;
use Format::*;
use canvas::View;
use clip_ui::buttons::{choice, toggle};
use egui::Key;

impl Graph {
    pub(in crate::text_editor::builder) fn surface(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
        reveal: &mut Option<Range<usize>>,
    ) -> Option<String> {
        if let Some(id) = view.focus.take() {
            self.board.reveal = true;
            self.focus(
                self.nodes
                    .iter()
                    .position(|n| n.id == id)
                    .map(|i| Pick::Port(i.into())),
            );
        }
        ui.add_space(6.);
        let mut edit = self.header(ui, p, s, view);
        ui.add_space(4.);
        let height = (ui.available_height() - if view.docked { 32. } else { 148. }).max(116.);
        if view.matrix {
            let link = egui::ScrollArea::both()
                .id_salt("matrix")
                .max_height(height)
                .auto_shrink([false, false])
                .show(ui, |ui| self.matrix(ui, p))
                .inner;
            if let Some((a, b)) = link {
                edit = self.join(s, a, b);
            }
        } else if let Some(event) = self.board.show(ui, view, height, p) {
            edit = self.respond(s, event);
        }
        if let Some(note) = &self.note {
            ui.colored_label(ui.visuals().warn_fg_color, note);
        } else if self.board.moving {
            ui.small("Drag a node to move it · Turn off Move to draw connections");
        } else if !view.matrix {
            ui.small("Drag between nodes to connect · Drag blank space to pan · Scroll to zoom");
        }
        if view.docked {
            return edit;
        }
        self.properties(ui, s, p, view, reveal, ui.available_height())
            .or(edit)
    }
    pub(in crate::text_editor::builder) fn properties(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
        reveal: &mut Option<Range<usize>>,
        height: f32,
    ) -> Option<String> {
        let mut next = None;
        egui::ScrollArea::vertical()
            .id_salt("graph_inspector")
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(5.);
                if let Some(i) = self.selected {
                    ui.strong("Connection");
                    next = self.link_edit(ui, p, s, i, reveal);
                } else if let Some(i) = self.selected_node {
                    next = self.node_edit(ui, p, s, i, reveal);
                    if view.docked {
                        self.neighbors(ui, i);
                    }
                } else {
                    ui.horizontal(|ui| {
                        ui.strong("Outline");
                        ui.small(format!(
                            "{} nodes   ·   {} links",
                            self.nodes.len(),
                            self.links.len()
                        ));
                    });
                    self.outline(ui);
                }
            });
        if next.is_some() {
            view.focus = self.selected_node.map(|i| self.nodes[i].id.clone());
        }
        next
    }
    fn outline(&mut self, ui: &mut Ui) {
        let mut pick = None;
        for (i, n) in self.nodes.iter().enumerate() {
            ui.horizontal(|ui| {
                if ui.selectable_label(false, short(&n.name, 24)).clicked() {
                    pick = Some(Pick::Port(i.into()));
                }
                if !n.id.eq_ignore_ascii_case(&n.name) {
                    ui.weak(short(&n.id, 14));
                }
            });
        }
        if let Some(pick) = pick {
            self.focus(Some(pick));
            self.board.reveal = true;
        }
    }
    fn neighbors(&mut self, ui: &mut Ui, i: usize) {
        ui.separator();
        ui.strong("Connections");
        let mut selected = None;
        for (k, link) in self
            .links
            .iter()
            .enumerate()
            .filter(|(_, e)| e.from == i || e.to == i)
        {
            let (arrow, j) = if link.from == i {
                ("→", link.to)
            } else {
                ("←", link.from)
            };
            let text = format!(
                "{arrow}  {}    {}",
                short(&self.nodes[j].name, 22),
                short(&link.label, 14)
            );
            if ui.selectable_label(false, text).clicked() {
                selected = Some(Pick::Link(k));
            }
        }
        if let Some(pick) = selected {
            self.focus(Some(pick));
            self.board.reveal = true;
        }
    }
    fn header(&mut self, ui: &mut Ui, p: &AppPalette, s: &str, view: &mut View) -> Option<String> {
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            if self.format == Plantuml {
                for kind in ["Person", "System", "Container", "Component"] {
                    choice(ui, &mut self.kind, kind, kind);
                }
            }
            edit = self.create_node(ui, p, s, view);
            if matches!(self.format, Graphviz | D2) {
                ui.separator();
                egui::ComboBox::from_id_salt("graph_direction")
                    .width(112.)
                    .selected_text(format!("Flow   {}", self.flow.name()))
                    .show_ui(ui, |ui| {
                        for flow in Direction::ALL {
                            if ui
                                .selectable_label(self.flow == flow, flow.name())
                                .clicked()
                                && flow != self.flow
                            {
                                edit = self.redirect(s, flow);
                                view.reset();
                            }
                        }
                    });
            }
            if self.format == Tikz {
                toggle(ui, &mut view.moving, "Move")
                    .on_hover_text("Drag a node to change its coordinates");
                self.board.moving = view.moving;
            }
            ui.separator();
            if toggle(ui, &mut view.matrix, "Matrix").changed() {
                self.focus(None);
            }
            if !view.matrix {
                view.controls(ui, p);
            }
        });
        if self.labeled() {
            ui.horizontal_wrapped(|ui| {
                ui.label("New relationship");
                field(ui, &mut self.message, "Label", 155.);
            });
        }
        edit
    }
    fn create_node(
        &mut self,
        ui: &mut Ui,
        p: &AppPalette,
        s: &str,
        view: &mut View,
    ) -> Option<String> {
        field(ui, &mut self.name, "New node", 132.);
        let valid = self.nodes.len() < 64
            && plain(&self.name)
            && (self.format != Nomnoml || !self.nodes.iter().any(|n| n.id == self.name.trim()));
        let alone = action(ui, p, "Add node", valid);
        let after = ui
            .add_enabled(
                valid && self.can_link() && self.selected_node.is_some(),
                ButtonRole::Secondary.button("Add after", p).compact(),
            )
            .on_disabled_hover_text("Select a node and enter a new node name")
            .clicked();
        if !alone && !after {
            return None;
        }
        let (id, draft) = self.add(s, if after { self.selected_node } else { None });
        view.focus = Some(id);
        Some(draft)
    }
    fn labeled(&self) -> bool {
        matches!(self.format, Structurizr | Plantuml)
    }
    fn can_link(&self) -> bool {
        self.links.len() < 256 && (!self.labeled() || plain(&self.message))
    }
    fn add(&self, s: &str, after: Option<usize>) -> (String, String) {
        let name = self.name.trim();
        let id = if self.format == Nomnoml {
            name.to_string()
        } else {
            self.next_id(s)
        };
        let mut text = self.declare(&id, name);
        if let Some(i) = after {
            text.push_str(newline(s));
            text.push_str(&self.relation(&self.nodes[i].id, &id));
        }
        (id, insert(s, self.end, &text))
    }

    fn join(&mut self, s: &str, i: usize, j: usize) -> Option<String> {
        if !self.can_link() {
            self.note = Some("Check the relationship label or the 256-link limit.".into());
            return None;
        }
        if let Some(k) = self.links.iter().position(|e| {
            (e.from == i && e.to == j) || (!self.directed && e.from == j && e.to == i)
        }) {
            self.focus(Some(Pick::Link(k)));
            self.note = Some("This connection already exists.".into());
            return None;
        }
        Some(self.connect(s, i, j))
    }
    fn respond(&mut self, s: &str, event: Gesture) -> Option<String> {
        match event {
            Gesture::Select(pick) => {
                self.focus(pick);
                None
            }
            Gesture::Join(a, b) => self.join(s, a.node, b.node),
            Gesture::Move(i, delta) => {
                let edit = self.move_node(s, i, delta);
                if edit.is_none() {
                    self.note = Some("Move requires explicit numeric coordinates.".into());
                }
                edit
            }
        }
    }

    fn focus(&mut self, pick: Option<Pick>) {
        self.note = None;
        self.selected = None;
        self.selected_node = None;
        self.board.selected = pick;
        self.board.cancel();
        match pick {
            Some(Pick::Port(port)) => {
                self.selected_node = Some(port.node);
                self.rename = self.nodes[port.node].name.clone();
            }
            Some(Pick::Link(i)) => self.select(i),
            None => {}
        }
    }
    fn node_edit(
        &mut self,
        ui: &mut Ui,
        p: &AppPalette,
        s: &str,
        i: usize,
        reveal: &mut Option<Range<usize>>,
    ) -> Option<String> {
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            let n = &self.nodes[i];
            ui.strong("Node");
            ui.monospace(short(&n.id, 16));
            if n.span.is_some() || matches!(self.format, Graphviz | Blockdiag | Actdiag | D2) {
                if commit_label(ui, p, &mut self.rename, &n.name) {
                    edit = self.label(s, i, &self.rename);
                }
            }
            let selected = self.board.connect.is_some();
            if ui
                .selectable_label(
                    selected,
                    if selected {
                        "Choose target…"
                    } else {
                        "Connect…"
                    },
                )
                .clicked()
            {
                self.board.connect = (!selected).then_some(i.into());
            }
            let span = n.line.clone().or_else(|| {
                self.links
                    .iter()
                    .find(|e| e.from == i || e.to == i)
                    .map(|e| e.range.clone())
            });
            if let Some(range) = span {
                show_source(ui, p, s, range, reveal);
            }
        });
        ui.horizontal_wrapped(|ui| {
            for &(label, value) in self.shapes() {
                if ui
                    .add(ButtonRole::Secondary.button(label, p).compact())
                    .clicked()
                {
                    edit = self.reshape(s, i, value);
                }
            }
            if let Some(range) = self.nodes[i]
                .line
                .clone()
                .filter(|r| self.removable(s, i, r))
                && ui
                    .add(ButtonRole::Destructive.button("Remove node", p).compact())
                    .clicked()
            {
                edit = Some(replace(s, range, ""));
            }
        });
        if !self.shapes().is_empty() {
            let props = self.nodes[i].effective();
            let current = props
                .fill
                .as_ref()
                .map_or("", |r| s[r.clone()].trim_matches('"'));
            if let Some(color) = clip_ui::ui_ext::swatches(ui, current, super::super::super::FILLS)
            {
                edit = self.fill(s, i, &color);
            }
        }
        edit
    }
    fn removable(&self, s: &str, i: usize, r: &Range<usize>) -> bool {
        if !matches!(
            self.format,
            Graphviz | Blockdiag | Actdiag | D2 | Lini | Nomnoml | Tikz
        ) {
            return false;
        }
        let id = &self.nodes[i].id;
        !s[..r.start].contains(id)
            && !s[r.end..].contains(id)
            && !s[r.clone()].contains("->")
            && !self.links.iter().any(|e| e.from == i || e.to == i)
    }
    fn link_edit(
        &mut self,
        ui: &mut Ui,
        p: &AppPalette,
        s: &str,
        i: usize,
        reveal: &mut Option<Range<usize>>,
    ) -> Option<String> {
        let e = &self.links[i];
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            let arrow = if self.directed { "→" } else { "—" };
            ui.strong(format!(
                "{} {arrow} {}",
                short(&self.nodes[e.from].name, 18),
                short(&self.nodes[e.to].name, 18)
            ));
            show_source(ui, p, s, e.range.clone(), reveal);
        });
        let Some(line) = e.line.clone() else {
            ui.small("Part of a chain. Open the source line to edit it as a group.");
            return None;
        };
        ui.horizontal_wrapped(|ui| {
            if (e.span.is_some() || e.props.append.is_some() || self.format == D2)
                && commit_label(ui, p, &mut self.rename, &e.label)
            {
                edit = e.props.set_label(s, &self.rename).or_else(|| {
                    if let Some(r) = &e.span {
                        Some(replace(s, r.clone(), &self.rename))
                    } else if self.format == D2 {
                        let at = line.start + s[line.clone()].trim_end().len();
                        Some(replace(s, at..at, &format!(": \"{}\"", self.rename)))
                    } else {
                        None
                    }
                });
            }
            if e.props.append.is_some()
                && ui.selectable_label(e.props.dashed(s), "Dashed").clicked()
            {
                edit = e.props.toggle_dash(s);
            }
            if ui
                .add(ButtonRole::Destructive.button("Remove link", p).compact())
                .clicked()
            {
                edit = Some(replace(s, line, ""));
            }
        });
        edit
    }
}

fn commit_label(ui: &mut Ui, p: &AppPalette, value: &mut String, current: &str) -> bool {
    let response = ui.add(
        egui::TextEdit::singleline(value)
            .desired_width(138.)
            .hint_text("Label")
            .char_limit(100),
    );
    let valid = plain(value) && value != current;
    action(ui, p, "Apply", valid)
        || valid && response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
}

fn show_source(
    ui: &mut Ui,
    p: &AppPalette,
    s: &str,
    r: Range<usize>,
    reveal: &mut Option<Range<usize>>,
) {
    let line = 1 + s[..r.start].bytes().filter(|&b| b == b'\n').count();
    if ui
        .add(
            ButtonRole::Secondary
                .button(format!("Line {line}"), p)
                .compact(),
        )
        .on_hover_text("Select this statement in Source")
        .clicked()
    {
        *reveal = Some(r);
    }
}
