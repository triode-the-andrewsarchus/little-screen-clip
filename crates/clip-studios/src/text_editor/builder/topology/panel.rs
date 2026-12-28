use super::*;
use clip_ui::buttons::{
    ButtonRole::{Destructive, Secondary},
    choice, selection_button,
};

impl Surface for Topology {
    fn owns_escape(&self) -> bool {
        self.armed.is_some()
    }
    fn cancel(&mut self) {
        self.drag = None;
        self.armed = None;
        self.note = None;
    }
    fn rendered(&mut self, geometry: Option<&clip_ui::vectors::svg::Geometry>) {
        if let Some(image) = geometry {
            self.output
                .get_or_insert_with(|| check::OutputCheck::inspect(&self.net, image));
        }
    }
    fn selected(&self) -> Option<Pick> {
        self.selection.as_ref().map(|s| match s {
            Selection::Node(i, _) => Pick::from(*i),
            Selection::Link(i, _) => Pick::Link(*i),
        })
    }
    fn show(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, view: &mut View) -> Option<String> {
        self.restore(view);
        let edit = self.toolbar(ui, s, p, view);
        self.workspace(ui, s, p, view).or(edit)
    }
    fn properties(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        let wide = ui.available_width() >= 830.;
        let mut jump = None;
        let mut inspect = |ui: &mut Ui| match self.selection.as_mut() {
            Some(Selection::Node(i, part)) => {
                if !wide {
                    // Leave room for connected-service shortcuts below a text badge.
                    ui.spacing_mut().item_spacing.y = 3.;
                }
                let edit = self
                    .net
                    .node_panel(ui, panel, *i, part, &mut self.focus_label);
                ui.end_row();
                jump = self.net.related(ui, *i);
                edit
            }
            Some(Selection::Link(i, link)) => {
                self.net
                    .link_panel(ui, panel, *i, link, &mut self.focus_label)
            }
            None => {
                ui.strong("Service topology");
                ui.label("Add a service with the icons above the canvas. Select a group to build inside it.");
                ui.label("Drag between ports to connect. Select a link to change arrows or add a junction.");
                ui.separator();
                for (i, n) in self.net.nodes.iter().enumerate() {
                    if ui
                        .selectable_label(
                            false,
                            format!(
                                "{}   ·   {}",
                                n.part.kind.title(),
                                short(n.part.caption(), 24)
                            ),
                        )
                        .clicked()
                    {
                        jump = Some(i.into());
                    }
                }
                None
            }
        };
        let edit = if wide {
            ui.horizontal_wrapped(inspect).inner
        } else {
            inspect(ui)
        };
        if let Some(target) = jump {
            self.select(Some(target));
            self.reveal = true;
        }
        edit
    }
}

impl Topology {
    fn toolbar(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, view: &mut View) -> Option<String> {
        ui.add_space(5.);
        let parent = self.container();
        let context = parent.map_or_else(
            || "diagram".into(),
            |i| short(self.net.nodes[i].part.caption(), 16),
        );
        let mut new = None;
        let edit = ui
            .horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                let edit = self.title.show(ui, s, p, 18);
                ui.separator();
                ui.add_enabled_ui(self.net.nodes.len() < MAX_PARTS, |ui| {
                    ui.small("+ Service");
                    if let Some(icon) = icons(ui, p, None, &format!("Add to {context}")) {
                        new = Some((Kind::Service, icon));
                    }
                    for (kind, icon) in [(Kind::Group, "cloud"), (Kind::Junction, "")] {
                        if ui
                            .add(Secondary.button(format!("+ {}", kind.title()), p).compact())
                            .on_hover_text(format!("Add to {context}"))
                            .clicked()
                        {
                            new = Some((kind, icon));
                        }
                    }
                });
                ui.separator();
                view.controls(ui, p);
                edit
            })
            .inner;
        ui.add_space(5.);
        let Some((kind, icon)) = new else { return edit };
        let part = self.net.fresh(kind, icon, parent);
        let from = self.armed.filter(|_| kind != Kind::Group);
        view.focus = Some(part.id.clone());
        Some(self.net.add(s, &part, from))
    }
}

fn icons(ui: &mut Ui, p: &AppPalette, current: Option<&Badge>, hint: &str) -> Option<&'static str> {
    let mut selected = None;
    for (index, name) in ICONS.into_iter().enumerate() {
        let on = current.is_some_and(|b| !b.text && b.name == name);
        let response = ui
            .add(selection_button(None, "", on, p).min_size(vec2(32., 27.)))
            .on_hover_text(format!("{name}  ·  {hint}"));
        let color = if on {
            let accent = clip_ui::ui_appearance::WorkbenchColors::from_palette(p).accent;
            clip_ui::ui_ext::contrast_text_c32(accent, None, p)
        } else {
            clip_ui::ui_ext::trace_ink(ui.visuals().panel_fill, drawing::series(p, index))
        };
        paint::icon(ui.painter(), response.rect.center(), 21., name, color);
        if response.clicked() {
            selected = Some(name);
        }
    }
    selected
}

fn input(ui: &mut Ui, name: &str, value: &mut String, hint: &str, focus: &mut bool) -> bool {
    let limit = if ui.layout().is_horizontal() {
        164.
    } else {
        252.
    };
    ui.horizontal(|ui| {
        ui.add_sized([54., 25.], egui::Label::new(name));
        text_field(ui, value, hint, focus, ui.available_width().min(limit), 128)
    })
    .inner
}

impl Network {
    fn owner_picker(&self, ui: &mut Ui, i: usize, part: &mut Part) {
        let group = part.parent.map_or_else(
            || "No group".into(),
            |p| short(self.nodes[p].part.caption(), 22),
        );
        ui.horizontal(|ui| {
            ui.add_sized([54., 25.], egui::Label::new("Inside"));
            egui::ComboBox::from_id_salt("topology_group")
                .width(182.)
                .selected_text(group)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut part.parent, None, "No group");
                    for (j, node) in self.nodes.iter().enumerate() {
                        if node.part.kind == Kind::Group && !self.inside(Some(j), i) {
                            ui.selectable_value(
                                &mut part.parent,
                                Some(j),
                                format!(
                                    "{}  ·  {}",
                                    short(node.part.caption(), 18),
                                    short(&node.part.id, 15)
                                ),
                            );
                        }
                    }
                });
        });
    }

    fn node_panel(
        &self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        i: usize,
        part: &mut Part,
        focus: &mut bool,
    ) -> Option<String> {
        let node = &self.nodes[i];
        let p = panel.palette;
        ui.horizontal_wrapped(|ui| {
            ui.strong(part.kind.title());
            ui.weak(short(&node.part.id, 18));
            panel.line(ui, node.decl.statement.line.clone());
        });
        let mut enter = false;
        if part.kind != Kind::Junction {
            enter = input(ui, "Label", &mut part.title, "Optional display name", focus);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                ui.add_sized([54., 25.], egui::Label::new("Icon"));
                if let Some(name) = icons(ui, p, Some(&part.badge), "Change icon") {
                    part.badge = Badge {
                        name: name.into(),
                        text: false,
                    };
                }
                choice(ui, &mut part.badge, Badge::default(), "None");
                if part.kind == Kind::Service
                    && ui
                        .add(selection_button(None, "Aa", part.badge.text, p))
                        .on_hover_text("Use a short text badge")
                        .clicked()
                    && !part.badge.text
                {
                    part.badge = Badge {
                        name: part.id.chars().take(3).collect::<String>().to_uppercase(),
                        text: true,
                    };
                }
            });
            ui.end_row();
            if part.badge.text {
                enter |= input(
                    ui,
                    "Badge",
                    &mut part.badge.name,
                    "Up to 8 characters",
                    focus,
                );
            }
        }
        enter |= input(ui, "ID", &mut part.id, "Unique identifier", focus);
        self.owner_picker(ui, i, part);
        let problem = self.part_problem(i, part);
        if let Some(message) = problem {
            ui.colored_label(ui.visuals().warn_fg_color, message);
        }
        ui.horizontal_wrapped(|ui| {
            let dirty = *part != node.part;
            let valid = dirty && problem.is_none();
            if action(ui, p, "Apply", valid) || enter && valid {
                panel.view.focus = Some(part.id.clone());
                return Some(self.change_part(panel.source, i, part));
            }
            if ui
                .add_enabled(dirty, Secondary.button("Reset", p).compact())
                .clicked()
            {
                *part = node.part.clone();
            }
            if ui
                .add_enabled(
                    node.refs.is_empty(),
                    Destructive.button("Delete", p).compact(),
                )
                .on_disabled_hover_text(
                    "Remove links, group members and alignment references first.",
                )
                .clicked()
            {
                return self.remove(panel.source, i.into());
            }
            None
        })
        .inner
    }

    fn related(&self, ui: &mut Ui, i: usize) -> Option<Pick> {
        let mut jump = None;
        ui.separator();
        if self.nodes[i].part.kind == Kind::Group {
            ui.small("Members");
            for (j, node) in self
                .nodes
                .iter()
                .enumerate()
                .filter(|(_, n)| n.part.parent == Some(i))
            {
                if ui
                    .selectable_label(false, short(node.part.caption(), 28))
                    .clicked()
                {
                    jump = Some(j.into());
                }
            }
        } else {
            let node = &self.nodes[i];
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                ui.small(units(node.sockets.iter().flatten().count(), "link"));
                for (side, links) in SIDES.iter().zip(&node.sockets) {
                    for &index in links {
                        let c = &self.links[index].connection;
                        let other = c.ends[usize::from(c.ends[0].node == i)];
                        let to = &self.nodes[other.node].part;
                        let label = format!("{} · {}", side.code(), short(to.caption(), 10));
                        if ui
                            .selectable_label(false, label)
                            .on_hover_text(format!("{} · {}  {}", side.name(), to.id, c.title))
                            .clicked()
                        {
                            jump = Some(Pick::Link(index));
                        }
                    }
                }
            });
        }
        jump
    }

    fn endpoint(&self, ui: &mut Ui, i: usize, c: &mut Connection, k: usize) {
        let pin = &mut c.ends[k];
        let old = pin.node;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            ui.add_sized([34., 25.], egui::Label::new(["From", "To"][k]));
            egui::ComboBox::from_id_salt(("endpoint", k))
                .width(104.)
                .selected_text(short(&self.nodes[pin.node].part.id, 11))
                .show_ui(ui, |ui| {
                    for (j, node) in self
                        .nodes
                        .iter()
                        .enumerate()
                        .filter(|(_, n)| n.part.kind != Kind::Group)
                    {
                        ui.selectable_value(
                            &mut pin.node,
                            j,
                            format!(
                                "{}  ·  {}",
                                short(&node.part.id, 18),
                                short(node.part.caption(), 18)
                            ),
                        );
                    }
                });
            if pin.node != old {
                c.boundary[k] = false;
                if !self.free(*pin, Some(i))
                    && let Some(side) = SIDES.into_iter().find(|side| {
                        self.free(
                            Socket {
                                node: pin.node,
                                side: *side,
                            },
                            Some(i),
                        )
                    })
                {
                    pin.side = side;
                }
            }
            for side in SIDES {
                let socket = Socket {
                    node: pin.node,
                    side,
                };
                let free = self.free(socket, Some(i));
                ui.add_enabled_ui(free || side == pin.side, |ui| {
                    choice(ui, &mut pin.side, side, side.code().to_string())
                        .on_hover_text(side.name());
                })
                .response
                .on_disabled_hover_text("Occupied port");
            }
        });
        if let Some(owner) = self.nodes[pin.node].part.parent
            && (c.boundary[k] || !self.inside(self.nodes[c.ends[1 - k].node].part.parent, owner))
        {
            ui.checkbox(
                &mut c.boundary[k],
                format!(
                    "Use {} boundary",
                    short(self.nodes[owner].part.caption(), 18)
                ),
            );
        }
    }

    fn link_panel(
        &self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        i: usize,
        c: &mut Connection,
        focus: &mut bool,
    ) -> Option<String> {
        let link = &self.links[i];
        let p = panel.palette;
        ui.horizontal(|ui| {
            ui.strong("Connection");
            panel.line(ui, link.statement.line.clone());
        });
        self.endpoint(ui, i, c, 0);
        self.endpoint(ui, i, c, 1);
        ui.end_row();
        ui.horizontal_wrapped(|ui| {
            ui.label("Arrows");
            for (mode, text, name) in [
                ([false, false], "—", "No arrows"),
                ([false, true], "→", "Forward"),
                ([true, false], "←", "Reverse"),
                ([true, true], "↔", "Both ends"),
            ] {
                choice(ui, &mut c.arrows, mode, text).on_hover_text(name);
            }
        });
        let enter = input(
            ui,
            "Label",
            &mut c.title,
            "Optional connection label",
            focus,
        );
        let problem = self.link_problem(Some(i), c);
        if let Some(message) = problem {
            ui.colored_label(ui.visuals().warn_fg_color, message);
        }
        let dirty = *c != link.connection;
        ui.horizontal_wrapped(|ui| {
            let valid = dirty && problem.is_none();
            if action(ui, p, "Apply", valid) || enter && valid {
                panel.view.field_focus = Some(i.into());
                return Some(self.change_link(panel.source, i, c));
            }
            if ui
                .add_enabled(dirty, Secondary.button("Reset", p).compact())
                .clicked()
            {
                *c = link.connection.clone();
            }
            if ui.add(Destructive.button("Delete", p).compact()).clicked() {
                return self.remove(panel.source, Pick::Link(i));
            }
            let can_split = !dirty && self.nodes.len() < MAX_PARTS && self.links.len() < MAX_LINKS;
            if ui
                .add_enabled(can_split, Secondary.button("+ Junction", p).compact())
                .on_hover_text("Split this link and keep its label and arrows")
                .clicked()
            {
                let [left, right] = c.ends.map(|e| self.nodes[e.node].part.parent);
                let hub = self.fresh(Kind::Junction, "", left.filter(|_| left == right));
                panel.view.focus = Some(hub.id.clone());
                return Some(self.split(panel.source, i, &hub));
            }
            None
        })
        .inner
    }
}
