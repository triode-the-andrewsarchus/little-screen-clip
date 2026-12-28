//! Build the outline on the same worker as the source index. The picker
//! covers the whole document even when only a few nodes fit on the canvas.
use super::*;
use crate::text_editor::builder::{short, text_field};
use clip_ui::{
    buttons::selection_button,
    icons::Icon,
    ui_ext::{selectable_text_row, selectable_text_row_height},
};
use egui::{Key, Modifiers, ScrollArea, Ui};

pub(super) struct Row {
    target: Target,
    caption: String,
    terms: String,
}

impl Row {
    pub(super) fn index(model: &Editable) -> Vec<Self> {
        let nodes = model.nodes.iter().map(|node| {
            let caption = if node.label == node.id {
                node.id.clone()
            } else {
                format!("{} · {}", node.id, node.label)
            };
            Self::new(Target::Node(node.id.clone()), caption)
        });
        let links = model.edges.iter().map(|edge| {
            let mut caption = format!("{} → {}", edge.from, edge.to);
            if !edge.label.is_empty() {
                caption.push_str(" · ");
                caption.push_str(&edge.label);
            }
            Self::new(Target::Edge(edge.id.clone()), caption)
        });
        nodes.chain(links).collect()
    }

    fn new(target: Target, caption: String) -> Self {
        Self {
            target,
            terms: caption.to_lowercase(),
            caption: caption.replace(['\n', '\r'], " "),
        }
    }

    fn show(&self, ui: &mut Ui, selected: bool, h: f32) -> bool {
        selectable_text_row(ui, short(&self.caption, 125), selected, h)
            .on_hover_text(&self.caption)
            .clicked()
    }
}

#[derive(Default)]
pub(super) struct Finder {
    query: String,
    pub(super) open: bool,
    focus: bool,
    hot: usize,
}

impl Finder {
    pub(super) fn button(&mut self, ui: &mut Ui, palette: &AppPalette, shortcut: bool) {
        let clicked = ui
            .add(selection_button(
                Some(Icon::Search),
                "Find",
                self.open,
                palette,
            ))
            .on_hover_text("Find a step or an arrow by name or ID  ·  Ctrl+F")
            .clicked();
        if clicked && self.open {
            *self = Self::default();
        } else if clicked
            || (shortcut && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)))
        {
            self.open = true;
            self.focus = true;
        }
    }

    fn results<'a>(&self, model: &'a Model, link: Option<&Link>) -> Vec<&'a Row> {
        let query = self.query.to_lowercase();
        let terms: Vec<_> = query.split_whitespace().collect();
        model
            .outline
            .iter()
            .filter(|row| {
                link.is_none_or(|link| matches!(&row.target, Target::Node(id) if link.accepts(id)))
            })
            .filter(|row| terms.iter().all(|term| row.terms.contains(term)))
            .collect()
    }

    fn search(&mut self, ui: &mut Ui, model: &Model, link: Option<&Link>) -> Option<Target> {
        let old = self.query.clone();
        let mut move_by = 0isize;
        if ui.is_enabled() {
            ui.input_mut(|i| {
                if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                    move_by = -1;
                } else if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                    move_by = 1;
                }
            });
        }
        let enter = text_field(
            ui,
            &mut self.query,
            "Find by label or ID",
            &mut self.focus,
            ui.available_width(),
            128,
        );
        let matches = self.results(model, link);
        if matches.is_empty() {
            self.hot = 0;
            ui.weak(if link.is_some() {
                "No available steps"
            } else {
                "No matching steps or arrows"
            });
            return None;
        }
        if self.query != old {
            self.hot = 0;
        }
        self.hot = self
            .hot
            .saturating_add_signed(move_by)
            .min(matches.len() - 1);
        ui.small(format!(
            "{} of {}   ·   ↑ ↓ move   ·   Enter selects",
            self.hot + 1,
            matches.len()
        ));
        if enter {
            return Some(matches[self.hot].target.clone());
        }
        let h = selectable_text_row_height(ui, 26.);
        let mut scroll = ScrollArea::vertical()
            .id_salt("mermaid_results")
            .auto_shrink([false, false]);
        if old != self.query {
            scroll = scroll.vertical_scroll_offset(0.);
        }
        if move_by != 0 {
            let top = (h + ui.spacing().item_spacing.y) * self.hot as f32;
            let desired = top - (ui.available_height() - h) * 0.5;
            scroll = scroll.vertical_scroll_offset(desired.max(0.));
        }
        scroll
            .show_rows(ui, h, matches.len(), |ui, rows| {
                rows.into_iter().find_map(|i| {
                    let row = matches[i];
                    row.show(ui, i == self.hot, h).then(|| row.target.clone())
                })
            })
            .inner
    }
}

impl MermaidEditor {
    pub(super) fn outline_panel(&mut self, ui: &mut Ui, palette: &AppPalette) {
        let Some(model) = self.model.clone() else {
            return;
        };
        let mut close = false;
        if let Some(link) = &self.link {
            ui.strong(link.prompt());
            close = ui
                .add(ButtonRole::Secondary.button("Cancel connection", palette))
                .clicked();
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.strong("Find in flowchart");
                close = ui
                    .add(ButtonRole::Secondary.button("Done", palette).compact())
                    .clicked();
            });
        }
        if close {
            self.cancel();
        } else if let Some(target) = self.finder.search(ui, &model, self.link.as_ref()) {
            self.choose(Some(target), true);
            if let Some(id) = self.focus {
                ui.memory_mut(|m| m.request_focus(id));
            }
        }
    }

    pub(super) fn nearby(&mut self, ui: &mut Ui, model: &Model) {
        ui.separator();
        let (nodes, links) = model.outline.split_at(model.editable.nodes.len());
        for (title, items) in [("Nodes", nodes), ("Relationships", links)] {
            ui.horizontal(|ui| {
                ui.strong(title);
                ui.weak(items.len().to_string());
            });
            let height = selectable_text_row_height(ui, 26.);
            for row in items.iter().take(8) {
                if row.show(ui, self.selected.as_ref() == Some(&row.target), height) {
                    self.choose(Some(row.target.clone()), true);
                }
            }
            if items.len() > 8 && ui.link("Find in all steps and arrows…").clicked() {
                self.finder.open = true;
                self.finder.focus = true;
            }
        }
    }
}
