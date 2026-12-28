//! Native, structural and matrix views share one set of edit proposals.
use super::*;
use canvas::View;

impl Graph {
    pub(in crate::text_editor::builder::graph) fn report_block<T>(
        &mut self,
        result: Result<T, &'static str>,
    ) -> Option<T> {
        result
            .map_err(|message| self.note = Some(message.into()))
            .ok()
    }

    pub(super) fn remove_block_item(&mut self, s: &str) -> Option<String> {
        let regions = self.regions.as_ref()?;
        if let Some(i) = self.selected {
            let proposal = regions.remove_link(s, &self.links[i]);
            return self.report_block(proposal);
        }
        let span = if let Some(i) = regions.active {
            regions.empty(s, i)
        } else {
            self.removable(s, self.selected_node?)
        };
        if let Some(span) = span {
            return Some(replace(s, span, ""));
        }
        self.note = Some(
            "Remove connections or move members first. Keep shared declarations in Source.".into(),
        );
        None
    }

    pub(in crate::text_editor::builder::graph) fn block_gesture(
        &mut self,
        ui: &mut Ui,
        view: &mut View,
        s: &str,
        event: Option<Gesture>,
    ) -> Option<String> {
        let edit = if let Some((i, side, to)) = self.native.changed.take() {
            let proposal = self.reattach(s, i, side, to.node);
            let next = self.report_block(proposal);
            if next.is_some() {
                view.focus = Some(format!("#link{i}"));
            }
            next
        } else if std::mem::take(&mut self.native.remove) {
            self.remove_block_item(s)
        } else {
            event.and_then(|event| self.event(s, event, view))
        };
        if let Some(note) = &self.note {
            ui.colored_label(ui.visuals().warn_fg_color, note);
        } else if [&self.rename, &self.name, &self.message]
            .iter()
            .any(|s| s.contains(['"', '\\']))
        {
            ui.small("Use Source for labels with double quotes or backslashes.");
        } else if self.board.connect.is_some() {
            ui.small("Choose a destination or use the arrow keys and Enter   ·   Esc cancels");
        } else if self.board.moving {
            ui.small("Drag into a group or lane   ·   Drag out to clear assignment   ·   Turn off Assign to connect");
        } else if self.selected.is_some_and(|i| self.links[i].line.is_none()) {
            ui.small("Split this statement to edit each link separately.");
        } else if self.selected.is_some() && !view.schematic && !view.matrix {
            ui.small("Drag an end circle to reconnect   ·   Name a node and choose Insert to add it here");
        } else if !view.matrix {
            if view.schematic {
                ui.small("Drag to connect   ·   Drop a node on a heading to assign it");
            } else {
                ui.small("Drag or press C to connect   ·   Double-click or F2 to edit   ·   Drag paper to pan   ·   Scroll to zoom");
            }
        }
        edit
    }
}
