use super::*;
use crate::text_editor::builder::short;

pub(super) struct Scene<'a> {
    pub camera: &'a Camera,
    pub paint: egui::Painter,
    pub r: Rect,
    pub colors: WorkbenchColors,
}

impl Scene<'_> {
    fn xy(&self, pt: Pos2) -> Pos2 {
        self.camera.screen([pt.x.into(), pt.y.into()], self.r)
    }
    fn rect(&self, r: Rect) -> Rect {
        self.camera.screen_rect(r, self.r)
    }
    fn scale(&self) -> f32 {
        self.camera.scale as f32
    }
    fn background(&self) {
        self.paint.rect_filled(self.r, 5., self.colors.recessed);
        let step = (24. * self.scale()).clamp(16., 52.);
        let offset = self.xy(Pos2::ZERO) - self.r.min;
        let dots = self.colors.text_muted.gamma_multiply(0.24);
        let mut y = self.r.top() + offset.y.rem_euclid(step);
        while y < self.r.bottom() {
            let mut x = self.r.left() + offset.x.rem_euclid(step);
            while x < self.r.right() {
                self.paint.circle_filled(pos2(x, y), 0.8, dots);
                x += step;
            }
            y += step;
        }
    }
    fn card(&self, card: &Card, rect: Rect, selected: bool, hover: bool) {
        if !rect.intersects(self.r) {
            return;
        }
        let accent = self.colors.accent;
        let scale = self.scale();
        let border = if selected || hover {
            accent
        } else {
            self.colors.text_muted
        };
        let color = card.color.unwrap_or(self.colors.raised);
        let fg = if card.color.is_some() {
            if color.intensity() > 0.58 {
                Color32::from_gray(24)
            } else {
                Color32::WHITE
            }
        } else {
            self.colors.text_primary
        };
        let stroke = Stroke::new(
            if selected {
                2.8
            } else if hover {
                2.
            } else {
                1.1
            },
            border,
        );
        if selected {
            self.paint.rect_stroke(
                rect.expand(5.),
                7.,
                Stroke::new(1., accent),
                StrokeKind::Outside,
            );
        }
        self.body(rect, card.shape, color, stroke);
        if scale < 0.27 {
            return;
        }
        if !card.rows.is_empty() {
            self.table(card, rect, fg);
            return;
        }
        self.caption(card, rect, fg);
    }
    fn caption(&self, card: &Card, rect: Rect, fg: Color32) {
        let scale = self.scale();
        let actor = card.shape == Shape::Actor;
        let pad = if actor {
            vec2(13. * scale, 0.)
        } else {
            Vec2::ZERO
        };
        let center = rect.center() + pad;
        let detail = !card.detail.is_empty() && scale >= 0.60;
        let offset = if detail { 9. * scale } else { 0. };
        let title = short(
            &card.title,
            if card.shape == Shape::Diamond { 16 } else { 23 },
        );
        self.fitted_text(
            center - vec2(0., offset),
            title,
            fg,
            14.5,
            (rect.width() - pad.x * 2.) * 0.88,
        );
        if detail {
            self.fitted_text(
                center + vec2(0., 11. * scale),
                short(&card.detail, 23),
                fg.gamma_multiply(0.76),
                11.5,
                rect.width() * 0.79,
            );
        }
    }
    fn fitted_text(&self, center: Pos2, text: String, fg: Color32, size: f32, width: f32) {
        let font = FontId::proportional(size * self.scale());
        let galley = self.paint.layout_no_wrap(text.clone(), font.clone(), fg);
        if galley.rect.width() <= width {
            self.paint.galley(center - galley.size() * 0.5, galley, fg);
        } else {
            let fit = (font.size * width / galley.rect.width()).max(1.);
            self.paint.text(
                center,
                Align2::CENTER_CENTER,
                text,
                FontId::proportional(fit),
                fg,
            );
        }
    }
    fn body(&self, r: Rect, shape: Shape, color: Color32, stroke: Stroke) {
        let scale = self.scale();
        match shape {
            Shape::Diamond => {
                self.paint.add(egui::Shape::convex_polygon(
                    vec![
                        r.center_top(),
                        r.right_center(),
                        r.center_bottom(),
                        r.left_center(),
                    ],
                    color,
                    stroke,
                ));
            }
            Shape::Ellipse => {
                self.paint.add(egui::Shape::ellipse_filled(
                    r.center(),
                    r.size() * 0.5,
                    color,
                ));
                self.paint.add(egui::Shape::ellipse_stroke(
                    r.center(),
                    r.size() * 0.5,
                    stroke,
                ));
            }
            Shape::Storage => {
                let delta = vec2(0., 9. * scale);
                let radius = vec2(r.width() * 0.5, delta.y);
                let top = r.center_top() + delta;
                let base = r.center_bottom() - delta;
                self.paint
                    .add(egui::Shape::ellipse_filled(base, radius, color));
                self.paint
                    .add(egui::Shape::ellipse_stroke(base, radius, stroke));
                self.paint.rect_filled(r.shrink2(delta), 0., color);
                for x in [r.left(), r.right()] {
                    self.paint
                        .line_segment([pos2(x, top.y), pos2(x, base.y)], stroke);
                }
                self.paint
                    .add(egui::Shape::ellipse_filled(top, radius, color));
                self.paint
                    .add(egui::Shape::ellipse_stroke(top, radius, stroke));
            }
            _ => {
                let radius = if shape == Shape::Round {
                    r.height() * 0.5
                } else {
                    6. * scale
                };
                self.paint
                    .rect(r, radius, color, stroke, StrokeKind::Inside);
                if shape == Shape::Actor {
                    let center = r.left_center() + vec2(19., 0.) * scale;
                    self.paint
                        .circle_stroke(center - vec2(0., 6.) * scale, 5. * scale, stroke);
                    self.paint.add(egui::Shape::line(
                        vec![
                            center + vec2(-9., 10.) * scale,
                            center + vec2(-6., 3.) * scale,
                            center + vec2(6., 3.) * scale,
                            center + vec2(9., 10.) * scale,
                        ],
                        stroke,
                    ));
                }
            }
        }
    }
    fn table(&self, card: &Card, r: Rect, fg: Color32) {
        let scale = self.scale();
        let y = r.top() + HEADER * scale;
        self.fitted_text(
            pos2(r.center().x, (r.top() + y) * 0.5),
            short(&card.title, 24),
            fg,
            15.,
            r.width() - 12. * scale,
        );
        self.paint.line_segment(
            [pos2(r.left(), y), pos2(r.right(), y)],
            Stroke::new(1., self.colors.border),
        );
        if scale < 0.48 {
            return;
        }
        for (i, (name, kind)) in card.rows.iter().enumerate() {
            let y = y + ROW * (i as f32 + 0.5) * scale;
            if y < self.r.top() - 20. || y > self.r.bottom() + 20. {
                continue;
            }
            let font = FontId::monospace(12. * scale);
            let n = if kind.is_empty() { 25 } else { 15 };
            self.paint.text(
                pos2(r.left() + 11. * scale, y),
                Align2::LEFT_CENTER,
                short(name, n),
                font.clone(),
                fg,
            );
            self.paint.text(
                pos2(r.right() - 11. * scale, y),
                Align2::RIGHT_CENTER,
                short(kind, 9),
                font,
                fg.gamma_multiply(0.78),
            );
        }
    }
    fn line(&self, points: &[Pos2], wire: &Wire, active: bool) {
        let ink = if active {
            self.colors.accent
        } else {
            self.colors.text_secondary
        };
        let stroke = Stroke::new(if active { 2.6 } else { 1.6 }, ink);
        let points: Vec<_> = points.iter().map(|pt| self.xy(*pt)).collect();
        if !self.r.intersects(Rect::from_points(&points)) {
            return;
        }
        let n = points.len();
        let dir = (points[n - 1] - points[n - 2]).normalized();
        if wire.dashed {
            self.paint
                .extend(egui::Shape::dashed_line(&points, stroke, 6., 4.));
        } else {
            self.paint.add(egui::Shape::line(points.clone(), stroke));
        }
        if wire.directed {
            let tip = points[n - 1];
            let delta = dir * (10. * self.scale()).clamp(4., 12.);
            self.paint.add(egui::Shape::convex_polygon(
                vec![
                    tip,
                    tip - delta + delta.rot90() * 0.5,
                    tip - delta - delta.rot90() * 0.5,
                ],
                ink,
                Stroke::NONE,
            ));
        }
    }
}

impl Board {
    pub(super) fn hover_hint(&self, response: &egui::Response, hover: Option<Pick>) {
        let Some(hit) = hover else {
            return;
        };
        let tip = match hit {
            Pick::Port(port) => {
                let card = &self.cards[port.node];
                if let Some(row) = port.row {
                    format!("{} · {}", card.title, card.rows[row].0)
                } else {
                    card.title.clone()
                }
            }
            Pick::Link(i) => {
                let wire = &self.wires[i];
                format!(
                    "{} → {}   {}",
                    self.cards[wire.from.node].title, self.cards[wire.to.node].title, wire.label
                )
            }
        };
        response
            .clone()
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(tip);
    }
    pub(super) fn draw(
        &self,
        scene: &Scene,
        hover: Option<Pick>,
        pt: Option<Pos2>,
        origin: Option<Pos2>,
    ) {
        scene.background();
        let active = |pick| self.selected == Some(pick) || hover == Some(pick);
        for (i, wire) in self.wires.iter().enumerate() {
            scene.line(&self.paths[i], wire, active(Pick::Link(i)));
        }
        for (i, wire) in self.wires.iter().enumerate() {
            if let Some(label) = self.label_rect(i)
                && scene.scale() > 0.4
            {
                let r = scene.rect(label);
                let fg = if active(Pick::Link(i)) {
                    scene.colors.accent
                } else {
                    scene.colors.text_primary
                };
                scene.paint.rect_filled(r, 4., scene.colors.recessed);
                scene.fitted_text(r.center(), short(&wire.label, 17), fg, 12.5, r.width() - 3.);
            }
        }
        for (i, card) in self.cards.iter().enumerate() {
            let selected = matches!(self.selected,Some(Pick::Port(port)) if port.node==i);
            let hovered = matches!(hover,Some(Pick::Port(port)) if port.node==i);
            let r = scene.rect(self.boxes[i]);
            scene.card(card, r, selected, hovered);
            for pick in [self.selected, hover] {
                if let Some(Pick::Port(Port {
                    node,
                    row: Some(row),
                })) = pick
                    && node == i
                {
                    let scale = scene.scale();
                    let center =
                        r.center_top() + vec2(0., (HEADER + ROW * (row as f32 + 0.5)) * scale);
                    scene.paint.rect_filled(
                        Rect::from_center_size(center, vec2(r.width() - 2., ROW * scale)),
                        2.,
                        scene.colors.accent.gamma_multiply(0.24),
                    );
                }
            }
        }
        self.feedback(scene, pt, origin);
    }
    fn feedback(&self, scene: &Scene, pt: Option<Pos2>, origin: Option<Pos2>) {
        let Some(from) = self.drag.or(self.connect) else {
            return;
        };
        let r = scene.rect(self.boxes[from.node]);
        if self.moving
            && let (Some(start), Some(end)) = (origin, pt)
        {
            scene.card(
                &self.cards[from.node],
                r.translate(end - start),
                true,
                false,
            );
            return;
        }
        let accent = scene.colors.accent;
        let center = from.row.map_or(r.center(), |row| {
            r.center_top() + vec2(0., (HEADER + ROW * (row as f32 + 0.5)) * scene.scale())
        });
        scene.paint.circle_filled(center, 4., accent);
        if let Some(pt) = pt
            && pt.distance(center) > 6.
        {
            scene
                .paint
                .arrow(center, pt - center, Stroke::new(2., accent));
        }
    }
    pub(super) fn minimap(&self, scene: &Scene, map: egui::emath::RectTransform) {
        let r = map.to().expand(5.);
        let camera = Rect::from_two_pos(
            world(scene.camera, scene.r.min, scene.r),
            world(scene.camera, scene.r.max, scene.r),
        );
        scene.paint.rect(
            r,
            5.,
            scene.colors.panel,
            Stroke::new(1., scene.colors.border),
            StrokeKind::Inside,
        );
        for &rect in &self.boxes {
            scene
                .paint
                .rect_filled(map.transform_rect(rect), 1., scene.colors.text_muted);
        }
        scene.paint.rect_stroke(
            map.transform_rect(camera).intersect(r),
            1.,
            Stroke::new(1.5, scene.colors.accent),
            StrokeKind::Inside,
        );
    }
}
