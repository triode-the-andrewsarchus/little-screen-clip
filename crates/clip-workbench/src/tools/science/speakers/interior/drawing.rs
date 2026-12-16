use super::super::{Units, view};
use super::{Divider, Geometry, Interior, MAX, Project, Section, Segment, V};
use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Sense, Shape, Ui, vec2};

#[derive(Default)]
pub(super) struct Drawing {
    pub selected: usize,
    drag: Option<Drag>,
}
struct Drag {
    adding: bool,
    start: V,
    original: Divider,
    handle: Option<usize>,
}
struct Canvas {
    painter: Painter,
    origin: Pos2,
    scale: f32,
    ink: Color32,
    bg: Color32,
    accent: Color32,
}
impl Drawing {
    pub fn show(
        &mut self,
        ui: &mut Ui,
        p: &mut Project,
        g: &Geometry,
        u: Units,
        h: f32,
        edit: bool,
    ) -> bool {
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click_and_drag());
        let scale = ((rect.width() - 32.) / g.depth as f32).min((h - 65.) / g.height as f32);
        let c = Canvas {
            painter: ui.painter_at(rect),
            origin: rect.center() - vec2(g.depth as f32, g.height as f32) * scale * 0.5,
            scale,
            ink: ui.visuals().text_color(),
            bg: view::plot_bg(ui),
            accent: ui.visuals().hyperlink_color,
        };
        c.painter.rect_filled(rect, 6., c.bg);
        c.cabinet(g);
        c.hardware(g);
        let length = c
            .path(g)
            .map(|n| format!("   ·   Path ≈ {}", u.length(n)))
            .unwrap_or_default();
        c.text(
            rect.center_top() + vec2(0., 15.),
            format!(
                "Front    ←    {} deep   ×   {} high{}",
                u.length(g.depth),
                u.length(g.height),
                length
            ),
        );
        for (i, panel) in g.interior.panels[..g.interior.count].iter().enumerate() {
            c.panel(g.section(), *panel, i, edit && i == self.selected);
        }
        let hint = if edit {
            "Drag to draw   ·   Move a panel or drag its ends"
        } else {
            "Proposed layout   ·   Apply to edit"
        };
        c.text(rect.center_bottom() - vec2(0., 15.), hint);
        if !edit {
            self.drag = None;
            return false;
        }
        if response.drag_stopped() || !ui.input(|i| i.pointer.primary_down()) {
            self.drag = None;
        }
        let s = g.section();
        let drawing = response.drag_started_by(egui::PointerButton::Primary);
        let started = drawing || response.clicked_by(egui::PointerButton::Primary);
        if started
            && let Some(origin) =
                ui.input(|i| i.pointer.press_origin().or(i.pointer.interact_pos()))
        {
            self.begin(&p.interior, s, c.world(origin), 10. / scale as f64, drawing);
        }
        if let Some(pos) = response.interact_pointer_pos() {
            self.update_drag(&mut p.interior, s, c.world(pos));
        }
        started
    }
    fn update_drag(&mut self, inside: &mut Interior, s: Section, at: V) {
        let Some(d) = &mut self.drag else { return };
        let board = d.moved(s, at);
        if d.adding {
            if board.full(s).length() < s.wall || inside.count == MAX {
                return;
            }
            self.selected = inside.count;
            inside.push(board.ends[0], board.ends[1], 0.);
            d.adding = false;
        } else if self.selected < inside.count
            && (d.original.ends[0] != d.original.ends[1] || board.full(s).length() >= s.wall)
        {
            inside.panels[self.selected] = board;
        }
    }
    fn begin(&mut self, inside: &Interior, s: Section, at: V, tol: f64, draw: bool) {
        let near = inside.panels[..inside.count]
            .iter()
            .enumerate()
            .map(|(i, board)| (i, board.full(s).distance(at)))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((i, _)) = near.filter(|(_, d)| *d <= tol.max(s.wall * 0.5)) {
            self.selected = i;
            let original = inside.panels[i];
            let handle = original
                .ends
                .iter()
                .position(|v| (s.point(*v) - at).norm() < tol);
            self.drag = draw.then_some(Drag {
                adding: false,
                start: at,
                original,
                handle,
            });
        } else if draw && inside.count < MAX && (s.point(s.fraction(at)) - at).norm() <= s.wall {
            self.drag = Some(Drag {
                adding: true,
                start: at,
                original: Divider {
                    ends: [s.fraction(at); 2],
                    gap: 0.,
                },
                handle: Some(1),
            });
        }
    }
}
impl Drag {
    fn moved(&self, s: Section, at: V) -> Divider {
        let mut result = self.original;
        if let Some(i) = self.handle {
            result.ends[i] = s.fraction(at);
        } else {
            let from = self.original.ends.map(|v| s.point(v));
            let dy = (at.y - self.start.y).clamp(
                s.wall - from[0].y.min(from[1].y),
                s.height - s.wall - from[0].y.max(from[1].y),
            );
            let min = s.wall - from[0].x.min(from[1].x);
            let max = from
                .map(|v| s.end(v.y + dy) - v.x)
                .into_iter()
                .fold(f64::INFINITY, f64::min);
            if min <= max {
                let delta = V::new((at.x - self.start.x).clamp(min, max), dy);
                result.ends = from.map(|v| s.fraction(v + delta));
            }
        }
        result
    }
}
impl Canvas {
    fn pos(&self, v: V) -> Pos2 {
        self.origin + vec2(v.x as f32, v.y as f32) * self.scale
    }
    fn world(&self, pos: Pos2) -> V {
        let d = (pos - self.origin) / self.scale;
        V::new(d.x as f64, d.y as f64)
    }
    fn text(&self, p: Pos2, t: impl ToString) {
        self.painter.text(
            p,
            Align2::CENTER_CENTER,
            t,
            FontId::proportional(13.),
            self.ink,
        );
    }
    fn rear(&self, s: Section) -> impl Iterator<Item = Pos2> + '_ {
        (0..=64).map(move |i| self.pos(s.point([1., i as f64 / 64.])))
    }
    fn cabinet(&self, g: &Geometry) {
        let outer = Section {
            wall: 0.,
            ..g.section()
        };
        for (s, color) in [
            (outer, Color32::from_rgb(156, 109, 77)),
            (g.section(), self.bg),
        ] {
            let mut path = vec![self.pos(s.point([0., 0.]))];
            path.extend(self.rear(s));
            path.push(self.pos(s.point([0., 1.])));
            self.painter
                .add(Shape::convex_polygon(path, color, egui::Stroke::NONE));
        }
        let l = g.interior.lining;
        if l.material.resistivity().is_none() {
            return;
        }
        let s = g.section();
        let color = self.accent.gamma_multiply(0.46 * l.coverage as f32);
        for (wall, points) in [
            (2, [[0., 0.], [1., 0.]]),
            (3, [[0., 1.], [1., 1.]]),
            (4, [[0., 0.], [0., 1.]]),
        ] {
            if l.walls[wall] {
                let line = points.map(|p| self.pos(s.point(p)));
                self.painter
                    .line_segment(line, (l.thickness as f32 * self.scale, color));
            }
        }
        if l.walls[5] {
            self.painter.add(Shape::line(
                self.rear(s).collect(),
                (l.thickness as f32 * self.scale, color),
            ));
        }
    }
    fn hardware(&self, g: &Geometry) {
        let fill = Color32::from_rgb(93, 101, 110);
        for &o in &g.openings {
            let [x, y] = o.center;
            let r = o.cut[1] / 2.;
            if !o.driver() {
                let route = g.route(o);
                for i in 0..route.legs {
                    let corners = [(i, -r), (i + 1, -r), (i + 1, r), (i, r)]
                        .map(|(j, d)| self.pos(route.point(j, d)));
                    self.painter.add(Shape::convex_polygon(
                        corners.to_vec(),
                        fill,
                        (1., self.ink),
                    ));
                }
            } else if g.side(o) {
                self.painter.circle(
                    self.pos(V::new(x, y)),
                    r as f32 * self.scale,
                    fill,
                    (1., self.ink),
                );
            } else {
                let rect = Rect::from_two_pos(
                    self.pos(V::new(0., y - r)),
                    self.pos(V::new(g.basket, y + r)),
                );
                self.painter.rect_filled(rect, 3., fill);
                self.text(rect.center(), "Driver");
            }
        }
    }
    fn panel(&self, s: Section, board: Divider, i: usize, selected: bool) {
        let color = if selected {
            self.accent
        } else {
            Color32::from_rgb(214, 154, 93)
        };
        for seg in board.parts(s) {
            let n = seg.normal() * (s.wall * 0.5);
            let shape = [seg.a + n, seg.b + n, seg.b - n, seg.a - n].map(|v| self.pos(v));
            self.painter.add(Shape::convex_polygon(
                shape.to_vec(),
                color,
                egui::Stroke::NONE,
            ));
        }
        let [a, b] = board.ends.map(|p| self.pos(s.point(p)));
        let center = a.lerp(
            b,
            if board.gap == 0. {
                0.5
            } else {
                (1. - board.gap as f32) * 0.25
            },
        );
        self.painter.circle(center, 9., self.bg, (1., color));
        self.text(center, i + 1);
        if selected {
            for (pt, label) in [(a, "A"), (b, "B")] {
                self.painter.circle(pt, 8., self.bg, (1.5, color));
                self.text(pt, label);
            }
        }
    }
    // Illustrative passage centerline only. The pressure solver uses the walls directly.
    fn path(&self, g: &Geometry) -> Option<f64> {
        let points = g.passage()?;
        let line: Vec<_> = points.iter().map(|v| self.pos(*v)).collect();
        self.painter.extend(Shape::dashed_line(
            &line,
            (1.5, Color32::from_rgb(68, 189, 156)),
            5.,
            4.,
        ));
        Some(path_length(&points))
    }
}

pub(super) fn path_length(points: &[V]) -> f64 {
    points.windows(2).map(|w| (w[1] - w[0]).norm()).sum()
}
impl Divider {
    fn upright(self, s: Section, min: f64, max: f64) -> Option<Segment> {
        let line = self.full(s);
        (line.a.x > min && line.a.x < max && (line.a.x - line.b.x).abs() < 0.1 && self.gap == 0.)
            .then_some(line)
    }
}
impl Geometry {
    pub(super) fn passage(&self) -> Option<Vec<V>> {
        let g = self;
        let inside = g.interior;
        let s = g.section();
        let shelf = inside.panels[0].full(s);
        if g.folded()
            || inside.count < 3
            || (shelf.a.y - shelf.b.y).abs() > 0.1
            || shelf.a.x > s.wall + 0.1
        {
            return None;
        }
        let driver = g.openings.iter().find(|o| o.driver())?;
        let vent = g.openings.iter().find(|o| !o.driver())?;
        let mouth = g.route(*vent).end();
        let mut points = vec![V::new(
            if g.side(*driver) {
                driver.center[0]
            } else {
                g.basket
            },
            driver.center[1],
        )];
        let mut last = points[0].x;
        for (i, panel) in inside.panels[1..inside.count].iter().enumerate() {
            let Segment { a, b } = panel.upright(s, last, shelf.b.x)?;
            let y = if i % 2 == 0 {
                (b.y + shelf.a.y) / 2.
            } else {
                (a.y + s.wall) / 2.
            };
            let mid = (a.x + last) / 2.;
            points.push(V::new(mid, points.last()?.y));
            points.push(V::new(mid, y));
            last = a.x;
        }
        let rear = (shelf.b.x + s.end(shelf.b.y)) / 2.;
        points.extend([V::new(rear, points.last()?.y), V::new(rear, mouth.y), mouth]);

        Some(points)
    }
}

#[test]
fn drawing_commits_only_a_usable_panel() {
    let mut p = Project::default();
    let g = Geometry::new(&p, p.size().unwrap());
    let s = g.section();
    let at = s.point([0.5, 0.5]);
    let mut d = Drawing::default();
    d.begin(&p.interior, s, at, 5., true);
    d.update_drag(&mut p.interior, s, at + V::x());
    assert_eq!(p.interior.count, 0);
    d.update_drag(&mut p.interior, s, at + V::x() * 40.);
    assert_eq!(p.interior.count, 1);
    d.update_drag(&mut p.interior, s, at);
    assert!(p.interior.panels[0].full(s).length() >= s.wall);
}
