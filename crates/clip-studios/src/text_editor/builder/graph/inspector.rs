//! Source navigation, labels and endpoints shared across native graph editors.
use super::*;
use clip_ui::buttons::ButtonRole::Secondary;

pub(super) fn split_button(ui: &mut Ui, p: &AppPalette) -> bool {
    ui.horizontal_wrapped(|ui| {
        let split = ui
            .add(Secondary.button("Split chain", p).compact())
            .on_hover_text("Make separate statements, keeping every link’s label and style")
            .clicked();
        ui.weak("Shared caption and style");
        split
    })
    .inner
}

impl Graph {
    pub(super) fn inspector_heading(
        &mut self,
        ui: &mut Ui,
        panel: &mut drawing::Inspector<'_>,
        heading: &str,
        range: Option<Range<usize>>,
    ) -> bool {
        let leave = ui
            .horizontal_wrapped(|ui| {
                ui.strong(heading);
                if let Some(span) = range {
                    panel.line(ui, span);
                }
                ui.add(Secondary.button("Outline", panel.palette).compact())
                    .clicked()
            })
            .inner;
        if leave {
            self.focus(None);
        }
        leave
    }

    pub(super) fn directory_filter(&mut self, ui: &mut Ui, hint: &str) -> String {
        outline_heading(ui, "node", self.nodes.len(), self.links.len());
        ui.add(
            egui::TextEdit::singleline(&mut self.filter)
                .hint_text(hint)
                .desired_width(f32::INFINITY)
                .char_limit(96),
        );
        self.filter.trim().to_lowercase()
    }

    /// End the filtered outline with links and reveal the selection, even
    /// if the view needs to pan to a different part of the document.
    pub(super) fn finish_directory(&mut self, ui: &mut Ui, filter: &str, mut pick: Option<Pick>) {
        if !self.links.is_empty() {
            ui.separator();
            self.paths(ui, filter, &mut pick);
        }
        if let Some(item) = pick {
            self.focus(Some(item));
            self.board.reveal = true;
        }
    }

    fn paths(&self, ui: &mut Ui, filter: &str, pick: &mut Option<Pick>) {
        for (i, link) in self.links.iter().enumerate() {
            let [a, b] = link.ports().map(|p| self.endpoint_title(p));
            let symbol = link.arrow.connection_mark();
            let long = format!("{a} {symbol} {b}  {}", link.label);
            if !filter.is_empty() && !long.to_lowercase().contains(filter) {
                continue;
            }
            let label = format!("{} {symbol} {}", short(&a, 15), short(&b, 15));
            ui.horizontal(|ui| {
                if ui
                    .selectable_label(false, label)
                    .on_hover_text(long)
                    .clicked()
                {
                    *pick = Some(Pick::Link(i));
                }
                if !link.label.is_empty() {
                    ui.weak(short(&link.label, 10));
                }
            });
        }
    }

    pub(super) fn title_form(
        &mut self,
        ui: &mut Ui,
        p: &AppPalette,
        locked: bool,
        current: &str,
    ) -> bool {
        if locked {
            self.native.rename_focus = false;
            ui.weak("Edit this formatted or computed label in Source.");
            return false;
        }
        ui.horizontal_wrapped(|ui| {
            let width = (ui.available_width() - 80.).clamp(96., 276.);
            let enter = text_field(
                ui,
                &mut self.rename,
                "Label",
                &mut self.native.rename_focus,
                width,
                240,
            );
            let clear =
                self.rename.trim().is_empty() && matches!(self.board.selected, Some(Pick::Link(_)));
            let valid = (clear || self.valid_title(&self.rename)) && self.rename.trim() != current;
            action(ui, p, "Apply", valid) || valid && enter
        })
        .inner
    }

    pub(super) fn endpoint_fields(
        &self,
        ui: &mut Ui,
        i: usize,
        enabled: [bool; 2],
    ) -> Option<(usize, Port)> {
        let link = &self.links[i];
        let [a, b] = link.ports();
        let (left, right) = link.arrow.endpoints(a, b);
        let labels = match link.arrow {
            Arrow::Forward => ["From", "To"],
            Arrow::Reverse => ["To", "From"],
            Arrow::Line | Arrow::Both => ["End A", "End B"],
        };
        for (side, port) in [left, right].into_iter().enumerate() {
            if let Some(pick) = self.endpoint_picker(ui, port, labels[side], enabled[side]) {
                return Some((side, pick));
            }
        }
        None
    }

    fn endpoint_picker(&self, ui: &mut Ui, port: Port, label: &str, enabled: bool) -> Option<Port> {
        let mut result = None;
        ui.add_enabled_ui(enabled, |ui| {
            ui.horizontal(|ui| {
                ui.add_sized([55., 20.], egui::Label::new(label));
                let width = (ui.available_width() - 6.).clamp(108., 267.);
                egui::ComboBox::from_id_salt(("graph_end", label))
                    .width(width)
                    .selected_text(short(&self.endpoint_title(port), 28))
                    .show_ui(ui, |ui| {
                        for (node, n) in self.nodes.iter().enumerate() {
                            let options =
                                std::iter::once(None).chain((0..n.members.len()).map(Some));
                            for row in options {
                                let item = Port { node, row };
                                let label = if let Some(i) = row {
                                    format!("    {}", n.members[i].key)
                                } else {
                                    n.name.clone()
                                };
                                if ui
                                    .selectable_label(item == port, short(&label, 32))
                                    .on_hover_text(&self.endpoint(item).id)
                                    .clicked()
                                    && item != port
                                {
                                    result = Some(item);
                                }
                            }
                        }
                    });
            });
        })
        .response
        .on_disabled_hover_text("Split the chain or edit indexed connections in Source");
        result
    }
}
