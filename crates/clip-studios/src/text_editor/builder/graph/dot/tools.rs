//! One selection and one set of creation tools for all three views.
use super::*;

const ROUTES: &[Choice] = &[
    ("Spline", "spline"),
    ("Straight", "line"),
    ("Polyline", "polyline"),
    ("Orthogonal", "ortho"),
    ("Curved", "curved"),
];

enum Create {
    Top,
    Inside(usize),
    After(Port),
    Cluster(Option<usize>),
    Route(&'static str),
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
        g.board.editable_ends = match g.board.selected {
            Some(Pick::Link(i)) => self.editable_ends(page.source, i),
            _ => [false; 2],
        };
        let event = g.native_event(ui, view, &page, self.places.len(), |_, key| self.group(key));
        let event = event.or(self.reconnect(g, ui, page.source));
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
            .horizontal_wrapped(|ui| {
                let create = self.creation_controls(g, ui, page.palette);
                if view.matrix {
                    return create;
                }
                ui.separator();
                ui.label("Routes")
                    .on_hover_text("Choose how Graphviz draws connections in Artwork");
                let route = routes(ui, page.palette, self.routing(page.source));
                create.or(route.map(Create::Route))
            })
            .inner?;
        let (kind, parent, after) = match command {
            Create::Top => (self.shape, None, None),
            Create::Inside(i) => (self.shape, Some(i), None),
            Create::After(port) => (self.shape, g.nodes[port.node].parent, Some(port)),
            Create::Cluster(owner) => ("cluster", owner, None),
            Create::Route(route) => {
                view.reset();
                if let Some(Pick::Link(i)) = g.board.selected {
                    view.focus = Some(format!("#link{i}"));
                }
                return Some(self.route(page.source, route));
            }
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

    pub(super) fn routing<'a>(&self, s: &'a str) -> &'a str {
        let graph = &self.scopes[0].graph;
        if !graph.other.contains_key("splines") {
            return "spline";
        }
        let value = graph.read(s, "splines");
        match value.to_ascii_lowercase().as_str() {
            "true" | "yes" | "1" => "spline",
            "false" | "no" | "0" => "line",
            "" | "none" => "Hidden",
            _ => ROUTES
                .iter()
                .find(|(_, key)| key.eq_ignore_ascii_case(value))
                .map_or(value, |(_, key)| *key),
        }
    }

    pub(super) fn route(&self, s: &str, route: &str) -> String {
        let root = &self.scopes[0];
        if let Some(span) = root.graph.other.get("splines") {
            return replace(s, body(s, span), route);
        }
        patches(s, vec![root.append(s, &format!("splines={route};"))])
    }

    fn creation_controls(&mut self, g: &mut Graph, ui: &mut Ui, p: &AppPalette) -> Option<Create> {
        let selected = match g.board.selected {
            Some(Pick::Port(port)) => Some(port),
            _ => None,
        };
        let inside = selected
            .filter(|a| a.node >= self.places.len())
            .map(|a| a.node);
        let node = selected.filter(|a| a.node < self.places.len());
        ui.spacing_mut().item_spacing.x = 6.;
        let button = trigger(ui, p, SHAPES, self.shape, 97.)
            .on_hover_text("Choose a shape for the new node");
        if let Some(shape) = palette::menu(&button, p, SHAPES, self.shape, |_| true) {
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
            Gesture::Reconnect(i, side, to) => {
                (format!("#link{i}"), self.drop_port(s, g, i, side, to))
            }
            Gesture::Move(i, _, target) => (g.nodes[i].id.clone(), self.move_to(s, g, i, target)),
            Gesture::Join(a, b) if b.node >= self.places.len() => (
                g.nodes[a.node].id.clone(),
                self.move_to(s, g, a.node, Some(b.node)),
            ),
            Gesture::Join(a, b) => (format!("#link{}", g.links.len()), self.connect(s, g, a, b)),
        };
        let text = report(g, edit)?;
        if text == s {
            return None;
        }
        view.focus = Some(focus);
        Some(text)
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

    fn link_hint(&self, g: &Graph, ui: &mut Ui, view: &View, i: usize) {
        let statement = &self.statements[self.segments[i].statement];
        let hint = match g.native.handle {
            Some(0) => "Drop on a new source node   ·   Esc cancels",
            Some(_) => "Drop on a new destination node   ·   Esc cancels",
            None if statement.chain.is_empty() => {
                "A set of nodes shares this connection   ·   Edit membership in Source"
            }
            None if statement.chain.len() > 2 && g.board.editable_ends == [false; 2] => {
                "Split chain to change one of these shared ends"
            }
            None if statement.chain.len() > 2 => {
                "Drag an outer circle to reconnect   ·   Split chain to change a shared end"
            }
            None if view.schematic => "Drag a circle to another node or port row   ·   Esc cancels",
            None if g.board.editable_ends == [false; 2] => "Edit cluster ends in Source",
            None => {
                "Drag an end circle to reconnect   ·   Zoom in for short links   ·   Esc cancels"
            }
        };
        ui.small(hint);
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
        } else if g.native.changed.is_some() {
            ui.small("Choose a target port or Whole node   ·   Esc cancels");
        } else if !view.matrix
            && let Some(Pick::Link(i)) = g.board.selected
        {
            self.link_hint(g, ui, view, i);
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

fn caption<'a>(options: &[Choice], current: &'a str) -> &'a str {
    options
        .iter()
        .find(|(_, id)| *id == current)
        .map_or(current, |&(name, _)| name)
}

fn trigger(
    ui: &mut Ui,
    p: &AppPalette,
    options: &[Choice],
    current: &str,
    width: f32,
) -> egui::Response {
    let label = short(caption(options, current), 14);
    ui.add(
        ButtonRole::Secondary
            .button(format!("{label}   ▾"), p)
            .compact()
            .min_size(vec2(width, 30.)),
    )
}

fn routes(ui: &mut Ui, p: &AppPalette, current: &str) -> Option<&'static str> {
    let button = trigger(ui, p, ROUTES, current, 113.);
    let mut picked = None;
    egui::Popup::menu(&button).width(432.).show(|ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(4.);
            for &(name, key) in ROUTES {
                let response = drawing::tile(ui, p, name, key == current, |paint, r, ink| {
                    draw_route(paint, r, key, ink)
                });
                if response.clicked() {
                    if key != current {
                        picked = Some(key);
                    }
                    ui.close();
                }
            }
        });
        ui.weak("Orthogonal can shift labels and ignore named ports.");
    });
    picked
}

fn draw_route(p: &egui::Painter, r: Rect, key: &str, ink: egui::Color32) {
    let a = r.left_bottom();
    let b = r.right_top();
    let stroke = Stroke::new(1.7, ink);
    let through = |x| pos2(x, a.y);
    let end = |x| pos2(x, b.y);
    let mid = r.center().x;
    let shape = match key {
        "ortho" => egui::Shape::line(vec![a, through(mid), end(mid), b], stroke),
        "polyline" => egui::Shape::line(vec![a, through(mid - 7.), end(mid + 7.), b], stroke),
        "line" => egui::Shape::line_segment([a, b], stroke),
        _ => {
            let points = if key == "curved" {
                [a, r.left_top(), r.left_top(), b]
            } else {
                [a, through(mid + 12.), end(mid - 12.), b]
            };
            egui::epaint::CubicBezierShape::from_points_stroke(
                points,
                false,
                egui::Color32::TRANSPARENT,
                stroke,
            )
            .into()
        }
    };
    p.add(shape);
    for pt in [a, b] {
        p.circle_filled(pt, 2.4, ink);
    }
}

pub(super) fn choices(
    ui: &mut Ui,
    salt: &str,
    options: &[Choice],
    current: &str,
    width: f32,
) -> Option<&'static str> {
    let mut chosen = None;
    let label = caption(options, current);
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
