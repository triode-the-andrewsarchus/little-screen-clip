//! Shared 3D perspective/orthographic instrument, hardware, shadow, and mic
//! rendering primitives built directly on `placement::Geometry`.
use super::*;
use crate::tools::live_audio::views::drums::model::placement::{Capsule, Instrument, Point};
use egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, pos2, vec2};
use std::f32::consts::TAU;

/// Abstraction implemented by both the perspective `Camera3D` (3D Stage) and the
/// orthographic `Projection` (`Desk::Room`) so both views share rich 3D geometry.
pub(in super::super) trait Project3D {
    fn project_point(&self, world: Point) -> Option<(Pos2, f32, f32)>;
    fn camera_eye(&self) -> Point;
    fn depth_of(&self, world: Point) -> f32;
}

pub(in super::super) struct InstrumentRenderOpts {
    pub alpha: f32,
    pub draw_stands: bool,
    pub draw_shadow: bool,
    pub draw_details: bool,
    pub outline: metalwork::Outline,
    pub thumbnail: Option<egui::TextureId>,
}

impl Default for InstrumentRenderOpts {
    fn default() -> Self {
        Self {
            alpha: 1.0,
            draw_stands: true,
            draw_shadow: true,
            draw_details: true,
            outline: Default::default(),
            thumbnail: None,
        }
    }
}

const LIGHT_DIR: [f32; 3] = [0.42, -0.52, 0.74];

fn light_vec() -> Point {
    let v = Point::new(LIGHT_DIR[0], LIGHT_DIR[1], LIGHT_DIR[2]);
    v.normalize()
}

pub(in super::super) fn shell_color(piece: Piece) -> Color32 {
    let rgb = Color32::from_rgb;
    [
        rgb(211, 150, 89),
        rgb(188, 104, 58),
        rgb(147, 67, 50),
        rgb(152, 111, 63),
        rgb(159, 172, 178),
        rgb(207, 161, 74),
    ][piece.material.min(5)]
}

pub(in super::super) fn cymbal_color(piece: Piece) -> Color32 {
    let rgb = Color32::from_rgb;
    [
        rgb(212, 161, 86),
        rgb(213, 133, 72),
        rgb(227, 187, 97),
        rgb(186, 180, 167),
    ][piece.material.min(3)]
}

fn head_color(piece: Piece, role: usize, front_is_batter: bool) -> Color32 {
    let rgb = Color32::from_rgb;
    let head = piece.heads[usize::from(!front_is_batter)];
    match role {
        TAIKO => rgb(225, 190, 145),
        KICK => {
            if front_is_batter {
                if head == 1 {
                    rgb(216, 212, 202)
                } else {
                    rgb(166, 173, 178)
                }
            } else {
                rgb(46, 48, 52)
            }
        }
        _ if head == 1 => rgb(226, 222, 213),
        _ if head == 4 => rgb(206, 212, 216),
        _ => rgb(184, 191, 195),
    }
}

fn apply_alpha(c: Color32, alpha: f32) -> Color32 {
    if alpha >= 0.999 {
        c
    } else {
        c.gamma_multiply(alpha.clamp(0.0, 1.0))
    }
}

pub(in super::super) fn shade_surface(base: Color32, normal: Point, alpha: f32) -> Color32 {
    let l = light_vec();
    let n_dot_l = normal.dot(&l).clamp(-1.0, 1.0);
    let hemi = (normal.z * 0.5 + 0.5).clamp(0.0, 1.0);
    let diff = (n_dot_l.max(0.0) * 0.62 + hemi * 0.24 + 0.22).clamp(0.18, 1.15);
    let c = if diff >= 1.0 {
        base.lerp_to_gamma(Color32::WHITE, (diff - 1.0) * 1.4)
    } else {
        Color32::from_gray(14).lerp_to_gamma(base, diff)
    };
    apply_alpha(c, alpha)
}

pub(super) fn draw_shadow<P: Project3D>(
    p: &Painter,
    proj: &P,
    inst: &Instrument,
    outline: metalwork::Outline,
    alpha: f32,
) {
    let steps = 28;
    let mut pts = Vec::with_capacity(steps);
    let l = light_vec();
    let lx = l.x / l.z.max(0.35);
    let ly = l.y / l.z.max(0.35);
    for k in 0..steps {
        let a = TAU * k as f32 / steps as f32;
        let r = inst.radius * outline.radius(a);
        let world = inst.center + inst.axes.radial(a) * r;
        let floor_pt = Point::new(
            world.x - world.z.max(0.0) * lx * 0.28,
            world.y - world.z.max(0.0) * ly * 0.28,
            0.002,
        );
        if let Some((sp, _, _)) = proj.project_point(floor_pt) {
            pts.push(sp);
        }
    }
    if pts.len() >= 3 {
        p.add(Shape::convex_polygon(
            pts,
            Color32::from_black_alpha((54.0 * alpha.clamp(0.0, 1.0)) as u8),
            Stroke::NONE,
        ));
    }
}

/// Interactive floor hardware target (kick pedal or hi-hat footboard) returned
/// when projecting hardware on the 3D floor.
#[derive(Clone, Copy)]
pub(in super::super) struct FloorPedalHit {
    pub id: usize,
    pub rect: Rect,
    pub is_kick: bool,
}

pub(super) fn draw_stand_3d<P: Project3D>(
    p: &Painter,
    proj: &P,
    id: usize,
    piece: Piece,
    inst: &Instrument,
    alpha: f32,
    pedal_out: &mut Option<FloorPedalHit>,
) {
    let role = piece.role(id);
    let chrome_dark = apply_alpha(Color32::from_gray(82), alpha);
    let chrome_mid = apply_alpha(Color32::from_gray(142), alpha);
    let chrome_hi = apply_alpha(Color32::from_gray(205), alpha);
    let seg = |a: Point, b: Point, w: f32, c: Color32| {
        if let (Some((sa, _, _)), Some((sb, _, _))) = (proj.project_point(a), proj.project_point(b))
        {
            p.line_segment([sa, sb], (w, c));
        }
    };

    if role == KICK {
        // Two front spurs touching the floor + batter footboard pedal.
        let low = inst.center - Point::new(0.0, 0.0, inst.radius * 0.85);
        for side in [-1.0_f32, 1.0] {
            let mount = low
                + inst.axes.right * (side * inst.radius * 0.72)
                + inst.axes.normal * (-inst.depth * 0.2);
            let foot = Point::new(mount.x + side * 0.11, mount.y + 0.10, 0.0);
            seg(mount, foot, 3.2, chrome_dark);
            seg(mount, foot, 1.4, chrome_hi);
        }
        // Batter pedal extending toward the drummer from faces[0].
        let pedal_rear = Point::new(inst.faces[0].x, inst.faces[0].y - 0.03, 0.01);
        let pedal_front = Point::new(inst.faces[0].x, inst.faces[0].y - 0.28, 0.005);
        let right = Point::new(inst.axes.right.x, inst.axes.right.y, 0.0)
            .try_normalize(1e-5)
            .unwrap_or_else(Point::x);
        let hw = 0.055;
        let corners = [
            pedal_rear - right * hw,
            pedal_rear + right * hw,
            pedal_front + right * hw,
            pedal_front - right * hw,
        ];
        let projected: Vec<Pos2> = corners
            .iter()
            .filter_map(|&v| proj.project_point(v).map(|(sp, _, _)| sp))
            .collect();
        if projected.len() == 4 {
            let hit_rect = Rect::from_points(&projected).expand(4.0);
            p.add(Shape::convex_polygon(
                projected,
                apply_alpha(Color32::from_gray(58), alpha),
                Stroke::new(1.5, chrome_mid),
            ));
            // Beater shaft & head rising toward kick center.
            let beater_head = inst.faces[0] + inst.axes.normal * 0.035;
            seg(pedal_rear, beater_head, 2.4, chrome_hi);
            if let Some((sb, _, ppm)) = proj.project_point(beater_head) {
                let br = (0.028 * ppm).clamp(4.0, 12.0);
                p.circle_filled(sb, br, apply_alpha(Color32::from_gray(224), alpha));
                p.circle_stroke(sb, br, (1.4, chrome_dark));
            }
            *pedal_out = Some(FloorPedalHit {
                id,
                rect: hit_rect,
                is_kick: true,
            });
        }
        return;
    }

    // Tripod legs on floor directly under instrument anchor/base.
    let base_xy = if metal(role) {
        inst.center
    } else {
        inst.faces[1]
    };
    let foot_center = Point::new(base_xy.x, base_xy.y, 0.0);
    let hub_z = (base_xy.z * 0.24).clamp(0.14, 0.34);
    let hub = Point::new(base_xy.x, base_xy.y, hub_z);
    let leg_r = if metal(role) || matches!(role, TIMP | TAIKO) {
        0.24
    } else {
        0.20
    };
    for k in 0..3 {
        let a = TAU * (k as f32 / 3.0) + 0.35;
        let foot = Point::new(
            foot_center.x + a.cos() * leg_r,
            foot_center.y + a.sin() * leg_r,
            0.0,
        );
        seg(hub, foot, 3.0, chrome_dark);
        seg(hub, foot, 1.3, chrome_mid);
    }
    // Main column + upper cradle / tilter.
    let top_shaft = if metal(role) {
        inst.center - inst.axes.normal * 0.015
    } else {
        inst.faces[1]
    };
    let joint = Point::new(base_xy.x, base_xy.y, (top_shaft.z - 0.07).max(hub_z));
    seg(hub, joint, 3.4, chrome_dark);
    seg(hub, joint, 1.6, chrome_hi);
    seg(joint, top_shaft, 2.6, chrome_hi);

    if role == HAT {
        // Hi-hat pedal footboard + pull rod extending through both cymbals.
        let tip = inst.center + inst.axes.normal * (0.045);
        seg(top_shaft, tip, 1.6, chrome_hi);
        let front = Point::new(base_xy.x, base_xy.y - 0.24, 0.006);
        let back = Point::new(base_xy.x, base_xy.y - 0.02, 0.012);
        let hw = 0.052;
        let corners = [
            back - Point::x() * hw,
            back + Point::x() * hw,
            front + Point::x() * hw,
            front - Point::x() * hw,
        ];
        let projected: Vec<Pos2> = corners
            .iter()
            .filter_map(|&v| proj.project_point(v).map(|(sp, _, _)| sp))
            .collect();
        if projected.len() == 4 {
            let hit_rect = Rect::from_points(&projected).expand(4.0);
            p.add(Shape::convex_polygon(
                projected,
                apply_alpha(Color32::from_gray(58), alpha),
                Stroke::new(1.5, chrome_mid),
            ));
            *pedal_out = Some(FloorPedalHit {
                id,
                rect: hit_rect,
                is_kick: false,
            });
        }
    }
}

pub(in super::super) fn paint_instrument_3d<P: Project3D>(
    p: &Painter,
    proj: &P,
    id: usize,
    piece: Piece,
    inst: &Instrument,
    opts: &InstrumentRenderOpts,
    pedal_out: &mut Option<FloorPedalHit>,
) {
    let alpha = opts.alpha;
    if opts.draw_shadow {
        draw_shadow(p, proj, inst, opts.outline, alpha);
    }
    if opts.draw_stands && piece.build.is_none() {
        draw_stand_3d(p, proj, id, piece, inst, alpha, pedal_out);
    }
    if let Some(b) = piece.build {
        paint_percussion_3d(p, proj, piece, inst, b, alpha);
    } else if metal(piece.role(id)) {
        paint_cymbal_3d(p, proj, id, piece, inst, opts);
    } else {
        paint_drum_3d(p, proj, id, piece, inst, opts);
    }
}

fn project_ring<P: Project3D>(
    proj: &P,
    center: Point,
    axes: &placement::Frame,
    radius: f32,
    segs: usize,
) -> Vec<(Point, Pos2)> {
    (0..segs)
        .filter_map(|k| {
            let a = TAU * k as f32 / segs as f32;
            let world = center + axes.radial(a) * radius;
            proj.project_point(world).map(|(sp, _, _)| (world, sp))
        })
        .collect()
}

fn paint_drum_3d<P: Project3D>(
    p: &Painter,
    proj: &P,
    id: usize,
    piece: Piece,
    inst: &Instrument,
    opts: &InstrumentRenderOpts,
) {
    let role = piece.role(id);
    let alpha = opts.alpha;
    let wood = shell_color(piece);
    let eye = proj.camera_eye();
    let batter_faces_cam = (eye - inst.center).dot(&inst.axes.normal) >= 0.0;
    let (front_c, back_c, front_normal) = if batter_faces_cam {
        (inst.faces[0], inst.faces[1], inst.axes.normal)
    } else {
        (inst.faces[1], inst.faces[0], -inst.axes.normal)
    };
    let r_front = inst.radius;
    let r_back = if role == TIMP {
        inst.radius * 0.48
    } else {
        inst.radius
    };

    const SEGS: usize = 40;
    let front_pts = project_ring(proj, front_c, &inst.axes, r_front, SEGS);
    let back_pts = project_ring(proj, back_c, &inst.axes, r_back, SEGS);
    if front_pts.len() < 3 || back_pts.len() < 3 {
        return;
    }

    let hoop_col = apply_alpha(Color32::from_gray(196), alpha);
    let hoop_dark = apply_alpha(Color32::from_gray(72), alpha);

    // 1. Back cap & hoop (tinted darker) so open edges look solid.
    let back_poly: Vec<Pos2> = back_pts.iter().map(|&(_, sp)| sp).collect();
    let back_col = shade_surface(
        head_color(piece, role, !batter_faces_cam),
        -front_normal,
        alpha,
    );
    p.add(Shape::convex_polygon(
        back_poly.clone(),
        back_col,
        Stroke::new(1.8, hoop_dark),
    ));

    // 2. Cylindrical / kettle shell quads (only quads facing the eye).
    if front_pts.len() == SEGS && back_pts.len() == SEGS {
        let mut mesh = Mesh::default();
        for k in 0..SEGS {
            let kn = (k + 1) % SEGS;
            let a_mid = TAU * (k as f32 + 0.5) / SEGS as f32;
            let radial_out = inst.axes.radial(a_mid);
            let quad_mid = front_pts[k].0.lerp(&back_pts[kn].0, 0.5);
            if (eye - quad_mid).dot(&radial_out) < -0.14 {
                continue;
            }
            let c_top = shade_surface(wood, radial_out, alpha);
            let c_bot = shade_surface(wood.lerp_to_gamma(Color32::BLACK, 0.18), radial_out, alpha);
            let base_idx = mesh.vertices.len() as u32;
            mesh.colored_vertex(front_pts[k].1, c_top);
            mesh.colored_vertex(front_pts[kn].1, c_top);
            mesh.colored_vertex(back_pts[kn].1, c_bot);
            mesh.colored_vertex(back_pts[k].1, c_bot);
            mesh.add_triangle(base_idx, base_idx + 1, base_idx + 2);
            mesh.add_triangle(base_idx, base_idx + 2, base_idx + 3);
        }
        p.add(mesh);
    }

    // 3. Tension lugs & rods along visible side of shell.
    if opts.draw_details && role != ROTO {
        let lug_count = piece.lugs.clamp(4, 12);
        for l in 0..lug_count {
            let a = TAU * l as f32 / lug_count as f32;
            let radial = inst.axes.radial(a);
            let lug_top_w = front_c + radial * (r_front * 1.015);
            let lug_bot_w = back_c + radial * (r_back * 1.015);
            let mid_w = lug_top_w.lerp(&lug_bot_w, 0.5);
            if (eye - mid_w).dot(&radial) <= 0.08 {
                continue;
            }
            if let (Some((st, _, _)), Some((sb, _, _))) =
                (proj.project_point(lug_top_w), proj.project_point(lug_bot_w))
            {
                p.line_segment([st, sb], (3.4, apply_alpha(Color32::from_gray(48), alpha)));
                p.line_segment([st, sb], (1.4, hoop_col));
                p.circle_filled(st.lerp(sb, 0.55), 2.5, hoop_col);
            }
        }
    }

    // 4. Front drumhead as smooth radial triangle fan mesh (zero banding).
    if let Some((fc, _, f_ppm)) = proj.project_point(front_c) {
        let head = head_color(piece, role, batter_faces_cam);
        let head_center_col = shade_surface(head, front_normal, alpha);
        let head_edge_col = shade_surface(
            head.lerp_to_gamma(Color32::BLACK, 0.14),
            front_normal,
            alpha,
        );
        let mut fan = Mesh::default();
        fan.colored_vertex(fc, head_center_col);
        for &(_, sp) in &front_pts {
            fan.colored_vertex(sp, head_edge_col);
        }
        let n = front_pts.len() as u32;
        for k in 0..n {
            let next = if k + 1 < n { k + 1 } else { 0 };
            fan.add_triangle(0, 1 + k, 1 + next);
        }
        p.add(fan);

        // Kick front resonant port hole or kick felt strip + batter gels.
        if opts.draw_details {
            if role == KICK && !batter_faces_cam && piece.port > 0.0 {
                let port_r = r_front * (piece.port / piece.size).clamp(0.05, 0.44);
                let port_c = front_c + inst.axes.radial(0.55) * (r_front * 0.48);
                let ring = project_ring(proj, port_c, &inst.axes, port_r, 24);
                let poly: Vec<Pos2> = ring.into_iter().map(|(_, s)| s).collect();
                if poly.len() >= 3 {
                    p.add(Shape::convex_polygon(
                        poly,
                        apply_alpha(Color32::from_gray(16), alpha),
                        Stroke::new(1.4, apply_alpha(wood, alpha)),
                    ));
                }
            }
            if batter_faces_cam {
                for gel in piece.gels.iter().filter(|g| g.grams > 0.0) {
                    let gx = gel.xy[0];
                    let gy = gel.xy[1];
                    let gw = front_c + (inst.axes.right * gx + inst.axes.toward * gy) * r_front;
                    if let Some((gs, _, g_ppm)) = proj.project_point(gw) {
                        let gr = ((0.014 + gel.grams * 0.0012) * g_ppm).clamp(3.0, 10.0);
                        p.circle_filled(gs, gr, apply_alpha(motion::PAD_COLOR, alpha));
                        p.circle_stroke(gs, gr, (1.0, apply_alpha(Color32::BLACK, alpha * 0.6)));
                    }
                }
            }
            let rim_w = (f_ppm * 0.011).clamp(1.6, 3.6);
            let mut ring_pts: Vec<Pos2> = front_pts.iter().map(|&(_, sp)| sp).collect();
            ring_pts.push(front_pts[0].1);
            p.add(Shape::line(ring_pts, (rim_w, hoop_col)));
        }
    }
}

fn paint_cymbal_3d<P: Project3D>(
    p: &Painter,
    proj: &P,
    id: usize,
    piece: Piece,
    inst: &Instrument,
    opts: &InstrumentRenderOpts,
) {
    let role = piece.role(id);
    if role == HAT {
        // Bottom hi-hat cymbal first (bowl downward).
        let gap = 0.008 + piece.open.clamp(0.0, 1.0) * 0.032;
        let bottom_center = inst.center - inst.axes.normal * gap;
        paint_single_plate_3d(
            p,
            proj,
            piece,
            inst,
            bottom_center,
            -1.0,
            opts.outline,
            None,
            opts.alpha,
        );
    }
    paint_single_plate_3d(
        p,
        proj,
        piece,
        inst,
        inst.center,
        1.0,
        opts.outline,
        opts.thumbnail,
        opts.alpha,
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_single_plate_3d<P: Project3D>(
    p: &Painter,
    proj: &P,
    piece: Piece,
    inst: &Instrument,
    center: Point,
    profile_sign: f32,
    outline: metalwork::Outline,
    thumbnail: Option<egui::TextureId>,
    alpha: f32,
) {
    let bronze = cymbal_color(piece);
    const R_STEPS: usize = 6;
    const A_STEPS: usize = 44;
    let elev_scale = inst.radius * 0.44 * profile_sign;

    if let Some(tex) = thumbnail {
        let mut mesh = Mesh::with_texture(tex);
        for ri in 0..=R_STEPS {
            let r_frac = ri as f32 / R_STEPS as f32;
            let [h_raw, _, _] = piece.plate.section(f64::from(r_frac));
            let z_off = h_raw as f32 * elev_scale;
            for ai in 0..A_STEPS {
                let a = TAU * ai as f32 / A_STEPS as f32;
                let radial_r = r_frac * outline.radius(a);
                let world = center
                    + inst.axes.radial(a) * (radial_r * inst.radius)
                    + inst.axes.normal * z_off;
                let sp = proj.project_point(world).map_or(Pos2::ZERO, |(s, _, _)| s);
                let u = 0.5 + 0.5 * radial_r * a.cos();
                let v = 0.5 + 0.5 * radial_r * a.sin();
                let shine = (2.0 * a + 1.1).sin() * 0.14 + 0.92;
                let tint = Color32::from_gray((235.0 * shine).clamp(160.0, 255.0) as u8);
                mesh.vertices.push(egui::epaint::Vertex {
                    pos: sp,
                    uv: pos2(u, v),
                    color: apply_alpha(tint, alpha),
                });
            }
        }
        for ri in 0..R_STEPS {
            let r0 = (ri * A_STEPS) as u32;
            let r1 = ((ri + 1) * A_STEPS) as u32;
            for ai in 0..A_STEPS as u32 {
                let an = (ai + 1) % A_STEPS as u32;
                mesh.add_triangle(r0 + ai, r1 + ai, r1 + an);
                mesh.add_triangle(r0 + ai, r1 + an, r0 + an);
            }
        }
        p.add(mesh);
    } else {
        let mut mesh = Mesh::default();
        for ri in 0..=R_STEPS {
            let r_frac = ri as f32 / R_STEPS as f32;
            let [h_raw, slope, _] = piece.plate.section(f64::from(r_frac));
            let z_off = h_raw as f32 * elev_scale;
            for ai in 0..A_STEPS {
                let a = TAU * ai as f32 / A_STEPS as f32;
                let radial_r = r_frac * outline.radius(a);
                let radial = inst.axes.radial(a);
                let world = center + radial * (radial_r * inst.radius) + inst.axes.normal * z_off;
                let sp = proj.project_point(world).map_or(Pos2::ZERO, |(s, _, _)| s);
                let surf_n = (inst.axes.normal * profile_sign - radial * (slope as f32 * 0.44))
                    .try_normalize(1e-5)
                    .unwrap_or(inst.axes.normal);
                let aniso = (2.0 * a + 1.25).sin() * 0.16 + (5.0 * a).cos() * 0.06;
                let base_col = if aniso > 0.0 {
                    bronze.lerp_to_gamma(Color32::WHITE, aniso * 0.45)
                } else {
                    bronze.lerp_to_gamma(Color32::BLACK, (-aniso) * 0.45)
                };
                mesh.colored_vertex(sp, shade_surface(base_col, surf_n, alpha));
            }
        }
        for ri in 0..R_STEPS {
            let r0 = (ri * A_STEPS) as u32;
            let r1 = ((ri + 1) * A_STEPS) as u32;
            for ai in 0..A_STEPS as u32 {
                let an = (ai + 1) % A_STEPS as u32;
                mesh.add_triangle(r0 + ai, r1 + ai, r1 + an);
                mesh.add_triangle(r0 + ai, r1 + an, r0 + an);
            }
        }
        p.add(mesh);
        for (center_uv, size) in super::super::stage::cutout_centers(piece.holes) {
            let cw = center
                + (inst.axes.right * center_uv.x + inst.axes.toward * center_uv.y) * inst.radius;
            if let Some((cs, _, ppm)) = proj.project_point(cw) {
                p.circle_filled(
                    cs,
                    (size * inst.radius * ppm).clamp(2.0, 20.0),
                    apply_alpha(Color32::from_gray(24), alpha),
                );
            }
        }
    }

    // Center bell nut & rim stroke.
    let top_center = center + inst.axes.normal * (piece.plate.elevation(0.0) * elev_scale);
    if let Some((cs, _, _)) = proj.project_point(top_center) {
        p.circle_filled(cs, 3.0, apply_alpha(Color32::from_gray(42), alpha));
    }
    let rim_h = piece.plate.elevation(1.0) * elev_scale;
    let mut rim: Vec<Pos2> = (0..A_STEPS)
        .filter_map(|ai| {
            let a = TAU * ai as f32 / A_STEPS as f32;
            let w = center
                + inst.axes.radial(a) * (outline.radius(a) * inst.radius)
                + inst.axes.normal * rim_h;
            proj.project_point(w).map(|(s, _, _)| s)
        })
        .collect();
    if let Some(&first) = rim.first() {
        rim.push(first);
        p.add(Shape::line(
            rim,
            (1.2, apply_alpha(Color32::from_white_alpha(95), alpha)),
        ));
    }
}

fn paint_percussion_3d<P: Project3D>(
    p: &Painter,
    proj: &P,
    _piece: Piece,
    inst: &Instrument,
    b: Build,
    alpha: f32,
) {
    let wood = apply_alpha(Color32::from_rgb(176, 106, 62), alpha);
    let brass = apply_alpha(Color32::from_rgb(206, 151, 75), alpha);
    let steel = apply_alpha(Color32::from_rgb(121, 154, 163), alpha);
    let dark = apply_alpha(Color32::from_gray(38), alpha);
    let skin = apply_alpha(Color32::from_rgb(228, 201, 155), alpha);

    let poly = |pts3d: Vec<Point>, fill: Color32, stroke: Stroke| {
        let pts: Vec<Pos2> = pts3d
            .into_iter()
            .filter_map(|w| proj.project_point(w).map(|(s, _, _)| s))
            .collect();
        if pts.len() >= 3 {
            p.add(Shape::convex_polygon(pts, fill, stroke));
        }
    };

    if b.family.keys() {
        // Keyed bar rack (Xylophone / Vibraphone) with extruded bars + floor legs.
        let bar_col = if b.family == Family::Xylophone {
            wood
        } else {
            steel
        };
        let half_w = inst.radius * 0.92;
        let half_d = inst.radius * 0.28;
        let rack = [
            inst.faces[1] - inst.axes.right * half_w - inst.axes.toward * half_d,
            inst.faces[1] + inst.axes.right * half_w - inst.axes.toward * half_d,
            inst.faces[1] + inst.axes.right * half_w + inst.axes.toward * half_d,
            inst.faces[1] - inst.axes.right * half_w + inst.axes.toward * half_d,
        ];
        for corner in rack {
            let floor = Point::new(corner.x, corner.y, 0.0);
            if let (Some((a, _, _)), Some((b_pt, _, _))) =
                (proj.project_point(corner), proj.project_point(floor))
            {
                p.line_segment([a, b_pt], (2.2, apply_alpha(Color32::from_gray(96), alpha)));
            }
        }
        poly(rack.to_vec(), dark, Stroke::new(1.2, steel));
        for j in 0..b.family.zones() {
            let (r, a) = b.point(j);
            let x = r * a.cos() * inst.radius;
            let bar_h = 0.24 * inst.radius * (1.0 - 0.02 * j as f32);
            let bar_w = 0.068 * inst.radius;
            let c = inst.faces[0] + inst.axes.right * x;
            let corners = vec![
                c - inst.axes.right * bar_w - inst.axes.toward * bar_h,
                c + inst.axes.right * bar_w - inst.axes.toward * bar_h,
                c + inst.axes.right * bar_w + inst.axes.toward * bar_h,
                c - inst.axes.right * bar_w + inst.axes.toward * bar_h,
            ];
            let accidental = matches!(b.note(j).rem_euclid(12), 1 | 3 | 6 | 8 | 10);
            let col = if accidental {
                bar_col.gamma_multiply(0.7)
            } else {
                bar_col
            };
            poly(
                corners,
                shade_surface(col, inst.axes.normal, alpha),
                Stroke::new(0.8, dark),
            );
        }
        return;
    }

    match b.family {
        Family::Gong => {
            // Upright suspended brass gong with top crossbar frame.
            let top = inst.center + inst.axes.normal * 0.02 + Point::z() * (inst.radius * 1.15);
            for side in [-1.0_f32, 1.0] {
                let post_top = top + inst.axes.right * (side * inst.radius * 1.15);
                let post_bot = Point::new(post_top.x, post_top.y, 0.0);
                if let (Some((a, _, _)), Some((b_pt, _, _))) =
                    (proj.project_point(post_top), proj.project_point(post_bot))
                {
                    p.line_segment([a, b_pt], (3.0, dark));
                }
            }
            if let (Some((a, _, _)), Some((b_pt, _, _))) = (
                proj.project_point(top - inst.axes.right * (inst.radius * 1.15)),
                proj.project_point(top + inst.axes.right * (inst.radius * 1.15)),
            ) {
                p.line_segment([a, b_pt], (3.0, dark));
            }
            let ring: Vec<Point> = (0..36)
                .map(|k| {
                    let a = TAU * k as f32 / 36.0;
                    inst.center + inst.axes.radial(a) * inst.radius
                })
                .collect();
            poly(
                ring,
                shade_surface(brass, inst.axes.normal, alpha),
                Stroke::new(1.5, dark),
            );
            if let Some((cs, _, ppm)) = proj.project_point(inst.center) {
                p.circle_filled(cs, (inst.radius * 0.22 * ppm).clamp(4.0, 20.0), dark);
                p.circle_filled(cs, (inst.radius * 0.16 * ppm).clamp(3.0, 16.0), brass);
            }
        }
        Family::Bongos => {
            let largest = b.body[0].max(b.body[1]).max(1.0);
            for (ox, diam) in [(-0.52, b.body[0]), (0.52, b.body[1])] {
                let r = 0.48 * inst.radius * diam / largest;
                let c_top = inst.faces[0] + inst.axes.right * (ox * inst.radius);
                let c_bot = inst.faces[1] + inst.axes.right * (ox * inst.radius);
                let top_r: Vec<Point> = (0..24)
                    .map(|k| c_top + inst.axes.radial(TAU * k as f32 / 24.0) * r)
                    .collect();
                let bot_r: Vec<Point> = (0..24)
                    .map(|k| c_bot + inst.axes.radial(TAU * k as f32 / 24.0) * (r * 0.85))
                    .collect();
                poly(bot_r, wood.gamma_multiply(0.72), Stroke::NONE);
                poly(
                    top_r,
                    shade_surface(skin, inst.axes.normal, alpha),
                    Stroke::new(2.0, wood),
                );
            }
        }
        Family::Handpan | Family::SteelTongue | Family::WoodTongue | Family::Djembe => {
            let body_col = if b.family == Family::WoodTongue || b.family == Family::Djembe {
                wood
            } else {
                steel
            };
            let head_col = if b.family == Family::Djembe {
                skin
            } else {
                body_col
            };
            let bot_r: Vec<Point> = (0..28)
                .map(|k| {
                    inst.faces[1] + inst.axes.radial(TAU * k as f32 / 28.0) * (inst.radius * 0.68)
                })
                .collect();
            poly(bot_r, body_col.gamma_multiply(0.65), Stroke::new(1.0, dark));
            let top_r: Vec<Point> = (0..28)
                .map(|k| inst.faces[0] + inst.axes.radial(TAU * k as f32 / 28.0) * inst.radius)
                .collect();
            poly(
                top_r,
                shade_surface(head_col, inst.axes.normal, alpha),
                Stroke::new(1.6, body_col),
            );
            for j in 0..b.family.zones() {
                let (rz, az) = b.point(j);
                let zc = inst.faces[0] + inst.axes.radial(az) * (rz * inst.radius);
                if let Some((sp, _, ppm)) = proj.project_point(zc) {
                    p.circle_filled(sp, (inst.radius * 0.16 * ppm).clamp(3.0, 14.0), dark);
                }
            }
        }
        Family::Cowbell | Family::Block | Family::Cajon | Family::Claves | Family::Cabasa => {
            let col = match b.family {
                Family::Cowbell => brass,
                Family::Cabasa => steel,
                _ => wood,
            };
            let hw = inst.radius * 0.65;
            let hd = inst.radius * 0.58;
            let top = vec![
                inst.faces[0] - inst.axes.right * hw - inst.axes.toward * hd,
                inst.faces[0] + inst.axes.right * hw - inst.axes.toward * hd,
                inst.faces[0] + inst.axes.right * hw + inst.axes.toward * hd,
                inst.faces[0] - inst.axes.right * hw + inst.axes.toward * hd,
            ];
            let bot = vec![
                inst.faces[1] - inst.axes.right * hw - inst.axes.toward * hd,
                inst.faces[1] + inst.axes.right * hw - inst.axes.toward * hd,
                inst.faces[1] + inst.axes.right * hw + inst.axes.toward * hd,
                inst.faces[1] - inst.axes.right * hw + inst.axes.toward * hd,
            ];
            poly(bot, col.gamma_multiply(0.62), Stroke::NONE);
            poly(
                top,
                shade_surface(col, inst.axes.normal, alpha),
                Stroke::new(1.5, dark),
            );
        }
        _ => {}
    }
}

pub(in super::super) fn draw_capsule_3d<P: Project3D>(
    p: &Painter,
    proj: &P,
    c: &Capsule,
    color: Color32,
    radius_px: f32,
) -> Option<Pos2> {
    let (sp, _, _) = proj.project_point(c.position)?;
    if let Some((floor, _, _)) = proj.project_point(Point::new(c.position.x, c.position.y, 0.0)) {
        p.line_segment([sp, floor], (1.2, color.gamma_multiply(0.45)));
        p.circle_filled(floor, 2.5, color.gamma_multiply(0.55));
    }
    let dir_w = c.position + c.axis * 0.14;
    if let Some((dp, _, _)) = proj.project_point(dir_w) {
        let d = dp - sp;
        let dir2 = if d.length_sq() > 1e-6 {
            d.normalized()
        } else {
            vec2(0.0, -1.0)
        };
        motion::capsule(p, sp, dir2, color);
    } else {
        p.circle_filled(sp, radius_px, color);
    }
    Some(sp)
}
