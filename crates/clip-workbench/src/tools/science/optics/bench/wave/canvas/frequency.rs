//! Selection gestures and detector coordinates in the frequency probe.
use super::*;

impl Lab {
    pub(super) fn frequency_toolbar(&mut self, ui: &mut Ui) {
        let d = &mut self.display;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut d.layout, Layout::Compare, "Compare");
            ui.selectable_value(&mut d.layout, Layout::Detail, "Detail");
            if d.layout == Layout::Detail {
                egui::ComboBox::from_id_salt("frequency-view")
                    .selected_text(d.focus.name())
                    .show_ui(ui, |ui| {
                        use View::*;
                        for v in [
                            Input,
                            Filtered,
                            Selected,
                            Remainder,
                            Interference,
                            Recombined,
                        ] {
                            ui.selectable_value(&mut d.focus, v, v.name());
                        }
                    });
            }
            ui.checkbox(&mut d.show_padding, "Padding");
            if ui.small_button("Fit").clicked() {
                d.frequency.fit();
                d.object.fit();
            }
            ui.toggle_value(&mut self.job.paused, "Pause");
        });
    }

    pub(super) fn frequency_tile(
        &mut self,
        ui: &mut Ui,
        s: &Settings,
        r: &ResultSet,
        view: View,
        rect: Rect,
    ) {
        let tile = r.tile(view).or_else(|| self.frequency.tile(view));
        let Some(t) = tile else {
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                view.name(),
                FontId::proportional(12.),
                ui.visuals().weak_text_color(),
            );
            return;
        };
        let (map, clip, response) = self.display.frame(ui, r, t, rect, s.padding);
        let mark = map.gesture(clip, &response);
        let pressed = response.clicked() || response.dragged_by(PointerButton::Primary);
        if pressed {
            self.display.focus = view;
        }
        let p = ui.painter_at(clip);
        if view == View::Filtered {
            if let Some((a, b)) = mark {
                if pressed {
                    self.frequency.window.drag(a, b, map.grid.pitch_mm());
                    ui.ctx().request_repaint();
                } else {
                    r.hover(
                        response,
                        view,
                        display::nearest(map.grid, b),
                        s,
                        Pane::Explore,
                    );
                }
            }
            self.frequency.window.paint(&p, map);
            self.texture_guides(&p, map, s, r);
        } else if view.contribution() {
            if let Some((_, b)) = mark
                && pressed
            {
                self.frequency.probe = Some(map.grid.xy(display::nearest(map.grid, b)));
                ui.ctx().request_repaint();
            }
            let point = map.pos(self.frequency.probe.unwrap_or([0.; 2]));
            p.circle_stroke(point, 5., (2.5, Color32::BLACK));
            p.circle_stroke(point, 5., (1., GOLD));
        }
    }
}

impl selection::Window {
    fn paint(self, p: &egui::Painter, map: Map) {
        use selection::Shape;
        let circle = |point, r: f64| {
            let radius = (map.scale() * r as f32).clamp(1., 1e5);
            p.circle_stroke(map.pos(point), radius, (2.6, Color32::BLACK));
            p.circle_stroke(map.pos(point), radius, (1.35, AQUA));
        };
        match self.shape {
            Shape::Disk => circle(self.center, self.radius),
            Shape::Pair => {
                circle(self.center, self.radius);
                circle(
                    std::array::from_fn(|i| 2. * self.origin[i] - self.center[i]),
                    self.radius,
                );
            }
            Shape::Annulus => {
                circle(self.center, self.radius + self.width / 2.);
                if self.radius > self.width / 2. {
                    circle(self.center, self.radius - self.width / 2.);
                }
            }
            Shape::Rectangle => {
                let [a, b] = self.corners().map(|q| map.pos(q));
                p.rect_stroke(
                    Rect::from_two_pos(a, b),
                    0.,
                    (1.3, AQUA),
                    StrokeKind::Middle,
                );
            }
        }
    }
}
