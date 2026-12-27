use super::*;
use clip_ui::icons::Icon;
use link::Bend;
use tools::Drag;

pub(super) fn tile(ui: &Ui, p: &AppPalette, r: Rect, kind: Kind, selected: bool, hot: bool) {
    let colors = WorkbenchColors::from_palette(p);
    let border = if hot || selected {
        colors.accent
    } else {
        colors.border_subtle
    };
    let ink = if selected {
        colors.accent
    } else {
        colors.text_secondary
    };
    let mut camera = crate::diagram_preview::Camera::default();
    camera.scale = 0.3;
    let scene = Scene {
        camera: &camera,
        paint: ui.painter_at(r),
        r,
        colors,
    };
    let paper = if hot {
        scene.colors.hover
    } else {
        scene.colors.recessed
    };
    scene.paint.rect(
        r,
        6.,
        paper,
        Stroke::new(if selected { 2. } else { 1. }, border),
        StrokeKind::Inside,
    );
    let size = match kind {
        Kind::Actor => vec2(18., 29.),
        Kind::Storage => vec2(25., 24.),
        Kind::Diamond => vec2(30., 22.),
        k if k.fixed_ratio() => Vec2::splat(23.),
        _ => vec2(34., 21.),
    };
    let sample = Rect::from_center_size(r.center() - vec2(0., 8.), size);
    symbol(
        &scene,
        sample,
        kind,
        paper,
        Stroke::new(if kind == Kind::End { 3. } else { 1.5 }, ink),
    );
    if kind == Kind::Class {
        for y in [-3., 4.] {
            scene.paint.line_segment(
                [
                    sample.left_center() + vec2(0., y),
                    sample.right_center() + vec2(0., y),
                ],
                Stroke::new(1., ink),
            );
        }
    }
    scene.paint.text(
        r.center() + vec2(0., 16.),
        Align2::CENTER_CENTER,
        kind.title(),
        FontId::proportional(12.5),
        scene.colors.text_primary,
    );
}

fn actor(p: &egui::Painter, r: Rect, stroke: Stroke) {
    let h = r.height() * 0.75;
    let head = r.center_top() + vec2(0., h * 0.14);
    let neck = r.center_top() + vec2(0., h * 0.28);
    let hips = r.center_top() + vec2(0., h * 0.62);
    p.circle_stroke(head, h * 0.14, stroke);
    p.line_segment([neck, hips], stroke);
    for dx in [-1., 1.] {
        p.line_segment(
            [
                neck + vec2(0., h * 0.1),
                neck + vec2(h * 0.33 * dx, h * 0.15),
            ],
            stroke,
        );
        p.line_segment([hips, hips + vec2(h * 0.22 * dx, h * 0.38)], stroke);
    }
}

fn folded(p: &egui::Painter, r: Rect, bg: Color32, stroke: Stroke) {
    let f = (r.height() * 0.22).min(r.width() * 0.27);
    let a = r.right_top() - vec2(f, 0.);
    let b = r.right_top() + vec2(0., f);
    p.add(egui::Shape::convex_polygon(
        vec![r.left_top(), a, b, r.right_bottom(), r.left_bottom()],
        bg,
        stroke,
    ));
    p.add(egui::Shape::line(vec![a, a + vec2(0., f), b], stroke));
}

fn symbol(scene: &Scene, r: Rect, kind: Kind, bg: Color32, stroke: Stroke) {
    let p = &scene.paint;
    let ink = stroke.color;
    match kind {
        Kind::Actor => actor(p, r, stroke),
        Kind::Note => folded(p, r, bg, stroke),
        Kind::Task | Kind::User | Kind::Service | Kind::Box | Kind::Class | Kind::Round => {
            let radius = if matches!(kind, Kind::Box | Kind::Class) {
                0.
            } else {
                r.height() * 0.14
            };
            p.rect(r, radius, bg, stroke, StrokeKind::Inside);
            if kind == Kind::Service || kind == Kind::User {
                let size = (r.height() * 0.37).clamp(5., 18.);
                let slot = Rect::from_min_size(r.min + Vec2::splat(size * 0.35), Vec2::splat(size));
                if kind == Kind::Service {
                    Icon::Settings.paint(p, slot, ink)
                } else {
                    p.circle_stroke(
                        slot.center_top() + vec2(0., size * 0.23),
                        size * 0.2,
                        Stroke::new(1., ink),
                    );
                    p.rect_stroke(
                        Rect::from_min_max(slot.left_center(), slot.right_bottom()),
                        2.,
                        Stroke::new(1., ink),
                        StrokeKind::Inside,
                    );
                }
            }
        }
        Kind::Package => {
            let tab = Rect::from_min_size(r.min, vec2(r.width() * 0.43, r.height() * 0.17));
            p.rect(tab, 0., bg, stroke, StrokeKind::Inside);
            p.rect(
                Rect::from_min_max(tab.left_bottom(), r.max),
                0.,
                bg,
                stroke,
                StrokeKind::Inside,
            );
        }
        Kind::Hexagon => {
            let d = vec2(r.width() * 0.19, 0.);
            p.add(egui::Shape::convex_polygon(
                vec![
                    r.left_center(),
                    r.left_top() + d,
                    r.right_top() - d,
                    r.right_center(),
                    r.right_bottom() - d,
                    r.left_bottom() + d,
                ],
                bg,
                stroke,
            ));
        }
        Kind::Text => {
            p.text(
                r.center(),
                Align2::CENTER_CENTER,
                "T",
                FontId::proportional(17.),
                ink,
            );
        }
        _ => scene.body(r, kind.symbol(), bg, stroke),
    }
    match kind {
        Kind::Decision | Kind::Parallel => {
            let d = if kind == Kind::Decision {
                vec2(0.16, 0.16)
            } else {
                vec2(0.24, 0.)
            } * r.width();
            for v in [d, d.rot90()] {
                p.line_segment(
                    [r.center() + v, r.center() - v],
                    Stroke::new(stroke.width * 1.4, ink),
                );
            }
        }
        Kind::Intermediate => {
            p.circle_stroke(r.center(), r.height() * 0.36, stroke);
        }
        _ => {}
    }
}

fn color(name: &str) -> Option<Color32> {
    match name {
        "yellow" => Some(Color32::from_rgb(255, 255, 141)),
        "white" => Some(Color32::WHITE),
        "black" => Some(Color32::BLACK),
        _ => Color32::from_hex(name).ok(),
    }
}

impl Shape {
    fn colors(&self, c: &WorkbenchColors, active: bool) -> (Color32, Color32, Stroke) {
        let authored = self.paint.fill.as_deref().and_then(color);
        let fill = authored.unwrap_or(if self.container { c.panel } else { c.raised });
        let fg = match authored {
            Some(v) if v.intensity() > 0.58 => Color32::from_gray(27),
            Some(_) => Color32::WHITE,
            None => c.text_primary,
        };
        let line = if active {
            c.accent
        } else {
            self.paint
                .outline
                .as_deref()
                .and_then(color)
                .unwrap_or(if authored.is_some() {
                    fg.gamma_multiply(0.86)
                } else {
                    c.text_secondary
                })
        };
        let stroke = Stroke::new(
            if self.kind == Kind::End {
                3.4
            } else if active {
                2.2
            } else {
                1.4
            },
            line,
        );

        (fg, fill, stroke)
    }

    fn draw(&self, sc: &Scene, rect: Rect, active: bool) {
        let r = sc.rect(rect);
        if !r.expand(32.).intersects(sc.r) {
            return;
        }
        let c = &sc.colors;
        let (fg, fill, stroke) = self.colors(c, active);
        if self.kind != Kind::Text {
            symbol(sc, r, self.kind, fill, stroke);
        }
        if self.kind.external() {
            let center = if self.kind == Kind::Actor {
                r.center_bottom() - vec2(0., r.height() * 0.1)
            } else if let Some(label) = &self.label_box {
                sc.xy(label.rect.center()+rect.center().to_vec2()-self.rect().center().to_vec2())
            } else {
                r.center_bottom() + vec2(0., 14. * sc.scale())
            };
            sc.fitted_text(
                center,
                short(&self.caption.value, 32),
                c.text_primary,
                12.,
                130. * sc.scale(),
            );
        } else if let Style::Ux(panel) = &self.paint.source
            && matches!(self.kind, Kind::Class | Kind::Note)
        {
            panel.draw(sc, r, fg, self.kind);
        } else {
            let offset = if self.kind == Kind::Storage {
                6. * sc.scale()
            } else {
                0.
            };
            let name = if self.caption.value.contains('<') && self.caption.slot.is_none() {
                "Rich text"
            } else {
                self.name()
            };
            sc.fitted_text(
                r.center() + vec2(0., offset),
                short(name, 36),
                fg,
                13.,
                r.width() * 0.82,
            );
        }
    }
}

impl Panel {
    fn draw(&self, sc: &Scene, r: Rect, fg: Color32, kind: Kind) {
        let k = sc.scale();
        let mut y = r.top() + k * 14.;
        let mut header = kind == Kind::Class;
        for (text, _) in &self.lines {
            if text.contains('=') {
                continue;
            }
            if text == "--" {
                sc.paint.line_segment(
                    [pos2(r.left(), y - 6. * k), pos2(r.right(), y - 6. * k)],
                    Stroke::new(1., fg.gamma_multiply(0.6)),
                );
                header = false;
                y += 5. * k;
            } else {
                if y + 6. * k > r.bottom() {
                    break;
                }
                let size = if header { 13. } else { 11.5 };
                if header {
                    sc.fitted_text(
                        pos2(r.center().x, y),
                        short(text, 32),
                        fg,
                        size,
                        r.width() * 0.85,
                    )
                } else {
                    let limit = ((r.width() / k - 16.) / 7.).max(2.) as usize;
                    sc.paint.text(
                        pos2(r.left() + 8. * k, y),
                        Align2::LEFT_CENTER,
                        short(text, limit),
                        FontId::proportional(size * k),
                        fg,
                    );
                }
                y += 16. * k;
            }
            if y > r.bottom() {
                break;
            }
        }
    }
}

impl Layout {
    pub(super) fn draw(&self, sc: &Scene, cursor: Option<Pos2>, place: Option<Kind>) {
        sc.background();
        let moving = self.tools.moving();
        let hover = cursor.and_then(|pt| self.hit(pt, sc.scale()));
        let active = |p| self.selected == Some(p) || hover == Some(p);
        for v in self.shapes.iter().filter(|v| v.container) {
            v.draw(sc, v.rect(), false);
        }
        for (i, link) in self.links.iter().enumerate() {
            self.draw_link(sc, i, link, active(Pick::Link(i)));
        }
        for (i, shape) in self.shapes.iter().enumerate().filter(|(_, v)| !v.container) {
            let rect = moving
                .filter(|(j, _)| *j == i)
                .map_or(shape.rect(), |(_, r)| r);
            shape.draw(sc, rect, active(Pick::Port(i.into())));
            if self.selected == Some(Pick::Port(i.into())) {
                let r = sc.rect(rect);
                sc.paint.rect_stroke(
                    r.expand(3.),
                    4.,
                    Stroke::new(1., sc.colors.accent),
                    StrokeKind::Outside,
                );
                sc.paint.rect(
                    Rect::from_center_size(r.max, Vec2::splat(10.)),
                    1.,
                    sc.colors.accent,
                    Stroke::new(1., sc.colors.recessed),
                    StrokeKind::Middle,
                );
                if self.can_start(i) && moving.is_none() {
                    sc.paint.circle(
                        sc.xy(self.pin(i, sc.scale())),
                        6.,
                        sc.colors.accent,
                        Stroke::new(2., sc.colors.recessed),
                    );
                }
            }
        }
        if let Some(pt) = cursor {
            self.ghost(sc, pt, place)
        }
    }

    fn draw_link(&self, sc: &Scene, i: usize, link: &Link, hot: bool) {
        let mut via = link.base.clone();
        if let Some(Drag::Route(j, k, bend)) = self.tools.drag
            && i == j
        {
            match bend {
                Bend::Move(at) => via[k] = at,
                Bend::Add(at) => via.insert(k, at),
                Bend::Remove => {}
            }
        }
        let path = link.project(&self.shapes, self.tools.moving(), via.clone());
        sc.line(&path, link.tips, link.dashed, hot, None);
        if let Some(label) = self.label_rect(link, &path)
            && sc.scale() > 0.32
        {
            sc.line_label(label, &link.caption.value, hot);
        }
        if self.selected == Some(Pick::Link(i)) && via.len() > 2 {
            for (index, pt) in via.iter().enumerate().skip(1).take(via.len() - 2) {
                let fill = if self.tools.bend == Some(index) {
                    sc.colors.accent
                } else {
                    sc.colors.raised
                };
                sc.paint
                    .circle(sc.xy(*pt), 5., fill, Stroke::new(2., sc.colors.accent));
            }
        }
    }
    fn ghost(&self, sc: &Scene, pt: Pos2, place: Option<Kind>) {
        let c = &sc.colors;
        if let Some(kind) = place {
            let corner = self.tools.grid(pt - kind.size() * 0.5);
            let r = sc.rect(Rect::from_min_size(corner, kind.size()));
            symbol(
                sc,
                r,
                kind,
                c.accent.gamma_multiply(0.16),
                Stroke::new(2., c.accent),
            );
        }
        let start = match self.tools.drag {
            Some(Drag::Join(i)) => Some(i),
            _ => self.tools.connect,
        };
        if let Some(i) = start {
            let a = &self.shapes[i];
            if let Some(j) = self.shape_at(pt)
                && self.can_link(i, j)
            {
                let rect = self.shapes[j].rect();
                sc.paint.rect_stroke(
                    sc.rect(rect).expand(4.),
                    5.,
                    Stroke::new(2., c.success),
                    StrokeKind::Outside,
                );
                sc.line(
                    &self.connection_path(i, j),
                    [Tip::Line, Tip::Arrow],
                    true,
                    true,
                    None,
                );
            } else {
                sc.line(
                    &[link::border(a.rect(), pt, a.kind), pt],
                    [Tip::Line, Tip::Arrow],
                    true,
                    true,
                    None,
                );
            }
        }
    }
}
