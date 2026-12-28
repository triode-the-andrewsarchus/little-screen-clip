//! Creation and scope changes use the same path edits across all three views.
use super::*;
use clip_ui::buttons::{ButtonRole::Secondary, toggle};
use drawing::plane::Page;

impl Tools {
    pub(in crate::text_editor::builder::graph) fn declare(&self, id: &str, name: &str) -> String {
        let mut out = format!("{id}: {}", quoted_text(name));
        if !matches!(self.shape, "" | "rectangle") {
            out.push_str(&format!(" {{ shape: {} }}", self.shape));
        }
        out
    }

    fn link_options(&mut self, ui: &mut Ui, p: &AppPalette, message: &mut String) {
        let arrow = match self.arrow {
            Arrow::Forward => "→",
            Arrow::Reverse => "←",
            Arrow::Both => "↔",
            Arrow::Line => "—",
        };
        let summary = if self.dashed { "Dashed" } else { "New link" };
        let button = ui
            .add(
                Secondary
                    .button(format!("{arrow}  {summary}  ▾"), p)
                    .compact(),
            )
            .on_hover_text("Choose direction, label and style for new links");
        egui::Popup::menu(&button)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_min_width(258.);
                ui.strong("New connections");
                ui.horizontal(|ui| {
                    self.arrow.choose(ui, "d2_new_dir");
                    toggle(ui, &mut self.dashed, "Dashed");
                });
                field(ui, message, "Optional label", 252.);
                ui.small("Drag from the starting item to its destination.");
            });
    }
}

impl Graph {
    pub(in crate::text_editor::builder::graph) fn d2_surface(
        &mut self,
        ui: &mut Ui,
        view: &mut View,
        page: Page<'_>,
    ) -> Option<String> {
        let groups = self.d2.groups.iter().any(|v| *v);
        let mode = self.native_modes(ui, view, &page, false, groups);
        let add = ui
            .horizontal_wrapped(|ui| self.d2_create(ui, &page, view))
            .inner;
        let event = self.native_event(ui, view, &page, self.nodes.len(), native::Native::group);
        if let Some((edge, side, to)) = self.native.changed.take() {
            let next = self.rewire(page.source, edge, side, to)?;
            view.focus = Some(format!("#link{edge}"));
            return Some(next);
        }
        let edit = match event {
            None if std::mem::take(&mut self.native.remove) => self.remove_selected(page.source),
            Some(Gesture::Move(i, _, target)) => self.assign_to(page.source, i, target, view),
            Some(other) => self.event(page.source, other, view),
            None => None,
        };
        self.d2_status(ui, view);
        mode.or(add).or(edit)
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

    fn d2_create(&mut self, ui: &mut Ui, page: &Page<'_>, view: &mut View) -> Option<String> {
        let p = page.palette;
        let s = page.source;
        ui.spacing_mut().item_spacing.x = 5.;
        if let Some(shape) = palette::picker(ui, p, self.d2.shape, |_| true) {
            self.d2.shape = shape;
            self.native.name_focus = true;
        }
        let enter = text_field(
            ui,
            &mut self.name,
            "New name",
            &mut self.native.name_focus,
            148.,
            128,
        );
        let valid = self.nodes.len() < 64 && edit::valid(&self.name);
        let add = action(ui, p, "Add", valid);
        let selected = self.board.selected.and_then(|pick| match pick {
            Pick::Port(port) => Some(port),
            _ => None,
        });
        let after = ui
            .add_enabled(
                valid && self.can_link() && selected.is_some(),
                Secondary.button("Add after", p).compact(),
            )
            .on_disabled_hover_text("Select a predecessor and name the next item")
            .on_hover_text("Add a sibling and connect the selected item to it")
            .clicked();
        let inside = ui
            .add_enabled(
                valid && selected.is_some_and(|port| !self.nodes[port.node].table(s)),
                Secondary.button("Add inside", p).compact(),
            )
            .on_disabled_hover_text("Select a parent and name the new child")
            .on_hover_text("Give this shape a child, or add another item inside a group")
            .clicked();
        ui.separator();
        self.d2.link_options(ui, p, &mut self.message);
        let (id, next) = if inside {
            self.add_inside(s, selected?.node)
        } else if after || add || valid && enter {
            self.add(s, if after { selected } else { None })
        } else {
            return None;
        };
        view.focus = Some(id);
        Some(next)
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
            if view.schematic {
                ui.small("Drag from any node or field to connect   ·   Select a wire to edit it");
            } else {
                ui.small(self.artwork_hint());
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

impl Arrow {
    // Ports follow the direction of travel even for an authored reverse arrow.
    pub(super) fn connection_mark(self) -> &'static str {
        match self {
            Self::Line => "—",
            Self::Both => "↔",
            _ => "→",
        }
    }
}
