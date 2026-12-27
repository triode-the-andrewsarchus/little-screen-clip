//! Topmost-first list; bound labels represent their owners here too.
use super::*;
use clip_ui::ui_appearance::WorkbenchColors;
use std::collections::HashMap;

#[derive(Clone)]
struct LayerDrop(String);

impl DrawingEditor {
    pub(in super::super) fn layers_panel(
        &mut self,
        ui: &mut egui::Ui,
        palette: &AppPalette,
        canvas: Rect,
    ) {
        ui.horizontal(|ui| {
            ui.strong("Layers");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        ButtonRole::Secondary
                            .button("Properties", palette)
                            .compact(),
                    )
                    .clicked()
                {
                    self.layers_open = false;
                }
            });
        });
        ui.add_space(5.);
        ui.add(
            egui::TextEdit::singleline(&mut self.layer_filter)
                .desired_width(f32::INFINITY)
                .hint_text("Find by name, type or ID"),
        );
        ui.add_space(4.);
        ui.weak("Drag to reorder · double-click to center");
        ui.add_space(3.);
        let Some(model) = self.model.clone() else {
            return;
        };
        let query = self.layer_filter.trim().to_lowercase();
        let mut rows = rows(&model, &query);
        if rows.is_empty() {
            ui.weak(if query.is_empty() {
                "Draw an object to begin."
            } else {
                "No matching objects."
            });
            return;
        }
        rows.reverse();
        let height = 32.;
        egui::ScrollArea::vertical()
            .id_salt("drawing_layers")
            .auto_shrink([false; 2])
            .min_scrolled_height(0.)
            .show_rows(ui, height, rows.len(), |ui, range| {
                for (item, label) in &rows[range] {
                    ui.push_id(&item.id, |ui| {
                        let button = selection_button(
                            Some(icon(item)),
                            label.as_str(),
                            self.selected.contains(&item.id),
                            palette,
                        )
                        .sense(egui::Sense::click_and_drag())
                        .truncate()
                        .min_size(egui::vec2(ui.available_width(), height));
                        let r = ui
                            .add_enabled(!item.locked && !self.busy(), button)
                            .on_disabled_hover_text("Locked or applying an edit");
                        if r.enabled() {
                            self.layer_row(ui, r, item, &model, canvas, palette);
                        }
                    });
                }
            });
    }

    fn layer_row(
        &mut self,
        ui: &mut egui::Ui,
        r: egui::Response,
        item: &Item,
        model: &Scene,
        canvas: Rect,
        palette: &AppPalette,
    ) {
        let dragging = r.drag_started();
        if r.clicked() || (dragging && !self.selected.contains(&item.id)) {
            let shift = ui.input(|i| i.modifiers.shift);
            self.choose_tool(None, false, ui.ctx());
            if !shift {
                self.selected.clear();
            }
            self.pick(model, item, item.bounds.center(), shift);
            self.gesture = None;
            if r.double_clicked() && self.camera.scale > 0. {
                self.camera
                    .pan(canvas.center() - self.camera.screen(item.bounds.center(), canvas));
            }
        }
        if item.can_stack() {
            self.layer_drop(ui, &r, item, palette);
        }
        let suffix = if item.group.is_some() {
            " · grouped"
        } else {
            ""
        };
        r.on_hover_cursor(if item.can_stack() {
            egui::CursorIcon::Grab
        } else {
            egui::CursorIcon::PointingHand
        })
        .on_hover_text(format!("{} · {}{suffix}", item.kind.as_str(), item.id));
    }
    fn layer_drop(
        &mut self,
        ui: &mut egui::Ui,
        r: &egui::Response,
        item: &Item,
        palette: &AppPalette,
    ) {
        r.dnd_set_drag_payload(LayerDrop(item.id.clone()));
        if !self.selected.contains(&item.id)
            && r.dnd_hover_payload::<LayerDrop>().is_some()
            && let Some(pointer) = ui.input(|i| i.pointer.hover_pos())
        {
            let above = pointer.y < r.rect.center().y;
            let y = if above { r.rect.top() } else { r.rect.bottom() };
            ui.painter().hline(
                r.rect.x_range(),
                y,
                (3., WorkbenchColors::from_palette(palette).accent),
            );
            if let Some(drop) = r.dnd_release_payload::<LayerDrop>()
                && self.selected.contains(&drop.0)
            {
                self.layer_action(
                    LayerAction::Beside {
                        target: item.id.clone(),
                        above,
                    },
                    ui.ctx(),
                );
            }
        }
    }
}
fn icon(item: &Item) -> Icon {
    if item.locked {
        return Icon::Lock;
    }
    if item.group.is_some() {
        return Icon::Folder;
    }
    match item.kind {
        Kind::Arrow => Icon::ArrowRight,
        Kind::Line => Icon::ShapeLine,
        Kind::Text => Icon::Type,
        Kind::Image => Icon::Image,
        Kind::Freedraw => Icon::Pencil,
        Kind::Diamond => Icon::ShapeDiamond,
        Kind::Ellipse => Icon::ShapeCircle,
        _ => Icon::ShapeRect,
    }
}
fn rows<'a>(model: &'a Scene, query: &str) -> Vec<(&'a Item, String)> {
    let labels: HashMap<_, _> = model
        .items
        .iter()
        .filter_map(|i| Some((i.container.as_ref()?, i.text.as_deref()?)))
        .collect();
    let mut counts = HashMap::<&str, usize>::new();
    model
        .items
        .iter()
        .filter(|i| i.container.is_none())
        .filter_map(|item| {
            let kind = item.kind.as_str();
            let ordinal = counts.entry(kind).or_default();
            *ordinal += 1;
            let text = item
                .text
                .as_deref()
                .or_else(|| labels.get(&item.id).copied())
                .unwrap_or("")
                .trim();
            let title = text
                .lines()
                .next()
                .map(str::to_owned)
                .unwrap_or_else(|| object_name(item, *ordinal, &labels));
            if !query.is_empty()
                && ![text, kind, &item.id, &title]
                    .into_iter()
                    .any(|s| s.to_lowercase().contains(query))
            {
                return None;
            }
            Some((item, title))
        })
        .collect()
}

fn object_name(item: &Item, ordinal: usize, labels: &HashMap<&String, &str>) -> String {
    if let [Some(from), Some(to)] = item
        .attachments
        .each_ref()
        .map(|id| labels.get(id.as_ref()?)?.lines().next())
    {
        let short = |text: &str| text.chars().take(28).collect::<String>();
        return format!("{} → {}", short(from), short(to));
    }
    let kind = match item.kind {
        Kind::Freedraw => "Pencil stroke",
        Kind::Rectangle => "Rectangle",
        Kind::Ellipse => "Ellipse",
        Kind::Diamond => "Diamond",
        Kind::Arrow => "Arrow",
        Kind::Line => "Line",
        Kind::Image => "Image",
        Kind::Text => "Text",
        _ => item.kind.as_str(),
    };
    format!("{kind} {ordinal}")
}

#[cfg(test)]
mod tests {
    use super::*;
    const SOURCE: &str = include_str!("../../../../../docs/examples/diagrams/drawing.excalidraw");

    #[test]
    fn layer_search_resolves_bound_text_to_its_object_and_finds_types_and_ids() {
        let model = Scene::parse(SOURCE).unwrap();
        assert_eq!(rows(&model, "").len(), 6);
        let matches = rows(&model, "capture");
        assert_eq!(matches.len(), 2);
        assert_eq!(matches[0].0.id, "capture");
        assert_eq!(matches[0].1, "Capture");
        assert_eq!(rows(&model, "ellipse")[0].0.id, "explore");
        assert_eq!(rows(&model, "connect")[0].0.kind, Kind::Arrow);
        assert_eq!(rows(&model, "connect")[0].1, "Capture → Explore");
        assert!(rows(&model, "unmatched").is_empty());
    }

    #[test]
    fn duplicate_selects_only_the_copied_roots_and_preserves_arrangement_choices() {
        let model = Arc::new(Scene::parse(SOURCE).unwrap());
        let mut editor = DrawingEditor {
            model: Some(model.clone()),
            selected: vec!["capture".into(), "explore".into(), "connection".into()],
            ..Default::default()
        };
        assert_eq!(editor.arrangeable_count(), 2);
        let command: Action = Change::Layers {
            ids: editor.selected.clone(),
            action: LayerAction::Duplicate([12., 12.]),
        }
        .into();
        let update = edit_source(model, command.clone()).unwrap();
        assert!(update.publish);
        editor.accept_edit(command, &update.scene);
        let originals = &update.scene.items[..8];
        assert_eq!(editor.selected.len(), 3);
        assert!(
            originals
                .iter()
                .all(|item| !editor.selected.contains(&item.id))
        );
        assert_eq!(
            selection::roots(&update.scene, &editor.selected).unwrap(),
            editor.selected
        );
        editor.model = Some(update.scene);
        assert_eq!(editor.arrangeable_count(), 2);
    }
}
