use super::*;
use egui::{Painter, Pos2, Vec2};
use std::f32::consts::TAU;

pub const KEYS: [egui::Key; N] = {
    use egui::Key::*;
    [
        A, S, D, F, G, H, J, K, L, Semicolon, Q, W, E, Z, R, T, Y, U, I, O, P, X, C, V, B, N, M,
        Comma, Period,
    ]
};

// A shallow oblique view keeps percussion closeups playable.
#[derive(Clone, Copy)]
struct Face {
    c: Pos2,
    r: f32,
    aspect: f32,
}
impl Face {
    fn project(self, uv: Vec2) -> Vec2 {
        vec2(uv.x, self.aspect * uv.y) * self.r
    }
    fn local(self, v: Vec2) -> Vec2 {
        vec2(v.x, v.y / self.aspect) / self.r
    }
    fn hit(self, pt: Pos2, outline: metalwork::Outline) -> Option<Vec2> {
        let local = self.local(pt - self.c);
        (local.length() <= outline.radius(local.angle())).then_some(local)
    }
    fn radii(self) -> Vec2 {
        self.project(vec2(1., 1.))
    }
}

pub(super) fn cutout_centers(pattern: usize) -> impl Iterator<Item = (Vec2, f32)> {
    cutouts(pattern).iter().flat_map(|&(count, offset, size)| {
        let pitch = TAU / count as f32;
        (0..count).map(move |j| (Vec2::angled((j as f32 + 0.5) * pitch) * offset, size))
    })
}

impl Drums {
    pub(super) fn contact(&self, i: usize, uv: Vec2) -> Vec2 {
        let piece = self.kit.pieces[i];
        let (r, angle) = if let Some(s) = self.builder.plates.get(i) {
            s.top.sheet.nearest(uv.length(), uv.angle())
        } else if metal(piece.role(i)) && piece.holes != 0 {
            nearest_metal(piece.holes, uv.length(), uv.angle())
        } else {
            return uv;
        };
        Vec2::angled(angle) * r
    }
    pub(super) fn outline(&self, i: usize) -> metalwork::Outline {
        self.builder
            .plates
            .get(i)
            .map(|s| s.top.sheet.outline)
            .unwrap_or_default()
    }
    pub(super) fn sweep_at(
        &mut self,
        ui: &Ui,
        response: &egui::Response,
        i: usize,
        point: Vec2,
        movement: Vec2,
    ) {
        let piece = self.kit.pieces[i];
        if (piece.brush_span().is_none() && piece.build.is_none_or(|b| b.family != Family::Gong))
            || !response.dragged_by(egui::PointerButton::Primary)
            || movement == Vec2::ZERO
        {
            return;
        }
        // Use metres per second so the same gesture sounds alike in
        // the magnified view, on a small kit and across display rates.
        let dt = ui.input(|input| input.stable_dt).max(0.001);
        let speed = movement.length() * piece.size * 0.0127 / dt;
        if self.play.selected != i {
            self.select(i);
        }
        self.play.angle[i] = point.angle();
        self.play.radius[i] = point.length().min(1.);
        self.play.stroke = Stroke::Surface;
        self.trigger(Action::Sweep { speed });
    }
    fn play_at(&mut self, ui: &mut Ui, response: egui::Response, i: usize, delta: Vec2, pt: Pos2) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        let radial = delta.length();
        ui.painter_at(response.rect)
            .circle_stroke(pt, 5., (1.5, Color32::BLACK));
        let response = response.on_hover_text(format!(
            "{} · {}  ·  Right-click to damp",
            self.kit.label(i),
            self.kit.pieces[i]
                .build
                .filter(|b| b.family.zones() > 1 || b.family == Family::Gong)
                .map_or_else(
                    || zone(i, radial, self.playing_kit().pieces[i]).to_owned(),
                    |b| if b.family == Family::Gong {
                        "Drag to rub".to_owned()
                    } else {
                        b.zone_name(b.zone(radial, delta.angle()))
                    }
                )
        ));
        if response.clicked() || response.secondary_clicked() {
            self.select(i);
            if response.secondary_clicked() {
                self.trigger(Action::Choke(i));
            } else {
                self.play.angle[i] = delta.angle();
                self.play.radius[i] = radial;
                self.strike();
            }
        }
    }
}

pub fn zone(i: usize, r: f32, p: Piece) -> &'static str {
    match (metal(p.role(i)), r) {
        (true, x) if x < p.plate.bell => "Bell",
        (true, x) if x < 0.82_f32.min(1. - p.plate.lip) => "Bow",
        (true, _) => "Edge",
        (false, x) if x < 0.3 => "Center",
        (false, x) if x < 0.85 => "Off center",
        (false, _) => "Rim",
    }
}

impl Face {
    fn note_fields(self, p: &Painter, b: Build, ink: Color32) {
        for j in 0..b.family.zones() {
            let (r, a) = b.point(j);
            let (x, y) = (r * a.cos(), r * a.sin());
            let size = if j == 0 {
                0.3
            } else {
                0.233 - j as f32 * 0.006
            };
            let center = self.c + self.project(vec2(x, y));
            let radii = self.radii() * size;
            p.add(egui::Shape::ellipse_filled(
                center,
                radii,
                Color32::from_gray(36),
            ));
            p.add(egui::Shape::ellipse_filled(center, radii * 0.92, ink));
            if self.r > 105. {
                p.text(
                    center,
                    egui::Align2::CENTER_CENTER,
                    b.zone_name(j),
                    egui::FontId::proportional(16.),
                    Color32::BLACK,
                );
            }
        }
    }
    fn bars(self, p: &Painter, b: Build, ink: Color32) {
        let label_color = p.ctx().global_style().visuals.text_color();
        let rail = Color32::from_gray(36);
        p.rect_filled(
            Rect::from_center_size(self.c, self.project(vec2(1.82, 0.52))),
            3.,
            rail,
        );
        for j in 0..b.family.zones() {
            let (r, a) = b.point(j);
            let x = r * a.cos();
            let center = self.c + self.project(vec2(x, 0.));
            // Shorten the pictured outer keys to keep the whole playing
            // surface inside the same footprint as the strike projection.
            let h = 1.35 * (1. - 0.023 * j as f32).min((1. - x * x).sqrt());
            let size = self.project(vec2(0.142, h));
            let accidental = matches!(b.note(j).rem_euclid(12), 1 | 3 | 6 | 8 | 10);
            let fill = if accidental {
                ink.gamma_multiply(0.62)
            } else {
                ink
            };
            p.rect_filled(Rect::from_center_size(center, size), 3., fill);
            for sign in [-1., 1.] {
                p.add(egui::Shape::ellipse_filled(
                    center + vec2(0., sign * size.y * 0.29),
                    self.radii() * 0.017,
                    rail,
                ));
            }
            if size.x > 35. {
                p.text(
                    center + vec2(0., size.y * 0.5 + 11.),
                    egui::Align2::CENTER_CENTER,
                    b.zone_name(j),
                    egui::FontId::proportional(14.),
                    label_color,
                );
            }
        }
    }

    fn percussion(self, painter: &Painter, b: Build) {
        use Family::*;
        let art = Drawing {
            face: self,
            painter,
        };
        match b.family {
            Xylophone => self.bars(painter, b, WOOD),
            Vibraphone => self.bars(painter, b, STEEL),
            Handpan | SteelTongue | WoodTongue => {
                let ink = if b.family == WoodTongue { WOOD } else { STEEL };
                art.oval(0., 0., 0.99, ink.gamma_multiply(0.74));
                self.note_fields(painter, b, ink);
            }
            Bongos => {
                art.slab(0., 0., 0.5, 0.21, WOOD);
                let largest = b.body[0].max(b.body[1]);
                for (x, diameter) in [(-0.5, b.body[0]), (0.5, b.body[1])] {
                    let r = 0.49 * diameter / largest;
                    art.oval(x, 0., r, WOOD);
                    art.oval(x, 0., r * 0.87, SKIN);
                }
            }
            Djembe => {
                art.oval(0., 0., 1., WOOD);
                art.oval(0., 0., 0.89, SKIN);
            }
            Claves => {
                for (y, length) in [(-0.21, 1.), (0.21, b.body[4] / 100.)] {
                    let width = 1.77 * length / (b.body[4] / 100.).max(1.);
                    art.slab(0., y, width, 0.24, WOOD);
                    art.slab(0., y - 0.05, width - 0.06, 0.04, SKIN);
                }
            }
            Block | Cajon => art.box_body(b),
            Cabasa => art.shaker(b),
            Cowbell => art.bell(b),
            Gong => art.gong(b),
        }
    }
}

// Normalized stage coordinates keep the construction drawing and the
// playing regions aligned in the overhead, oblique and focused views.
struct Drawing<'a> {
    face: Face,
    painter: &'a Painter,
}
const WOOD: Color32 = Color32::from_rgb(176, 106, 62);
const BRASS: Color32 = Color32::from_rgb(206, 151, 75);
const STEEL: Color32 = Color32::from_rgb(121, 154, 163);
const DARK: Color32 = Color32::from_gray(36);
const SKIN: Color32 = Color32::from_rgb(228, 201, 155);

impl Drawing<'_> {
    fn oval(&self, x: f32, y: f32, r: f32, color: Color32) {
        self.painter.add(egui::Shape::ellipse_filled(
            self.face.c + self.face.project(vec2(x, y)),
            self.face.radii() * r,
            color,
        ));
    }
    fn slab(&self, x: f32, y: f32, w: f32, h: f32, color: Color32) {
        let c = self.face.c + self.face.project(vec2(x, y));
        self.painter.rect_filled(
            Rect::from_center_size(c, self.face.project(vec2(w, h))),
            3.,
            color,
        );
    }
    fn box_body(&self, b: Build) {
        self.slab(0., 0., 1.44, 1.34, WOOD);
        if b.family == Family::Block {
            let gap = (1.34 * b.body[4] / b.body[2]).clamp(0.04, 0.4);
            self.slab(0., 0., 1.28, gap, DARK);
        } else {
            for x in [-0.61, 0.61] {
                for y in [-0.53, 0., 0.53] {
                    self.oval(x, y, 0.027, DARK);
                }
            }
        }
    }
    fn shaker(&self, b: Build) {
        self.slab(0., 0.36, 0.2, 1.18, WOOD);
        self.slab(0., -0.19, 1.36, 0.93, DARK);
        let rows = b.body[3].round() as usize;
        let height = (0.86 * b.body[4] / (b.body[1] * 10.)).min(0.73 / rows as f32);
        for i in 0..rows {
            self.slab(
                0.,
                -0.62 + 0.86 * (i as f32 + 0.5) / rows as f32,
                1.29,
                height,
                STEEL,
            );
        }
    }
    fn bell(&self, b: Build) {
        let at = |x, y| self.face.c + self.face.project(vec2(x, y));
        let lip = 0.56 + 0.17 * b.body[5] / 32.;
        let neck = lip * (1. - b.body[4] / 100.);
        self.painter.add(egui::Shape::convex_polygon(
            vec![
                at(-neck, -0.8),
                at(neck, -0.8),
                at(lip, 0.64),
                at(-lip, 0.64),
            ],
            BRASS,
            egui::Stroke::NONE,
        ));
        self.slab(0., 0.58, lip * 1.86, 0.1, DARK);
    }
    fn gong(&self, b: Build) {
        let rim = (1. - b.body[3] / b.body[0]).max(0.7);
        let boss = (b.body[4] / b.body[0]).min(rim - 0.12);
        self.oval(0., 0., 1., BRASS);
        self.oval(0., 0., rim, DARK);
        self.oval(0., 0., rim - 0.07, BRASS);
        if boss > 0. {
            self.oval(0., 0., boss + 0.04, DARK);
            self.oval(0., 0., boss, BRASS);
        }
    }
}
impl Drums {
    pub(super) fn focus_extra(
        &mut self,
        ui: &mut Ui,
        b: Build,
        h: f32,
        frame: Option<surface::Field>,
    ) {
        let id = self.play.selected;
        ui.horizontal(|ui| {
            ui.strong(b.family.name());
            ui.weak(if b.family == Family::Gong {
                "Click to strike · Drag to rub · Right-click to damp"
            } else {
                "Strike anywhere · Right-click to damp"
            });
        });
        let wide = b.family.keys();
        let (area, response) = ui.allocate_exact_size(
            vec2(ui.available_width(), (h - 34.).max(166.)),
            if b.family == Family::Gong {
                Sense::click_and_drag()
            } else {
                Sense::click()
            },
        );
        let aspect = if wide { 0.46 } else { 1. };
        let face = Face {
            c: area.center(),
            r: 0.47 * area.width().min(area.height() / aspect),
            aspect,
        };
        let p = ui.painter_at(area);
        face.percussion(&p, b);
        let last = face.c + face.project(Vec2::angled(self.play.angle[id]) * self.play.radius[id]);
        p.circle_stroke(last, 7., (3., Color32::BLACK));
        p.circle_stroke(last, 7., (1.5, Color32::WHITE));
        if let Some(pt) = response.hover_pos()
            && let Some(delta) = face.hit(pt, Default::default())
        {
            self.sweep_at(ui, &response, id, delta, face.local(response.drag_delta()));
            self.play_at(ui, response, id, delta, pt);
        }
        if let Some(field) = frame {
            for j in 0..b.family.zones() {
                let (r, a) = b.point(j);
                let height = field
                    .iter()
                    .take(b.count())
                    .enumerate()
                    .map(|(k, &q)| surface::dot(q, b.shape(k, r, a)))
                    .sum::<f32>();
                let c = face.c + face.project(Vec2::angled(a) * r);
                let range = if wide { 0.067 } else { 0.17 };
                let radius = face.r * range * (height.abs() * 4.).min(1.);
                if radius > 1. {
                    p.circle_stroke(c, radius, (2., if height >= 0. { AQUA } else { GOLD }));
                }
            }
        }
    }
}
