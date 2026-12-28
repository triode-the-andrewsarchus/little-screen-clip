//! Keep navigation and editing available when the engine omits an empty
//! group or hides several statements behind the same painted connection.
use super::*;
use clip_ui::buttons::ButtonRole::Destructive;
use drawing::Inspector;

impl Graph {
    pub(in crate::text_editor::builder::graph) fn block_properties(
        &mut self,
        ui: &mut Ui,
        mut panel: Inspector<'_>,
    ) -> Option<String> {
        let m = self.regions.as_ref()?;
        let (heading, span) = if let Some(i) = m.active {
            let title = if m.lanes { "Lane" } else { "Group" };
            let span = m.areas[i]
                .section
                .map(|k| m.doc.sections[k].heading.span.clone());
            (title, span)
        } else if let Some(i) = self.selected {
            ("Connection", Some(self.links[i].range.clone()))
        } else if let Some(i) = self.selected_node {
            let span = self.nodes[i].line.clone().or_else(|| {
                self.links
                    .iter()
                    .find(|e| e.from == i || e.to == i)
                    .map(|e| e.range.clone())
            });
            (if m.lanes { "Task" } else { "Node" }, span)
        } else {
            self.native.rename_focus = false;
            self.block_outline(ui);
            return None;
        };
        if self.inspector_heading(ui, &mut panel, heading, span) {
            return None;
        }
        if let Some(i) = self.regions.as_ref()?.active {
            self.area_edit(ui, i, panel)
        } else if let Some(i) = self.selected {
            self.block_edge(ui, &mut panel, i)
        } else {
            self.block_node(ui, &mut panel, self.selected_node?)
        }
    }

    fn block_outline(&mut self, ui: &mut Ui) {
        let filter = self.directory_filter(ui, "Find a name, ID or connection");
        let m = self.regions.as_ref().unwrap();
        let pick = m.outline(ui, &self.nodes, &filter);
        self.finish_directory(ui, &filter, pick);
    }

    fn block_node(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>, i: usize) -> Option<String> {
        let p = panel.palette;
        let s = panel.source;
        let mut edit = None;
        if self.title_form(ui, p, false, &self.nodes[i].name.clone()) {
            edit = self.label(s, i, self.rename.trim());
        }
        ui.horizontal_wrapped(|ui| {
            let current = Properties::text(s, &self.nodes[i].effective().shape);
            if let Some(kind) = palette::picker(ui, p, self.shapes(), current, |_| true)
                && kind != current
            {
                edit = self.reshape(s, i, kind);
            }
            self.board.connect_button(ui, i.into());
            if self.removable(s, i).is_some()
                && ui.add(Destructive.button("Remove", p).compact()).clicked()
            {
                edit = self.remove_block_item(s);
            }
        });
        if let Some(choice) = self.regions.as_ref()?.assignment(ui, i) {
            edit = self.assign(s, i, choice);
        }
        edit = self.node_colors(ui, s, i).or(edit);
        if edit.is_some() {
            panel.view.focus = Some(self.nodes[i].id.clone());
        }
        if panel.view.docked {
            self.neighbors(ui, i.into());
            ui.weak(format!("ID   {}", short(&self.nodes[i].id, 36)));
        }
        edit
    }

    fn block_edge(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>, i: usize) -> Option<String> {
        let p = panel.palette;
        let s = panel.source;
        let mut edit = None;
        if self.title_form(ui, p, false, &self.links[i].label.clone()) {
            edit = self.links[i].props.set_label(s, self.rename.trim());
        }
        let single = self.links[i].line.is_some();
        if !single {
            if super::super::inspector::split_button(ui, p) {
                let proposal = self.regions.as_ref()?.split(s, &self.links[i]);
                edit = self.report_block(proposal);
            }
        } else if let Some((side, port)) = self.endpoint_fields(ui, i, [true; 2]) {
            edit = self.report_block(self.reattach(s, i, side, port.node));
        }
        let link = &self.links[i];
        let mut remove = false;
        ui.horizontal_wrapped(|ui| {
            if let Some(op) = link.operator.clone() {
                edit = choose(ui, self.format, s, op).or(edit.take());
            }
            if ui
                .selectable_label(link.props.dashed(s), "Dashed")
                .clicked()
            {
                edit = link.props.toggle_dash(s);
            }
            remove = single && ui.add(Destructive.button("Remove", p).compact()).clicked();
        });
        if remove {
            return self.remove_block_item(s);
        }
        if let Some(color) = link.props.stroke_picker(ui, s, "Line") {
            edit = link.props.set_stroke(s, &color);
        }
        if edit.is_some() {
            panel.view.focus = Some(format!("#link{i}"));
        }
        self.link_neighbors(ui, i);
        edit
    }

    fn link_neighbors(&mut self, ui: &mut Ui, i: usize) {
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            let link = &self.links[i];
            let mut select = None;
            for node in [link.from, link.to] {
                if ui
                    .selectable_label(false, short(&self.nodes[node].name, 18))
                    .clicked()
                {
                    select = Some(node);
                }
                if node == link.from {
                    ui.label(link.arrow.connection_mark());
                }
            }
            if let Some(node) = select {
                self.focus(Some(Pick::from(node)));
                self.board.reveal = true;
            }
        });
    }
}
