//! One selection and one set of creation tools for all three views.
use super::*;

enum Create {
    Top,
    Inside(usize),
    After(Port),
    Cluster(Option<usize>),
}

impl Editor {
    pub(in super::super) fn surface(
        &mut self,
        g: &mut Graph,
        ui: &mut Ui,
        view: &mut View,
        page: drawing::plane::Page<'_>,
    ) -> Option<String> {
        let mode = g.native_modes(
            ui,
            view,
            &page,
            self.custom_ids,
            g.nodes.len() > self.places.len(),
        );
        let add = self.create(g, ui, view, &page);
        let event = g.native_event(ui, view, &page, self.places.len(), |_, key| self.group(key));
        let edited = event.and_then(|event| self.respond(g, view, page.source, event));
        self.hint(g, ui, view);
        mode.or(add).or(edited)
    }

    fn create(
        &mut self,
        g: &mut Graph,
        ui: &mut Ui,
        view: &mut View,
        page: &drawing::plane::Page<'_>,
    ) -> Option<String> {
        let command = ui
            .horizontal_wrapped(|ui| self.creation_controls(g, ui, page.palette))
            .inner?;
        let (kind, parent, after) = match command {
            Create::Top => (self.shape, None, None),
            Create::Inside(i) => (self.shape, Some(i), None),
            Create::After(port) => (self.shape, g.nodes[port.node].parent, Some(port)),
            Create::Cluster(owner) => ("cluster", owner, None),
        };
        match self.add(g, page.source, kind, parent, after) {
            Ok((id, next)) => {
                view.focus = Some(id);
                Some(next)
            }
            Err(reason) => {
                g.note = Some(reason.into());
                None
            }
        }
    }

    fn creation_controls(&mut self, g: &mut Graph, ui: &mut Ui, p: &AppPalette) -> Option<Create> {
        let shapes = [
            ("Node", ""),
            ("Box", "box"),
            ("Decision", "diamond"),
            ("Ellipse", "ellipse"),
            ("Storage", "cylinder"),
            ("Record", "record"),
        ];
        let selected = match g.board.selected {
            Some(Pick::Port(port)) => Some(port),
            _ => None,
        };
        let inside = selected
            .filter(|a| a.node >= self.places.len())
            .map(|a| a.node);
        let node = selected.filter(|a| a.node < self.places.len());
        ui.spacing_mut().item_spacing.x = 6.;
        if let Some(shape) = choices(ui, "new_shape", &shapes, self.shape, 97.) {
            self.shape = shape;
            g.native.name_focus = true;
        }
        let enter = text_field(
            ui,
            &mut g.name,
            "New name",
            &mut g.native.name_focus,
            144.,
            96,
        );
        let named = !g.name.trim().is_empty();
        let valid = named && self.places.len() < 64;
        let add = action(ui, p, "Add", valid);
        let (title, enabled) = if inside.is_some() {
            ("Add inside", true)
        } else {
            ("Add after", node.is_some())
        };
        let local = ui
            .add_enabled(
                valid && enabled,
                ButtonRole::Secondary.button(title, p).compact(),
            )
            .on_disabled_hover_text("Name a new item and select its predecessor or cluster")
            .on_hover_text("Create inside the selected cluster or link from the selected node")
            .clicked();
        ui.separator();
        let cluster = ui
            .add_enabled(
                named,
                ButtonRole::Secondary
                    .button(
                        if inside.is_some() {
                            "Subcluster"
                        } else {
                            "New cluster"
                        },
                        p,
                    )
                    .compact(),
            )
            .on_disabled_hover_text("Enter a name for the new cluster")
            .on_hover_text("Group nodes inside a new Graphviz cluster")
            .clicked();
        if cluster {
            Some(Create::Cluster(inside))
        } else if local {
            inside
                .map(Create::Inside)
                .or_else(|| node.map(Create::After))
        } else if add || valid && enter {
            Some(Create::Top)
        } else {
            None
        }
    }

    pub(super) fn respond(
        &mut self,
        g: &mut Graph,
        view: &mut View,
        s: &str,
        event: Gesture,
    ) -> Option<String> {
        let (focus, edit) = match event {
            Gesture::Select(pick) => {
                g.focus(pick);
                return None;
            }
            Gesture::Move(i, _, target) => (g.nodes[i].id.clone(), self.move_to(s, g, i, target)),
            Gesture::Join(a, b) if b.node >= self.places.len() => (
                g.nodes[a.node].id.clone(),
                self.move_to(s, g, a.node, Some(b.node)),
            ),
            Gesture::Join(a, b) => (format!("#link{}", g.links.len()), self.connect(s, g, a, b)),
        };
        match edit {
            Ok(text) => {
                view.focus = Some(focus);
                Some(text)
            }
            Err(message) => {
                g.note = Some(message.into());
                None
            }
        }
    }

    fn hover_hint(&self, g: &Graph, ui: &mut Ui, pick: Pick) {
        let text = match pick {
            Pick::Port(port) => {
                let node = g.endpoint(port);
                let hint = if port.node >= self.places.len() {
                    "Select to add members"
                } else if !node.members.is_empty() {
                    "Open Ports to connect individual fields"
                } else {
                    "Drag to connect or double-click to rename"
                };
                format!("{}   ·   {hint}", short(&node.name, 26))
            }
            Pick::Link(i) => {
                let [a, b] = g.links[i]
                    .ports()
                    .map(|port| short(&g.endpoint_title(port), 20));
                let arrow = if g.directed { "→" } else { "—" };
                format!("{a} {arrow} {b}   ·   Select to edit the connection")
            }
        };
        ui.small(text);
    }

    fn hint(&self, g: &Graph, ui: &mut Ui, view: &View) {
        if let Some(note) = &g.note {
            ui.colored_label(ui.visuals().warn_fg_color, note);
        } else if g.board.connect.is_some() {
            ui.small("Choose the other node or port   ·   Esc cancels");
        } else if g.board.moving {
            ui.small(
                "Drag a node into a group or onto blank space   ·   Turn off Assign to connect",
            );
        } else if view.schematic {
            ui.small("Drag between nodes or port rows to connect   ·   Scroll to zoom");
        } else if !view.matrix
            && let Some(item) = g.native.hover
        {
            self.hover_hint(g, ui, item);
        } else if !view.matrix {
            ui.small("Drag to connect   ·   Double-click to rename   ·   Drag space to pan   ·   Scroll to zoom");
        }
    }
}

pub(super) type Choice = (&'static str, &'static str);

pub(super) fn choices(
    ui: &mut Ui,
    salt: &str,
    options: &[Choice],
    current: &str,
    width: f32,
) -> Option<&'static str> {
    let mut chosen = None;
    let label = options
        .iter()
        .find(|(_, id)| *id == current)
        .map_or(current, |&(name, _)| name);
    egui::ComboBox::from_id_salt(salt)
        .selected_text(short(label, 17))
        .width(width)
        .show_ui(ui, |ui| {
            for &(name, id) in options {
                if ui.selectable_label(current == id, name).clicked() && current != id {
                    chosen = Some(id);
                }
            }
        });
    chosen
}
