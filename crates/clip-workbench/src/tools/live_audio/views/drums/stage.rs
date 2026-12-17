use super::*;
use egui::{Painter, Pos2, Vec2};
use std::f32::consts::TAU;

pub const KEYS: [egui::Key; N] = {
    use egui::Key::*;
    [A, S, D, F, G, H, J, K, L, Semicolon, Q, W, E]
};

fn ring(c: Pos2, r: f32, n: usize) -> impl Iterator<Item = Pos2> {
    (0..n).map(move |k| c + Vec2::angled(TAU * (k as f32 / n as f32 - 0.25)) * r)
}
fn cymbal(p: &Painter, c: Pos2, r: f32, piece: Piece) {
    let rgb = Color32::from_rgb;
    let gold = [
        rgb(209, 157, 83),
        rgb(213, 133, 72),
        rgb(227, 187, 97),
        rgb(186, 180, 167),
    ][piece.material];
    p.circle_filled(c, r, gold.gamma_multiply(0.8));
    let mut mesh = egui::Mesh::default();
    let shade = |v: f32| {
        gold.lerp_to_gamma(
            if v > 0. {
                Color32::WHITE
            } else {
                Color32::BLACK
            },
            v.abs(),
        )
    };
    mesh.colored_vertex(c, gold);
    for j in 0..=80 {
        let a = TAU * j as f32 / 80.;
        let shine = (2. * a + 1.3).sin() * 0.24 + (5. * a).cos() * 0.09;
        mesh.colored_vertex(c + Vec2::angled(a) * r, shade(shine));
        if j > 0 {
            mesh.add_triangle(0, j, j + 1);
        }
    }
    p.add(mesh);
    let rings = (6. + piece.plate.grooves * 21.) as usize;
    for k in 1..rings {
        p.circle_stroke(
            c,
            r * k as f32 / rings as f32,
            (0.8, Color32::from_black_alpha(39)),
        );
    }
    if piece.plate.lip > 0. {
        p.circle_stroke(
            c,
            r * (1. - piece.plate.lip),
            (r * 0.09, Color32::from_white_alpha(72)),
        );
    }
    let bell = piece.plate.bell;
    p.circle_filled(c, r * bell, shade(-0.16));
    p.circle_stroke(c, r * bell, (1., shade(0.19)));
    p.circle_filled(c, 3., Color32::from_gray(45));
    let holes = |distance: f32, n: usize, size: f32| {
        for pt in ring(c, r * distance, n) {
            p.circle_filled(pt, r * size, Color32::from_gray(33));
        }
    };
    match piece.holes {
        1 => holes(0.69, 6, 0.12),
        2 => holes(0.74, 8, 0.09),
        3 => {
            holes(0.74, 12, 0.065);
            holes(0.49, 8, 0.048);
        }
        4 => {
            for n in 3..9 {
                holes(n as f32 * 0.105, n * 5, 0.021);
            }
        }
        _ => {}
    }
}
fn skin(p: &Painter, c: Pos2, r: f32, piece: Piece, i: usize) {
    let rgb = Color32::from_rgb;
    let wood = [
        rgb(211, 150, 89),
        rgb(188, 104, 58),
        rgb(147, 67, 50),
        rgb(152, 111, 63),
        rgb(159, 172, 178),
        rgb(207, 161, 74),
    ][piece.material];
    let face = match i {
        TAIKO => rgb(225, 190, 145),
        KICK => rgb(91, 93, 94),
        _ if piece.heads[0] == 1 => rgb(224, 220, 211),
        _ => rgb(180, 187, 190),
    };
    p.circle_filled(c, r, wood);
    p.circle_stroke(c, r * 0.97, (2., Color32::from_gray(184)));
    for k in (1..=14).rev() {
        let tint = face.lerp_to_gamma(Color32::BLACK, 0.18 * (k as f32 / 14.).powi(4));
        p.circle_filled(c, r * 0.89 * k as f32 / 14., tint);
    }
    p.circle_stroke(c, r * 0.9, (1.5, Color32::from_gray(47)));
    for pos in ring(c, r * 0.967, piece.lugs) {
        p.circle_filled(pos, r * 0.051, Color32::from_gray(58));
        p.circle_filled(pos, r * 0.029, Color32::from_gray(220));
    }
    if i == KICK && piece.port > 0. {
        let radius = r * piece.port / piece.size;
        let pos = c + vec2(0.46, 0.30) * r;
        p.circle_filled(pos, radius, Color32::from_gray(26));
        p.circle_stroke(pos, radius, (1., wood));
    }
}
fn badge(p: &Painter, pos: Pos2, label: &str, font: f32, active: bool) {
    let text = p.layout_no_wrap(
        label.into(),
        FontId::proportional(font),
        if active {
            Color32::BLACK
        } else {
            Color32::WHITE
        },
    );
    let rect = Rect::from_center_size(pos, text.size());
    p.rect_filled(
        rect.expand2(vec2(6., 3.)),
        5.,
        if active {
            AQUA
        } else {
            Color32::from_black_alpha(202)
        },
    );
    p.galley(rect.min, text, Color32::WHITE);
}
impl Drums {
    fn mic_placement(&mut self, ui: &mut Ui, p: &Painter, c: Pos2, r: f32, area: Rect) {
        let id = self.play.selected;
        let piece = &mut self.kit.pieces[id];
        for bottom in [false, true] {
            let mic = if bottom { piece.underside() } else { *piece };
            if bottom && mic.level == 0. {
                continue;
            }
            let dir = Vec2::angled(mic.azimuth.to_radians());
            let tip = c + dir * r * mic.radial;
            let handle = ui
                .interact(
                    Rect::from_center_size(tip, vec2(20., 20.)),
                    ui.scope_id().with(("mic-tip", bottom)),
                    Sense::drag(),
                )
                .on_hover_cursor(egui::CursorIcon::Grab)
                .on_hover_text(if bottom {
                    "Drag to move the under mic independently"
                } else {
                    "Drag to move the top mic"
                });
            if handle.dragged()
                && let Some(pt) = handle.interact_pointer_pos()
            {
                let d = (pt - c) / r;
                let azimuth = d.angle().to_degrees().clamp(-180., 180.);
                if bottom {
                    piece.under.radial = d.length().min(1.);
                    piece.under.azimuth = Some(azimuth);
                } else {
                    piece.radial = d.length().min(1.);
                    piece.move_top(azimuth);
                }
            }
            motion::capsule(
                p,
                tip,
                if bottom { -dir } else { dir },
                if bottom { GOLD } else { AQUA },
            );
        }

        let y = area.top() - 24.;
        let scale = (area.width() * 0.5 - 40.) / 120.;
        p.hline(
            area.left() + 12. ..=area.right() - 12.,
            y,
            (1., plot_grid(ui)),
        );
        for sign in [-1., 1.] {
            let start = pos2(area.center().x + sign * scale * self.kit.spread * 0.5, y);
            let pt = start + vec2(sign * 8., 0.);
            motion::capsule(p, pt, vec2(sign, 0.), GOLD);
            let response = ui
                .interact(
                    Rect::from_center_size(pt, vec2(25., 25.)),
                    ui.scope_id().with(("overhead", sign > 0.)),
                    Sense::drag(),
                )
                .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
                .on_hover_text("Drag to change overhead spacing");
            if response.dragged()
                && let Some(mouse) = response.interact_pointer_pos()
            {
                self.kit.spread =
                    (((mouse.x - area.center().x) * sign - 8.) * 2. / scale).clamp(0., 240.);
            }
        }
        p.text(
            pos2(area.center().x, y - 6.),
            Align2::CENTER_BOTTOM,
            format!("Overheads   {:.0} cm apart", self.kit.spread),
            FontId::proportional(12.),
            ui.visuals().text_color(),
        );
    }
    pub fn stage(&mut self, ui: &mut Ui, h: f32) {
        let (area, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
        let p = ui.painter_at(area);
        p.rect_filled(area, 10., plot_bg(ui));
        let area = if self.motion.show_mics {
            Rect::from_min_max(area.min + vec2(0., 48.), area.max)
        } else {
            area
        };
        let size = area.width().min(area.height() / 0.72);
        let origin = area.center() - vec2(0.5, 0.36) * size;
        let now = ui.input(|i| i.time);
        let mut hit = None;
        let base = Kit::default();
        let at = |i: usize| {
            let (x, y, r) = LAYOUT[i];
            let scale = (self.kit.pieces[i].size / base.pieces[i].size)
                .sqrt()
                .clamp(0.81, 1.08);
            (origin + vec2(x, y) * size, r * size * scale)
        };
        let range = if self.play.percussion {
            TIMP..N
        } else {
            0..TIMP
        };
        for i in range.clone() {
            let (c, r) = at(i);
            p.circle_filled(c + vec2(2., 5.), r + 3., Color32::from_black_alpha(72));
            if metal(i) {
                cymbal(&p, c, r, self.kit.pieces[i]);
            } else {
                skin(&p, c, r, self.kit.pieces[i], i);
            }
        }
        for i in range {
            let (c, r) = at(i);
            self.mark(ui, &p, i, c, r, now);
            if let Some(pointer) = response.hover_pos().filter(|pt| pt.distance(c) <= r) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
                let delta = pointer - c;
                let radial = delta.length() / r;
                p.circle_stroke(pointer, 5., (1.5, Color32::BLACK));
                if response.clicked() || response.secondary_clicked() {
                    hit = Some((i, radial, delta.angle()));
                }
                response.clone().on_hover_text(format!(
                    "{} · {}  ·  Right-click to damp",
                    NAMES[i],
                    zone(i, radial, self.kit.pieces[i])
                ));
            }
        }
        let pedals = [KICK, HAT].map(&at);
        if self.motion.show_mics {
            let (c, r) = at(self.play.selected);
            self.mic_placement(ui, &p, c, r, area);
        }
        if !self.play.percussion {
            for (i, (c, r)) in [KICK, HAT].into_iter().zip(pedals) {
                if footboard(ui, &p, c, r, i) {
                    self.inspect_hardware(ui, i);
                    return;
                }
            }
        }
        if let Some((i, r, a)) = hit {
            self.select(i);
            self.play.angle = a;
            self.play.radius = r;
            if response.secondary_clicked() {
                self.trigger(Action::Choke(i));
            } else {
                self.strike();
            }
        }
    }
}

pub fn zone(i: usize, r: f32, p: Piece) -> &'static str {
    match (metal(i), r) {
        (true, x) if x < p.plate.bell => "Bell",
        (true, x) if x < 0.82_f32.min(1. - p.plate.lip) => "Bow",
        (true, _) => "Edge",
        (false, x) if x < 0.3 => "Center",
        (false, x) if x < 0.85 => "Off center",
        (false, _) => "Rim",
    }
}

impl Drums {
    fn mark(&self, ui: &Ui, p: &Painter, i: usize, c: Pos2, r: f32, now: f64) {
        let selected = self.play.selected == i;
        let age = if self.flash[i] > 0. {
            (now - self.flash[i]) as f32
        } else {
            1.
        };
        if selected || age < 0.20 {
            p.circle_stroke(
                c,
                r + 3.,
                (3., trace_color(ui, if age < 0.20 { GOLD } else { AQUA })),
            );
            if age < 0.20 {
                ui.ctx().request_repaint_after(Duration::from_millis(40));
            }
        }
        let key = if i == CHINA { ";" } else { KEYS[i].name() };
        let title = if r < 26. {
            key.to_owned()
        } else {
            format!("{}  {}", key, NAMES[i])
        };
        badge(
            p,
            c + vec2(0., 0.35 * r),
            &title,
            (r * 0.19).clamp(11., 17.),
            selected,
        );
        if selected {
            let dot = c + Vec2::angled(self.play.angle) * (self.play.radius * r);
            p.circle_stroke(dot, 5., (2., Color32::BLACK));
            p.circle_stroke(dot, 7., (1.5, Color32::WHITE));
        }
    }
}

// Deliberately give the hardware its own click target outside the head.
fn footboard(ui: &mut Ui, p: &Painter, c: Pos2, r: f32, id: usize) -> bool {
    let kick = id == KICK;
    let h = (r * 0.76).clamp(35., 84.);
    let top = c + vec2(0., r + 2.);
    let rect = Rect::from_center_size(top + vec2(0., h * 0.5), vec2((0.43 * h).max(24.), h));
    let res = ui.interact(rect, ui.scope_id().with(("pedal", id)), Sense::click());
    let rim = if res.hovered() {
        GOLD
    } else {
        Color32::from_gray(176)
    };
    let center = rect.center();
    p.rect_filled(rect, 6., Color32::from_gray(49));
    p.rect_stroke(rect, 6., (1.6, rim), egui::StrokeKind::Inside);
    p.rect_filled(rect.shrink2(vec2(5., 4.)), 5., Color32::from_gray(118));
    for n in -2..=2 {
        p.hline(
            rect.shrink(7.).x_range(),
            center.y + h * 0.11 * n as f32,
            (1.5, Color32::from_gray(52)),
        );
    }
    if kick {
        let ball = top + vec2(-0.27 * r, -0.58 * r);
        p.line_segment([top, ball], (4., Color32::from_gray(32)));
        p.line_segment([top, ball], (1.6, rim));
        p.circle_filled(ball, r * 0.108, Color32::from_gray(226));
        p.circle_stroke(ball, r * 0.108, (1.7, Color32::from_gray(25)));
        if ui
            .interact(
                Rect::from_center_size(ball, vec2(26., 26.)),
                ui.scope_id().with("kick-beater"),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Edit kick beater and pedal")
            .clicked()
        {
            return true;
        }
    }
    res.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(if kick {
            "Edit kick beater and pedal"
        } else {
            "Edit hi-hat pedal and bottom cymbal"
        })
        .clicked()
}
