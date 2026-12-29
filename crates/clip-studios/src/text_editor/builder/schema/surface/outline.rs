use super::*;

const RESULTS: usize = 96;

impl Schema {
    pub(super) fn outline(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        let find = self.mode == Mode::Find;
        let mut enter = false;
        if find {
            ui.horizontal(|ui| {
                let width = (ui.available_width() - 82.).clamp(90., 380.);
                enter = text_field(
                    ui,
                    &mut self.query,
                    "Find a card, field or link",
                    &mut self.focus,
                    width,
                    128,
                );
                if ui.selectable_label(false, "Close").clicked() {
                    self.cancel();
                }
            });
        } else {
            outline_heading(
                ui,
                "card",
                self.document.groups.len(),
                self.document.links.len(),
            );
        }
        if self.document.groups.is_empty() {
            ui.weak(format!("Add a {} to begin.", self.language.noun()));
            return None;
        }
        ui.spacing_mut().interact_size.y = 21.;
        let query = if find {
            self.query.trim().to_lowercase()
        } else {
            String::new()
        };
        let mut found = self.matches(panel.source, &query);
        let more = found.len() > RESULTS;
        found.truncate(RESULTS);
        let mut pick = None;
        let mut links = false;
        for &id in &found {
            if !links && matches!(id, Pick::Link(_)) {
                ui.separator();
                ui.strong("Connections");
                links = true;
            }
            if self.result(ui, id) {
                pick = Some(id);
            }
        }
        if more {
            ui.weak("More matches · refine your search");
        }
        if found.is_empty() {
            ui.weak("No matches");
        }
        if enter {
            pick = found.first().copied();
        }
        if let Some(pick) = pick {
            self.select(panel.source, Some(pick));
            self.board.reveal = true;
            if matches!(pick, Pick::Port(Port { row: Some(_), .. })) {
                panel.view.matrix = false;
            }
        }
        None
    }

    fn matches(&self, s: &str, query: &str) -> Vec<Pick> {
        let mut out = Vec::new();
        let test = |value: &str| query.is_empty() || value.to_lowercase().contains(query);
        for (i, g) in self.document.groups.iter().enumerate() {
            if [g.name.as_str(), &g.key, &g.description]
                .into_iter()
                .any(test)
            {
                out.push(i.into());
            }
            if !query.is_empty() {
                for (j, m) in g.fields.iter().enumerate() {
                    if [&s[m.source.clone()], &m.kind, &m.badges]
                        .into_iter()
                        .any(test)
                    {
                        out.push(Pick::Port(row(i, j)));
                    }
                    if out.len() > RESULTS {
                        return out;
                    }
                }
            }
        }
        for (i, e) in self.document.links.iter().enumerate() {
            if test(&s[e.source.clone()])
                || test(self.language.relation_name(&e.style))
                || test(&self.endpoint(e.from))
                || test(&self.endpoint(e.to))
            {
                out.push(Pick::Link(i));
            }
        }
        out
    }

    fn result(&self, ui: &mut Ui, pick: Pick) -> bool {
        let n = ((ui.available_width() - 12.) / 7.7).clamp(16., 64.) as usize;
        match pick {
            Pick::Port(p) => {
                let g = &self.document.groups[p.node];
                if let Some(m) = self.member(p) {
                    let name = format!("{}  ·  {}   {}", g.name, m.display_name(), m.kind);
                    ui.selectable_label(false, short(&name, n))
                        .on_hover_text(name)
                        .clicked()
                } else {
                    ui.horizontal(|ui| {
                        let chosen = ui
                            .selectable_label(false, short(&g.name, n.saturating_sub(10)))
                            .on_hover_text(format!("{}  {}", g.key, g.description))
                            .clicked();
                        ui.weak(units(g.fields.len(), "row"));
                        chosen
                    })
                    .inner
                }
            }
            Pick::Link(i) => {
                let e = &self.document.links[i];
                let descriptor = if self.language == Network {
                    "↔"
                } else {
                    &e.style
                };
                let mut name = format!(
                    "{}   {}   {}",
                    self.endpoint(e.from),
                    descriptor,
                    self.endpoint(e.to)
                );
                if !e.label.is_empty() {
                    name.push_str(&format!("  ·  {}", e.label));
                }
                ui.selectable_label(false, short(&name, n))
                    .on_hover_text(name)
                    .clicked()
            }
        }
    }

    pub(super) fn connections(&mut self, ui: &mut Ui, s: &str, port: Port) {
        ui.spacing_mut().interact_size.y = 21.;
        let mut shown = false;
        for (i, e) in self.document.links.iter().enumerate() {
            if ![e.from, e.to]
                .iter()
                .any(|p| p.node == port.node && (port.row.is_none() || port == *p))
            {
                continue;
            }
            if !shown {
                ui.separator();
                ui.strong("Connections");
                shown = true;
            }
            if self.result(ui, Pick::Link(i)) {
                self.select(s, Some(Pick::Link(i)));
                self.board.reveal = true;
                break;
            }
        }
    }
}
