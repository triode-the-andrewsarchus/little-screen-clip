//! A compact route to coincident scores and dense diagrams. Horizontal
//! drags share the plot's rounding, keyboard controls and cancel behavior.
use super::*;

impl Radar {
    pub(in super::super) fn table(
        &mut self,
        ui: &mut Ui,
        view: &View,
        p: &AppPalette,
    ) -> Option<Edit> {
        let mut change = None;
        let cols = self.doc.curves.len();
        let width = ((ui.available_width() - 152.) / cols as f32 - 8.).clamp(107., 180.);
        let height = drawing::height(ui, view);
        egui::ScrollArea::both()
            .id_salt("radar_scores")
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let grid = egui::Grid::new("radar_matrix")
                    .spacing(vec2(6., 5.))
                    .show(ui, |ui| {
                        ui.strong("Axis");
                        for i in 0..cols {
                            let curve = &self.doc.data.curves[i];
                            let caption = short(&curve.label, (width / 8.) as usize);
                            let button =
                                selection_button(None, caption, i == self.selected.series, p);
                            if ui
                                .add_sized([width, 29.], button)
                                .on_hover_text(&curve.label)
                                .clicked()
                            {
                                self.select(Point {
                                    series: i,
                                    ..self.selected
                                });
                                self.fields.focus_cell = true;
                            }
                        }
                        ui.end_row();
                        for axis in 0..self.doc.axes.len() {
                            let name = &self.doc.data.axes[axis].label;
                            let button = selection_button(
                                None,
                                short(name, 17),
                                axis == self.selected.axis,
                                p,
                            );
                            if ui
                                .add_sized([133., 30.], button)
                                .on_hover_text(name)
                                .clicked()
                            {
                                self.select(Point {
                                    axis,
                                    ..self.selected
                                });
                                self.fields.focus_cell = true;
                            }
                            for series in 0..cols {
                                let point = Point { series, axis };
                                if let Some(edit) = self.cell(ui, p, point, width) {
                                    change = Some(edit);
                                }
                            }
                            ui.end_row();
                        }
                    });
                // Keep keyboard focus on the table while changing selection.
                // Moving focus to every next button loses rapid arrow repeats.
                let response = ui.interact(
                    grid.response.rect,
                    ui.make_persistent_id("score_cursor"),
                    Sense::focusable_noninteractive(),
                );
                if std::mem::take(&mut self.fields.focus_cell) && !response.has_focus() {
                    response.request_focus();
                }
                if self.drag.is_none() && change.is_none() {
                    change = self.keyboard(ui, &response, true);
                }
            });
        change
    }

    fn cell(&mut self, ui: &mut Ui, p: &AppPalette, point: Point, width: f32) -> Option<Edit> {
        let v = self.visible_score(point);
        let button = selection_button(
            None,
            compact_number(v, width - 10.),
            self.selected == point,
            p,
        )
        .sense(Sense::CLICK | Sense::DRAG);
        let response = ui
            .add_sized([width, 34.], button)
            .on_hover_cursor(CursorIcon::ResizeHorizontal);
        let r = response.rect.shrink(3.);
        let size = vec2(r.width() * self.doc.extent.fraction(v).clamp(0., 1.), 3.);
        let bar = Rect::from_min_size(r.left_bottom() - vec2(0., size.y), size);
        let ink = if self.selected == point {
            WorkbenchColors::from_palette(p).panel
        } else {
            drawing::series(p, point.series)
        };
        ui.painter().rect_filled(bar, 1., ink);
        if let Some(at) = drawing::press(ui, &response) {
            self.begin(Hit::Score(point), at, &response);
            self.fields.focus_cell = true;
        }
        if self.selected != point {
            return None;
        }
        if self.fields.focus_cell {
            response.scroll_to_me(None);
        }
        self.gesture(ui, &response, None)
    }
}
