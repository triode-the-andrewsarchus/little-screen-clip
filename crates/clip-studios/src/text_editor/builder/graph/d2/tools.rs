//! Creation and scope changes use the same path edits across all three views.
use super::*;

impl palette::Create {
    pub(in crate::text_editor::builder::graph) fn declare(&self, id: &str, name: &str) -> String {
        let mut out = format!("{id}: {}", quoted_text(name));
        if !matches!(self.shape, "" | "rectangle") {
            out.push_str(&format!(" {{ shape: {} }}", self.shape));
        }
        out
    }
}

impl Graph {
    pub(in crate::text_editor::builder::graph) fn d2_gesture(
        &mut self,
        ui: &mut Ui,
        view: &mut View,
        s: &str,
        event: Option<Gesture>,
    ) -> Option<String> {
        if let Some((edge, side, to)) = self.reconnect_target(&event) {
            let next = self.rewire(s, edge, side, to)?;
            view.focus = Some(format!("#link{edge}"));
            return Some(next);
        }
        let edit = match event {
            None if std::mem::take(&mut self.native.remove) => self.remove_selected(s),
            Some(Gesture::Move(i, _, target)) => self.assign_to(s, i, target, view),
            Some(other) => self.event(s, other, view),
            None => None,
        };
        self.d2_status(ui, view);
        edit
    }

    fn remove_selected(&mut self, s: &str) -> Option<String> {
        let line = match self.board.selected? {
            Pick::Port(p) => self.removable_d2(s, p),
            Pick::Link(i) => self.links[i].line.clone(),
        };
        if let Some(line) = line {
            return Some(replace(s, line, ""));
        }
        self.note = Some(
            "Only standalone declarations without dependents or comments can be removed.".into(),
        );
        None
    }

    pub(super) fn assign_to(
        &mut self,
        s: &str,
        i: usize,
        target: Option<usize>,
        view: &mut View,
    ) -> Option<String> {
        match self.reparent(s, i, target) {
            Ok((id, next)) => {
                view.focus = Some(id);
                Some(next)
            }
            Err(reason) => {
                self.note = Some(reason.into());
                None
            }
        }
    }

    fn d2_status(&self, ui: &mut Ui, view: &View) {
        if let Some(note) = &self.note {
            ui.colored_label(ui.visuals().warn_fg_color, note);
        } else if self.d2.omitted > 0 {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!(
                    "{} require Source. Use Ports to select explicit links.",
                    units(self.d2.omitted, "statement")
                ),
            );
        } else if self.board.connect.is_some() {
            ui.small("Choose a destination or use the arrow keys and Enter   ·   Escape cancels");
        } else if self.board.moving {
            ui.small("Drag into a group or onto blank paper for the root   ·   Turn off Assign to connect");
        } else if !view.matrix {
            if !view.schematic {
                ui.small(self.artwork_hint());
            } else if self.board.editable_ends.contains(&true) {
                ui.small(
                    "Drag an end circle onto a node or table field to reconnect   ·   Esc cancels",
                );
            } else {
                ui.small("Drag from any node or field to connect   ·   Select a wire to edit it");
            }
        }
    }

    fn artwork_hint(&self) -> String {
        if let Some(Pick::Link(i)) = self.board.selected {
            return if self.d2.edges[i].shared {
                "Split chain to reconnect shared ends   ·   Double-click to edit the shared caption"
            } else {
                "Reconnect with the endpoint menus or drag an end circle   ·   Double-click to edit"
            }
            .into();
        }
        match self.native.hover {
            Some(Pick::Link(i)) => {
                let link = &self.links[i];
                let [a,b] = link.ports().map(|port| short(&self.endpoint_title(port), 25));
                let symbol = link.arrow.connection_mark();
                format!("{a} {symbol} {b}   ·   Select to edit endpoints and style")
            }
            Some(Pick::Port(p)) => format!(
                "{}   ·   Drag to connect   ·   Double-click to edit",
                short(&self.endpoint_title(p), 38)
            ),
            None => "Drag or press C to connect   ·   Double-click or F2 to edit   ·   Drag paper to pan   ·   Scroll to zoom".into(),
        }
    }
}
