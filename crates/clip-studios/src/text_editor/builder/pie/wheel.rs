use super::*;
use clip_ui::ui_appearance::WorkbenchColors;

struct Wheel {
    center: Pos2,
    radius: f32,
}

fn turn(pt: Vec2) -> f32 {
    ((pt.angle() + FRAC_PI_2) / TAU).rem_euclid(1.)
}
fn ray(t: f32) -> Vec2 {
    Vec2::angled(t * TAU - FRAC_PI_2)
}

impl Wheel {
    fn handle(&self, t: f32) -> Pos2 {
        self.center + ray(t) * self.radius
    }
    fn hit(&self, pt: Pos2, stops: &[f32]) -> Option<Drag> {
        let divider = (1..stops.len().saturating_sub(1))
            .find(|&i| self.handle(stops[i]).distance(pt) <= 11.)?;
        Some(Drag::Divider {
            index: divider - 1,
            origin: turn(pt - self.center),
        })
    }
    fn sector(&self, pt: Pos2, stops: &[f32]) -> Option<usize> {
        let delta = pt - self.center;
        if !(self.radius * 0.36..=self.radius + 2.).contains(&delta.length()) {
            return None;
        }
        let at = turn(delta);
        stops
            .windows(2)
            .position(|pair| pair[0] <= at && at < pair[1])
    }
    fn show(
        &self,
        ui: &Ui,
        p: &AppPalette,
        values: &[f64],
        selected: Option<usize>,
        hover: Option<usize>,
    ) {
        let c = WorkbenchColors::from_palette(p);
        let total = values.iter().sum::<f64>();
        let ends = stops(values);
        let paint = ui.painter();
        paint.circle_filled(self.center, self.radius, c.hover);
        for (i, part) in ends.windows(2).enumerate() {
            let color = drawing::series(p, i);
            let active = selected == Some(i);
            let fill = if active || hover == Some(i) {
                color
            } else {
                c.recessed.lerp_to_gamma(color, 0.75)
            };
            self.wedge(paint, part, fill);
            if part[1] - part[0] > 0.055 && self.radius > 80. {
                let a = (part[0] + part[1]) * 0.5;
                let center = self.center + ray(a) * self.radius * 0.69;
                let ink = if fill.intensity() > 0.55 {
                    Color32::from_gray(18)
                } else {
                    Color32::WHITE
                };
                let label = format!("{}%", ((part[1] - part[0]) * 100.).round());
                paint.text(
                    center,
                    Align2::CENTER_CENTER,
                    label,
                    FontId::proportional(14.),
                    ink,
                );
            }
        }
        for (i, &t) in ends.iter().take(values.len()).enumerate() {
            let end = self.handle(t);
            paint.line_segment([self.center, end], Stroke::new(2., c.recessed));
            if i != 0 {
                paint.circle(end, 6.5, c.raised, Stroke::new(2., c.text_primary));
            }
        }
        paint.circle_filled(self.center, self.radius * 0.38, c.recessed);
        let font = (self.radius * 0.13).clamp(12., 22.);
        paint.text(
            self.center - vec2(0., 7.),
            Align2::CENTER_CENTER,
            compact_number(total, self.radius * 0.65),
            FontId::proportional(font),
            c.text_primary,
        );
        paint.text(
            self.center + vec2(0., font * 0.6),
            Align2::CENTER_CENTER,
            "Total",
            FontId::proportional(12.),
            c.text_secondary,
        );
    }
    fn wedge(&self, paint: &egui::Painter, part: &[f32], fill: Color32) {
        let mut mesh = egui::Mesh::default();
        let count = ((part[1] - part[0]) * 160.).ceil().max(1.) as u32;
        mesh.colored_vertex(self.center, fill);
        for i in 0..=count {
            let t = egui::lerp(part[0]..=part[1], i as f32 / count as f32);
            mesh.colored_vertex(self.handle(t), fill);
            if i > 0 {
                mesh.add_triangle(0, i, i + 1);
            }
        }
        paint.add(egui::Shape::mesh(mesh));
    }
}

fn stops(values: &[f64]) -> Vec<f32> {
    let total = values.iter().sum::<f64>();
    let mut stops = vec![0.];
    if total > 0. {
        let mut sum = 0.;
        for &v in values {
            sum += v;
            stops.push((sum / total) as f32);
        }
    }
    stops
}

impl Pie {
    pub(super) fn wheel(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
    ) -> Option<String> {
        let size = vec2(ui.available_width().max(60.), drawing::height(ui, view));
        let (r, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let side = (size.y.min(size.x) - 56.).max(42.);
        let wheel = Wheel {
            center: r.center(),
            radius: side * 0.5,
        };
        let c = WorkbenchColors::from_palette(p);
        ui.painter().rect_filled(r, 6., c.recessed);
        let mut values = match self.drag {
            Some(Drag::Amount(_)) => self.live.clone().unwrap_or_else(|| self.values()),
            _ => self.values(),
        };
        let ends = stops(&values);
        let pt = clip_ui::ui_ext::drag_position(ui, &response).or_else(|| response.hover_pos());
        let hover = pt.and_then(|pt| wheel.sector(pt, &ends));
        if response.clicked() || response.drag_started() {
            response.request_focus();
        }
        if response.clicked()
            && let Some(i) = hover
        {
            self.select(i);
        }
        if response.drag_started() {
            self.drag = ui
                .input(|input| input.pointer.press_origin())
                .and_then(|pt| wheel.hit(pt, &ends));
            if let Some(Drag::Divider { index, .. }) = self.drag {
                self.select(index);
            }
        }
        if let (Some(Drag::Divider { index, origin }), Some(pt)) = (self.drag, pt) {
            let delta = (turn(pt - wheel.center) - origin + 0.5).rem_euclid(1.) - 0.5;
            share(&mut values, index, delta);
            self.live = Some(values.clone());
        }
        wheel.show(ui, p, &values, self.selected, hover);
        if response.drag_stopped() && matches!(self.drag, Some(Drag::Divider { .. })) {
            self.cancel();
            view.focus = self.selected.map(|i| i.to_string());
            return Some(self.save_values(s, &values));
        }
        if let Some(i) = hover {
            response
                .clone()
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(format!("{}   ·   {}", self.sections[i].name, values[i]));
        }
        if pt.and_then(|p| wheel.hit(p, &ends)).is_some() {
            response.on_hover_cursor(egui::CursorIcon::Grab);
        }
        None
    }

    pub(super) fn bars(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        let mut values = self.values();
        let scale = Extent::for_bars(&values)?;
        let counts = values.iter().all(|n| n.fract() == 0.) && !ui.input(|i| i.modifiers.shift);
        if let Some(draft) = &self.live {
            values.clone_from(draft);
        }
        let c = WorkbenchColors::from_palette(panel.palette);
        for (i, entry) in self.sections.iter().enumerate() {
            let color = drawing::series(panel.palette, i);
            let (row, response) = ui.allocate_exact_size(
                vec2(ui.available_width().max(1.), 38.),
                Sense::click_and_drag(),
            );
            let track = Rect::from_min_max(
                row.left_bottom() + vec2(3., -12.),
                row.right_bottom() - vec2(7., 4.),
            );
            if response.clicked() {
                response.request_focus();
                self.select(i);
                return None;
            }
            if response.drag_started() {
                response.request_focus();
                self.drag = Some(Drag::Amount(i));
            }
            if matches!(self.drag,Some(Drag::Amount(j)) if i==j)
                && let Some(pt) = clip_ui::ui_ext::drag_position(ui, &response)
            {
                let value = scale.value((pt.x - track.left()) / track.width());
                values[i] = if counts { value.round() } else { value };
                self.live = Some(values.clone());
                if response.drag_stopped() {
                    self.cancel();
                    panel.view.focus = Some(i.to_string());
                    return Some(self.save_values(panel.source, &values));
                }
            }
            let paint = ui.painter_at(row);
            if self.selected == Some(i) || response.hovered() {
                paint.rect_filled(row, 5., c.hover);
            }
            paint.text(
                row.min + vec2(5., 2.),
                Align2::LEFT_TOP,
                short(&entry.name, 21),
                FontId::proportional(14.),
                c.text_primary,
            );
            paint.text(
                row.right_top() - vec2(6., -2.),
                Align2::RIGHT_TOP,
                compact_number(values[i], 76.),
                FontId::monospace(13.),
                c.text_primary,
            );
            paint.rect_filled(track, 3., c.border_subtle);
            let mut bar = track;
            bar.set_width(scale.fraction(values[i]) * track.width());
            paint.rect_filled(bar, 3., color);
            paint.circle_filled(bar.right_center(), 5.5, color);
            response
                .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
                .on_hover_text("Drag for an independent value · Shift for decimals");
        }
        None
    }
}
