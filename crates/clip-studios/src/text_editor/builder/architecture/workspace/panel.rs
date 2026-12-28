use super::*;

const LAYOUT: [(&str, &str); 4] = [
    ("tb", "Top to bottom"),
    ("lr", "Left to right"),
    ("bt", "Bottom to top"),
    ("rl", "Right to left"),
];

impl Book {
    fn switch(&mut self, view: &mut View, active: Option<usize>) {
        let key = active.map_or_else(|| "model".into(), |i| format!("view:{}", self.pages[i].key));
        if view.page_key.as_ref() != Some(&key) {
            self.cancel();
            view.matrix = false;
            view.moving = false;
            view.reset();
            view.page_key = Some(key);
        }
        self.active = active;
    }

    pub(super) fn restore(&mut self, view: &mut View) {
        let fresh = std::mem::take(&mut self.fresh);
        let Some(key) = view.focus.as_deref() else {
            if fresh {
                // Undo rebuilds the whole document without a focus request.
                // Preserve Model, or resolve the view by key in its new order.
                let active = match view.page_key.as_deref() {
                    None => self.active,
                    Some("model") => None,
                    Some(k) => k
                        .strip_prefix("view:")
                        .and_then(|name| self.pages.iter().position(|p| p.key == name))
                        .or(self.active),
                };
                self.switch(view, active);
            }
            return;
        };
        let Some(page) = key.strip_prefix("@workspace/") else {
            self.switch(view, None);
            return;
        };
        let mut fields = page.split('/');
        let active = fields
            .next()
            .and_then(|n| n.parse().ok())
            .filter(|&i| i < self.pages.len());
        let step = fields.next().and_then(|n| n.parse().ok());
        view.focus = None;
        self.switch(view, active);
        if let Some(i) = self.active
            && let Scene::Sequence(seq) = &mut self.pages[i].scene
        {
            seq.select(step);
            seq.reveal = true;
        }
    }

    pub(in super::super) fn tabs(
        &mut self,
        ui: &mut Ui,
        s: &str,
        view: &mut View,
    ) -> Option<String> {
        self.restore(view);
        let mut selected = self.active;
        let mut add = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.;
            let compact = ui.available_width() < 420.;
            if !compact {
                ui.strong("Workspace");
            }
            ui.selectable_value(&mut selected, None, "Model");
            let inline = self.pages.len() <= 2 && ui.available_width() > 435.;
            let mut tabs = |ui: &mut Ui| {
                for (i, page) in self.pages.iter().enumerate() {
                    let title = if inline {
                        short(&page.key, 16)
                    } else {
                        format!("{}   ·   {}", short(&page.key, 18), page.scope.label())
                    };
                    ui.selectable_value(&mut selected, Some(i), title)
                        .on_hover_text(format!("{}   ·   {}", page.scope.label(), page.draft));
                }
            };
            if inline {
                tabs(ui);
            } else if !self.pages.is_empty() {
                egui::ComboBox::from_id_salt("authored_views")
                    .selected_text(
                        self.active
                            .map_or_else(|| "Views".into(), |i| short(&self.pages[i].key, 15)),
                    )
                    .width(if compact { 122. } else { 150. })
                    .show_ui(ui, tabs);
            }
            if self.pages.len() < 16 {
                ui.menu_button("New view", |ui| {
                    if self.templates.is_empty() {
                        ui.weak("Add a system or person to the model first.");
                    }
                    egui::ScrollArea::vertical()
                        .max_height(340.)
                        .show(ui, |ui| {
                            for (i, template) in self.templates.iter().enumerate() {
                                if ui.selectable_label(false, &template.label).clicked() {
                                    add = Some(i);
                                    ui.close();
                                }
                            }
                        });
                });
            }
        });
        if selected != self.active {
            self.switch(view, selected);
        }
        ui.add_space(3.);
        if let Some(i) = add {
            view.reset();
            view.focus = Some(format!("@workspace/{}", self.pages.len()));
            return Some(self.add(s, &self.templates[i]));
        }
        None
    }

    pub(in super::super) fn show(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
        nodes: &[Element],
        relation: &mut String,
    ) -> Option<String> {
        let i = self.active?;
        let page = &mut self.pages[i];
        let mut edit = if matches!(page.scene, Scene::Protected(_)) {
            None
        } else {
            page.heading(ui, s, p, view, relation)
        };
        ui.add_space(4.);
        match &mut page.scene {
            Scene::Map(map) => self.join = map.show(ui, p, view, nodes),
            Scene::Sequence(seq) => {
                edit = seq.show(ui, p, view, s, &page.body, nodes).or(edit);
            }
            Scene::Protected(reason) => {
                ui.weak(self.problem.as_ref().unwrap_or(reason));
                ui.label("Inspect the native output in Rendered or make changes in Source.");
            }
        }
        if edit.is_some() {
            page.remember(i, view);
        }
        edit
    }

    pub(in super::super) fn properties(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        nodes: &[Element],
        links: &[Relation],
    ) -> Option<String> {
        let i = self.active?;
        let page = &mut self.pages[i];
        ui.spacing_mut().item_spacing.y = 3.;
        ui.horizontal_wrapped(|ui| {
            ui.strong(page.scope.label());
            ui.monospace(short(&page.key, 18));
            panel.line(ui, page.head.clone());
        });
        if let Some(j) = page.scope.environment.or(page.scope.target) {
            ui.label(&nodes[j].name);
        }
        ui.separator();
        let edit = match &mut page.scene {
            Scene::Map(map) => {
                let statement = map.properties(ui, panel, nodes, links)?;
                Site::block(panel.source, &page.body).insert(panel.source, &statement)
            }
            Scene::Sequence(seq) => seq.properties(ui, panel, &page.body, nodes)?,
            Scene::Protected(_) => return None,
        };
        page.remember(i, panel.view);
        Some(edit)
    }
}

impl Page {
    fn remember(&mut self, i: usize, view: &mut View) {
        let step = match &mut self.scene {
            Scene::Sequence(seq) => seq.pending.take().or(seq.selected),
            _ => None,
        };
        let suffix = step.map_or_else(String::new, |j| format!("/{j}"));
        view.focus = Some(format!("@workspace/{i}{suffix}"));
    }

    fn heading(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
        relation: &mut String,
    ) -> Option<String> {
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            ui.label("Title");
            let current = self.title.as_ref().map_or("", |r| &s[r.clone()]);
            let entered = text_field(ui, &mut self.draft, &self.key, &mut false, 158., 120);
            let valid = current != self.draft && edit::literal(&self.draft);
            if action(ui, p, "Apply", valid) || entered && valid {
                edit = Some(self.rename(s));
            }
            if matches!(self.scene, Scene::Map(_)) {
                let mut flow = self.orientation(s);
                egui::ComboBox::from_id_salt("view_direction")
                    .width(130.)
                    .selected_text(LAYOUT.iter().find(|(k, _)| *k == flow).unwrap().1)
                    .show_ui(ui, |ui| {
                        for (id, label) in LAYOUT {
                            ui.selectable_value(&mut flow, id, label);
                        }
                    });
                if flow != self.orientation(s) {
                    view.reset();
                    edit = Some(self.layout(s, flow));
                }
                ui.label("Link");
                field(ui, relation, "Relationship", 86.);
                ui.horizontal(|ui| view.controls(ui, p));
            }
        });
        edit
    }
}
