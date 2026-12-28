use super::*;
use crate::text_editor::builder::drawing::drag_arrow;
use crate::text_editor::builder::short;
use clip_ui::ui_ext::{paint_fitted_line, trace_ink};

pub(in crate::text_editor::builder) struct Scene<'a> {
    pub camera: &'a Camera,
    pub paint: egui::Painter,
    pub r: Rect,
    pub colors: WorkbenchColors,
}

impl Scene<'_> {
    pub fn xy(&self, pt: Pos2) -> Pos2 {
        self.camera.screen([pt.x.into(), pt.y.into()], self.r)
    }
    pub fn rect(&self, r: Rect) -> Rect {
        self.camera.screen_rect(r, self.r)
    }
    pub fn scale(&self) -> f32 {
        self.camera.scale as f32
    }
    pub fn background(&self) {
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
    fn heading(&self, card: &Card, r: Rect, active: bool) {
        let scale = self.scale();
        let bg = card.color.unwrap_or(self.colors.raised);
        let ink = trace_ink(bg, self.colors.text_primary);
        let border = if active {
            self.colors.accent
        } else {
            card.stroke.map_or(ink.gamma_multiply(0.42), |color| {
                trace_ink(self.colors.recessed, color)
            })
        };
        self.paint.rect(
            r,
            5.,
            bg,
            Stroke::new(if active { 2. } else { 1. }, border),
            StrokeKind::Inside,
        );
        let mut caption = short(&card.title, 30);
        if !card.detail.is_empty() {
            caption.push_str("     ·     ");
            caption.push_str(&short(&card.detail, 24));
        }
        self.fitted_text(r.center(), caption, ink, 14., r.width() - 18. * scale);
    }

    fn card(&self, card: &Card, rect: Rect, selected: bool, hover: bool) {
        if !rect.intersects(self.r) {
            return;
        }
        let accent = self.colors.accent;
        let scale = self.scale();
        let border = match card.stroke {
            Some(stroke) => trace_ink(self.colors.recessed, stroke),
            None if selected || hover => accent,
            None => self.colors.text_muted,
        };
        let color = card.color.unwrap_or(self.colors.raised);
        let fg = if card.color.is_some() {
            trace_ink(color, self.colors.text_primary)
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
        if matches!(card.shape, Shape::Start | Shape::End) {
            let ink = if selected || hover { accent } else { fg };
            let radius = rect.width() * 0.5;
            if card.shape == Shape::End {
                self.paint
                    .circle_stroke(rect.center(), radius, Stroke::new(2. * scale, ink));
                self.paint.circle_filled(rect.center(), radius * 0.63, ink);
            } else {
                self.paint.circle_filled(rect.center(), radius, ink);
            }
            return;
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
        let actor = matches!(card.shape, Shape::Actor | Shape::Component);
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
    pub fn fitted_text(&self, center: Pos2, text: String, fg: Color32, size: f32, width: f32) {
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
    pub fn body(&self, r: Rect, shape: Shape, color: Color32, stroke: Stroke) {
        shape.paint(&self.paint, r, color, stroke, self.scale());
    }
    fn table(&self, card: &Card, r: Rect, fg: Color32) {
        let scale = self.scale();
        let y = r.top() + HEADER * scale;
        let header = Rect::from_min_max(r.min, pos2(r.right(), y)).shrink(1.5);
        self.paint
            .rect_filled(header, 4., self.colors.accent.gamma_multiply(0.1));
        self.fitted_text(
            header.center()
                - vec2(
                    0.,
                    if card.detail.is_empty() {
                        0.
                    } else {
                        7. * scale
                    },
                ),
            short(&card.title, 28),
            fg,
            15.,
            r.width() - 12. * scale,
        );
        if !card.detail.is_empty() && scale >= 0.48 {
            self.fitted_text(
                header.center() + vec2(0., 9. * scale),
                short(&card.detail, 34),
                self.colors.text_secondary,
                10.5,
                r.width() - 10. * scale,
            );
        }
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
            if i % 2 == 1 {
                let row = Rect::from_center_size(
                    pos2(r.center().x, y),
                    vec2((r.width() - 4.).max(1.), ROW * scale),
                );
                self.paint.rect_filled(row, 0., fg.gamma_multiply(0.032));
            }
            let font = FontId::monospace(12. * scale);
            let mut row = Rect::from_center_size(
                pos2(r.center().x, y),
                vec2(r.width() - 22. * scale, ROW * scale),
            );
            let mut tag = row;
            tag.min.x += row.width() * 0.58;
            let used = paint_fitted_line(
                Align2::RIGHT_CENTER,
                &self.paint,
                tag,
                kind,
                font.clone(),
                fg.gamma_multiply(0.78),
            );
            if used > 0. {
                row.max.x -= used + 10. * scale;
            }
            paint_fitted_line(Align2::LEFT_CENTER, &self.paint, row, name, font, fg);
        }
    }
    pub fn line(
        &self,
        points: &[Pos2],
        tips: [Tip; 2],
        dashed: bool,
        active: bool,
        color: Option<Color32>,
    ) {
        let ink = match color {
            Some(ink) => trace_ink(self.colors.recessed, ink),
            None if active => self.colors.accent,
            None => self.colors.text_secondary,
        };
        let stroke = Stroke::new(if active { 2.6 } else { 1.6 }, ink);
        let points: Vec<_> = points.iter().map(|pt| self.xy(*pt)).collect();
        if !self.r.intersects(Rect::from_points(&points)) {
            return;
        }
        let n = points.len();
        if dashed {
            self.paint
                .extend(egui::Shape::dashed_line(&points, stroke, 6., 4.));
        } else {
            self.paint.add(egui::Shape::line(points.clone(), stroke));
        }
        self.tip(points[0], points[1], tips[0], ink);
        self.tip(points[n - 1], points[n - 2], tips[1], ink);
    }

    pub fn line_label(&self, label: Rect, text: &str, active: bool) {
        let r = self.rect(label);
        let fg = if active {
            self.colors.accent
        } else {
            self.colors.text_primary
        };
        self.paint.rect_filled(r, 4., self.colors.recessed);
        self.fitted_text(r.center(), short(text, 21), fg, 12.5, r.width() - 3.);
    }
    fn tip(&self, tip: Pos2, back: Pos2, style: Tip, ink: Color32) {
        let along = (back - tip).normalized() * (10. * self.scale()).clamp(4., 12.);
        let side = along.rot90() * 0.52;
        let stroke = Stroke::new(1.5, ink);
        let polygon = |points, filled: bool| {
            let fill = if filled { ink } else { self.colors.recessed };
            self.paint
                .add(egui::Shape::convex_polygon(points, fill, stroke));
        };
        let line = |a, b| {
            self.paint.line_segment([a, b], stroke);
        };
        match style {
            Tip::Line => {}
            Tip::Arrow | Tip::Inheritance => {
                polygon(
                    vec![tip, tip + along + side, tip + along - side],
                    style == Tip::Arrow,
                );
            }
            Tip::Diamond(filled) => polygon(
                vec![
                    tip,
                    tip + along * 0.75 + side,
                    tip + along * 1.5,
                    tip + along * 0.75 - side,
                ],
                filled,
            ),
            Tip::Cardinality { many, optional } => {
                let start = if many { along } else { along * 0.5 };
                if many {
                    line(tip + side, tip + start);
                    line(tip - side, tip + start);
                } else {
                    line(tip + start + side, tip + start - side);
                }
                let at = tip + along * 1.45;
                if optional {
                    self.paint
                        .circle(at, side.length() * 0.68, self.colors.recessed, stroke);
                } else {
                    line(at + side, at - side);
                }
            }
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
                let name = |p: Port| {
                    let card = &self.cards[p.node];
                    p.row.map_or_else(
                        || card.title.clone(),
                        |i| format!("{}.{}", card.title, card.rows[i].0),
                    )
                };
                format!(
                    "{}   ·   {}   {}",
                    name(wire.from),
                    name(wire.to),
                    wire.label
                )
            }
        };
        response
            .clone()
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(tip);
    }
    fn background(&self, scene: &Scene, active: impl Fn(Pick) -> bool) {
        for &(i, frame) in &self.groups {
            let ink = if active(Pick::from(i)) {
                scene.colors.accent
            } else {
                self.cards[i].stroke.map_or(scene.colors.text_muted, |c| {
                    trace_ink(scene.colors.recessed, c)
                })
            };
            let rect = scene.rect(frame);
            scene.paint.rect(
                rect,
                7.,
                self.cards[i].color.unwrap_or(ink).gamma_multiply(0.09),
                Stroke::new(1., ink.gamma_multiply(0.6)),
                StrokeKind::Inside,
            );
        }
        for (i, wire) in self.wires.iter().enumerate() {
            scene.line(
                &self.paths[i],
                wire.tips,
                wire.dashed,
                active(Pick::Link(i)),
                wire.stroke,
            );
        }
        for (i, wire) in self.wires.iter().enumerate() {
            if let Some(label) = self.label_rect(i)
                && scene.scale() > 0.4
            {
                scene.line_label(label, &wire.label, active(Pick::Link(i)));
            }
        }
    }

    pub(super) fn draw(
        &self,
        scene: &Scene,
        hover: Option<Pick>,
        pt: Option<Pos2>,
        origin: Option<Pos2>,
    ) {
        scene.background();
        let target = if self.moving && self.drag.is_some() {
            pt.and_then(|p| self.section_at(world(scene.camera, p, scene.r)))
                .map(Pick::from)
        } else {
            None
        };
        let active =
            |pick| self.selected == Some(pick) || hover == Some(pick) || target == Some(pick);
        self.background(scene, active);
        for (i, card) in self.cards.iter().enumerate() {
            let selected = matches!(self.selected,Some(Pick::Port(port)) if port.node==i);
            let hovered = matches!(hover,Some(Pick::Port(port)) if port.node==i);
            let r = scene.rect(self.boxes[i]);
            if self.groups.iter().any(|&(node, _)| node == i) {
                scene.heading(card, r, active(Pick::from(i)));
            } else {
                scene.card(card, r, selected, hovered);
            }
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
        let Some(from) = self.drag.map(|(port, _)| port).or(self.connect) else {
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
            drag_arrow(&scene.paint, center, pt, Stroke::new(2., accent));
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

impl Shape {
    pub fn paint(self, paint: &egui::Painter, r: Rect, color: Color32, stroke: Stroke, scale: f32) {
        match self {
            Shape::Diamond => {
                paint.add(egui::Shape::convex_polygon(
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
                paint.add(egui::Shape::ellipse_filled(
                    r.center(),
                    r.size() * 0.5,
                    color,
                ));
                paint.add(egui::Shape::ellipse_stroke(
                    r.center(),
                    r.size() * 0.5,
                    stroke,
                ));
            }
            Shape::File => {
                let corner = r.right_top();
                let fold = r.size().min_elem() * 0.30;
                let a = corner - vec2(fold, 0.);
                let b = corner + vec2(0., fold);
                paint.add(egui::Shape::convex_polygon(
                    vec![r.left_top(), a, b, r.right_bottom(), r.left_bottom()],
                    color,
                    stroke,
                ));
                paint.add(egui::Shape::line(vec![a, pos2(a.x, b.y), b], stroke));
            }
            Shape::Storage => {
                let delta = vec2(0., (9. * scale).min(r.height() * 0.24));
                let radius = vec2(r.width() * 0.5, delta.y);
                let top = r.center_top() + delta;
                let base = r.center_bottom() - delta;
                paint.add(egui::Shape::ellipse_filled(base, radius, color));
                paint.add(egui::Shape::ellipse_stroke(base, radius, stroke));
                paint.rect_filled(r.shrink2(delta), 0., color);
                for x in [r.left(), r.right()] {
                    paint.line_segment([pos2(x, top.y), pos2(x, base.y)], stroke);
                }
                paint.add(egui::Shape::ellipse_filled(top, radius, color));
                paint.add(egui::Shape::ellipse_stroke(top, radius, stroke));
            }
            _ => {
                let radius = if self == Shape::Round {
                    r.height() * 0.5
                } else {
                    6. * scale
                };
                paint.rect(r, radius, color, stroke, StrokeKind::Inside);
                if self == Shape::Component {
                    let at = r.left_center() + vec2(19., 0.) * scale;
                    let body = Rect::from_center_size(at, vec2(14., 19.) * scale);
                    paint.rect_stroke(body, 1., stroke, StrokeKind::Inside);
                    for y in [-4.5, 4.5] {
                        let tab = Rect::from_center_size(
                            body.left_center() + vec2(0., y) * scale,
                            vec2(7., 5.) * scale,
                        );
                        paint.rect(tab, 1., color, stroke, StrokeKind::Inside);
                    }
                }
                if self == Shape::Actor {
                    let center = r.left_center() + vec2(19., 0.) * scale;
                    paint.circle_stroke(center - vec2(0., 6.) * scale, 5. * scale, stroke);
                    paint.add(egui::Shape::line(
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
}
