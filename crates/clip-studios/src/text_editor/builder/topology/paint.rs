use super::*;
use clip_ui::{icons::Icon, ui_ext::trace_ink};
use workspace::Hit;

pub(super) fn icon(p: &egui::Painter, c: Pos2, size: f32, name: &str, ink: Color32) {
    let k = size / 24.;
    let stroke = Stroke::new((1.7 * k).clamp(1.1, 5.), ink);
    let square = Rect::from_center_size(c, Vec2::splat(size));
    match name {
        "internet" => Icon::Globe.paint(p, square, ink),
        "disk" => Icon::Drive.paint(p, square, ink),
        "server" => {
            for y in [-5., 5.] {
                let center = c + vec2(0., y * k);
                p.rect_stroke(
                    Rect::from_center_size(center, vec2(19., 8.) * k),
                    2.,
                    stroke,
                    StrokeKind::Middle,
                );
                p.circle_filled(center - vec2(5. * k, 0.), 1.25 * k, ink);
                p.line_segment([center + vec2(k, 0.), center + vec2(6. * k, 0.)], stroke);
            }
        }
        "database" => {
            let radius = vec2(8., 3.) * k;
            p.add(egui::Shape::ellipse_stroke(
                c - vec2(0., 7. * k),
                radius,
                stroke,
            ));
            for x in [-8., 8.] {
                p.line_segment([c + vec2(x, -7.) * k, c + vec2(x, 7.) * k], stroke);
            }
            for y in [0., 7.] {
                let rim = (0..=16)
                    .map(|n| {
                        c + vec2(0., y * k)
                            + Vec2::angled(std::f32::consts::PI * n as f32 / 16.) * radius
                    })
                    .collect();
                p.add(egui::Shape::line(rim, stroke));
            }
        }
        "cloud" => {
            let mut points = Vec::new();
            for (x, y, r, start) in [(-6., 3., 4., 90.), (0., -1., 6., 180.), (6., 3., 4., -90.)] {
                for n in usize::from(!points.is_empty())..=20 {
                    let angle: f32 = start + 9. * n as f32;
                    points.push(c + (vec2(x, y) + Vec2::angled(angle.to_radians()) * r) * k);
                }
            }
            p.add(egui::Shape::closed_line(points, stroke));
        }
        "" => Icon::ShapeRect.paint(p, square, ink),
        _ => Icon::Badge.paint(p, square, ink),
    }
}

fn tone(sc: &Scene<'_>, p: &AppPalette, badge: &Badge) -> Color32 {
    let index = ICONS
        .iter()
        .position(|&name| name == badge.name)
        .unwrap_or(5);
    trace_ink(sc.colors.raised, drawing::series(p, index))
}

fn service(sc: &Scene<'_>, r: Rect, part: &Part, ink: Color32) {
    let k = sc.scale();
    // At fit-to-page scale reserve the lower third for one readable
    // caption. The identifier remains available on hover and in details.
    let compact = k < 0.76;
    let badge = r.center_top() + vec2(0., if compact { 37. } else { 35. } * k);
    let size = if compact {
        (25. / k).clamp(33., 44.)
    } else {
        33.
    };
    sc.paint.rect_filled(
        Rect::from_center_size(badge, Vec2::splat((size + 11.) * k)),
        10.,
        ink.gamma_multiply(0.13),
    );
    if part.badge.text {
        sc.fitted_text(badge, short(&part.badge.name, 6), ink, 21., 38. * k);
    } else {
        icon(&sc.paint, badge, size * k, &part.badge.name, ink);
    }
    let caption = r.center_top() + vec2(0., if compact { 81. } else { 72. } * k);
    let font = (12. / k).clamp(16., 25.);
    sc.fitted_text(
        caption,
        short(part.caption(), if compact { 11 } else { 21 }),
        sc.colors.text_primary,
        font,
        r.width() - 16. * k,
    );
    if compact {
        return;
    }
    let sub = if part.title.is_empty() {
        &part.badge.name
    } else {
        &part.id
    };
    sc.fitted_text(
        caption + vec2(0., 18. * k),
        short(sub, 18),
        sc.colors.text_secondary,
        12.5,
        r.width() - 16. * k,
    );
}

impl Topology {
    pub(super) fn paint(
        &self,
        sc: &Scene<'_>,
        p: &AppPalette,
        hover: Option<Hit>,
        point: Option<Pos2>,
        target: Option<Socket>,
    ) {
        sc.background();
        if self.net.nodes.is_empty() {
            let center = sc.r.center();
            icon(
                &sc.paint,
                center - vec2(0., 45.),
                42.,
                "server",
                sc.colors.accent,
            );
            sc.paint.text(
                center,
                Align2::CENTER_CENTER,
                "Add your first service",
                FontId::proportional(19.),
                sc.colors.text_primary,
            );
            sc.paint.text(
                center + vec2(0., 28.),
                Align2::CENTER_CENTER,
                "Use the toolbar or double-click here",
                FontId::proportional(14.),
                sc.colors.text_secondary,
            );
        }
        let drop = point
            .filter(|_| matches!(self.drag, Some(Drag::Move(_))))
            .and_then(|pt| self.group_at(pt));
        for &i in &self.layout.groups {
            self.group(sc, p, i, drop == Some(i), hover == Some(Hit::Body(i)));
        }
        for i in 0..self.net.links.len() {
            self.wire(sc, i, hover == Some(Hit::Link(i)));
        }
        for (i, node) in self.net.nodes.iter().enumerate() {
            if node.part.kind == Kind::Group {
                continue;
            }
            let hot =
                hover == Some(Hit::Body(i)) || matches!(hover,Some(Hit::Port(pin)) if pin.node==i);
            self.card(sc, p, i, hot);
            for side in SIDES {
                self.socket(sc, Socket { node: i, side }, hot, target, hover);
            }
        }
        if let (Some(action), Some(pt)) = (self.joining(), point) {
            self.feedback(sc, action, pt, target);
        }
    }

    fn group(&self, sc: &Scene<'_>, p: &AppPalette, i: usize, drop: bool, hover: bool) {
        let r = sc.rect(self.layout.frames[i]);
        if !r.intersects(sc.r) {
            return;
        }
        let head = sc.rect(self.layout.heading(i));
        let selected = self.selected() == Some(i.into());
        let ink = if drop || selected {
            sc.colors.accent
        } else {
            trace_ink(sc.colors.recessed, drawing::series(p, i + 3))
        };
        let opacity = if drop || hover { 0.16 } else { 0.052 };
        let line = Stroke::new(
            if selected || drop { 2.4 } else { 1.25 },
            ink.gamma_multiply(if selected || drop { 1. } else { 0.65 }),
        );
        sc.paint.rect(
            r,
            12.,
            ink.gamma_multiply(opacity),
            line,
            StrokeKind::Inside,
        );
        sc.paint
            .rect_filled(head.shrink(1.), 10., ink.gamma_multiply(0.08));
        let part = &self.net.nodes[i].part;
        let k = sc.scale();
        icon(
            &sc.paint,
            head.left_center() + vec2(23. * k, 0.),
            (23. * k).max(14.).min(head.height() * 0.84),
            &part.badge.name,
            ink,
        );
        let text_size = (15. * k).max(11.).min(head.height() * 0.6);
        let offset = (43. * k).max(22.).min(head.width() * 0.28);
        sc.paint.text(
            head.left_center() + vec2(offset, 0.),
            Align2::LEFT_CENTER,
            short(
                part.caption(),
                ((head.width() - offset - 12.) / (text_size * 0.72)) as usize,
            ),
            FontId::proportional(text_size),
            sc.colors.text_primary,
        );
        if !self.net.nodes.iter().any(|n| n.part.parent == Some(i)) {
            sc.fitted_text(
                r.center() + vec2(0., 16. * k),
                "Drop here or double-click".into(),
                sc.colors.text_secondary,
                13.,
                r.width() - 20. * k,
            );
        }
    }

    fn card(&self, sc: &Scene<'_>, p: &AppPalette, i: usize, hover: bool) {
        let r = sc.rect(self.layout.frames[i]);
        if !r.intersects(sc.r) {
            return;
        }
        let part = &self.net.nodes[i].part;
        let selected = self.selected() == Some(i.into());
        let ink = tone(sc, p, &part.badge);
        let edge = if selected || hover {
            sc.colors.accent
        } else {
            sc.colors.text_muted.gamma_multiply(0.64)
        };
        let k = sc.scale();
        let stroke = Stroke::new(if selected { 2.5 } else { 1.25 }, edge);
        let junction = part.kind == Kind::Junction;
        let radius = if junction { 20 } else { 10 };
        if selected {
            sc.paint
                .rect_filled(r.expand(4.), radius, edge.gamma_multiply(0.12));
        }
        sc.paint
            .rect(r, radius, sc.colors.raised, stroke, StrokeKind::Inside);
        if junction {
            sc.fitted_text(
                r.center(),
                short(&part.id, 7),
                sc.colors.text_primary,
                14.,
                r.width() - 16. * k,
            );
            return;
        }
        if self.output.as_ref().is_some_and(|check| check.affected(i)) {
            let warning =
                Rect::from_center_size(r.right_top() + vec2(-15., 16.) * k, Vec2::splat(18. * k));
            Icon::Alert.paint(&sc.paint, warning, sc.colors.warning);
        }
        service(sc, r, part, ink);
    }

    fn socket(
        &self,
        sc: &Scene<'_>,
        pin: Socket,
        hot: bool,
        target: Option<Socket>,
        hover: Option<Hit>,
    ) {
        let center = sc.xy(self.layout.socket(pin));
        let occupied = self.net.sockets(pin);
        let active =
            target == Some(pin) || self.armed == Some(pin) || hover == Some(Hit::Port(pin));
        let selected = self.selected() == Some(pin.node.into());
        let ink = if occupied.len() > 1 {
            sc.colors.warning
        } else if active || selected || hot {
            sc.colors.accent
        } else {
            sc.colors.text_muted
        };
        let show_side = active || hot && !matches!(self.drag, Some(Drag::Move(_)));
        if show_side && sc.scale() > 0.48 {
            sc.paint.circle(
                center,
                9.5,
                sc.colors.recessed,
                Stroke::new(if active { 2.3 } else { 1.3 }, ink),
            );
            sc.paint.text(
                center,
                Align2::CENTER_CENTER,
                pin.side.code(),
                FontId::monospace(12.),
                ink,
            );
        } else {
            let radius = (4.4 * sc.scale()).clamp(2., 6.);
            let fill = if occupied.is_empty() {
                sc.colors.recessed
            } else {
                ink
            };
            sc.paint.circle(center, radius, fill, Stroke::new(1.6, ink));
        }
    }

    fn wire(&self, sc: &Scene<'_>, i: usize, hover: bool) {
        let route = &self.layout.routes[i];
        let c = &self.net.links[i].connection;
        let active = hover || self.selected() == Some(Pick::Link(i));
        let tips = c.arrows.map(|yes| {
            if yes {
                canvas::Tip::Arrow
            } else {
                canvas::Tip::Line
            }
        });
        for (k, pin) in c.ends.iter().enumerate() {
            if c.boundary[k] {
                let tip = route.points[k * (route.points.len() - 1)];
                sc.line(
                    &[self.layout.socket(*pin), tip],
                    [canvas::Tip::Line; 2],
                    true,
                    false,
                    Some(sc.colors.text_muted),
                );
            }
        }
        // Keep arrowheads clear of the socket handles, including at low zoom.
        let mut path = route.points.clone();
        for (k, pin) in c.ends.iter().enumerate() {
            if c.arrows[k] && !c.boundary[k] {
                let step = (5.5 * sc.scale()).clamp(2.5, 7.) / sc.scale();
                let endpoint = k * (path.len() - 1);
                path[endpoint] += pin.side.normal() * step.min(10.);
            }
        }
        sc.line(&path, tips, false, active, None);
        if let Some(r) = route.label {
            let chars = ((r.width() - 10.) / 7.) as usize;
            sc.line_label(r, &short(&c.title, chars), active);
        }
    }

    fn feedback(&self, sc: &Scene<'_>, action: Drag, point: Pos2, target: Option<Socket>) {
        let start = match action {
            Drag::Join(pin) => pin,
            Drag::Reroute(i, k) => self.net.links[i].connection.ends[1 - k],
            Drag::Move(i) => {
                let r = Rect::from_center_size(sc.xy(point), vec2(124., 34.));
                sc.paint.rect(
                    r,
                    6.,
                    sc.colors.raised,
                    Stroke::new(1.6, sc.colors.accent),
                    StrokeKind::Inside,
                );
                sc.paint.text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    short(self.net.nodes[i].part.caption(), 14),
                    FontId::proportional(13.),
                    sc.colors.text_primary,
                );
                return;
            }
        };
        let from = sc.xy(self.layout.socket(start));
        let to = sc.xy(target.map_or(point, |pin| self.layout.socket(pin)));
        let ink = match target {
            None => sc.colors.accent,
            Some(pin) if self.valid_target(action, pin) => sc.colors.success,
            Some(_) => sc.colors.danger,
        };
        let direction = (to - from).normalized();
        let clearance = if target.is_some() { 11. } else { 0. };
        if to.distance(from) > clearance + 7. {
            drawing::drag_arrow(
                &sc.paint,
                from + direction * 6.,
                to - direction * clearance,
                Stroke::new(2.6, ink),
            );
        }
    }
}
