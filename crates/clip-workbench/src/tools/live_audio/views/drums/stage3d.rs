//! True 3D perspective drum kit stage and interactive spatial arranger.
use super::*;
use crate::tools::live_audio::views::drums::model::placement::{
    Bounds, Geometry, Instrument, Point,
};
use egui::{
    Color32, CursorIcon, FontId, Painter, Pos2, Rect, Sense, Shape, Stroke, Vec2, pos2, vec2,
};
use std::f32::consts::{PI, TAU};

mod pick;
const NEAR: f32 = 0.08;
pub(super) mod render;
use render::{InstrumentRenderOpts, Project3D, draw_capsule_3d, paint_instrument_3d};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum CameraPreset {
    #[default]
    Drummer,
    Audience,
    Top,
    Side,
    Custom,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum StageMode {
    #[default]
    Play,
    Arrange,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Camera3D {
    pub preset: CameraPreset,
    pub mode: StageMode,
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub pan: Point,
    pub show_labels: bool,
    orbit_drag: bool,
    pub drag_piece: Option<(usize, Point)>,
    pub height_drag: Option<(usize, f32, f32)>,
}

impl Default for Camera3D {
    fn default() -> Self {
        Self::from_preset(CameraPreset::Drummer)
    }
}

impl Camera3D {
    pub fn from_preset(preset: CameraPreset) -> Self {
        let (yaw, pitch, distance) = preset_angles(preset);
        Self {
            preset,
            mode: StageMode::Play,
            yaw,
            pitch,
            distance,
            pan: Point::zeros(),
            show_labels: true,
            orbit_drag: false,
            drag_piece: None,
            height_drag: None,
        }
    }

    pub fn apply_preset(&mut self, preset: CameraPreset) {
        let (yaw, pitch, distance) = preset_angles(preset);
        self.preset = preset;
        self.yaw = yaw;
        self.pitch = pitch;
        self.distance = distance;
        self.pan = Point::zeros();
    }

    pub fn orbit(&mut self, delta: Vec2) {
        self.preset = CameraPreset::Custom;
        self.yaw -= delta.x * 0.008;
        self.pitch = (self.pitch + delta.y * 0.008).clamp(0.08, 1.50);
    }

    fn navigate(&mut self, ui: &Ui, response: &egui::Response, area: Rect, origin: Point) -> bool {
        use egui::PointerButton::{Middle, Primary, Secondary};
        if response.hovered() {
            let wheel = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y));
            if wheel != 0. {
                self.zoom_by(wheel);
            }
        }
        // Latch the gesture at drag start. Releasing Alt first must not
        // turn the rest of an orbit into a stroke or an arrangement edit.
        if response.drag_started_by(Primary) {
            self.orbit_drag = ui.input(|i| i.modifiers.alt);
        }
        let orbit = self.orbit_drag && response.dragged_by(Primary);
        if !response.dragged_by(Primary) {
            self.orbit_drag = false;
        }
        if !(orbit || response.dragged_by(Middle) || response.dragged_by(Secondary)) {
            return false;
        }
        let d = response.drag_delta();
        if ui.input(|i| i.modifiers.ctrl) {
            let proj = Perspective::new(area, self, origin);
            self.pan -= (proj.right * d.x - proj.up * d.y) * (self.distance / proj.focal);
            self.preset = CameraPreset::Custom;
        } else {
            self.orbit(d);
        }
        true
    }

    pub fn zoom_by(&mut self, wheel_y: f32) {
        let factor = (-wheel_y * 0.0025).exp();
        self.preset = CameraPreset::Custom;
        self.distance = (self.distance * factor).clamp(1.15, 6.2);
    }
}

fn preset_angles(preset: CameraPreset) -> (f32, f32, f32) {
    match preset {
        CameraPreset::Drummer | CameraPreset::Custom => (0.0, 0.56, 2.55),
        CameraPreset::Audience => (PI - 0.34, 0.36, 2.85),
        CameraPreset::Top => (0.0, 1.48, 3.05),
        CameraPreset::Side => (-1.38, 0.24, 2.85),
    }
}

#[derive(Clone, Copy)]
pub(super) struct Perspective {
    rect: Rect,
    eye: Point,
    right: Point,
    up: Point,
    forward: Point,
    focal: f32,
}

impl Perspective {
    pub fn new(rect: Rect, cam: &Camera3D, kit_origin: Point) -> Self {
        let target = kit_origin + Point::new(0.0, 0.10, 0.78) + cam.pan;
        let (sy, cy) = cam.yaw.sin_cos();
        let (sp, cp) = cam.pitch.sin_cos();
        let eye_dir = Point::new(sy * cp, -cy * cp, sp);
        let eye = target + eye_dir * cam.distance;
        let forward = (target - eye).try_normalize(1e-6).unwrap_or(Point::y());
        let world_up = Point::z();
        let right = forward
            .cross(&world_up)
            .try_normalize(1e-6)
            .unwrap_or(Point::x());
        let up = right.cross(&forward);
        let fov_rad = 40.0_f32.to_radians();
        let min_dim = rect.width().min(rect.height() * 1.18).max(120.0);
        let focal = 0.5 * min_dim / (0.5 * fov_rad).tan();
        Self {
            rect,
            eye,
            right,
            up,
            forward,
            focal,
        }
    }

    pub fn screen_ray(&self, screen: Pos2) -> (Point, Point) {
        let c = self.rect.center();
        let dx = (screen.x - c.x) / self.focal;
        let dy = -(screen.y - c.y) / self.focal;
        let dir = (self.forward + self.right * dx + self.up * dy)
            .try_normalize(1e-6)
            .unwrap_or(self.forward);
        (self.eye, dir)
    }

    pub fn intersect_plane(&self, screen: Pos2, plane_pt: Point, plane_n: Point) -> Option<Point> {
        let (ro, rd) = self.screen_ray(screen);
        let denom = rd.dot(&plane_n);
        if denom.abs() < 1e-4 {
            return None;
        }
        let t = (plane_pt - ro).dot(&plane_n) / denom;
        (t > 0.05).then(|| ro + rd * t)
    }
}

impl Project3D for Perspective {
    fn project_point(&self, world: Point) -> Option<(Pos2, f32, f32)> {
        let d = world - self.eye;
        let depth = d.dot(&self.forward);
        if depth <= NEAR {
            return None;
        }
        let scale = self.focal / depth;
        let sx = self.rect.center().x + d.dot(&self.right) * scale;
        let sy = self.rect.center().y - d.dot(&self.up) * scale;
        Some((pos2(sx, sy), depth, scale))
    }

    fn camera_eye(&self) -> Point {
        self.eye
    }

    fn depth_of(&self, world: Point) -> f32 {
        (world - self.eye).dot(&self.forward)
    }
}

fn overhead_spacing(kit: &Kit, g: &Geometry, side: usize, hit: Point) -> f32 {
    let bar = &kit.placement;
    let axis = placement::Frame::new(0., bar.bar_yaw).right;
    let center =
        g.bounds.origin + Point::new(kit.bar.offset * 0.01, bar.bar_y, kit.overhead_height());
    let sign = if side == 0 { -1. } else { 1. };
    ((hit - center).dot(&axis) * 200. * sign).clamp(0., 240.)
}

fn arrange_destination(kit: &Kit, id: usize, stage_xy: [f32; 2]) -> (Option<usize>, [f32; 2]) {
    let r = LAYOUT[id].2;
    let x = stage_xy[0].clamp(r, 1.0 - r);
    let y = stage_xy[1].clamp(r, 0.72 - r);
    let mut target = None;
    let mut nearest = f32::INFINITY;
    for j in kit.bank(percussion(id)).filter(|&i| i != id) {
        let [a, b] = kit.positions.0[j];
        let d = (x - a).hypot(y - b);
        if d < r.max(LAYOUT[j].2) && d < nearest {
            target = Some(j);
            nearest = d;
        }
    }
    (target, [x, y])
}

fn paint_floor_and_rug(p: &Painter, proj: &Perspective, kit: &Kit, bounds: &Bounds, ui: &Ui) {
    let rug = kit.space.treatment.rug;
    let o = bounds.origin;
    let grid_col = plot_grid(ui).gamma_multiply(0.55);
    let floor = Point::new(o.x, o.y, 0.);
    for (count, step, span) in [
        (6, Point::x() * 0.25, Point::y() * 1.4),
        (5, Point::y() * 0.25, Point::x() * 1.6),
    ] {
        for n in -count..=count {
            let mid = floor + step * n as f32;
            if let (Some((a, _, _)), Some((b, _, _))) = (
                proj.project_point(mid - span),
                proj.project_point(mid + span),
            ) {
                p.line_segment([a, b], (1., grid_col));
            }
        }
    }
    if rug.enabled {
        let [cx, cy] = rug.centre;
        let [hx, hy] = [rug.size[0] * 0.5, rug.size[1] * 0.5];
        let corners = [
            Point::new(cx - hx, cy - hy, 0.001),
            Point::new(cx + hx, cy - hy, 0.001),
            Point::new(cx + hx, cy + hy, 0.001),
            Point::new(cx - hx, cy + hy, 0.001),
        ];
        let pts: Vec<Pos2> = corners
            .into_iter()
            .filter_map(|w| proj.project_point(w).map(|(sp, _, _)| sp))
            .collect();
        if pts.len() == 4 {
            p.add(Shape::convex_polygon(
                pts,
                trace_color(ui, GOLD).gamma_multiply(0.08),
                Stroke::new(1.2, trace_color(ui, GOLD).gamma_multiply(0.32)),
            ));
        }
    }
}

impl Drums {
    pub(super) fn stage_3d(&mut self, ui: &mut Ui, h: f32) {
        let arrange = self.camera3d.mode == StageMode::Arrange;
        let outer = egui::Frame::new()
            .fill(plot_bg(ui))
            .corner_radius(10.0)
            .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
            .inner_margin(egui::Margin::symmetric(8, 6));
        outer.show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            self.stage3d_toolbar(ui);
            let reserve_bottom = if arrange { 64.0 } else { 8.0 };
            let canvas_h = (h - 42.0 - reserve_bottom).max(200.0);
            let (area, response) = ui.allocate_exact_size(
                vec2(ui.available_width(), canvas_h),
                Sense::click_and_drag(),
            );
            let p = ui.painter_at(area);
            let preview = self.render_stage_3d(ui, &p, area, &response, arrange);
            if arrange {
                self.arrange_footer(ui, &preview);
            }
        });
    }

    fn stage3d_toolbar(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for (mode, label, tip) in [
                (
                    StageMode::Play,
                    "Play",
                    "Click to strike · Right-click to damp · Right-drag to orbit · Ctrl+right-drag to pan",
                ),
                (
                    StageMode::Arrange,
                    "Arrange",
                    "Drag drums & cymbals in 3D space (Ctrl+drag for height)",
                ),
            ] {
                if ui
                    .selectable_label(self.camera3d.mode == mode, label)
                    .on_hover_text(tip)
                    .clicked()
                {
                    self.camera3d.mode = mode;
                }
            }
            ui.separator();
            for (preset, label) in [
                (CameraPreset::Drummer, "Drummer"),
                (CameraPreset::Audience, "Audience"),
                (CameraPreset::Top, "Top"),
                (CameraPreset::Side, "Side"),
            ] {
                if ui
                    .selectable_label(self.camera3d.preset == preset, label)
                    .clicked()
                {
                    self.camera3d.apply_preset(preset);
                }
            }
            if self.camera3d.preset == CameraPreset::Custom && ui.button("Reset view").clicked() {
                self.camera3d.apply_preset(CameraPreset::Drummer);
            }
            ui.separator();
            if ui
                .toggle_value(&mut self.motion.show_mics, "Mics")
                .on_hover_text("Show and drag close mics and overhead stereo pair in 3D")
                .changed()
            {
                self.camera3d.show_labels |= self.motion.show_mics;
            }
            ui.toggle_value(&mut self.camera3d.show_labels, "Labels");
        });
    }

    fn render_stage_3d(
        &mut self,
        ui: &mut Ui,
        p: &Painter,
        area: Rect,
        response: &egui::Response,
        arrange: bool,
    ) -> Kit {
        let base_g = Geometry::new(&self.kit);
        let navigating = self
            .camera3d
            .navigate(ui, response, area, base_g.bounds.origin);
        let proj = Perspective::new(area, &self.camera3d, base_g.bounds.origin);
        let preview = self.handle_stage3d_interaction(
            ui,
            p,
            response,
            &proj,
            &base_g,
            arrange && !navigating,
        );
        let g = if arrange && (response.dragged() || response.drag_stopped()) {
            Geometry::new(&preview)
        } else {
            base_g
        };

        paint_floor_and_rug(p, &proj, &preview, &g.bounds, ui);

        // Depth-sort all pieces in active bank far -> near.
        let mut order: Vec<(usize, f32)> = preview
            .bank(self.play.percussion)
            .map(|i| (i, proj.depth_of(g.instruments[i].center)))
            .collect();
        order.sort_by(|a, b| b.1.total_cmp(&a.1));

        let hovered_piece = response
            .hover_pos()
            .filter(|_| !arrange && !navigating)
            .and_then(|pt| self.pick_stage(&g, &proj, pt));
        let now = ui.input(|i| i.time);
        let mut pedal_clicked = None;
        for &(i, _) in &order {
            let mut pedal_hit = None;
            let opts = InstrumentRenderOpts {
                alpha: 1.0,
                draw_stands: true,
                draw_shadow: true,
                draw_details: true,
                outline: self.outline(i),
                thumbnail: self.builder.thumbnail(i),
            };
            paint_instrument_3d(
                p,
                &proj,
                i,
                preview.pieces[i],
                &g.instruments[i],
                &opts,
                &mut pedal_hit,
            );
            if !arrange
                && let Some(hit) = pedal_hit
                && ui
                    .interact(
                        hit.rect,
                        ui.scope_id().with(("pedal3d", hit.id)),
                        Sense::click(),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(if hit.is_kick {
                        "Edit kick beater and pedal"
                    } else {
                        "Edit hi-hat pedal and bottom cymbal"
                    })
                    .clicked()
            {
                pedal_clicked = Some(hit.id);
            }
            self.mark_piece_3d(
                ui,
                p,
                &proj,
                i,
                &preview,
                &g.instruments[i],
                hovered_piece.is_some_and(|(h_id, _)| h_id == i),
                now,
            );
        }

        if let Some(id) = pedal_clicked {
            self.inspect_hardware(ui, id);
            return preview;
        }

        // Arrange overhead path lines or interactive 3D microphones.
        if arrange {
            let sel = self.play.selected;
            let source = g.instruments[sel].anchor;
            for (capsule, label) in g.overhead.into_iter().zip(["L", "R"]) {
                if let (Some((sa, _, _)), Some((sb, _, _))) = (
                    proj.project_point(source),
                    proj.project_point(capsule.position),
                ) {
                    p.add(Shape::dashed_line(
                        &[sa, sb],
                        (1.4, Color32::from_white_alpha(165)),
                        4.0,
                        4.0,
                    ));
                    p.circle_filled(sb, 4.5, trace_color(ui, AQUA));
                    p.text(
                        sb + vec2(0.0, -10.0),
                        egui::Align2::CENTER_BOTTOM,
                        label,
                        FontId::proportional(11.0),
                        ui.visuals().text_color(),
                    );
                }
            }
        }
        if self.motion.show_mics {
            self.interact_mics_3d(ui, p, &proj, &g);
        }

        // Subtle HUD hint in bottom-left corner of canvas.
        if let Some(hit) = hovered_piece {
            self.handle_play_at_3d(ui, response, &proj, &g, hit);
        } else if response.hovered() && !arrange {
            p.text(
                area.left_bottom() + vec2(10.0, -8.0),
                egui::Align2::LEFT_BOTTOM,
                "Click piece to strike · Right-click to damp · Right-drag to orbit · Ctrl+right-drag to pan · Wheel to zoom",
                FontId::proportional(11.5),
                ui.visuals().weak_text_color(),
            );
        }

        preview
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_stage3d_interaction(
        &mut self,
        ui: &Ui,
        p: &Painter,
        response: &egui::Response,
        proj: &Perspective,
        g: &Geometry,
        arrange: bool,
    ) -> Kit {
        if !arrange {
            self.camera3d.drag_piece = None;
            self.camera3d.height_drag = None;
            return self.kit;
        }
        let mut preview = self.kit;
        let vertical = ui.input(|i| i.modifiers.ctrl);

        if response.drag_started_by(egui::PointerButton::Primary)
            && let Some(pt) = ui.input(|i| i.pointer.press_origin())
            && let Some((id, _)) = self.pick_stage(g, proj, pt)
        {
            self.select(id);
            if vertical {
                let cur_z = self.kit.placement.stands[id]
                    .height
                    .unwrap_or_else(|| placement::Stand::nominal_height(id, self.kit.pieces[id]));
                self.camera3d.height_drag = Some((id, cur_z, pt.y));
            } else {
                let anchor = g.instruments[id].anchor;
                let hit_w = proj
                    .intersect_plane(pt, anchor, Point::z())
                    .unwrap_or(anchor);
                self.camera3d.drag_piece = Some((id, anchor - hit_w));
            }
        }

        if !response.dragged_by(egui::PointerButton::Primary)
            && !response.drag_stopped_by(egui::PointerButton::Primary)
        {
            self.camera3d.drag_piece = None;
            self.camera3d.height_drag = None;
        }

        if let Some((id, start_z, start_y)) = self.camera3d.height_drag
            && let Some(pt) = response.interact_pointer_pos()
        {
            let dz = (start_y - pt.y) * 0.004;
            let new_z = (start_z + dz).clamp(0.15, g.bounds.size.z - 0.15);
            preview.placement.stands[id].height = Some(new_z);
            ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
            if let Some((sp, _, _)) = proj.project_point(g.instruments[id].anchor) {
                p.text(
                    sp + vec2(12.0, -12.0),
                    egui::Align2::LEFT_BOTTOM,
                    format!("{:.1} cm high", new_z * 100.0),
                    FontId::monospace(12.0),
                    trace_color(ui, GOLD),
                );
            }
            if response.drag_stopped_by(egui::PointerButton::Primary) {
                self.kit = preview;
                self.camera3d.height_drag = None;
            }
            return preview;
        }

        if let Some((id, offset_w)) = self.camera3d.drag_piece
            && let Some(pt) = response.interact_pointer_pos()
        {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            let anchor = g.instruments[id].anchor;
            if let Some(hit_w) = proj.intersect_plane(pt, anchor, Point::z()) {
                let stage_xy = g.bounds.stage(hit_w + offset_w);
                let (swap, dest) = arrange_destination(&self.kit, id, stage_xy);
                if let Some(other) = swap {
                    preview.move_piece(other, self.kit.positions.0[id]);
                    preview.move_piece(id, self.kit.positions.0[other]);
                    if let Some((sp, _, _)) = proj.project_point(g.instruments[other].center) {
                        p.circle_stroke(sp, 18.0, (2.0, trace_color(ui, GOLD)));
                    }
                } else {
                    preview.move_piece(id, dest);
                }
            }
            if response.drag_stopped_by(egui::PointerButton::Primary) {
                self.camera3d.drag_piece = None;
                self.kit = preview;
            }
            return preview;
        }

        if response.clicked()
            && let Some(pt) = response.hover_pos()
            && let Some((id, hit)) = self.pick_stage(g, proj, pt)
        {
            self.select(id);
            let uv = self.contact(id, hit.uv);
            self.play.angle[id] = uv.angle();
            self.play.radius[id] = uv.length();
            self.strike();
        }
        preview
    }

    fn handle_play_at_3d(
        &mut self,
        ui: &mut Ui,
        response: &egui::Response,
        proj: &Perspective,
        g: &Geometry,
        (i, hit): (usize, pick::Hit),
    ) {
        let p = ui.painter_at(proj.rect);
        let delta = self.contact(i, hit.uv);
        let inst = g.instruments[i];
        if let Some(pt) = response.hover_pos() {
            p.circle_stroke(pt, 5.0, (1.6, Color32::BLACK));
            p.circle_stroke(pt, 6.5, (1.2, Color32::WHITE));
        }
        ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        let radial = delta.length();
        let zone_label = self.kit.pieces[i]
            .build
            .filter(|b| b.family.zones() > 1 || b.family == Family::Gong)
            .map_or_else(
                || stage::zone(i, radial, self.playing_kit().pieces[i]).to_owned(),
                |b| {
                    if b.family == Family::Gong {
                        "Drag to rub".to_owned()
                    } else {
                        b.zone_name(b.zone(radial, delta.angle()))
                    }
                },
            );
        p.text(
            proj.rect.left_bottom() + vec2(10.0, -8.0),
            egui::Align2::LEFT_BOTTOM,
            format!(
                "{} · {}  ·  Click to strike · Right-click to damp",
                self.kit.label(i),
                zone_label
            ),
            FontId::proportional(11.5),
            ui.visuals().text_color(),
        );
        if response.dragged_by(egui::PointerButton::Primary)
            && let Some(pt) = response.hover_pos()
        {
            let movement = proj.stroke_delta(&inst, pt, response.drag_delta(), hit);
            self.sweep_at(ui, response, i, delta, movement);
        }
        if response.clicked() {
            self.select(i);
            self.play.angle[i] = delta.angle();
            self.play.radius[i] = radial;
            self.strike();
        } else if response.secondary_clicked() {
            self.select(i);
            self.trigger(Action::Choke(i));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn mark_piece_3d(
        &self,
        ui: &Ui,
        p: &Painter,
        proj: &Perspective,
        i: usize,
        kit: &Kit,
        inst: &Instrument,
        hovered: bool,
        now: f64,
    ) {
        let selected = self.play.selected == i;
        let age = if self.flash[i] > 0.0 {
            (now - self.flash[i]) as f32
        } else {
            1.0
        };
        if selected || hovered || age < 0.20 {
            let outline = self.outline(i);
            let col = trace_color(
                ui,
                if age < 0.20 {
                    GOLD
                } else if selected {
                    AQUA
                } else {
                    Color32::WHITE
                },
            );
            let width = if selected || age < 0.20 { 2.4 } else { 1.4 };
            let mut pts: Vec<Pos2> = (0..40)
                .filter_map(|k| {
                    let a = TAU * k as f32 / 40.0;
                    let r = inst.radius * (outline.radius(a) + 0.04);
                    proj.project_point(inst.faces[0] + inst.axes.radial(a) * r)
                        .map(|(sp, _, _)| sp)
                })
                .collect();
            if let Some(&first) = pts.first() {
                pts.push(first);
                p.add(Shape::line(pts, (width, col)));
            }
            if age < 0.20 {
                ui.ctx().request_repaint_after(Duration::from_millis(40));
            }
        }
        if self.camera3d.show_labels || selected {
            let label_world = inst.faces[0] + inst.axes.toward * (inst.radius * 0.28);
            if let Some((pos, _, ppm)) = proj.project_point(label_world) {
                let key = if i == CHINA {
                    ";"
                } else {
                    stage::KEYS[i].name()
                };
                let title = if ppm * inst.radius < 22.0 {
                    key.to_owned()
                } else {
                    format!("{key}  {}", kit.label(i))
                };
                let text = p.layout_no_wrap(
                    title,
                    FontId::proportional((ppm * 0.022).clamp(10.5, 13.0)),
                    if selected {
                        Color32::BLACK
                    } else {
                        Color32::WHITE
                    },
                );
                let rect = Rect::from_center_size(pos, text.size());
                p.rect_filled(
                    rect.expand2(vec2(5.0, 2.0)),
                    4.0,
                    if selected {
                        AQUA
                    } else {
                        Color32::from_black_alpha(178)
                    },
                );
                p.galley(rect.min, text, Color32::WHITE);
            }
        }
        if selected {
            let delta = self.contact(i, Vec2::angled(self.play.angle[i]) * self.play.radius[i]);
            let w = inst.strike(delta.length(), delta.angle());
            if let Some((dot, _, _)) = proj.project_point(w) {
                p.circle_stroke(dot, 4.5, (2.0, Color32::BLACK));
                p.circle_stroke(dot, 6.2, (1.4, Color32::WHITE));
            }
        }
    }

    fn interact_mics_3d(&mut self, ui: &mut Ui, p: &Painter, proj: &Perspective, g: &Geometry) {
        let sel = self.play.selected;
        let modifiers = ui.input(|i| i.modifiers);
        let vertical = modifiers.ctrl;
        let drag = |sp, size, id, hint: &'static str| {
            let res = ui
                .interact(
                    Rect::from_center_size(sp, Vec2::splat(size)),
                    id,
                    Sense::drag(),
                )
                .on_hover_cursor(CursorIcon::Grab)
                .on_hover_text(hint);
            if modifiers.alt || !res.dragged_by(egui::PointerButton::Primary) {
                return None;
            }
            Some((res.interact_pointer_pos()?, res.drag_delta()))
        };
        // Close mics on selected instrument.
        for bottom in [false, true] {
            let mic = self.kit.pieces[sel].mic(bottom);
            if bottom && mic.level == 0.0 {
                continue;
            }
            let cap = &g.close[sel][usize::from(bottom)];
            let col = trace_color(ui, if bottom { GOLD } else { AQUA });
            if let Some(sp) = draw_capsule_3d(p, proj, cap, col, 6.0)
                && let Some((pt, delta)) = drag(
                    sp,
                    22.,
                    ui.scope_id().with(("mic3d", bottom)),
                    "Drag to position close mic (Ctrl+drag for distance)",
                )
            {
                let inst = &g.instruments[sel];
                if vertical {
                    let [lo, hi] = mic.mic_limits();
                    let next_close = (mic.close - delta.y * 0.2).clamp(lo, hi);
                    let mut m = mic;
                    m.close = next_close;
                    self.kit.pieces[sel].position_mic(m, bottom);
                } else if let Some(hit) = proj.intersect_plane(pt, cap.position, inst.axes.normal) {
                    placement::Destination::Close(sel, bottom).move_to(&mut self.kit, g, hit);
                }
            }
        }
        // Overhead stereo pair in 3D space.
        let oh = g.overhead;
        if let (Some((sl, _, _)), Some((sr, _, _))) = (
            proj.project_point(oh[0].position),
            proj.project_point(oh[1].position),
        ) && self.kit.placement.overhead_stands.is_none()
        {
            p.line_segment([sl, sr], (2.0, trace_color(ui, GOLD).gamma_multiply(0.7)));
        }
        for (side, cap) in oh.iter().enumerate() {
            let col = trace_color(ui, GOLD);
            let Some((pt, delta)) = draw_capsule_3d(p, proj, cap, col, 6.5).and_then(|sp| {
                drag(
                    sp,
                    24.,
                    ui.scope_id().with(("oh3d", side)),
                    "Drag overhead mic (Ctrl+drag for height)",
                )
            }) else {
                continue;
            };
            let dest = placement::Destination::Overhead(side);
            if vertical {
                // The placement model translates linked bars as a unit.
                dest.move_to(
                    &mut self.kit,
                    g,
                    cap.position - Point::z() * (delta.y * 0.005),
                );
            } else if let Some(hit) = proj.intersect_plane(pt, cap.position, Point::z()) {
                if self.kit.placement.overhead_stands.is_none() {
                    self.kit.spread = overhead_spacing(&self.kit, g, side, hit);
                } else {
                    dest.move_to(&mut self.kit, g, hit);
                }
            }
        }
    }

    fn arrange_footer(&mut self, ui: &mut Ui, preview: &Kit) {
        let id = self.play.selected;
        let ids = self.kit.bank(self.play.percussion);
        ui.horizontal_wrapped(|ui| {
            if ui
                .button("Mirror")
                .on_hover_text("Switch between right- and left-handed layouts")
                .clicked()
            {
                for i in ids.clone() {
                    let [x, y] = self.kit.positions.0[i];
                    self.kit.move_piece(i, [1.0 - x, y]);
                    self.kit.placement.stands[i].yaw *= -1.0;
                }
            }
            if ui.button("Reset positions").clicked() {
                let default = self.kit.home_positions();
                for i in ids.clone() {
                    self.kit.move_piece(i, default.0[i]);
                    self.kit.placement.stands[i] = placement::Stand::factory(self.kit.role(i));
                }
            }
            if ui
                .button("Pan to kit")
                .on_hover_text("Reset close-mic panning to follow kit positions.")
                .clicked()
            {
                for i in ids {
                    self.kit.channels[i].pan = self.kit.positions.0[i][0] * 2.0 - 1.0;
                }
            }
            ui.separator();
            let body = Geometry::new(preview).instruments[id];
            let auto = placement::Stand::nominal_height(id, self.kit.pieces[id]);
            let mount = &mut self.kit.placement.stands[id];
            let mut height = mount.height.unwrap_or(auto) * 100.0;
            ui.colored_label(
                trace_color(ui, mix::color(id)),
                self.kit.pieces[id].label(id),
            );
            ui.label(if self.kit.pieces[id].role(id) == KICK {
                "Center"
            } else {
                "Height"
            });
            if ui
                .add(
                    egui::DragValue::new(&mut height)
                        .fixed_decimals(1)
                        .suffix(" cm")
                        .range(0.0..=700.0)
                        .speed(0.2),
                )
                .changed()
            {
                mount.height = Some(height * 0.01);
            }
            for (label, angle) in [("Tilt", &mut mount.tilt), ("Azimuth", &mut mount.yaw)] {
                ui.label(label);
                ui.add(
                    egui::DragValue::new(angle)
                        .fixed_decimals(1)
                        .suffix("°")
                        .range(-180.0..=180.0)
                        .speed(0.25),
                );
            }
            if ui.button("Reset stand").clicked() {
                *mount = placement::Stand::factory(self.kit.pieces[id].role(id));
            }
            let [l, r] = Geometry::new(preview)
                .overhead_paths(id)
                .map(|path| placement::milliseconds(path.distance));
            ui.monospace(format!("OH L {l:.2} · R {r:.2} ms"));
            if body.limit.is_some() {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!("Room limit · {:.1} cm", body.anchor.z * 100.0),
                );
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perspective_projection_and_ray_pick_hit_snare_kick_and_cymbals() {
        let kit = Kit::default();
        let g = Geometry::new(&kit);
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 620.0));
        let cam = Camera3D::from_preset(CameraPreset::Drummer);
        let proj = Perspective::new(rect, &cam, g.bounds.origin);

        for id in [SNARE, KICK, HAT, CRASH, RIDE] {
            let center = g.instruments[id].faces[0];
            let (sp, depth, ppm) = proj.project_point(center).expect("visible");
            assert!(depth > 0.2 && ppm > 50.0);
            let ray = proj.screen_ray(sp);
            let pick::Hit { uv, .. } =
                pick::instrument(ray, &g.instruments[id], &kit.pieces[id], Default::default())
                    .expect("ray hits projected center");
            assert!(uv.length() < 0.15, "piece {id} uv={uv:?}");
        }
    }

    #[test]
    fn all_camera_presets_and_modes_render_cleanly_at_desktop_sizes() {
        let ctx = egui::Context::default();
        let mut drums = Drums::default();
        for [w, h] in [[1100.0, 720.0], [1600.0, 950.0]] {
            for mode in [StageMode::Play, StageMode::Arrange] {
                for preset in [
                    CameraPreset::Drummer,
                    CameraPreset::Audience,
                    CameraPreset::Top,
                    CameraPreset::Side,
                ] {
                    for show_mics in [false, true] {
                        drums.camera3d.mode = mode;
                        drums.camera3d.apply_preset(preset);
                        drums.motion.show_mics = show_mics;
                        clip_ui::test_support::run_ui(
                            &ctx,
                            egui::RawInput {
                                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(w, h))),
                                ..Default::default()
                            },
                            |ui| drums.stage_3d(ui, h - 80.0),
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn spread_uses_the_rotated_stereo_axis() {
        let mut kit = Kit::default();
        kit.bar.offset = 15.;
        kit.placement.bar_y = 0.22;
        for yaw in [0., 45., 90., -135.] {
            kit.placement.bar_yaw = yaw;
            let g = Geometry::new(&kit);
            for side in 0..2 {
                let value = overhead_spacing(&kit, &g, side, g.overhead[side].position);
                assert!((value - kit.spread).abs() < 0.001, "{yaw} {side} {value}");
            }
        }
    }

    #[test]
    fn releasing_alt_mid_orbit_does_not_move_the_drum_under_the_pointer() {
        use egui::{Event, Modifiers, PointerButton};
        let ctx = egui::Context::default();
        let mut d = Drums::default();
        d.camera3d.mode = StageMode::Arrange;
        d.motion.show_mics = false;
        let original = d.kit;
        let area = Rect::from_min_size(Pos2::ZERO, vec2(1500., 900.));
        let g = Geometry::new(&d.kit);
        let proj = Perspective::new(area, &d.camera3d, g.bounds.origin);
        let start = proj.project_point(g.instruments[SNARE].faces[0]).unwrap().0;
        assert!(d.pick_stage(&g, &proj, start).is_some());
        for (x, pressed, modifiers) in [
            (0., None, Modifiers::NONE),
            (0., Some(true), Modifiers::ALT),
            (32., None, Modifiers::ALT),
            (54., None, Modifiers::NONE),
            (54., Some(false), Modifiers::NONE),
        ] {
            let pos = start + vec2(x, 0.);
            let mut events = vec![Event::ModifiersChanged(modifiers), Event::PointerMoved(pos)];
            if let Some(pressed) = pressed {
                events.push(Event::PointerButton {
                    pos,
                    pressed,
                    modifiers,
                    button: PointerButton::Primary,
                });
            }
            clip_ui::test_support::run_ui(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(area),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let res = ui.interact(
                        area,
                        ui.make_persistent_id("stage-test"),
                        Sense::click_and_drag(),
                    );
                    let p = ui.painter_at(area);
                    d.render_stage_3d(ui, &p, area, &res, true);
                },
            );
            assert!(d.camera3d.drag_piece.is_none() && d.kit == original);
        }
        assert_ne!(d.camera3d.yaw, 0.);
    }

    #[test]
    fn arrange_destination_swaps_within_current_bank_only() {
        let kit = Kit::default();
        let swap = |id, dest: usize| arrange_destination(&kit, id, kit.positions.0[dest]).0;
        assert_eq!(swap(HAT, RIDE), Some(RIDE));
        assert_eq!(swap(ROTO, TIMP), Some(TIMP));
        assert_ne!(swap(SNARE, TIMP), Some(TIMP));
        let (_, [x, y]) = arrange_destination(&kit, HAT, [-2.0, 5.0]);
        assert!(x >= LAYOUT[HAT].2 && y <= 0.72 - LAYOUT[HAT].2);
    }
}
