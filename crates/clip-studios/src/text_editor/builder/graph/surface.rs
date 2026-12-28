//! Editing, picking and the optional adjacency matrix share one graph.
use super::*;
use crate::text_editor::{FILLS, PAINTS};
use Format::*;
use canvas::View;
use clip_ui::buttons::toggle;
use egui::Key;

impl Graph {
    pub(in crate::text_editor::builder) fn cancel(&mut self) {
        self.board.cancel();
        if let Some(editor) = self.dot.as_mut() {
            editor.cancel();
        }
        self.lanes.drag = None;
        if let Some(scene) = &mut self.scene {
            scene.input.cancel();
        }
        if let Some(pic) = &mut self.picture {
            pic.input.cancel();
        }
    }

    pub(in crate::text_editor::builder) fn surface(
        &mut self,
        ui: &mut Ui,
        view: &mut View,
        page: drawing::plane::Page<'_>,
    ) -> Option<String> {
        if let Some(mut editor) = self.dot.take() {
            let edit = editor.surface(self, ui, view, page);
            self.dot = Some(editor);
            return edit;
        }
        if let Some(scene) = &mut self.scene {
            return scene.show(ui, view, page, &mut self.board);
        }
        if let Some(pic) = &mut self.picture {
            let active = !view.schematic && !view.matrix;
            if pic.modes(ui, page.source, page.palette, view, self.board.selected) {
                if active {
                    let selected = pic.pick();
                    self.focus(selected);
                }
                return None;
            }
            if active {
                let edit = pic.show(ui, view, page);
                self.board.selected = pic.pick();
                return edit;
            }
        }
        self.board_surface(ui, page.source, page.palette, view)
    }

    fn board_surface(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
    ) -> Option<String> {
        let requested = view
            .focus
            .take()
            .and_then(|id| self.lookup(&id))
            .or_else(|| self.board.take_field_focus(view));
        if requested.is_some() {
            self.board.reveal = true;
            self.focus(requested);
        }
        ui.add_space(6.);
        let mut edit = self.header(ui, p, s, view);
        ui.add_space(4.);
        let height = drawing::height(ui, view);
        if let Some(event) = self.board.graph(ui, view, height, p) {
            edit = self.event(s, event, view);
        }
        if let Some(note) = &self.note {
            ui.colored_label(ui.visuals().warn_fg_color, note);
        } else if self.d2.omitted > 0 {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!(
                    "{} shown only in Source or Rendered",
                    units(self.d2.omitted, "statement")
                ),
            );
        } else if self.regions.is_some() && self.board.moving {
            ui.small("Drag a node into a group or lane · Turn off Assign to draw connections");
        } else if self.board.moving {
            ui.small("Drag a node to move it · Turn off Move to draw connections");
        } else if !view.matrix {
            ui.small("Drag between nodes to connect · Drag blank space to pan · Scroll to zoom");
        }
        edit
    }
    pub(in crate::text_editor::builder) fn properties(
        &mut self,
        ui: &mut Ui,
        mut panel: drawing::Inspector<'_>,
    ) -> Option<String> {
        if let Some(mut editor) = self.dot.take() {
            let edit = editor.properties(self, ui, panel);
            self.dot = Some(editor);
            return edit;
        }
        if let Some(scene) = &mut self.scene {
            return scene.properties(ui, &mut panel);
        }
        if let Some(pic) = &mut self.picture
            && !panel.view.schematic
            && !panel.view.matrix
        {
            return pic.properties(ui, panel);
        }
        self.board_properties(ui, panel)
    }

    fn board_properties(&mut self, ui: &mut Ui, panel: drawing::Inspector<'_>) -> Option<String> {
        if let Some(i) = self.regions.as_ref().and_then(|m| m.active) {
            return self.area_edit(ui, i, panel);
        }
        let drawing::Inspector {
            source: s,
            palette: p,
            view,
            reveal,
        } = panel;
        let mut next = None;
        if let Some(i) = self.selected {
            ui.strong("Connection");
            return self.link_edit(ui, p, s, i, view, reveal);
        } else if let Some(Pick::Port(port)) = self.board.selected
            && port.row.is_some()
        {
            next = self.member_panel(ui, p, s, port, reveal);
            if next.is_some() {
                view.field_focus = Some(port);
            }
            if view.docked {
                self.neighbors(ui, port);
            }
            return next;
        } else if let Some(i) = self.selected_node {
            next = self.node_edit(ui, p, s, i, reveal);
            if self.nodes[i].table(s) {
                next = self.member_form(ui, p, s, i, view).or(next);
            }
            if view.docked {
                self.neighbors(ui, i.into());
            }
            if next.is_some() && view.field_focus.is_none() {
                view.focus = Some(self.nodes[i].id.clone());
            }
        } else {
            outline_heading(ui, "node", self.nodes.len(), self.links.len());
            self.outline(ui);
        }
        next
    }
    fn outline(&mut self, ui: &mut Ui) {
        if let Some(m) = &self.regions {
            if let Some(pick) = m.outline(ui, &self.nodes) {
                self.focus(Some(pick));
                self.board.reveal = true;
            }
            return;
        }
        let mut pick = None;
        for (i, n) in self.nodes.iter().enumerate() {
            ui.horizontal(|ui| {
                let depth = std::iter::successors(n.parent, |&k| self.nodes[k].parent).count();
                if depth > 0 {
                    ui.add_space(12. * depth.min(5) as f32);
                }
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
    pub(super) fn neighbors(&mut self, ui: &mut Ui, port: Port) {
        let matches = |p: Port| p.node == port.node && (port.row.is_none() || p.row == port.row);
        let mut selected = None;
        let mut first = true;
        for (k, link) in self.links.iter().enumerate() {
            let [a, b] = link.ports();
            let (arrow, other) = if matches(a) {
                ("→", b)
            } else if matches(b) {
                ("←", a)
            } else {
                continue;
            };
            let arrow = if self.directed { arrow } else { "—" };
            if first {
                ui.separator();
                ui.strong("Connections");
                first = false;
            }
            let text = format!(
                "{arrow}  {}    {}",
                short(&self.endpoint_title(other), 22),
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
            if self.regions.is_some() {
                ui.spacing_mut().item_spacing.x = 5.;
            }
            edit = self.create_node(ui, p, s, view);
            if let Some(m) = &self.regions {
                edit = m.header(ui, p, s, self, view).or(edit.take());
                self.board.moving = view.moving && !view.matrix;
            }
            if self.format == Blockdiag {
                let (label, next) = if self.flow == Direction::Right {
                    ("→ Right", Direction::Down)
                } else {
                    ("↓ Down", Direction::Right)
                };
                if ui
                    .add(ButtonRole::Secondary.button(label, p).compact())
                    .on_hover_text("Switch flow direction")
                    .clicked()
                {
                    edit = self.redirect(s, next);
                    view.reset();
                }
            }
            if self.format == D2 {
                edit = self.flow_controls(ui, s, view).or(edit.take());
            }
            if self.format == Tikz {
                toggle(ui, &mut view.moving, "Move")
                    .on_hover_text("Drag a node to change its coordinates");
                self.board.moving = view.moving;
            }
            if self.format != D2 {
                self.view_controls(ui, p, view);
            }
        });
        if self.format == D2 {
            ui.horizontal_wrapped(|ui| {
                self.d2.header(ui, &mut self.message);
                self.view_controls(ui, p, view);
            });
        }
        edit
    }
    pub(super) fn flow_controls(&self, ui: &mut Ui, s: &str, view: &mut View) -> Option<String> {
        let mut edit = None;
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
        edit
    }
    fn view_controls(&mut self, ui: &mut Ui, p: &AppPalette, view: &mut View) {
        ui.separator();
        if self.format != Tikz && toggle(ui, &mut view.matrix, "Matrix").changed() {
            self.focus(None);
        }
        if !view.matrix {
            view.controls(ui, p);
        }
    }
    fn create_node(
        &mut self,
        ui: &mut Ui,
        p: &AppPalette,
        s: &str,
        view: &mut View,
    ) -> Option<String> {
        let (hint, width) = match self.format {
            Blockdiag | Actdiag => ("Name", 110.),
            _ => ("New node", 132.),
        };
        field(ui, &mut self.name, hint, width);
        let valid = self.nodes.len() < 64 && plain(&self.name);
        let alone = action(ui, p, "Add node", valid);
        let after = ui
            .add_enabled(
                valid && self.can_link() && self.selected_node.is_some(),
                ButtonRole::Secondary.button("Add after", p).compact(),
            )
            .on_disabled_hover_text("Select a node and enter a new node name")
            .clicked();
        if self.format == D2
            && ui
                .add_enabled(
                    valid && self.selected_node.is_some_and(|i| !self.nodes[i].table(s)),
                    ButtonRole::Secondary.button("Add inside", p).compact(),
                )
                .on_disabled_hover_text("Select a parent and enter the new child's name")
                .clicked()
            && let Some(i) = self.selected_node
        {
            let (id, draft) = self.add_inside(s, i);
            view.focus = Some(id);
            return Some(draft);
        }
        if !alone && !after {
            return None;
        }
        let (id, draft) = self.add(s, if after { self.selected_node } else { None });
        view.focus = Some(id);
        Some(draft)
    }
    fn can_link(&self) -> bool {
        self.links.len() < 256
            && (self.format != D2 || self.message.is_empty() || plain(&self.message))
    }
    fn add(&self, s: &str, after: Option<usize>) -> (String, String) {
        let name = self.name.trim();
        let key = self.next_id(s);
        let id = match after.and_then(|i| self.nodes[i].parent) {
            Some(i) => format!("{}.{key}", self.nodes[i].id),
            None => key,
        };
        if let Some(m) = &self.regions {
            let draft = self.add_member(s, m, &id, after);
            return (id, draft);
        }
        let mut text = self.declare(&id, name);
        if let Some(i) = after {
            text.push_str(newline(s));
            text.push_str(&self.relation(&self.nodes[i].id, &id));
        }
        (id, insert(s, self.end, &text))
    }

    fn join(&mut self, s: &str, i: Port, j: Port) -> Option<String> {
        if !self.can_link() {
            self.note = Some("Check the link label and the 256-link limit.".into());
            return None;
        }
        let (src, dst) = self.d2.arrow.endpoints(i, j);
        if let Some(k) = self.links.iter().position(|e| {
            let [a, b] = e.ports();
            ((a == src && b == dst) || (!self.directed && a == dst && b == src))
                && (self.format != D2 || self.message.trim() == e.label)
        }) {
            self.focus(Some(Pick::Link(k)));
            self.note = Some("This connection already exists.".into());
            return None;
        }
        Some(self.connect(s, i, j))
    }
    fn event(&mut self, s: &str, event: Gesture, view: &mut View) -> Option<String> {
        let n = self.nodes.len();
        let drop = match event {
            Gesture::Join(a, b) if b.node >= n => Some((a.node, b.node)),
            Gesture::Move(i, _, target) if self.regions.is_some() => Some((i, target?)),
            _ => None,
        };
        if let Some((i, header)) = drop {
            let text = self.assign(s, i, Some(header.checked_sub(n)?))?;
            view.focus = Some(self.nodes[i].id.clone());
            return Some(text);
        }
        let joining = matches!(event, Gesture::Join(..));
        let edit = self.respond(s, event)?;
        if joining {
            view.focus = Some(format!("#link{}", self.links.len()));
        }
        Some(edit)
    }
    fn respond(&mut self, s: &str, event: Gesture) -> Option<String> {
        match event {
            Gesture::Select(pick) => {
                self.focus(pick);
                None
            }
            Gesture::Join(a, b) => self.join(s, a, b),
            Gesture::Move(i, delta, _) => {
                let edit = self.move_node(s, i, delta);
                if edit.is_none() {
                    self.note = Some("Move requires explicit numeric coordinates.".into());
                }
                edit
            }
        }
    }

    pub(super) fn lookup(&self, id: &str) -> Option<Pick> {
        id.strip_prefix("#link")
            .and_then(|s| s.parse().ok())
            .filter(|&i| i < self.links.len())
            .map(Pick::Link)
            .or_else(|| self.regions.as_ref()?.lookup(id))
            .or_else(|| self.nodes.iter().position(|n| n.id == id).map(Pick::from))
    }

    pub(super) fn focus(&mut self, pick: Option<Pick>) {
        if let Some(m) = &mut self.regions {
            m.active = None;
        }
        self.note = None;
        self.selected = None;
        self.selected_node = None;
        self.board.selected = pick;
        self.board.cancel();
        match pick {
            Some(Pick::Port(port)) => {
                if let Some(title) = self.regions.as_mut().and_then(|m| m.focus(port)) {
                    self.rename = title;
                    return;
                }
                self.selected_node = Some(port.node);
                let node = self.endpoint(port);
                self.rename = if port.row.is_some() && node.span.is_none() {
                    String::new()
                } else {
                    node.name.clone()
                };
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
            if !n.fixed_label
                && (n.span.is_some() || matches!(self.format, Graphviz | Blockdiag | Actdiag | D2))
                && commit_label(ui, p, &mut self.rename, &n.name)
            {
                edit = self.label(s, i, &self.rename);
            }
            self.board.connect_button(ui, i.into());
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
            if let Some(value) = self.shape_picker(ui, s, i) {
                edit = self.reshape(s, i, value);
            }
            if let Some(range) = self.removable(s, i)
                && ui
                    .add(ButtonRole::Destructive.button("Remove node", p).compact())
                    .clicked()
            {
                edit = Some(replace(s, range, ""));
            }
        });
        if let Some(choice) = self.regions.as_ref().and_then(|m| m.assignment(ui, i)) {
            return self.assign(s, i, choice);
        }
        self.node_colors(ui, s, i).or(edit)
    }
    fn node_colors(&self, ui: &mut Ui, s: &str, i: usize) -> Option<String> {
        if self.shapes().is_empty() {
            return None;
        }
        let props = self.nodes[i].effective();
        if let Some(color) = paint_picker(ui, "Fill", Properties::text(s, &props.fill), FILLS) {
            return self.fill(s, i, &color);
        }
        if matches!(self.format, Graphviz | D2 | Blockdiag | Actdiag)
            && let Some(color) = props.stroke_picker(ui, s, "Border")
        {
            return Some(self.border(s, i, &color));
        }
        None
    }
    fn removable(&self, s: &str, i: usize) -> Option<Range<usize>> {
        if self.links.iter().any(|e| e.from == i || e.to == i) {
            return None;
        }
        if self.format == D2 {
            return self.d2_removal(s, i);
        }
        let node = &self.nodes[i];
        let r = node.line.as_ref()?;
        (matches!(self.format, Graphviz | Blockdiag | Actdiag | Lini | Tikz)
            && unreferenced(s, &node.id, r)
            && !s[r.clone()].contains("->"))
        .then(|| r.clone())
    }
    fn link_heading(
        &self,
        ui: &mut Ui,
        p: &AppPalette,
        s: &str,
        e: &Link,
        reveal: &mut Option<Range<usize>>,
    ) {
        ui.horizontal_wrapped(|ui| {
            let arrow = match e.operator.as_ref().map(|r| &s[r.clone()]) {
                Some("<->") => "↔",
                Some("--") => "—",
                _ if self.directed => "→",
                _ => "—",
            };
            ui.strong(format!(
                "{} {arrow} {}",
                short(&self.endpoint_title(e.ports()[0]), 22),
                short(&self.endpoint_title(e.ports()[1]), 22)
            ));
            show_source(ui, p, s, e.range.clone(), reveal);
        });
    }
    fn link_edit(
        &mut self,
        ui: &mut Ui,
        p: &AppPalette,
        s: &str,
        i: usize,
        view: &mut View,
        reveal: &mut Option<Range<usize>>,
    ) -> Option<String> {
        let e = &self.links[i];
        self.link_heading(ui, p, s, e, reveal);
        let mut edit = None;
        if self.format == D2 {
            return self.d2_edge(ui, p, s, i, view);
        }
        let mut removed = false;
        if e.line.is_none() {
            if e.props.append.is_none() {
                ui.small("Open the source line to edit this group.");
                return None;
            }
            ui.small("Label and style apply to every link in this chain.");
        }
        ui.horizontal_wrapped(|ui| {
            if (e.span.is_some() || e.props.append.is_some())
                && commit_label(ui, p, &mut self.rename, &e.label)
            {
                edit = e
                    .props
                    .set_label(s, &self.rename)
                    .or_else(|| e.span.clone().map(|r| replace(s, r, &self.rename)));
            }
            if e.props.append.is_some()
                && ui.selectable_label(e.props.dashed(s), "Dashed").clicked()
            {
                edit = e.props.toggle_dash(s);
            }
            if let Some(line) = &e.line
                && ui
                    .add(ButtonRole::Destructive.button("Remove link", p).compact())
                    .clicked()
            {
                edit = Some(replace(s, line.clone(), ""));
                removed = true;
            }
        });
        if removed {
            return edit;
        }
        edit = e.style_controls(ui, self.format, s).or(edit);
        if edit.is_some() {
            view.focus = Some(format!("#link{i}"));
        }
        edit
    }
}

pub(super) use drawing::paint_picker;

impl Properties {
    pub(super) fn stroke_picker(&self, ui: &mut Ui, s: &str, label: &str) -> Option<String> {
        paint_picker(ui, label, Self::text(s, &self.stroke), &PAINTS[..7])
    }
}

pub(super) fn unreferenced(s: &str, id: &str, r: &Range<usize>) -> bool {
    !s[..r.start].contains(id) && !s[r.end..].contains(id)
}

pub(super) fn commit_label(ui: &mut Ui, p: &AppPalette, value: &mut String, current: &str) -> bool {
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

impl Link {
    fn style_controls(&self, ui: &mut Ui, format: Format, s: &str) -> Option<String> {
        if !matches!(format, Graphviz | Blockdiag | Actdiag) {
            return None;
        }
        if format != Graphviz
            && let Some(r) = &self.operator
            && let Some(edit) = block::choose(ui, format, s, r.clone())
        {
            return Some(edit);
        }
        self.props
            .stroke_picker(ui, s, "Line")
            .and_then(|c| self.props.set_stroke(s, &c))
    }

    pub(super) fn ports(&self) -> [Port; 2] {
        [
            Port {
                node: self.from,
                row: self.rows[0],
            },
            Port {
                node: self.to,
                row: self.rows[1],
            },
        ]
    }
}

impl Graph {
    pub(super) fn endpoint_title(&self, port: Port) -> String {
        let node = &self.nodes[port.node];
        match port.row {
            Some(i) => format!("{}.{}", node.name, node.members[i].key),
            None => node.name.clone(),
        }
    }

    pub(super) fn shape_picker(&self, ui: &mut Ui, s: &str, i: usize) -> Option<&'static str> {
        let choices = self.shapes();
        if choices.is_empty() {
            return None;
        }
        let node = &self.nodes[i];
        let current = Properties::text(s, &node.effective().shape);
        let label = choices.iter().find(|a| a.1 == current).map_or_else(
            || {
                if current.is_empty() {
                    "Default"
                } else {
                    current
                }
            },
            |a| a.0,
        );
        let mut picked = None;
        let group = self.nodes.iter().any(|n| n.parent == Some(i));
        egui::ComboBox::from_id_salt("graph_node_shape")
            .width(132.)
            .selected_text(format!("Shape   {}", short(label, 12)))
            .show_ui(ui, |ui| {
                for &(text, key) in choices {
                    let tabular = matches!(key, "sql_table" | "class");
                    let available = if tabular {
                        !group
                    } else {
                        node.members.is_empty()
                    };
                    ui.add_enabled_ui(available, |ui| {
                        if ui.selectable_label(current == key, text).clicked() && key != current {
                            picked = Some(key);
                        }
                    })
                    .response
                    .on_disabled_hover_text("Changing this shape would reinterpret its children.");
                }
            });
        picked
    }
}
