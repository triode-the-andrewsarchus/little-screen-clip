use super::*;
use egui::{Painter, Pos2, Vec2};
use std::f32::consts::TAU;

mod arrange;
#[derive(Default, PartialEq)]
pub(super) enum View {
    #[default]
    Angled,
    Top,
    Arrange,
}

pub const KEYS: [egui::Key; N] = {
    use egui::Key::*;
    [
        A, S, D, F, G, H, J, K, L, Semicolon, Q, W, E, Z, R, T, Y, U, I, O, P, X, C, V, B, N, M,
        Comma, Period,
    ]
};

// A shallow oblique view keeps all head surfaces playable. Vertical
// distances share a compressed scale so tall stands fit beside the kit.
#[derive(Clone, Copy)]
struct Face {
    c: Pos2,
    r: f32,
    aspect: f32,
    lift: f32,
}
impl Face {
    fn place(i: usize, kit: &Kit, base: Piece, angled: bool, origin: Pos2, size: f32) -> Self {
        let [mut x, mut y] = kit.positions.0[i];
        let r = LAYOUT[i].2;
        let piece = kit.pieces[i];
        if angled {
            match piece.role(i) {
                SPLASH => x -= 0.02,
                2 | 3 => y += 0.03,
                KICK => y += 0.047,
                _ => {}
            }
        }
        let ratio = (piece.size / base.size).sqrt().clamp(0.81, 1.08);
        Face {
            c: origin + vec2(x, y) * size,
            r: r * size * ratio,
            aspect: if angled { 0.70 } else { 1. },
            lift: if angled { size * 0.0024 } else { 0. },
        }
    }
    fn perimeter(self, outline: metalwork::Outline, extra: f32) -> Vec<Pos2> {
        outline
            .contour(80)
            .map(|v| self.c + vec2(v.x, v.y) * (self.radii() + Vec2::splat(extra)))
            .collect()
    }
    fn paint(self, p: &Painter, piece: Piece, i: usize, builder: &construction::Builder) {
        if let Some(b) = piece.build {
            self.percussion(p, b);
            return;
        }
        let depth = self.depth(piece, i);
        if self.lift > 0. && metal(piece.role(i)) {
            let joint = self.c + vec2(0., self.r * 1.16);
            p.line_segment([self.c, joint], (3., Color32::from_gray(108)));
            for sign in [-1., 1.] {
                p.line_segment(
                    [joint, joint + vec2(sign * self.r * 0.34, self.r * 0.18)],
                    (2., Color32::from_gray(136)),
                );
            }
        }
        let shadow = self.c + vec2(2., 5. + depth);
        if let Some(image) = builder.thumbnail(i) {
            let outline = builder
                .plates
                .get(i)
                .map(|s| s.top.sheet.outline)
                .unwrap_or_default();
            p.add(egui::Shape::convex_polygon(
                Self { c: shadow, ..self }.perimeter(outline, 2.),
                Color32::from_black_alpha(80),
                egui::Stroke::NONE,
            ));
            p.image(
                image,
                Rect::from_center_size(self.c, 2. * self.radii()),
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                Color32::WHITE,
            );
            p.add(egui::Shape::closed_line(
                self.perimeter(outline, 0.),
                (1., Color32::from_white_alpha(86)),
            ));
            p.circle_filled(self.c, 3., Color32::from_gray(43));
            return;
        }
        p.add(egui::Shape::ellipse_filled(
            shadow,
            self.radii() + Vec2::splat(3.),
            Color32::from_black_alpha(72),
        ));
        if metal(piece.role(i)) {
            cymbal(p, self, piece);
        } else {
            skin(p, self, piece, piece.role(i));
            for gel in piece.gels.iter().filter(|g| g.grams > 0.) {
                p.add(egui::Shape::ellipse_filled(
                    self.c + self.project(gel.xy.into()),
                    self.radii() * (1. / piece.size),
                    motion::PAD_COLOR,
                ));
            }
        }
    }
    fn normal(self, i: usize) -> f32 {
        if kind(i) == KICK {
            -self.lift
        } else {
            self.lift
        }
    }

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
    fn obscures(self, pt: Pos2, piece: Piece, i: usize) -> bool {
        let depth = self.depth(piece, i);
        let dy = (pt.y - self.c.y).clamp(depth.min(0.), depth.max(0.));
        depth != 0. && self.local(pt - self.c - vec2(0., dy)).length_sq() <= 1.
    }
    fn radii(self) -> Vec2 {
        self.project(vec2(1., 1.))
    }
    fn depth(self, piece: Piece, i: usize) -> f32 {
        match piece.role(i) {
            ROTO => self.r * 0.09,
            _ if metal(piece.role(i)) => 0.,
            _ => self.normal(piece.role(i)) * 2.54 * piece.depth,
        }
    }
    fn shell(self, p: &Painter, piece: Piece, i: usize, wood: Color32) {
        if self.lift == 0. {
            return;
        }
        let drop = self.depth(piece, i);
        let mut mesh = egui::Mesh::default();
        let shrink = if i == TIMP { 0.5 } else { 1. };
        let base = self.c + vec2(0., drop);
        p.add(egui::Shape::ellipse_filled(
            base,
            self.radii() * shrink,
            wood.gamma_multiply(0.58),
        ));
        for j in 0..=48 {
            let angle = std::f32::consts::PI * j as f32 / 48.;
            let offset = self.project(Vec2::angled(angle * drop.signum()));
            let light = 0.25 + 0.69 * (angle - 1.97).cos().max(0.);
            let color = Color32::from_gray(12).lerp_to_gamma(wood, light);
            mesh.colored_vertex(self.c + offset, color);
            mesh.colored_vertex(
                base + offset * shrink,
                color.lerp_to_gamma(Color32::BLACK, 0.23),
            );
            if j > 0 {
                let n = 2 * j;
                mesh.add_triangle(n - 2, n - 1, n);
                mesh.add_triangle(n, n - 1, n + 1);
            }
        }
        p.add(mesh);
        let edge = (0..=48)
            .map(|n| {
                base + self.project(Vec2::angled(TAU * n as f32 / 96. * drop.signum())) * shrink
            })
            .collect();
        p.add(egui::Shape::line(edge, (2.3, Color32::from_gray(150))));
        for pt in ring(self, piece.lugs).filter(|pt| (pt.y - self.c.y) * drop.signum() > 1.) {
            let end = base + (pt - self.c) * shrink;
            p.line_segment([pt, end], (4., Color32::from_gray(48)));
            p.line_segment([pt, end], (1.6, Color32::from_gray(196)));
            p.circle_filled(pt.lerp(end, 0.62), 3., Color32::from_gray(175));
        }
    }
}
fn ring(face: Face, n: usize) -> impl Iterator<Item = Pos2> {
    (0..n).map(move |k| face.c + face.project(Vec2::angled(TAU * (k as f32 / n as f32 - 0.25))))
}
fn cymbal(p: &Painter, face: Face, piece: Piece) {
    let Face { c, r, .. } = face;
    let rgb = Color32::from_rgb;
    let gold = [
        rgb(209, 157, 83),
        rgb(213, 133, 72),
        rgb(227, 187, 97),
        rgb(186, 180, 167),
    ][piece.material];
    p.add(egui::Shape::ellipse_filled(
        c,
        face.radii(),
        gold.gamma_multiply(0.8),
    ));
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
        mesh.colored_vertex(c + face.project(Vec2::angled(a)), shade(shine));
        if j > 0 {
            mesh.add_triangle(0, j, j + 1);
        }
    }
    p.add(mesh);
    let rings = (6. + piece.plate.grooves * 21.) as usize;
    for k in 1..rings {
        p.add(egui::Shape::ellipse_stroke(
            c,
            face.radii() * (k as f32 / rings as f32),
            (0.8, Color32::from_black_alpha(39)),
        ));
    }
    if piece.plate.lip > 0. {
        p.add(egui::Shape::ellipse_stroke(
            c,
            face.radii() * (1. - piece.plate.lip),
            (r * 0.09, Color32::from_white_alpha(72)),
        ));
    }
    let bell = piece.plate.bell;
    p.add(egui::Shape::ellipse_filled(
        c,
        face.radii() * bell,
        shade(-0.16),
    ));
    p.add(egui::Shape::ellipse_stroke(
        c,
        face.radii() * bell,
        (1., shade(0.19)),
    ));
    p.circle_filled(c, 3., Color32::from_gray(45));
    for (center, size) in cutout_centers(piece.holes) {
        p.add(egui::Shape::ellipse_filled(
            c + face.project(center),
            face.radii() * size,
            Color32::from_gray(33),
        ));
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
    fn outline(&self, i: usize) -> metalwork::Outline {
        self.builder
            .plates
            .get(i)
            .map(|s| s.top.sheet.outline)
            .unwrap_or_default()
    }
}
fn skin(p: &Painter, face: Face, piece: Piece, i: usize) {
    let Face { c, r, .. } = face;
    let rgb = Color32::from_rgb;
    let wood = [
        rgb(211, 150, 89),
        rgb(188, 104, 58),
        rgb(147, 67, 50),
        rgb(152, 111, 63),
        rgb(159, 172, 178),
        rgb(207, 161, 74),
    ][piece.material];
    let skin_color = match kind(i) {
        TAIKO => rgb(225, 190, 145),
        KICK => rgb(91, 93, 94),
        _ if piece.heads[0] == 1 => rgb(224, 220, 211),
        _ => rgb(180, 187, 190),
    };
    face.shell(p, piece, i, wood);
    p.add(egui::Shape::ellipse_filled(c, face.radii(), wood));
    p.add(egui::Shape::ellipse_stroke(
        c,
        face.radii() * 0.97,
        (2., Color32::from_gray(184)),
    ));
    for k in (1..=14).rev() {
        let tint = skin_color.lerp_to_gamma(Color32::BLACK, 0.18 * (k as f32 / 14.).powi(4));
        p.add(egui::Shape::ellipse_filled(
            c,
            face.radii() * (0.89 * k as f32 / 14.),
            tint,
        ));
    }
    p.add(egui::Shape::ellipse_stroke(
        c,
        face.radii() * 0.9,
        (1.5, Color32::from_gray(47)),
    ));
    for pos in ring(
        Face {
            r: r * 0.967,
            ..face
        },
        piece.lugs,
    ) {
        p.circle_filled(pos, r * 0.051, Color32::from_gray(58));
        p.circle_filled(pos, r * 0.029, Color32::from_gray(220));
    }
    if kind(i) == KICK && face.lift == 0. && piece.port > 0. {
        let radius = face.radii() * (piece.port / piece.size);
        let pos = c + face.project(vec2(0.46, 0.30));
        p.add(egui::Shape::ellipse_filled(
            pos,
            radius,
            Color32::from_gray(26),
        ));
        p.add(egui::Shape::ellipse_stroke(pos, radius, (1., wood)));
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
    fn mic_placement(&mut self, ui: &mut Ui, p: &Painter, face: Face, area: Rect) {
        let c = face.c;
        let id = self.play.selected;
        let piece = &mut self.kit.pieces[id];
        for bottom in [false, true] {
            let mic = piece.mic(bottom);
            if bottom && mic.level == 0. {
                continue;
            }
            let dir = Vec2::angled(mic.azimuth.to_radians());
            let anchor = c + face.project(dir * mic.radial);
            let reversed = bottom || mic.inside.is_some();
            let drop = if bottom {
                face.depth(*piece, id) + mic.close * face.normal(piece.role(id))
            } else if reversed {
                mic.close * face.normal(piece.role(id))
            } else {
                -mic.close * face.normal(piece.role(id))
            };
            let offset = vec2(
                0.,
                drop.clamp(area.top() - anchor.y + 12., area.bottom() - anchor.y - 12.),
            );
            let tip = anchor + offset;
            if face.lift > 0. {
                p.line_segment([anchor, tip], (2., Color32::from_black_alpha(176)));
                p.circle_stroke(anchor, 3., (1., Color32::WHITE));
            }
            let handle = ui
                .interact(
                    Rect::from_center_size(tip, vec2(20., 20.)),
                    ui.scope_id().with(("mic-tip", bottom)),
                    Sense::drag(),
                )
                .on_hover_cursor(egui::CursorIcon::Grab)
                .on_hover_text(format!(
                    "Drag to place the {} mic",
                    piece.mic_names(id)[usize::from(bottom)].to_lowercase()
                ));
            if handle.dragged()
                && let Some(pt) = handle.interact_pointer_pos()
            {
                let d = face.local(pt - c - offset);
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
                if face.lift == 0. {
                    if reversed { -dir } else { dir }
                } else {
                    let (sin, cos) = mic.angle.to_radians().sin_cos();
                    (dir * sin
                        + vec2(
                            0.,
                            if reversed == (piece.role(id) != KICK) {
                                cos
                            } else {
                                -cos
                            },
                        ))
                    .normalized()
                },
                if bottom { GOLD } else { AQUA },
            );
        }

        self.overhead_pair(ui, p, area, face.lift > 0.);
    }
    fn overhead_pair(&mut self, ui: &mut Ui, p: &Painter, area: Rect, angled: bool) {
        let g = placement::Geometry::new(&self.kit);
        let linked = self.kit.placement.overhead_stands.is_none();
        let [l, r] = g.overhead.map(|mic| mic.position);
        let min_height = if linked { 1.25 } else { 0. };
        let max_height = if linked { 3.35 } else { g.bounds.size.z };
        let height_scale =
            (area.top() - p.clip_rect().top() - 48.).max(1.) / (max_height - min_height);
        let extent = g
            .overhead
            .iter()
            .map(|c| (c.position.x - g.bounds.origin.x).abs())
            .fold(1.2, f32::max);
        let scale = (area.width() * 0.5 - 45.).max(1.) / extent;
        let y_at = |height: f32| {
            area.top()
                - 24.
                - if angled {
                    (height - min_height).max(0.) * height_scale
                } else {
                    0.
                }
        };
        let y = y_at(l.z.max(r.z));
        if linked {
            p.hline(
                area.left() + 12. ..=area.right() - 12.,
                y,
                (1., plot_grid(ui)),
            );
        }
        for (side, capsule) in g.overhead.iter().enumerate() {
            let sign = if (l.x > r.x) ^ (side == 1) { 1. } else { -1. };
            // Keep coincident capsule handles apart in this strip. Their
            // acoustic positions and the distance readout stay coincident.
            let x = area.center().x + scale * (capsule.position.x - g.bounds.origin.x);
            let y = y_at(capsule.position.z);
            let pt = pos2(x + sign * 13., y);
            Self::overhead_stand(p, area, pt, sign, angled, capsule);
            let response = ui
                .interact(
                    Rect::from_center_size(pt, vec2(25., 25.)),
                    ui.scope_id().with(("overhead", side)),
                    Sense::drag(),
                )
                .on_hover_cursor(egui::CursorIcon::Grab)
                .on_hover_text(if linked {
                    "Drag to change bar spacing. In the angled view drag vertically for height."
                } else {
                    "Independent stand · drag horizontally or use the angled view for height."
                });
            if response.dragged() {
                let delta = response.drag_delta();
                let x = delta.x / scale;
                let z = if angled { -delta.y / height_scale } else { 0. };
                if linked {
                    self.kit.spread = (self.kit.spread + sign * 200. * x).clamp(0., 240.);
                    if z != 0. {
                        self.kit.set_overhead_height(l.z + z);
                    }
                } else {
                    placement::Destination::Overhead(side).move_to(
                        &mut self.kit,
                        &g,
                        capsule.position + placement::Point::new(x, 0., z),
                    );
                }
            }
        }
        let separation = (l - r).norm() * 100.;
        let height = if linked {
            format!("{:.0} cm high", l.z * 100.)
        } else {
            format!("L {:.0} · R {:.0} cm high", l.z * 100., r.z * 100.)
        };
        p.text(
            pos2(area.center().x, y - 6.),
            Align2::CENTER_BOTTOM,
            format!("Overheads   {separation:.0} cm apart   ·   {height}"),
            FontId::proportional(12.),
            ui.visuals().text_color(),
        );
    }
    fn overhead_stand(
        p: &Painter,
        area: Rect,
        pt: Pos2,
        sign: f32,
        angled: bool,
        capsule: &placement::Capsule,
    ) {
        if angled {
            let foot = pos2(
                area.center().x + sign * (area.width() * 0.5 - 18.),
                area.center().y,
            );
            let joint = pos2(foot.x, pt.y);
            p.line_segment([joint, foot], (3., Color32::from_gray(108)));
            p.line_segment([joint, pt], (2., Color32::from_gray(148)));
            for x in [-12., 0., 12.] {
                p.line_segment(
                    [foot, foot + vec2(x, 15. - x.abs() * 0.55)],
                    (2., Color32::from_gray(130)),
                );
            }
        }
        let dir = vec2(-capsule.axis.x, capsule.axis.z);
        motion::capsule(
            p,
            pt,
            if dir.length_sq() > 0.01 {
                dir.normalized()
            } else {
                vec2(sign, 0.)
            },
            GOLD,
        );
    }
    // Swapping a small splash and a large ride may put the ride outside
    // the original footprint. Keep the kit centred on the overhead pair.
    fn footprint(&self, base: &Kit, angled: bool, pedals: bool) -> Vec2 {
        let mid = vec2(0.5, if angled { 0.42 } else { 0.36 });
        let mut extent = mid;
        for i in self.kit.bank(self.play.percussion) {
            let f = Face::place(i, &self.kit, base.pieces[i], angled, Pos2::ZERO, 1.);
            let center = f.c.to_vec2() - mid;
            let below = if pedals && matches!(self.kit.role(i), HAT | KICK) {
                f.r * 0.76
            } else {
                0.
            };
            extent = extent.max(center.abs() + f.radii());
            extent.y = extent
                .y
                .max((center.y + f.depth(self.kit.pieces[i], i)).abs() + f.radii().y)
                .max(center.y + f.radii().y + below);
        }
        extent * 2.
    }
    pub fn stage(&mut self, ui: &mut Ui, h: f32) {
        let (area, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click_and_drag());
        let p = ui.painter_at(area);
        p.rect_filled(area, 10., plot_bg(ui));
        let angled = self.view == View::Angled;
        let reserve = if !self.motion.show_mics {
            0.
        } else if angled {
            48. + area.height() * 0.19
        } else {
            48.
        };
        let area = Rect::from_min_max(area.min + vec2(0., reserve), area.max);
        let base = Kit::default();
        let extent = self.footprint(&base, angled, true);
        let size = ((area.width() - 12.) / extent.x).min((area.height() - 12.) / extent.y);
        let origin = area.center() - vec2(0.5, if angled { 0.42 } else { 0.36 }) * size;
        let now = ui.input(|i| i.time);
        let at = |i: usize| Face::place(i, &self.kit, base.pieces[i], angled, origin, size);
        let order: &[usize] = if self.play.percussion {
            &[TIMP, TAIKO, ROTO]
        } else {
            &[
                CRASH, CRASH_2, RIDE, KICK, LEFT_KICK, 2, 3, RACK_3, RACK_4, SPLASH, CHINA, HAT, 4,
                FLOOR_2, FLOOR_3, SNARE,
            ]
        };
        let visible = order
            .iter()
            .copied()
            .chain(FIXED..N)
            .filter(|&i| percussion(i) == self.play.percussion)
            .filter(|&i| self.kit.has(i));
        let hovered = response.hover_pos().and_then(|pt| {
            // A nearer shell can obscure a playable head behind it.
            for i in visible.clone().rev() {
                let face = at(i);
                if let Some(delta) = face.hit(pt, self.outline(i)) {
                    return Some((i, delta, face));
                }
                if face.obscures(pt, self.kit.pieces[i], i) {
                    break;
                }
            }
            None
        });
        for i in visible {
            let face = at(i);
            face.paint(&p, self.kit.pieces[i], i, &self.builder);
            self.mark(ui, &p, i, face, now);
        }

        if !self.play.percussion {
            for i in self.kit.bank(false) {
                let role = self.kit.role(i);
                if matches!(role, KICK | HAT) {
                    let face = at(i);
                    if footboard(ui, &p, face.c, face.r * face.aspect, i, role == KICK) {
                        self.inspect_hardware(ui, i);
                        return;
                    }
                }
            }
        }
        if self.motion.show_mics {
            self.mic_placement(ui, &p, at(self.play.selected), area);
        }
        if let Some((i, delta, face)) = hovered {
            let delta = self.contact(i, delta);
            let pt = face.c + face.project(delta);
            self.sweep_at(ui, &response, i, delta, face.local(response.drag_delta()));
            self.play_at(ui, response, i, delta, pt);
        }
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

impl Drums {
    fn mark(&self, ui: &Ui, p: &Painter, i: usize, face: Face, now: f64) {
        let Face { c, r, .. } = face;
        let selected = self.play.selected == i;
        let age = if self.flash[i] > 0. {
            (now - self.flash[i]) as f32
        } else {
            1.
        };
        if selected || age < 0.20 {
            p.add(egui::Shape::closed_line(
                face.perimeter(self.outline(i), 3.),
                (3., trace_color(ui, if age < 0.20 { GOLD } else { AQUA })),
            ));

            if age < 0.20 {
                ui.ctx().request_repaint_after(Duration::from_millis(40));
            }
        }
        let key = if i == CHINA { ";" } else { KEYS[i].name() };
        let title = if r < 26. {
            key.to_owned()
        } else {
            format!("{}  {}", key, self.kit.label(i))
        };
        badge(
            p,
            c + face.project(vec2(
                0.,
                if self.kit.role(i) == KICK {
                    -0.29
                } else {
                    0.35
                },
            )),
            &title,
            (r * 0.19).clamp(11., 17.),
            selected,
        );
        if selected {
            let dot = c + face
                .project(self.contact(i, Vec2::angled(self.play.angle[i]) * self.play.radius[i]));
            p.circle_stroke(dot, 5., (2., Color32::BLACK));
            p.circle_stroke(dot, 7., (1.5, Color32::WHITE));
        }
    }
}

// Deliberately give the hardware its own click target outside the head.
fn footboard(ui: &mut Ui, p: &Painter, c: Pos2, r: f32, id: usize, kick: bool) -> bool {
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
                ui.scope_id().with(("kick-beater", id)),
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

#[test]
fn stage_projection_and_pick_agree_for_heads_and_microphones() {
    let mut piece = Kit::default().pieces[SNARE];
    for aspect in [0.7, 1.] {
        let face = Face {
            c: pos2(68., 103.),
            r: 78.,
            aspect,
            lift: if aspect == 1. { 0. } else { 1.5 },
        };
        let direction = Vec2::angled(2.3) * 0.86;
        let tip = face.c + face.project(direction);
        assert!((face.local(tip - face.c) - direction).length() < 1e-5);
        let before = face.depth(piece, SNARE);
        piece.depth += 2.;
        assert_eq!(face.depth(piece, SNARE) > before, aspect < 1.);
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
            if size.x > 35. && self.lift == 0. {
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
            lift: 0.,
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
