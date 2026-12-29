//! Edit connections as connections: distinguish endpoint ports, routing
//! compass points and arrowheads from the direction of the authored edge.
use super::*;
use connection::{COMPASS, attachment, suffix};
use tools::Choice;

const DIRECTIONS: &[Choice] = &[
    ("Forward", "forward"),
    ("Back", "back"),
    ("Both", "both"),
    ("No arrow", "none"),
];
const HEADS: &[Choice] = &[
    ("Normal", "normal"),
    ("Open", "onormal"),
    ("Vee", "vee"),
    ("Diamond", "diamond"),
    ("Circle", "dot"),
    ("Square", "box"),
    ("Crow", "crow"),
    ("Bar", "tee"),
    ("None", "none"),
];
impl Editor {
    pub(super) fn edge(
        &self,
        g: &mut Graph,
        columns: &mut [Ui],
        panel: &mut Inspector<'_>,
        i: usize,
    ) -> Option<String> {
        let statement = &self.statements[self.segments[i].statement];
        let s = panel.source;
        let mut change = None;
        let ui = &mut columns[0];
        if statement.chain.len() > 2 {
            ui.horizontal_wrapped(|ui| {
                ui.weak(format!("Shared by {} links", statement.count));
                if ui
                    .add(
                        ButtonRole::Secondary
                            .button("Split chain", panel.palette)
                            .compact(),
                    )
                    .on_hover_text("Keep each segment’s style and label as a separate link")
                    .clicked()
                {
                    change = report(g, statement.split(s));
                }
            });
        } else if statement.chain.is_empty() {
            ui.weak(format!(
                "One endpoint set shares this style across {} links.",
                statement.count
            ));
        }
        let last = columns.len() - 1;
        let endpoints = &mut columns[last / 2];
        if statement.chain.len() == 2 {
            for side in 0..2 {
                change = self.endpoint_menu(g, endpoints, s, i, side).or(change);
            }
        } else {
            let [a, b] = g.links[i].ports().map(|p| short(&g.endpoint_title(p), 16));
            endpoints.label(format!(
                "{a}   {}   {b}",
                if g.directed { "→" } else { "—" }
            ));
        }
        let styled = statement.appearance(&mut columns[last], s, g.directed);
        if statement.chain.len() == 2 {
            let ui = &mut columns[0];
            let removable = Self::removable(s, &g.links[i]);
            let remove = ui
                .horizontal_wrapped(|ui| {
                    let remove = ui
                        .add_enabled(
                            removable.is_some(),
                            ButtonRole::Destructive
                                .button("Remove link", panel.palette)
                                .compact(),
                        )
                        .on_disabled_hover_text(
                            "Use Source to retain this connection’s inline comments",
                        )
                        .clicked();
                    if g.directed
                        && ui
                            .add_enabled(
                                self.editable_ends(s, i) == [true; 2],
                                ButtonRole::Secondary
                                    .button("Reverse", panel.palette)
                                    .compact(),
                            )
                            .on_hover_text("Swap ends and keep each port with its node")
                            .on_disabled_hover_text("Reverse links with cluster ends in Source")
                            .clicked()
                    {
                        change = report(g, self.reverse(s, g, i));
                    }
                    remove
                })
                .inner;
            if remove {
                panel.view.focus = Some("#removed".into());
                return self.remove_edge(s, g, i);
            }
        }
        styled.or(change)
    }

    fn endpoint_menu(
        &self,
        g: &mut Graph,
        ui: &mut Ui,
        s: &str,
        i: usize,
        side: usize,
    ) -> Option<String> {
        let segment = &self.segments[i];
        let statement = &self.statements[segment.statement];
        let end = &segment.ends[side];
        let role = ["From", "To"][side];
        let node = &g.nodes[end.node];
        if !self.editable_ends(s, i)[side] {
            ui.weak(format!(
                "{role} {}   ·   Edit cluster end in Source",
                short(&node.name, 15)
            ));
            return None;
        }
        let mut target = end.node;
        let value = statement.port(s, end, side);
        let mut suffix = None;
        ui.push_id(("dot_endpoint", side), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                ui.add_sized([40., 26.], egui::Label::new(role));
                egui::ComboBox::from_id_salt("node")
                    .selected_text(short(&node.name, 10))
                    .width(97.)
                    .show_ui(ui, |ui| {
                        for (index, n) in g.nodes.iter().enumerate().take(self.places.len()) {
                            ui.selectable_value(&mut target, index, short(&n.name, 22))
                                .on_hover_text(&n.key);
                        }
                    })
                    .response
                    .on_hover_text("Reconnect to another node");
                suffix = port_menu(ui, node, value);
            });
        });
        if target != end.node {
            return report(g, self.rewire(s, g, i, side, target, None));
        }
        report(
            g,
            suffix?.and_then(|value| statement.attach(s, end, side, &value)),
        )
    }
}

fn port_menu(ui: &mut Ui, n: &Node, value: &str) -> Option<edit::Draft> {
    let (old, side) = attachment(n, value);
    let mut port = old;
    if !old.is_empty() || n.members.iter().any(|f| !f.key.is_empty()) {
        egui::ComboBox::from_id_salt("port")
            .width(77.)
            .selected_text(if old.is_empty() {
                "Port".into()
            } else {
                short(old, 7)
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut port, "", "Whole node");
                for field in n.members.iter().filter(|f| !f.key.is_empty()) {
                    let text = format!("{}   {}", short(&field.key, 11), short(&field.name, 16));
                    ui.selectable_value(&mut port, &field.key, text);
                }
            })
            .response
            .on_hover_text("Attach to a named record or table field");
    }
    let compass = choices(ui, "compass", COMPASS, side, 78.).unwrap_or(side);
    if port == old && side == compass {
        return None;
    }
    Some(suffix(n, port, compass))
}

impl Statement {
    fn tip(&self, ui: &mut Ui, s: &str, key: &str) -> Option<String> {
        let current = self.style.read(s, key);
        let name = if current.is_empty() {
            "normal"
        } else {
            current
        };
        let chosen = choices(ui, key, HEADS, name, 107.)?;
        self.set(s, key, chosen)
    }

    fn appearance(&self, ui: &mut Ui, s: &str, directed: bool) -> Option<String> {
        let mut draft = None;
        let dir = self.style.read(s, "dir");
        let mode = if dir.is_empty() {
            if directed { "forward" } else { "none" }
        } else {
            dir
        };
        ui.horizontal_wrapped(|ui| {
            ui.add_sized([50., 26.], egui::Label::new("Arrows"));
            if let Some(name) = choices(ui, "direction", DIRECTIONS, mode, 115.) {
                draft = self.set(s, "dir", name);
            }
            if !matches!(mode, "both" | "none") {
                let tip = if mode == "back" {
                    "arrowtail"
                } else {
                    "arrowhead"
                };
                draft = self.tip(ui, s, tip).or(draft.take());
            }
        });
        if mode == "both" {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                for (label, key) in [("From tip", "arrowtail"), ("To tip", "arrowhead")] {
                    ui.label(label);
                    draft = self.tip(ui, s, key).or(draft.take());
                }
            });
        }
        let props = &self.style.props;
        ui.horizontal_wrapped(|ui| {
            ui.add_sized([50., 26.], egui::Label::new("Stroke"));
            if let Some(next) = line_style(ui, Properties::text(s, &props.style)) {
                let local = &self.attrs.props;
                draft = local.set(s, &local.style, "style", &next);
            }
            let width = self.style.read(s, "penwidth");
            let pts = if width.is_empty() { "1" } else { width };
            let widths = [
                ("Fine · 0.5", "0.5"),
                ("Normal · 1", "1"),
                ("Wide · 2", "2"),
                ("Heavy · 3", "3"),
                ("Extra · 5", "5"),
            ];
            if let Some(width) = choices(ui, "penwidth", &widths, pts, 119.) {
                draft = self.set(s, "penwidth", width);
            }
        });
        if let Some(color) = palette(ui, s, "Line", &props.stroke, &PAINTS[..7]) {
            draft = self.attrs.props.set_stroke(s, &color);
        }
        draft
    }
}
