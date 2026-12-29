//! A projection's card indices are local. Follow each binding back to
//! its actual model item before applying any gesture.
use super::*;

pub(super) struct Map {
    pub board: Board,
    pub members: Vec<usize>,
    edges: Vec<Connection>,
    eligible: Vec<usize>,
    required: Option<usize>,
    filter: String,
    palette: Option<bool>,
}

impl Map {
    pub(super) fn read(
        s: &str,
        page: &Page,
        nodes: &[Element],
        binding: Binding,
    ) -> Result<Self, String> {
        let members = binding
            .members
            .iter()
            .map(|id| {
                alias(nodes, id).ok_or("Some model declarations are only available in Source.")
            })
            .collect::<Result<Vec<_>, _>>()?;
        let local = |id: &str| {
            members
                .iter()
                .position(|&i| nodes[i].id.as_deref() == Some(id))
                .ok_or("Cannot identify this view endpoint.")
        };
        let mut wires = Vec::new();
        for edge in &binding.links {
            wires.push(Wire::new(
                local(&edge.from)?,
                local(&edge.to)?,
                &short(&edge.caption, 15),
            ));
        }
        let cards = members
            .iter()
            .map(|&i| {
                let n = &nodes[i];
                let mut card = n.card(s);
                if n.kind == "deploymentNode" {
                    card.detail = n.fields.read(s, n.fields.technology).into();
                }
                card
            })
            .collect();
        let parents: Vec<_> = members
            .iter()
            .map(|&i| {
                let parent = nodes[i].parent?;
                members.iter().position(|&j| j == parent)
            })
            .collect();
        let direction = page.orientation(s);
        let vertical = matches!(direction, "tb" | "bt");
        // The shared hierarchy rotates child ranks when the root flows
        // down. A single root in a deployment should orient its contents.
        let single_group = parents.len() > 1 && parents.iter().filter(|r| r.is_none()).count() == 1;
        let mut board = Board::nested(cards, wires, &parents, vertical ^ single_group)?;
        if matches!(direction, "rl" | "bt") {
            board.mirror(vertical);
        }
        let eligible = (0..nodes.len())
            .filter(|&i| page.scope.allows(nodes, i))
            .collect();
        Ok(Self {
            board,
            members,
            eligible,
            edges: binding.links,
            filter: String::new(),
            required: page
                .scope
                .target
                .filter(|_| page.scope.kind == "systemContext"),
            palette: None,
        })
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        p: &AppPalette,
        view: &mut View,
        nodes: &[Element],
    ) -> Option<[usize; 2]> {
        let height = drawing::height(ui, view);
        if self.members.is_empty() {
            ui.label("Select members in the inspector to populate this view.");
            return None;
        }
        if self.palette != Some(p.is_dark) {
            self.palette = Some(p.is_dark);
            for (j, &i) in self.members.iter().enumerate() {
                let detail = self.board.card(j)?.detail.clone();
                self.board.node_feedback(j, detail, Some(nodes[i].ink(p)));
            }
        }
        match self.board.show(ui, view, height, p) {
            Some(Gesture::Select(pick)) => {
                self.board.selected = pick;
                if let Some(Pick::Port(port)) = pick
                    && ui.input(|i| {
                        i.pointer
                            .button_double_clicked(egui::PointerButton::Primary)
                    })
                {
                    view.focus = Some(nodes[self.members[port.node]].key());
                }
            }
            Some(Gesture::Join(a, b)) => return Some([self.members[a.node], self.members[b.node]]),
            _ => {}
        }
        ui.small(
            "Double-click a card to edit its model  ·  Drag between cards to add a model link",
        );
        None
    }

    fn model_link(
        &self,
        s: &str,
        i: usize,
        nodes: &[Element],
        links: &[Relation],
    ) -> Option<String> {
        let edge = &self.edges[i];
        let mut matches = links.iter().enumerate().filter(|(_, link)| {
            nodes[link.from].id.as_ref() == Some(&edge.from)
                && nodes[link.to].id.as_ref() == Some(&edge.to)
                && edge.caption == link.name
                && edge.technology.as_deref().unwrap_or_default()
                    == link.fields.read(s, link.fields.technology)
        });
        let (index, _) = matches.next()?;
        matches.next().is_none().then(|| format!("#{index}"))
    }

    fn inspect(
        &self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        nodes: &[Element],
        links: &[Relation],
    ) {
        let Some(pick) = self.board.selected else {
            return;
        };
        let key = match pick {
            Pick::Port(port) => {
                let n = &nodes[self.members[port.node]];
                ui.strong(short(&n.name, 32));
                Some(n.key())
            }
            Pick::Link(i) => {
                let e = &self.edges[i];
                ui.strong(short(&e.caption, 34));
                ui.label(format!("{} → {}", e.from, e.to));
                self.model_link(panel.source, i, nodes, links)
            }
        };
        if let Some(key) = key {
            if action(ui, panel.palette, "Edit in model", true) {
                panel.view.focus = Some(key);
            }
        } else {
            ui.weak("This link is derived or ambiguous. Inspect the endpoints in Model.");
        }
        ui.separator();
    }

    pub(super) fn properties(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        nodes: &[Element],
        links: &[Relation],
    ) -> Option<String> {
        self.inspect(ui, panel, nodes, links);
        ui.horizontal_wrapped(|ui| {
            ui.strong("Members");
            ui.small(format!("{} included", self.members.len()));
            if self.eligible.len() > 8 {
                field(ui, &mut self.filter, "Filter", 116.);
            }
        });
        let find = self.filter.to_lowercase();
        for &i in &self.eligible {
            let n = &nodes[i];
            if !n.matches(&find) {
                continue;
            }
            let label = format!("{}  ·  {}", n.name, n.key());
            let index = self.members.iter().position(|&member| member == i);
            let mut included = index.is_some();
            let changed = ui
                .horizontal(|ui| {
                    let checked = ui
                        .add_enabled(
                            self.required != Some(i),
                            egui::Checkbox::without_text(&mut included),
                        )
                        .on_disabled_hover_text("A context view includes its scoped system")
                        .on_hover_text(if included {
                            "Exclude from this view"
                        } else {
                            "Include in this view"
                        });
                    let selected = index.is_some_and(|j| self.board.selected == Some(j.into()));
                    let text = if included {
                        egui::RichText::new(short(&label, 32))
                    } else {
                        egui::RichText::new(short(&label, 32)).weak()
                    };
                    if ui
                        .selectable_label(selected, text)
                        .on_hover_text(label)
                        .clicked()
                    {
                        if let Some(j) = index {
                            self.board.selected = Some(j.into());
                            self.board.reveal = true;
                        } else {
                            included = true;
                        }
                    }
                    checked.changed() || included != index.is_some()
                })
                .inner;
            if changed {
                let op = if included { "include" } else { "exclude" };
                return Some(format!("{op} {}", n.key()));
            }
        }
        None
    }
}
