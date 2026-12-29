//! Selection refers to visible objects. Core edits expand their composition
//! so a caption moves with its owner without adding an extra selection box.
use super::*;

pub(super) fn roots(model: &Scene, ids: &[String]) -> Result<Vec<String>, String> {
    Ok(model
        .composition(ids)
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|item| item.container.is_none())
        .map(|item| item.id.clone())
        .collect())
}

impl DrawingEditor {
    pub(super) fn single(&self) -> Option<&Item> {
        let [id] = self.selected.as_slice() else {
            return None;
        };
        self.model
            .as_ref()?
            .items
            .iter()
            .find(|item| item.id == *id)
    }

    pub(super) fn reset_selection(&mut self) {
        self.bend = None;
        self.text_selection = None;
        self.text_draft = None;
        self.edit_error = None;
    }

    pub(super) fn pick(&mut self, model: &Scene, item: &Item, point: [f64; 2], shift: bool) {
        self.reset_selection();
        let batch = match roots(model, std::slice::from_ref(&item.id)) {
            Ok(batch) => batch,
            Err(error) => {
                self.edit_error = Some(error);
                return;
            }
        };
        if batch.iter().all(|id| self.selected.contains(id)) {
            if shift {
                self.selected.retain(|id| !batch.contains(id));
                return;
            }
        } else {
            if !shift {
                self.selected.clear();
            }
            for id in batch {
                if !self.selected.contains(&id) {
                    self.selected.push(id)
                }
            }
        }
        let owner = item
            .container
            .as_ref()
            .and_then(|id| model.items.iter().find(|i| i.id == *id))
            .unwrap_or(item);
        self.style = owner.style.clone();
        self.gesture = Some(Gesture::Move {
            start: point,
            current: point,
            ids: self.selected.clone(),
        });
    }

    pub(super) fn marquee(&mut self, model: &Scene, start: [f64; 2], end: [f64; 2], add: bool) {
        let mut ids = if add {
            self.selected.clone()
        } else {
            Vec::new()
        };
        for item in model
            .items
            .iter()
            .filter(|i| !i.locked && i.container.is_none())
        {
            let center = item.bounds.center();
            if (0..2).all(|k| (start[k].min(end[k])..=start[k].max(end[k])).contains(&center[k])) {
                ids.push(item.id.clone());
            }
        }
        match roots(model, &ids) {
            Ok(items) => {
                self.selected = items;
                if let Some(item) = self.single() {
                    self.style = item.style.clone();
                }
            }
            Err(error) => self.edit_error = Some(error),
        }
    }

    pub(super) fn selection_feedback(&self, painter: &egui::Painter, rect: Rect, accent: Color32) {
        let gesture = self.gesture.as_ref().or(self.ghost.as_ref());
        let by = match gesture {
            Some(Gesture::Move { start, current, .. }) => {
                [current[0] - start[0], current[1] - start[1]]
            }
            _ => [0.; 2],
        };
        if self.selected.is_empty() {
            return;
        }
        let mut groups = std::collections::HashMap::new();
        let labelled: std::collections::HashSet<_> = self
            .model
            .iter()
            .flat_map(|s| &s.items)
            .filter_map(|i| i.container.as_ref())
            .collect();
        for item in self.selected_items() {
            if item.is_connector() && matches!(gesture, Some(Gesture::Path(_))) {
                continue;
            }
            let points = if item.is_connector() {
                self.connection_outline(item, by, rect)
            } else {
                let b = match gesture {
                    Some(Gesture::Resize { id, current, .. }) if id == &item.id => *current,
                    _ => item.bounds,
                };
                [
                    [0., 0.],
                    [b.width, 0.],
                    [b.width, b.height],
                    [0., b.height],
                    [0., 0.],
                ]
                .map(|point| {
                    let [x, y] = b.to_world(point);
                    self.camera.screen([x + by[0], y + by[1]], rect)
                })
                .to_vec()
            };
            if let Some(group) = &item.group {
                let area = groups.entry(group).or_insert(Rect::NOTHING);
                *area = area.union(Rect::from_points(&points));
            }
            if item.kind != Kind::Arrow || !labelled.contains(&item.id) {
                painter.add(egui::Shape::line(points, egui::Stroke::new(1.5, accent)));
            }
        }
        for area in groups.values().filter(|area| area.intersects(rect)) {
            let area = area.expand(6.);
            let stroke = egui::Stroke::new(1., accent);
            if area.size().max_elem() < rect.size().max_elem() * 2. {
                let path = [
                    area.left_top(),
                    area.right_top(),
                    area.right_bottom(),
                    area.left_bottom(),
                    area.left_top(),
                ];
                painter.extend(egui::Shape::dashed_line(&path, stroke, 5., 4.));
            } else {
                painter.rect_stroke(area, 0., stroke, egui::StrokeKind::Outside);
            }
        }
    }

    /// The two ends can follow different boxes. Keep the selection highlight
    /// on the actual path when a marquee includes only one of those boxes.
    fn connection_outline(&self, item: &Item, by: [f64; 2], rect: Rect) -> Vec<egui::Pos2> {
        let ends = item.attachments.each_ref().map(|id| {
            if id.as_ref().is_some_and(|id| !self.selected.contains(id)) {
                [0.; 2]
            } else {
                by
            }
        });
        item.points
            .iter()
            .enumerate()
            .map(|(i, point)| {
                let [x, y] = item.bounds.to_world(*point);
                let [dx, dy] = if i == 0 || ends[0] == ends[1] {
                    ends[0]
                } else if i + 1 == item.points.len() {
                    ends[1]
                } else {
                    by
                };
                self.camera.screen([x + dx, y + dy], rect)
            })
            .collect()
    }

    pub(super) fn can_label(&self) -> bool {
        let (Some(item), Some(model)) = (self.single(), &self.model) else {
            return false;
        };
        (item.is_shape() || (item.kind == Kind::Arrow && model.route(&item.id).is_ok()))
            && self.text_draft.is_none()
            && matches!(model.text_info(&item.id), Ok(None))
    }

    pub(super) fn double_click(&mut self, model: &Scene) {
        if self.tool.is_some() || self.busy() {
            return;
        }
        if self.can_label() {
            self.new_text([0.; 2], self.selected.first().cloned());
        } else if let Some(item) = self.single()
            && model.text_info(&item.id).ok().flatten().is_some()
        {
            // The first click may already have opened this draft. Retain
            // its identity so Apply and Cancel do not reopen it next frame.
            if self.text_draft.is_none() {
                self.text_selection = None;
            }
            self.layers_open = false;
            self.text_focus = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selecting_and_toggling_labels_is_atomic_with_their_owners() {
        let model = Arc::new(
            Scene::parse(include_str!(
                "../../../../docs/examples/diagrams/drawing.excalidraw"
            ))
            .unwrap(),
        );
        let mut editor = DrawingEditor {
            model: Some(model.clone()),
            ..Default::default()
        };
        let item = |name: &str| model.items.iter().find(|i| i.id == name).unwrap();
        editor.pick(&model, item("capture-label"), [90., 95.], false);
        assert_eq!(editor.selected, ["capture"]);
        assert_eq!(editor.style.fill, "#d0ebff");
        editor.pick(&model, item("explore"), [400., 95.], true);
        assert_eq!(editor.selected, ["capture", "explore"]);
        assert!(editor.single().is_none());
        editor.pick(&model, item("capture-label"), [90., 95.], true);
        assert_eq!(editor.selected, ["explore"]);
    }
}
