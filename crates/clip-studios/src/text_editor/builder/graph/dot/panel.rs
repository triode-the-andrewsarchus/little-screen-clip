//! The right inspector becomes three columns beneath a wide canvas.
use super::*;
use crate::text_editor::{FILLS, PAINTS};
use drawing::Inspector;
use egui::Color32;
use tools::choices;

mod edge;

impl Editor {
    pub(in super::super) fn properties(
        &mut self,
        g: &mut Graph,
        ui: &mut Ui,
        mut panel: Inspector<'_>,
    ) -> Option<String> {
        ui.spacing_mut().item_spacing.y = 3.;
        let Some(selection) = g.board.selected else {
            self.outline(g, ui);
            return None;
        };
        let mut inspect = |columns: &mut [Ui]| {
            let edit = self.identity(g, &mut columns[0], &mut panel, selection);
            let extra = match selection {
                Pick::Port(port) => self.node(g, columns, &mut panel, port),
                Pick::Link(i) => self.edge(g, columns, &mut panel, i),
            };
            edit.or(extra)
        };
        let changed = if ui.available_width() >= 850. {
            ui.columns(3, inspect)
        } else {
            inspect(std::slice::from_mut(ui))
        };
        if changed.is_some() && panel.view.focus.is_none() && panel.view.field_focus.is_none() {
            match selection {
                Pick::Link(i) => panel.view.focus = Some(format!("#link{i}")),
                Pick::Port(port) if port.row.is_some() => panel.view.field_focus = Some(port),
                Pick::Port(port) => panel.view.focus = Some(g.nodes[port.node].id.clone()),
            }
        }
        changed
    }

    fn outline(&mut self, g: &mut Graph, ui: &mut Ui) {
        outline_heading(ui, "node", self.places.len(), g.links.len());
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 48.).clamp(100., 270.);
            field(ui, &mut self.filter, "Find a node, port or group", width);
            if !self.filter.is_empty() && ui.selectable_label(false, "Clear").clicked() {
                self.filter.clear();
            }
        });
        let filter = self.filter.trim().to_lowercase();
        let mut pick = self.branch(g, ui, None, 0, &filter).map(Pick::from);
        if !g.links.is_empty() {
            ui.collapsing("Connections", |ui| {
                for (i, e) in g.links.iter().enumerate() {
                    let arrow = if g.directed { "→" } else { "—" };
                    let [a, b] = e.ports().map(|port| short(&g.endpoint_title(port), 12));
                    let title = format!("{a} {arrow} {b}   {}", short(&e.label, 10));
                    if title.to_lowercase().contains(&filter)
                        && ui.selectable_label(false, title).clicked()
                    {
                        pick = Some(Pick::Link(i));
                    }
                }
            });
        }
        if let Some(item) = pick {
            g.focus(Some(item));
            g.board.reveal = true;
        }
    }

    fn branch(
        &self,
        g: &Graph,
        ui: &mut Ui,
        parent: Option<usize>,
        depth: u8,
        filter: &str,
    ) -> Option<usize> {
        let mut pick = None;
        let children = g
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.parent == parent);
        let mut order: Vec<_> = children.collect();
        order.sort_by_key(|(i, n)| {
            n.line
                .as_ref()
                .map(|r| r.start)
                .unwrap_or_else(|| self.places[*i].first.start)
        });
        for (i, node) in order {
            let matches = filter.is_empty()
                || contains(node, filter)
                || node.members.iter().any(|m| contains(m, filter));
            if matches {
                ui.horizontal(|ui| {
                    ui.add_space(12. * f32::from(depth.min(5)));
                    if let Some(card) = g.board.card(i) {
                        badge(ui, card);
                    }
                    let label = short(&node.name, 24);
                    let text = if i < self.places.len() {
                        egui::RichText::new(label)
                    } else {
                        egui::RichText::new(label).strong()
                    };
                    if ui
                        .selectable_label(false, text)
                        .on_hover_text(&node.key)
                        .clicked()
                    {
                        pick = Some(i);
                    }
                    if !node.members.is_empty() {
                        ui.weak(units(node.members.len(), "field"));
                    }
                });
            }
            if i >= self.places.len() {
                let query = if matches { "" } else { filter };
                pick = pick.or_else(|| self.branch(g, ui, Some(i), depth + 1, query));
            }
        }
        pick
    }

    fn identity(
        &mut self,
        g: &mut Graph,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        pick: Pick,
    ) -> Option<String> {
        let s = panel.source;
        let (title, current, editable, span) = match pick {
            Pick::Link(i) => {
                let l = &g.links[i];
                (
                    "Connection",
                    &l.label,
                    self.link_label(s, i),
                    l.range.clone(),
                )
            }
            Pick::Port(port) => {
                let base = &g.nodes[port.node];
                let n = port.row.map_or(base, |j| &base.members[j]);
                let title = if port.row.is_some() {
                    "Field"
                } else if port.node >= self.places.len() {
                    if self.scopes[self.scope(Some(port.node))].cluster {
                        "Cluster"
                    } else {
                        "Group"
                    }
                } else {
                    "Node"
                };
                let span = n
                    .line
                    .clone()
                    .or_else(|| n.span.clone())
                    .unwrap_or_else(|| self.places[port.node].first.clone());
                (title, &n.name, self.can_name(g, port), span)
            }
        };
        let back = ui
            .horizontal_wrapped(|ui| {
                let back = ui.selectable_label(false, "‹ Outline").clicked();
                ui.strong(title);
                if let Pick::Port(port) = pick {
                    ui.monospace(short(&g.endpoint(port).key, 13));
                }
                panel.line(ui, span);
                back
            })
            .inner;
        let mut edit = None;
        if editable {
            let submit = ui
                .horizontal_wrapped(|ui| {
                    let width = (ui.available_width() - 78.).clamp(90., 244.);
                    let enter = text_field(
                        ui,
                        &mut g.rename,
                        "Label",
                        &mut g.native.rename_focus,
                        width,
                        512,
                    );
                    let valid = g.rename.trim() != current
                        && (!g.rename.trim().is_empty() || matches!(pick, Pick::Link(_)));
                    action(ui, panel.palette, "Apply", valid) || valid && enter
                })
                .inner;
            if submit {
                edit = self.rename(s, g, pick, &g.rename);
            }
        } else {
            g.native.rename_focus = false;
            ui.weak("Use Source for this rich label.");
        }
        if back {
            g.focus(None);
        }
        edit
    }

    fn node(
        &self,
        g: &mut Graph,
        columns: &mut [Ui],
        panel: &mut Inspector<'_>,
        port: Port,
    ) -> Option<String> {
        let i = port.node;
        let group = i >= self.places.len();
        let mut edit = self.node_actions(g, &mut columns[0], panel, port);
        let last = columns.len() - 1;
        if port.row.is_none() {
            let middle = &mut columns[last / 2];
            if panel.view.docked && !panel.view.schematic && !panel.view.matrix {
                middle.separator();
                middle.strong("Appearance");
            }
            edit = self.appearance(g, middle, panel, i, group).or(edit);
        }
        let panel_ui = &mut columns[last];
        if group {
            if self.scopes[self.scope(Some(i))].members.is_empty() {
                panel_ui.weak("Add a node inside this cluster to see it in Artwork.");
            }
            if let Some(item) = self.branch(g, panel_ui, Some(i), 0, "") {
                g.focus(Some(item.into()));
                g.board.reveal = true;
            }
        } else {
            edit = self.fields(g, panel_ui, panel, port).or(edit);
            g.neighbors(panel_ui, port);
        }
        edit
    }

    fn node_actions(
        &self,
        g: &mut Graph,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        port: Port,
    ) -> Option<String> {
        let i = port.node;
        let group = i >= self.places.len();
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            if port.row.is_some() && ui.selectable_label(false, "Parent node").clicked() {
                g.focus(Some(i.into()));
            }
            if !group && !panel.view.matrix {
                g.board.connect_button(ui, port);
                if g.board.connect.is_some() {
                    panel.view.moving = false;
                }
            }
            if let Some(range) = self
                .remove_node(panel.source, g, i)
                .filter(|_| port.row.is_none())
                && ui
                    .add(
                        ButtonRole::Destructive
                            .button("Remove", panel.palette)
                            .compact(),
                    )
                    .clicked()
            {
                panel.view.focus = Some("#removed".into());
                edit = Some(replace(panel.source, range, ""));
            }
        });
        if !group && self.places.len() < g.nodes.len() && port.row.is_none() {
            edit = self.assignment(g, ui, panel, i).or(edit);
        }
        edit
    }

    fn assignment(
        &self,
        g: &mut Graph,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        i: usize,
    ) -> Option<String> {
        let mut choice = g.nodes[i].parent;
        ui.horizontal_wrapped(|ui| {
            ui.label("Group");
            let current = choice.map_or("Top level", |j| g.nodes[j].name.as_str());
            egui::ComboBox::from_id_salt("dot_group")
                .selected_text(short(current, 20))
                .width(160.)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut choice, None, "Top level");
                    for (k, n) in g.nodes.iter().enumerate().skip(self.places.len()) {
                        ui.selectable_value(&mut choice, Some(k), short(&n.name, 22));
                    }
                });
        });
        if choice == g.nodes[i].parent {
            return None;
        }
        match self.move_to(panel.source, g, i, choice) {
            Ok(draft) => Some(draft),
            Err(reason) => {
                g.note = Some(reason.into());
                None
            }
        }
    }

    fn appearance(
        &self,
        g: &Graph,
        ui: &mut Ui,
        panel: &Inspector<'_>,
        i: usize,
        group: bool,
    ) -> Option<String> {
        let s = panel.source;
        let n = &g.nodes[i];
        let props = n.effective();
        let mut edit = None;
        let style = Properties::text(s, &props.style);
        ui.horizontal_wrapped(|ui| {
            let current = Properties::text(s, &props.shape);
            let current = if current.is_empty() {
                "ellipse"
            } else {
                current
            };
            if !group
                && !n.fixed_label
                && let Some(shape) =
                    palette::picker(ui, panel.palette, g.shapes(), current, |_| true)
                && shape != current
            {
                edit = self.node_attr(s, g, i, "shape", &n.props.shape, shape);
            }
            if let Some(next) = line_style(ui, style) {
                edit = self.node_attr(s, g, i, "style", &n.props.style, &next);
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (word, label) in [
                ("rounded", "Rounded"),
                ("bold", "Bold"),
                ("filled", "Filled"),
            ] {
                let mut on = styles::has(style, word);
                if clip_ui::buttons::toggle(ui, &mut on, label).changed() {
                    let next = edit::style_with(style, &[word], on.then_some(word));
                    edit = self.node_attr(s, g, i, "style", &n.props.style, &next);
                }
            }
        });
        if let Some(color) = palette(ui, s, "Fill", &props.fill, FILLS) {
            edit = self.fill(s, g, i, &color);
        }
        if let Some(color) = palette(ui, s, "Border", &props.stroke, &PAINTS[..7]) {
            edit = self.node_attr(s, g, i, "color", &n.props.stroke, &color);
        }
        edit
    }

    fn fields(
        &self,
        g: &mut Graph,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        port: Port,
    ) -> Option<String> {
        let i = port.node;
        let s = panel.source;
        let n = &g.nodes[i];
        if !n.members.is_empty() {
            ui.separator();
            ui.strong("Fields and ports");
        }
        if self.record_end(s, g, i).is_some() {
            let create = ui
                .horizontal_wrapped(|ui| {
                    let enter = text_field(ui, &mut g.message, "New field", &mut false, 145., 80);
                    let valid = !g.message.trim().is_empty();
                    action(ui, panel.palette, "Add port", valid) || enter && valid
                })
                .inner;
            if create {
                panel.view.field_focus = Some(Port {
                    node: i,
                    row: Some(n.members.len()),
                });
                return self.add_port(s, g, i, &g.message);
            }
        }
        let mut target = None;
        for (row, f) in n.members.iter().enumerate() {
            ui.horizontal(|ui| {
                if ui
                    .selectable_label(
                        port.row == Some(row),
                        if f.name.is_empty() {
                            short(&f.key, 15)
                        } else {
                            short(&f.name, 22)
                        },
                    )
                    .clicked()
                {
                    target = Some(Pick::Port(Port {
                        node: i,
                        row: Some(row),
                    }));
                }
                if !f.name.is_empty() {
                    ui.weak(short(&f.key, 15));
                }
            });
        }
        if let Some(target) = target {
            g.focus(Some(target));
        }
        None
    }
}

fn palette(
    ui: &mut Ui,
    s: &str,
    label: &str,
    value: &Option<Span>,
    colors: &[&str],
) -> Option<String> {
    let mut options = colors.to_vec();
    let hex = styles::paint(s, value).map(|c| {
        let [r, g, b, a] = c.to_srgba_unmultiplied();
        let rgb = format!("#{r:02x}{g:02x}{b:02x}");
        if a == 255 {
            rgb
        } else {
            format!("{rgb}{a:02x}")
        }
    });
    if let Some(current) = hex.as_deref()
        && !options.contains(&current)
    {
        options.push(current);
    }
    drawing::paint_picker(ui, label, hex.as_deref().unwrap_or_default(), &options)
}

fn contains(n: &Node, query: &str) -> bool {
    n.name.to_lowercase().contains(query) || n.key.to_lowercase().contains(query)
}

fn badge(ui: &mut Ui, card: &Card) {
    let (rect, _) = ui.allocate_exact_size(vec2(18., 14.), Sense::hover());
    let stroke = Stroke::new(
        1.1,
        card.stroke.unwrap_or_else(|| ui.visuals().text_color()),
    );
    let color = card.color.unwrap_or(Color32::TRANSPARENT);
    card.shape.paint(ui.painter(), rect, color, stroke, 0.6);
}

fn line_style(ui: &mut Ui, style: &str) -> Option<String> {
    let known = ["solid", "dashed", "dotted"];
    let current = known
        .into_iter()
        .find(|word| styles::has(style, word))
        .unwrap_or("solid");
    let word = choices(
        ui,
        "pen_style",
        &[
            ("Solid", "solid"),
            ("Dashed", "dashed"),
            ("Dotted", "dotted"),
        ],
        current,
        95.,
    )?;
    Some(edit::style_with(style, &known, Some(word)))
}
