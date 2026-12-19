use super::*;
use egui::{Shape, Stroke, StrokeKind};
use placement::Instrument;
use std::f32::consts::TAU;

pub(super) struct Drawing<'a> {
    pub p: Painter,
    pub q: &'a Projection,
    pub bg: Color32,
    ink: Color32,
    pub(super) faint: Color32,
    grid: Color32,
    pub gold: Color32,
    pub blue: Color32,
    aqua: Color32,
}

impl<'a> Drawing<'a> {
    pub(super) fn new(ui: &Ui, q: &'a Projection, area: Rect) -> Self {
        let p = ui.painter_at(area);
        let bg = plot_bg(ui);
        p.rect_filled(area, 7., bg);
        Self {
            p,
            q,
            bg,
            ink: ui.visuals().text_color(),
            faint: ui.visuals().weak_text_color(),
            grid: plot_grid(ui),
            gold: trace_color(ui, GOLD),
            aqua: trace_color(ui, AQUA),
            blue: trace_color(ui, BLUE),
        }
    }

    fn face(&self, corners: [Point; 4], color: Color32, stroke: Stroke) {
        let points = corners.map(|v| self.q.project(v));
        self.p
            .add(Shape::convex_polygon(points.to_vec(), color, stroke));
    }

    fn grid(&self, origin: Point, w: Point, h: Point) {
        self.face(
            [origin, origin + w, origin + w + h, origin + h],
            self.faint.gamma_multiply(0.045),
            Stroke::new(1., self.faint.gamma_multiply(0.65)),
        );
        for (a, b) in [(w, h), (h, w)] {
            let step = if self.q.scale > 265. { 0.25 } else { 1. };
            for i in 1..(a.norm() / step).ceil() as usize {
                let pos = origin + placement::unit(a) * i as f32 * step;
                let ends = [pos, pos + b].map(|v| self.q.project(v));
                self.p
                    .line_segment(ends, (1., self.grid.gamma_multiply(0.59)));
            }
        }
    }

    fn dimension(&self, ends: [Point; 2], label: &str) {
        let [a, b] = ends.map(|v| self.q.project(v));
        let mid = a.lerp(b, 0.5);
        let mut outward = (b - a).normalized().rot90();
        if outward.dot(mid - self.q.center) < 0. {
            outward = -outward;
        }
        for end in [a, b] {
            self.p
                .line_segment([end + outward * 6., end + outward * 14.], (1., self.faint));
        }
        self.p
            .line_segment([a + outward * 10., b + outward * 10.], (1., self.faint));
        let text = format!("{label}  {:.2} m", (ends[0] - ends[1]).norm());
        self.badge(mid + outward * 14., text, self.faint);
    }

    fn room(&self, g: &Geometry, view: View) {
        let size = g.bounds.size;
        let (i, j, k) = view.plane();
        let axis = |a: usize| Point::ith(a, size[a]);
        let (w, h) = (axis(i), axis(j));
        let z = Point::zeros();
        self.grid(z, w, h);
        if view == View::Orbit {
            let v = axis(k);
            let eye = self.q.u.cross(&self.q.v);
            let side = if eye.x > 0. { z } else { w };
            let back = if eye.y > 0. { z } else { h };
            self.grid(side, h, v);
            self.grid(back, w, v);
            let near = w + h - side - back;
            for end in [w - side, h - back, z] {
                let to = near - end + v;
                self.p.add(Shape::dashed_line(
                    &[
                        self.q.project(near + v),
                        self.q.project(if end == z { near } else { to }),
                    ],
                    (1., self.faint.gamma_multiply(0.6)),
                    4.,
                    5.,
                ));
            }
            self.dimension([h - back, h - back + w], "X");
            self.dimension([w - side, w - side + h], "Y");
            self.dimension([side + h - back, side + h - back + v], "Z");
        } else {
            self.dimension([z, w], ["X", "Y", "Z"][i]);
            self.dimension([z, h], ["X", "Y", "Z"][j]);
        }
    }

    fn badge(&self, point: Pos2, name: String, color: Color32) {
        let text = self
            .p
            .layout_no_wrap(name, FontId::proportional(12.), color);
        let r = Rect::from_center_size(point, text.size());
        self.p.rect_filled(r.expand2(vec2(4., 2.)), 3., self.bg);
        self.p.galley(r.min, text, color);
    }

    fn floor(&self, k: &Kit, g: &Geometry, e: &Editor, hot: Option<Handle>) {
        let rug = k.space.treatment.rug;
        if rug.enabled && matches!(self.q.view, View::Top | View::Orbit) {
            let a = rug_handle(k);
            let w =
                Point::x() * ((rug.centre[0] + rug.size[0] * 0.5).min(k.space.width) - a.x).max(0.);
            let d =
                Point::y() * ((rug.centre[1] + rug.size[1] * 0.5).min(k.space.depth) - a.y).max(0.);
            let ink = if hot == Some(Handle::Rug) || e.focus == Handle::Rug {
                self.gold
            } else {
                self.faint
            };
            self.face(
                [a, a + w, a + w + d, a + d],
                self.gold.gamma_multiply(0.10),
                Stroke::new(1., ink),
            );
            let handle = Rect::from_center_size(self.q.project(a), vec2(11., 11.));
            self.p
                .rect(handle, 2., self.bg, (1.5, ink), StrokeKind::Inside);
        }
        let origin = self.q.project(g.bounds.origin);
        let ink = if hot == Some(Handle::Kit) || e.focus == Handle::Kit {
            self.aqua
        } else {
            self.faint
        };
        self.p.circle(origin, 7., self.bg, (1., ink));
        for delta in [vec2(10., 0.), vec2(0., 10.)] {
            self.p
                .line_segment([origin - delta, origin + delta], (1., ink));
        }
    }

    fn shell(&self, a: &[Pos2], c: &[Pos2], ink: Color32, ghost: bool) {
        self.p.add(Shape::convex_polygon(
            c.to_vec(),
            self.bg.gamma_multiply(if ghost { 0.40 } else { 1. }),
            (1., ink),
        ));
        let normal = (a[0] - c[0]).rot90();
        let top = (0..a.len())
            .max_by(|&i, &j| {
                a[i].to_vec2()
                    .dot(normal)
                    .total_cmp(&a[j].to_vec2().dot(normal))
            })
            .unwrap_or(0);
        let n = (top + a.len() / 2) % a.len();
        self.p.add(Shape::convex_polygon(
            vec![a[top], c[top], c[n], a[n]],
            self.bg.gamma_multiply(if ghost { 0.5 } else { 1. }),
            Stroke::NONE,
        ));
        self.p.add(Shape::convex_polygon(
            vec![a[top], c[top], c[n], a[n]],
            self.aqua.gamma_multiply(0.14),
            Stroke::NONE,
        ));
        for i in [n, top] {
            self.p.line_segment([a[i], c[i]], (1., ink));
        }
    }

    fn body(&self, i: usize, b: Instrument, active: bool, hot: bool, ghost: bool) {
        let ink = if hot {
            self.ink
        } else if active {
            self.gold
        } else if metal(i) {
            self.gold.gamma_multiply(0.72)
        } else {
            self.faint
        };
        let floor = self.q.project(Point::new(b.center.x, b.center.y, 0.));
        self.p.line_segment(
            [floor, self.q.project(b.center)],
            (1.3, self.faint.gamma_multiply(0.5)),
        );
        let front = usize::from(self.q.depth(b.faces[1]) > self.q.depth(b.faces[0]));
        let rim = |face: usize, r: f32| -> Vec<Pos2> {
            (0..40)
                .map(|n| {
                    let a = TAU * n as f32 / 40.;
                    self.q
                        .project(b.faces[face] + b.axes.radial(a) * b.radius * r)
                })
                .collect()
        };
        let a = rim(front, 1.);
        let face = if metal(i) { self.gold } else { self.aqua };
        if !metal(i) {
            self.shell(&a, &rim(1 - front, 1.), ink, ghost);
        }
        let edge = if active || hot { 2.2 } else { 1. };
        self.p.add(Shape::convex_polygon(
            a.clone(),
            self.bg.gamma_multiply(if ghost { 0.45 } else { 1. }),
            Stroke::NONE,
        ));
        self.p.add(Shape::convex_polygon(
            a,
            face.gamma_multiply(if active { 0.36 } else { 0.14 }),
            (edge, ink),
        ));
        if b.radius * self.q.scale > 13. {
            self.p.add(Shape::closed_line(
                rim(front, if metal(i) { 0.22 } else { 0.83 }),
                (1., ink.gamma_multiply(0.65)),
            ));
        }
        if active {
            let base = self.q.project(b.anchor);
            let tip = self.q.project(b.anchor + b.axes.normal * (b.radius + 0.10));
            if base.distance(tip) > 6. {
                self.p.arrow(base, tip - base, (1.4, self.gold));
            }
        }
    }

    fn cable(&self, d: Destination, c: Capsule, selected: bool, hot: bool) {
        let pos = self.q.project(c.position);
        let base = self.q.project(Point::new(c.position.x, c.position.y, 0.));
        let color = if hot {
            self.ink
        } else if selected {
            self.aqua
        } else {
            self.blue
        };
        if !matches!(d, Destination::Close(..)) {
            self.p
                .line_segment([base, pos], (1.3, color.gamma_multiply(0.6)));
            self.p
                .line_segment([base - vec2(6., 0.), base + vec2(6., 0.)], (2., color));
        }
        let tip = self.q.project(c.position + c.axis * 0.3) - pos;
        if tip.length() > 0.8 {
            let length = if selected { 32. } else { 23. };
            self.p.arrow(pos, tip.normalized() * length, (1.7, color));
            self.p
                .line_segment([pos, pos - tip.normalized() * 8.], (4., color));
        }
        let r = if selected { 6.5 } else { 4. };
        if selected {
            self.p.circle_stroke(pos, r + 4., (1.6, color));
        }
        self.p.circle(pos, r, color, (1., self.bg));
    }

    fn path(&self, s: &Study, a: &Arrival, color: Color32, width: f32) {
        let origin = if a.ray.bounces[0].is_none()
            && let Destination::Close(i, bottom) = s.target
            && i == s.id
        {
            s.g.instruments[i].faces[usize::from(bottom)]
        } else {
            s.origin
        };
        let ends = std::iter::once(origin)
            .chain(a.ray.bounces.iter().flatten().map(|b| b.point))
            .chain([s.mic.position]);
        self.p.add(Shape::line(
            ends.map(|v| self.q.project(v)).collect(),
            (width, color),
        ));
        if width > 1. {
            for bounce in a.ray.bounces.iter().flatten() {
                self.p
                    .circle(self.q.project(bounce.point), 4., self.bg, (2., color));
            }
        }
    }

    fn labels(&self, k: &Kit, s: &Study, e: &Editor) {
        let source = self.q.project(s.origin);
        self.p.circle(source, 4.5, self.gold, (1., self.bg));
        let destination = self.q.project(s.mic.position);
        let selected = &s.paths[s.selected(e)];
        // Keep labels clear of the physical handles, including when two
        // stands line up in elevation or the floor bounce sits under a drum.
        let mut occupied = vec![source, destination];
        occupied.extend(
            selected
                .ray
                .bounces
                .iter()
                .flatten()
                .map(|b| self.q.project(b.point)),
        );
        let mut used: Vec<_> = occupied
            .iter()
            .map(|p| Rect::from_center_size(*p, Vec2::splat(20.)))
            .collect();
        let mut mark = |pt: Pos2, text: String, c: Color32, sign: f32| {
            let size = self
                .p
                .layout_no_wrap(text.clone(), FontId::proportional(12.), c)
                .size()
                + vec2(10., 6.);
            let dx = size.x * 0.5 + 15.;
            for offset in [
                vec2(0., 22. * sign),
                vec2(-dx, 0.),
                vec2(dx, 0.),
                vec2(0., -22. * sign),
                vec2(dx, 22. * sign),
                vec2(-dx, 22. * sign),
            ] {
                let r = Rect::from_center_size(pt + offset, size);
                if self.p.clip_rect().contains_rect(r)
                    && !used.iter().any(|prev| prev.intersects(r))
                {
                    self.badge(r.center(), text, c);
                    used.push(r);
                    break;
                }
            }
        };
        mark(destination, studio::mic_name(s.target, k), self.aqua, -1.);
        mark(source, NAMES[s.id].to_owned(), self.gold, 1.);
        if e.tab != Tab::Modes {
            for bounce in selected.ray.bounces.iter().flatten() {
                mark(
                    self.q.project(bounce.point),
                    inspect::wall_name(bounce.wall).into(),
                    self.aqua,
                    -1.,
                );
            }
        }
        if let Some((pair, side)) = s.target.pair() {
            let other = self.q.project(pair.capsules(&s.g)[1 - side].position);
            if other.distance(destination) > 30. {
                mark(other, ["R", "L"][side].to_owned(), self.blue, -1.);
            }
        }
        let view = self.q.view;
        let caption = match view {
            View::Top => "Top   ·   X × Y",
            View::Front => "Front   ·   X × Z",
            View::Side => "Side   ·   Y × Z",
            View::Orbit => "3D   ·   metres",
        };
        self.p.text(
            self.p.clip_rect().left_top() + vec2(9., 9.),
            Align2::LEFT_TOP,
            caption,
            FontId::proportional(12.),
            self.faint,
        );
    }

    pub(super) fn scene(&self, k: &Kit, s: &Study, e: &Editor, hot: Option<Handle>) {
        self.room(&s.g, self.q.view);
        self.floor(k, &s.g, e, hot);
        if e.tab == Tab::Modes
            && let Some(mode) = s.mode(e)
        {
            field::pressure(self, &e.camera, s, mode);
        }
        let mut order: Vec<_> = k.bank(percussion(s.id)).collect();
        order.sort_by(|&a, &b| {
            self.q
                .depth(s.g.instruments[a].center)
                .total_cmp(&self.q.depth(s.g.instruments[b].center))
        });
        for i in order {
            self.body(
                i,
                s.g.instruments[i],
                i == s.id,
                hot == Some(Handle::Body(i)),
                e.tab == Tab::Modes,
            );
        }
        if e.tab != Tab::Modes {
            let chosen = s.selected(e);
            if e.camera.show_all {
                for (i, a) in s.paths.iter().enumerate().skip(1) {
                    if i != chosen {
                        self.path(s, a, self.blue.gamma_multiply(0.26), 0.8);
                    }
                }
            }
            self.path(s, &s.paths[0], self.gold, 1.6);
            if chosen > 0 {
                self.path(s, &s.paths[chosen], self.aqua, 2.);
            }
        }
        for d in mics(k, s, e.camera.spots) {
            self.cable(d, d.mic(&s.g), d == s.target, hot == Some(Handle::Mic(d)));
        }
        self.labels(k, s, e);
    }
}
