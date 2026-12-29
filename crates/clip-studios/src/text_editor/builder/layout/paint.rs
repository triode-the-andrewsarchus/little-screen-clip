use super::*;
mod feedback;
mod symbols;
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
        Kind::Electrical(Circuit::InverterContact) => Vec2::splat(13.),
        Kind::Electrical(Circuit::Resistor | Circuit::IecResistor) => vec2(34., 9.),
        Kind::Diamond => vec2(30., 22.),
        k if k.fixed_ratio() => Vec2::splat(23.),
        _ => vec2(34., 21.),
    };
    let caption = r.height() >= 50.;
    let center = if caption {
        r.center() - vec2(0., 8.)
    } else {
        r.center()
    };
    let scale = ((r.width() - 8.) / size.x).min(1.);
    let sample = Rect::from_center_size(center, size * scale);
    symbol(
        &scene,
        sample,
        kind,
        paper,
        Stroke::new(if kind.ends() { 3. } else { 1.5 }, ink),
        None,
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
    if !caption {
        return;
    }
    clip_ui::ui_ext::fitted_line(
        Align2::CENTER_CENTER,
        &scene.paint,
        Rect::from_center_size(r.center() + vec2(0., 16.), vec2(r.width() - 4., 18.)),
        kind.title(),
        12.5,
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

fn symbol(
    scene: &Scene,
    r: Rect,
    kind: Kind,
    bg: Color32,
    stroke: Stroke,
    style: Option<&CellStyle>,
) {
    let p = &scene.paint;
    let ink = stroke.color;
    match kind {
        Kind::Electrical(glyph) => symbols::circuit(scene, r, glyph, bg, stroke, style),
        Kind::Actor => actor(p, r, stroke),
        Kind::Note => folded(p, r, bg, stroke),
        k if k.task() => symbols::activity(p, r, k, bg, stroke),
        k if k.gateway() => symbols::gateway(scene, r, k, bg, stroke),
        k if k.event() => symbols::event(scene, r, k, bg, stroke),
        Kind::Box | Kind::Class | Kind::Round => {
            let radius = if kind == Kind::Round {
                r.height() * 0.14
            } else {
                0.
            };
            p.rect(r, radius, bg, stroke, StrokeKind::Inside);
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
        Kind::Oval | Kind::Diamond | Kind::Storage | Kind::State | Kind::UseCase => {
            scene.body(r, kind.symbol(), bg, stroke)
        }
        _ => symbols::process(p, r, kind, bg, stroke),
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
    pub(super) fn colors(&self, c: &WorkbenchColors, active: bool) -> (Color32, Color32, Stroke) {
        let authored = self.paint.fill.as_deref().and_then(color);
        let fill = authored.unwrap_or(if self.frame.is_some() {
            c.panel
        } else {
            c.raised
        });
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
            if self.kind.ends() {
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

    fn draw(&self, sc: &Scene, rect: Rect, active: bool, scale: f32) {
        let r = sc.rect(rect);
        if !r.expand(32.).intersects(sc.r) {
            return;
        }
        let c = &sc.colors;
        let (fg, fill, stroke) = self.colors(c, active);
        if let Some(artwork) = self.placement.as_ref().and_then(|v| v.artwork.as_ref()) {
            artwork.paint(&sc.paint, r);
        } else if self.kind != Kind::Text {
            symbol(
                sc,
                r,
                self.kind,
                fill,
                stroke,
                self.placement.as_ref().map(|v| &v.style),
            );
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
                12_f32.max(10.5 / sc.scale()),
                130. * sc.scale(),
            );
        } else if let Style::Ux(panel) = &self.paint.source
            && matches!(self.kind, Kind::Class | Kind::Note)
        {
            panel.draw(sc, r, fg, self.kind, scale);
        } else {
            let r = self
                .placement
                .as_ref()
                .filter(|v| v.artwork.is_some())
                .map_or(r, |v| {
                    let [x, y, w, h] = v
                        .style
                        .label_frame([r.left(), r.top(), r.width(), r.height()].map(f64::from))
                        .map(|value| value as f32);
                    Rect::from_min_size(pos2(x, y), vec2(w, h))
                });
            let offset = match self.kind {
                Kind::Storage | Kind::Package | Kind::ManualInput => 6. * sc.scale(),
                Kind::Document => -r.height() * 0.07,
                k if k.task() && k != Kind::Task => r.height() * 0.06,
                _ => 0.,
            };
            let size = (13. * sc.scale()).max(11.).min(r.height() * 0.58);
            sc.fitted_text(
                r.center() + vec2(0., offset),
                short(&self.caption.value, 60),
                fg,
                size / sc.scale(),
                r.width()
                    * if matches!(
                        self.kind,
                        Kind::Cloud | Kind::Data | Kind::Process | Kind::Component
                    ) {
                        0.68
                    } else {
                        0.82
                    },
            );
        }
    }
}

impl Panel {
    fn draw(&self, sc: &Scene, r: Rect, fg: Color32, kind: Kind, scale: f32) {
        let k = sc.scale() * scale;
        for row in self.rows() {
            let y = r.top() + k * row.y;
            if y + 6. * k > r.bottom() {
                break;
            }
            if row.text == "--" {
                sc.paint.line_segment(
                    [pos2(r.left(), y - 6. * k), pos2(r.right(), y - 6. * k)],
                    Stroke::new(1., fg.gamma_multiply(0.6)),
                );
            } else if row.section == 0 && kind == Kind::Class {
                sc.fitted_text(
                    pos2(r.center().x, y),
                    short(row.text, 32),
                    fg,
                    13. * scale,
                    r.width() * 0.85,
                );
            } else {
                let limit = ((r.width() / k - 16.) / 7.).max(2.) as usize;
                sc.paint.text(
                    pos2(r.left() + 8. * k, y),
                    Align2::LEFT_CENTER,
                    short(row.text, limit),
                    FontId::proportional(11.5 * k),
                    fg,
                );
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
        for (i, v) in self
            .shapes
            .iter()
            .enumerate()
            .filter(|(_, v)| v.frame.is_some())
        {
            v.draw_frame(
                sc,
                v.live(&self.shapes, i, moving),
                active(Pick::Port(i.into())),
            );
        }
        for (i, link) in self.links.iter().enumerate() {
            self.draw_link(sc, i, link, active(Pick::Link(i)));
        }
        for (i, shape) in self
            .shapes
            .iter()
            .enumerate()
            .filter(|(_, v)| v.frame.is_none())
        {
            shape.draw(
                sc,
                shape.live(&self.shapes, i, moving),
                active(Pick::Port(i.into())),
                self.tools.step / 10.,
            );
        }
        match self.selected {
            Some(Pick::Port(port)) => self.handles(sc, port.node),
            Some(Pick::Link(i)) => self.terminals(sc, i),
            None => (),
        }
        self.feedback(sc, cursor, place);
    }

    fn handles(&self, sc: &Scene, i: usize) {
        let shape = &self.shapes[i];
        let rect = shape.live(&self.shapes, i, self.tools.moving());
        let r = sc.rect(rect);
        sc.paint.rect_stroke(
            r.expand(3.),
            4.,
            Stroke::new(1., sc.colors.accent),
            StrokeKind::Outside,
        );
        if shape.movable() {
            sc.paint.rect(
                Rect::from_center_size(r.max, Vec2::splat(10.)),
                1.,
                sc.colors.accent,
                Stroke::new(1., sc.colors.recessed),
                StrokeKind::Middle,
            );
        }
        if self.can_start(i) && self.tools.moving().is_none() {
            sc.paint.circle(
                sc.xy(self.pin(i, sc.scale())),
                6.,
                sc.colors.accent,
                Stroke::new(2., sc.colors.recessed),
            );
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
        sc.line(&path, link.tips, link.dashed, hot, link.ink(hot));
        link.annotations(sc, &path);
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
}
