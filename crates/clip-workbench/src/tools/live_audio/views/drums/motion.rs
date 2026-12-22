//! Slow replay of modal displacements captured on the audio clock.
//! Reconstructing them here keeps geometry and painting off the mixer thread.
use super::*;
use egui::{Painter, Pos2, Vec2};
use std::f32::consts::TAU;
use surface::{Field, PARTS, dot};

mod grid;

pub(super) const PAD_COLOR: Color32 = Color32::from_rgb(211, 157, 255);
// Resolve the retained plate modes (up to 18 radial nodes and 39
// angular cycles) without folding short waves into false low modes.
use surface::construction::{RINGS, SECTORS, SPOKES, Solution};

#[derive(Default)]
pub struct Motion {
    grids: [grid::Grid; 2],
    solved: Option<std::sync::Arc<Solution>>,
    tilt_deg: f32,
    basis: Vec<Field>,
    frames: Vec<sound::Snapshot>,
    id: Option<usize>,
    plate: u64,
    role: usize,
    extra: Option<Family>,
    cursor: f32,
    paused: bool,
    replay: bool,
    was_replay: bool,
    slow_hits: bool,
    speed: usize,
    gain: usize,
    pub show_mics: bool,
}
impl Motion {
    pub fn clear(&mut self) {
        self.frames.clear();
        self.cursor = 0.;
        self.paused = false;
        self.replay = false;
    }
    pub(super) fn capture(
        &mut self,
        id: usize,
        piece: Piece,
        audio: &mut Audio,
        plates: &surface::construction::Plates,
    ) {
        let role = piece.role(id);
        let family = piece.build.map(|b| b.family);
        if (self.id, self.plate, self.role, self.extra)
            != (Some(id), plates.serial(id), role, family)
        {
            self.role = role;
            self.extra = family;
            self.plate = plates.serial(id);
            self.clear();
            self.id = Some(id);
            self.solved = plates.get(id).cloned();
            if self.solved.is_none() && family.is_none() {
                self.load_basis(role);
            }
        }
        let Some(rx) = &mut audio.motion else { return };
        while let Ok(f) = rx.pop() {
            if f.id != id || f.plate != self.plate {
                continue;
            }
            if self
                .frames
                .last()
                .is_some_and(|last| last.serial != f.serial || f.tick <= last.tick)
            {
                self.clear();
            }
            if self.frames.is_empty() && self.slow_hits {
                self.replay = true;
            }
            self.frames.push(f);
        }
        if !self.paused && !self.replay {
            self.cursor = self.frames.len().saturating_sub(1) as f32;
        }
    }
    fn load_basis(&mut self, id: usize) {
        self.basis.clear();
        for j in 0..=RINGS {
            let radius = j as f32 / RINGS as f32;
            let radial: [_; PARTS] = std::array::from_fn(|k| surface::radial(id, k, radius));
            for n in 0..SPOKES {
                let a = TAU * n as f32 / SPOKES as f32;
                self.basis.push(radial.map(|(order, scale)| {
                    let (s, c) = (a * order as f32).sin_cos();
                    [scale * c, scale * s]
                }));
            }
        }
    }
    fn shapes(&self) -> &[Field] {
        self.solved.as_ref().map_or(&self.basis, |s| &s.grid)
    }
    fn leading_edge(&self) -> &Field {
        if let Some(s) = &self.solved
            && !s.rim.is_empty()
        {
            let first = s.contacts(self.tilt_deg).points;
            let slope = self.tilt_deg.to_radians().tan() * s.top.sheet.radius_mm;
            let gap = |j: usize| s.rim[j].height_mm - slope * s.rim[j].x;
            let index = first
                .into_iter()
                .min_by(|a, b| gap(*a).total_cmp(&gap(*b)))
                .unwrap_or(0);
            &s.rim[index].field
        } else {
            &self.shapes()[RINGS * SPOKES]
        }
    }

    fn controls(&mut self, ui: &mut Ui, id: usize, title: &str) {
        ui.horizontal_wrapped(|ui| {
            ui.strong(title);
            ui.weak(if metal(id) {
                "Plate motion"
            } else {
                "Head motion"
            });
            ui.toggle_value(&mut self.show_mics, "Mics");
            ui.toggle_value(&mut self.slow_hits, "Slow on hit")
                .on_hover_text(
                    "Replay each new impact in slow motion. Sound stays at normal speed.",
                );
        });
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(!self.frames.is_empty(), |ui| {
                let live = !self.replay && !self.paused;
                if ui
                    .selectable_label(live, "Live")
                    .on_hover_text("Follow the current sound, including the decay")
                    .clicked()
                {
                    self.replay = false;
                    self.was_replay = false;
                    self.paused = false;
                }
                if ui
                    .selectable_label(self.replay, "Slow replay")
                    .on_hover_text(
                        "Inspect the attack or the full buzz stroke, then return to live motion",
                    )
                    .clicked()
                {
                    self.cursor = 0.;
                    self.paused = false;
                    self.replay = true;
                    self.was_replay = true;
                }
                if ui
                    .button(if self.paused { "Resume" } else { "Pause" })
                    .clicked()
                {
                    if !self.paused {
                        self.was_replay = self.replay;
                        self.paused = true;
                        self.replay = false;
                    } else {
                        self.paused = false;
                        self.replay = self.was_replay;
                    }
                }
            });
            cycle(ui, "Speed", &mut self.speed, &["1/100", "1/250", "1/40"]);
            cycle(ui, "Motion", &mut self.gain, &["1×", "2×", "½×"]);
        });
    }
    pub(super) fn tick(&self, serial: Option<u32>) -> usize {
        self.frames
            .get(self.cursor as usize)
            .filter(|f| Some(f.serial) == serial)
            .map_or(0, |f| f.tick as usize)
    }
    pub(super) fn seek(&mut self, tick: u32) {
        let next = self.frames.partition_point(|f| f.tick < tick);
        let Some(prev) = next.checked_sub(1) else {
            self.cursor = 0.;
            self.paused = true;
            return;
        };
        self.cursor = if let Some(f) = self.frames.get(next)
            && f.tick - tick < tick - self.frames[prev].tick
        {
            next as f32
        } else {
            prev as f32
        };
        self.paused = true;
    }
    // Sample the leading edge of both plates using the very same shape
    // functions as the wireframe. One shared scale preserves relative motion.
    pub(super) fn pedal_plot(&mut self, ui: &mut Ui, height: f32) -> bool {
        if self.frames.first().is_none_or(|f| f.pedal_rim.is_none()) {
            return false;
        }
        let shape = self.leading_edge();
        let closure = self
            .frames
            .iter()
            .position(|f| f.pedal_rim == Some(u16::MAX));
        // Select a window at least 8 ms wide around the actual contact
        // sequence. Stay within the uniformly sampled attack for splashes.
        let attack = self.frames.partition_point(|f| f.tick <= 3072);
        if attack == 0 {
            return false;
        }
        let count = closure.map_or(attack, |i| (i * 2).max(192).min(attack));
        let samples: Vec<_> = self.frames[..count]
            .iter()
            .map(|frame| {
                [0, 1].map(|n| {
                    Layer {
                        hat: Some(n),
                        ..Default::default()
                    }
                    .displacement(shape, &frame.field)
                })
            })
            .collect();
        let peak = samples
            .iter()
            .flatten()
            .map(|v| v.abs())
            .fold(1e-8, f32::max);
        let ms = 1000. / voice::RATE;
        let span = self.frames[count - 1].tick as f32 * ms;
        ui.horizontal_wrapped(|ui|{
            ui.strong(format!("Rim motion  ·  {span:.0} ms")).on_hover_text("Relative displacement at the first point of contact. Gold dots mark where the plates have met. Drag the graph to inspect the motion.");
            ui.colored_label(trace_color(ui,AQUA),"Top");
            ui.colored_label(trace_color(ui,BLUE),"Bottom");
            if let Some(index)=closure {
                let last=&self.frames[index];
                ui.weak(format!("Full contact by {:.2} ms",last.tick as f32*ms));
            }
        });
        let (rect, _) = graph(ui, height);
        let response = ui.interact(
            rect,
            ui.scope_id().with("pedal-motion"),
            Sense::click_and_drag(),
        );
        let plot = rect.shrink(8.);
        let end = (samples.len() - 1).max(1) as f32;
        let x = |index: f32| plot.left() + plot.width() * index / end;
        if let Some(pt) = response.interact_pointer_pos() {
            self.cursor = (((pt.x - plot.left()) / plot.width()).clamp(0., 1.) * end)
                .min((samples.len() - 1) as f32);
            self.paused = true;
        }
        let p = ui.painter_at(rect);
        p.hline(plot.x_range(), plot.center().y, (1., plot_grid(ui)));
        for (n, ink) in [AQUA, BLUE].into_iter().enumerate() {
            let points = samples
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    pos2(
                        x(i as f32),
                        plot.center().y - s[n] * plot.height() * 0.47 / peak,
                    )
                })
                .collect();
            p.add(egui::Shape::line(points, (1.4, trace_color(ui, ink))));
        }
        if let Some(index) = closure {
            p.vline(x(index as f32), plot.y_range(), (1., trace_color(ui, GOLD)));
        }
        if self.cursor <= end {
            p.vline(
                x(self.cursor),
                plot.y_range(),
                (1., ui.visuals().text_color()),
            );
        }
        true
    }
    fn timeline(&mut self, ui: &mut Ui, focused: bool) {
        let end = self.frames.len().saturating_sub(1) as f32;
        let (rect, res) =
            ui.allocate_exact_size(vec2(ui.available_width(), 42.), Sense::click_and_drag());
        let p = ui.painter_at(rect);
        let x = |t: f32| rect.left() + rect.width() * t / end.max(1.);
        let y = rect.bottom() - 6.;
        p.hline(rect.x_range(), y, (2., plot_grid(ui)));
        if self.frames.is_empty() {
            p.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "Strike to capture motion",
                FontId::proportional(14.),
                ui.visuals().weak_text_color(),
            );
            return;
        }
        if let Some(pt) = res.interact_pointer_pos() {
            self.cursor = ((pt.x - rect.left()) / rect.width()).clamp(0., 1.) * end;
            self.paused = true;
        }
        let frame = &self.frames[self.cursor as usize];
        let label = if let Some(mask) = frame.pedal_rim {
            format!(
                "{:.2} ms  ·  {} / 16 rim contacts",
                frame.tick as f32 * 1000. / voice::RATE,
                mask.count_ones()
            )
        } else if frame.cross_stick {
            format!(
                "{:.2} ms  ·  Cross-stick  ·  vel {}",
                frame.tick as f32 * 1000. / voice::RATE,
                (frame.strike[2] * 127.).round()
            )
        } else {
            format!(
                "{:.2} ms  ·  {:.0}% radius  ·  vel {}",
                frame.tick as f32 * 1000. / voice::RATE,
                frame.strike[0] * 100.,
                (frame.strike[2] * 127.).round()
            )
        };
        p.text(
            rect.min,
            Align2::LEFT_TOP,
            label,
            FontId::monospace(12.),
            ui.visuals().text_color(),
        );
        if focused && rect.width() > 450. && frame.stick_pose.is_some() && frame.pedal_rim.is_none()
        {
            let contact = match (frame.id, frame.shoulder) {
                (SNARE, true) => "Tip + hoop",
                (_, true) => "Shoulder",
                _ => "Tip",
            };
            let direction = if frame.tip_speed >= 0. { "Down" } else { "Up" };
            p.text(
                rect.right_top(),
                Align2::RIGHT_TOP,
                format!("{contact}  ·  {direction} {:.2} m/s", frame.tip_speed.abs()),
                FontId::proportional(13.),
                trace_color(ui, GOLD),
            );
        }
        if !focused && rect.width() > 355. && self.frames.iter().any(|f| f.force > 0.) {
            let peak = self.frames.iter().map(|f| f.force).fold(0f32, f32::max);
            p.text(
                rect.right_top(),
                Align2::RIGHT_TOP,
                analysis::peak_force(peak),
                FontId::proportional(13.),
                trace_color(ui, GOLD),
            );
        }
        p.hline(rect.left()..=x(self.cursor), y, (2., trace_color(ui, AQUA)));
        p.circle_filled(
            pos2(x(self.cursor).clamp(rect.left() + 5., rect.right() - 5.), y),
            5.,
            trace_color(ui, AQUA),
        );
    }
    pub(super) fn advance_replay(&mut self, ui: &Ui) {
        if !self.paused
            && self.replay
            && let Some(frame) = self.frames.get(self.cursor as usize)
        {
            let end = self.frames.len().saturating_sub(1) as f32;
            let last = if frame.pressed { 16_384 } else { 3072 };
            if frame.tick >= last || self.cursor >= end {
                self.replay = false;
                self.cursor = end;
                ui.ctx().request_repaint();
                return;
            }
            let stride = if frame.tick < 3072 { 2. } else { 8. };
            self.cursor = (self.cursor
                + ui.input(|i| i.stable_dt.min(0.05)) * voice::RATE
                    / stride
                    / [100., 250., 40.][self.speed])
                .min(end);
            ui.ctx().request_repaint();
        }
    }
    fn move_pads(&self, ui: &mut Ui, p: &Painter, c: Pos2, r: f32, piece: &mut Piece) -> bool {
        let mut busy = false;
        let scale = vec2(r, r * Layer::default().tilt());
        for (i, gel) in piece
            .gels
            .iter_mut()
            .enumerate()
            .filter(|(_, g)| g.grams > 0.)
        {
            let uv = Vec2::from(gel.xy);
            let mut center = c + scale * uv;
            if let Some(frame) = self.frames.get(self.cursor as usize) {
                let j = (uv.length() * RINGS as f32).round() as usize;
                let k =
                    (uv.angle().rem_euclid(TAU) / TAU * SPOKES as f32).round() as usize % SPOKES;
                let d = Layer::default().displacement(&self.basis[j * SPOKES + k], &frame.field);
                center.y += r * 0.30 * (d * 0.32 * [1., 2., 0.5][self.gain]).tanh();
            }
            let rect = Rect::from_center_size(center, vec2((2. * r / piece.size).max(28.), 21.));
            let handle = ui
                .interact(
                    rect.expand(3.),
                    ui.scope_id().with(("drum-gel", i)),
                    Sense::drag(),
                )
                .on_hover_cursor(egui::CursorIcon::Grab)
                .on_hover_text(format!(
                    "Gel {} · {:.1} g · {:.0}% of radius · Drag to move",
                    i + 1,
                    gel.grams,
                    100. * uv.length()
                ));
            if handle.dragged() {
                let moved = uv + handle.drag_delta() / scale;
                gel.xy = (moved / (moved.length() / 0.96).max(1.)).into();
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            }
            busy |= handle.dragged() || handle.hovered();
            p.rect_filled(rect, 8., PAD_COLOR);
            p.rect_stroke(
                rect,
                8.,
                (
                    1.5,
                    if handle.hovered() {
                        Color32::WHITE
                    } else {
                        Color32::BLACK
                    },
                ),
                egui::StrokeKind::Outside,
            );
            p.text(
                center,
                Align2::CENTER_CENTER,
                i + 1,
                FontId::proportional(15.),
                Color32::BLACK,
            );
        }
        busy
    }
    fn mark_contacts(&self, p: &Painter, nodes: &[(Pos2, Color32)], mask: u16, accent: Color32) {
        let contacts = self
            .solved
            .as_ref()
            .filter(|s| !s.rim.is_empty())
            .map(|s| (s, s.contacts(self.tilt_deg)));
        for i in 0..SECTORS {
            if mask & (1 << i) == 0 {
                continue;
            }
            let pt = if let Some((s, sectors)) = &contacts {
                let rim = &s.rim[sectors.points[i]];
                grid::Sample::at(rim.radius, rim.angle).point(nodes)
            } else {
                nodes[RINGS * SPOKES + i * SPOKES / SECTORS].0
            };
            p.circle_filled(pt, 4., accent);
        }
    }

    fn mesh(&self, ui: &Ui, p: &Painter, c: Pos2, r: f32, layer: Layer) -> Vec<(Pos2, Color32)> {
        let fg = trace_color(ui, if layer.lower() { BLUE } else { AQUA });
        let accent = trace_color(ui, GOLD);
        let frame = self.frames.get(self.cursor as usize);
        let gain = [1., 2., 0.5][self.gain];
        let tilt = layer.tilt();
        let scale = if layer.plate.is_some() { 5.5 } else { 0.32 };
        let grid = &self.grids[usize::from(layer.lower())];
        let layer = layer.profile(self.solved.as_deref());
        let shapes = self.shapes();
        let mut nodes = Vec::with_capacity(shapes.len());
        for (j, shape) in shapes.iter().enumerate() {
            let d = frame.map_or(0., |f| layer.displacement(shape, &f.field));
            let uv = grid::uv(j);
            let displacement = (d * scale * gain).tanh();
            let relief = grid.relief.get(j).copied().unwrap_or(0.);
            let lift = layer.height(uv) + if layer.lower() { -relief } else { relief };
            // Amplify motion while keeping a closed pair on opposite
            // sides of its contact plane.
            let y = match layer.hat {
                Some(0) => (0.094 * displacement - lift).min(0.),
                Some(_) => (0.094 * displacement - lift).max(0.),
                None => 0.30 * displacement - lift,
            };
            let pt = c + vec2(uv.x, tilt * uv.y + y) * r;
            let ink = fg.lerp_to_gamma(accent, (displacement.abs() * 1.65).min(1.));
            nodes.push((pt, ink));
        }
        grid.paint(p, &nodes);
        if let Some(f) = frame
            && !layer.lower()
        {
            if let Some(mask) = f.pedal_rim {
                self.mark_contacts(p, &nodes, mask, accent);
            } else {
                draw_contact(p, f, &nodes, r, layer.tilt());
            }
        }
        nodes
    }
}

fn draw_contact(p: &Painter, f: &sound::Snapshot, nodes: &[(Pos2, Color32)], r: f32, tilt: f32) {
    if let Some(sweep) = f.sweep {
        draw_brush(p, sweep, nodes, r);
    }
    if f.brush {
        draw_brush(p, [f.strike[0], f.strike[1], f.patch], nodes, r);
        return;
    }
    if f.sweep.is_some() && f.stick_pose.is_none() {
        return;
    }
    let pt = grid::Sample::at(f.strike[0], f.strike[1]).point(nodes);
    if f.cross_stick {
        // Show the resting bead on the mesh and the shaft extending
        // past the actual rim contact. The pivot location is schematic.
        let bead = grid::Sample::at(0.62, f.strike[1] + std::f32::consts::PI).point(nodes);
        let butt = pt + (pt - bead) * 0.075;
        let neck = bead.lerp(butt, 0.20);
        p.line_segment([bead, butt], (9., Color32::from_black_alpha(170)));
        p.line_segment([bead, neck], (4., GOLD));
        p.line_segment([neck, butt], (7., GOLD));
        p.circle_filled(bead, 5., GOLD);
        p.circle_stroke(bead, 5., (1., Color32::BLACK));
        p.circle_stroke(pt, 9., (2., GOLD));
        return;
    }
    let width = f.patch * r;
    if let Some([gap, bend]) = f.stick_pose {
        // Draw a foreshortened shaft from the moving tip. Both the
        // head and gap are exaggerated for slow-motion inspection.
        let tip = pt
            - vec2(
                0.,
                (gap * if f.pressed { 0.004 } else { 0.016 }).min(0.40) * r,
            );
        let side = if pt.x > p.clip_rect().center().x {
            -1.
        } else {
            1.
        };
        let (handle, bead) = match (f.shoulder, f.id) {
            (true, SNARE) => {
                let rim = grid::Sample::at(1., f.strike[1]).point(nodes);
                p.circle_stroke(rim, 7., (2., GOLD));
                (rim + (rim - pt).normalized() * 0.16 * r + (tip - pt), tip)
            }
            (true, HAT) => {
                // The hat contacts the wood behind the bead.
                let bead = tip + vec2(-0.17 * side, -0.02) * r;
                p.line_segment([tip, bead], (4., GOLD));
                (tip + vec2(0.38 * side, -0.11) * r, bead)
            }
            _ => (tip + vec2(0.38 * side, -0.34) * r, tip),
        };
        let curve = (0.055 * bend).clamp(-0.14, 0.14) * r;
        let shaft: Vec<_> = (0..=12)
            .map(|i| {
                let t = i as f32 / 12.;
                tip.lerp(handle, t) - vec2(0., 4. * t * (1. - t) * curve)
            })
            .collect();
        p.add(egui::Shape::line(shaft, (5., GOLD)));
        p.circle_filled(bead, 5., GOLD);
        p.circle_stroke(bead, 5., (1., Color32::BLACK));
    }
    if width > 0. {
        let radii = vec2(width, width * tilt);
        let fill = if f.force > 0. { 0.8 } else { 0.16 };
        p.add(egui::Shape::ellipse_filled(
            pt,
            radii,
            GOLD.gamma_multiply(fill),
        ));
        p.add(egui::Shape::ellipse_stroke(pt, radii, (1.5, GOLD)));
    } else {
        p.circle_stroke(pt, 10., (1.5, GOLD));
    }
    p.circle_filled(pt, 3., Color32::BLACK);
    p.circle_filled(pt, 2., GOLD);
}

fn draw_brush(p: &Painter, [radius, angle, span]: [f32; 3], nodes: &[(Pos2, Color32)], r: f32) {
    let pt = grid::Sample::at(radius, angle).point(nodes);
    let width = span * r;
    let length = (width * 1.96).min(pt.y - p.clip_rect().top() - 7.).max(16.);
    let handle = pt - vec2(0., length);
    let base = handle + vec2(0., length * 0.30);
    let uv = Vec2::angled(angle) * radius;
    for wire in -16..=16 {
        let offset = wire as f32 / 16.;
        let point = uv + vec2(span * offset, 0.);
        if point.length_sq() > 1. {
            continue;
        }
        let ring = (point.length() * RINGS as f32).round() as usize;
        let spoke = (point.angle().rem_euclid(TAU) / TAU * SPOKES as f32).round() as usize % SPOKES;
        let mut tip = nodes[ring * SPOKES + spoke].0;
        tip.x = pt.x + offset * width;
        let start = base + vec2(offset * 4., 0.);
        p.line_segment([start, tip], (1., Color32::from_gray(204)));
        if wire % 8 == 0 {
            p.circle_filled(tip, 2.5, GOLD);
        }
    }
    p.line_segment([handle, base], (12., Color32::from_gray(40)));
    p.line_segment([handle, base], (8., GOLD));
}

// The plate bank interleaves upper and lower modes. Keep the fields
// separate in the display even at zero gap, where they can cancel.
#[derive(Clone, Copy, Default)]
struct Layer {
    plate: Option<Plate>,
    hat: Option<usize>,
    gap: f32,
}
impl Layer {
    fn profile(mut self, solution: Option<&Solution>) -> Self {
        if let (Some(s), Some(p)) = (solution, self.plate) {
            let mut plate = s.skin(self.lower()).profile;
            plate.tilt_deg = p.tilt_deg;
            // Custom undulations come from the same height field used
            // by the contact solver. Do not add the factory ripple.
            plate.seat = 0;
            if self.lower() {
                self.gap -= s.contacts(p.tilt_deg).seat_mm / s.top.sheet.radius_mm;
            }
            self.plate = Some(plate);
        }
        self
    }
    fn lower(self) -> bool {
        self.hat == Some(1)
    }
    fn tilt(self) -> f32 {
        if self.hat.is_some() { 0.24 } else { 0.45 }
    }
    fn height(self, uv: Vec2) -> f32 {
        let Some(plate) = self.plate else {
            return self.gap;
        };
        let radius = uv.length();
        let z = plate.elevation(radius) + self.gap;
        if !self.lower() {
            return z;
        }
        let tilt = plate.tilt_deg.to_radians().tan() * (1. - uv.x);
        let ripple = if plate.seat == 2 {
            0.009 * (1. - (8. * uv.angle()).cos()) * radius.powi(8)
        } else {
            0.
        };
        -z - tilt - ripple
    }
    fn displacement(self, shape: &Field, field: &Field) -> f32 {
        let stride = if self.hat.is_some() { 2 } else { 1 };
        (self.hat.unwrap_or(0)..PARTS)
            .step_by(stride)
            .map(|i| dot(shape[i], field[i]))
            .sum()
    }
}

fn cycle(ui: &mut Ui, title: &str, index: &mut usize, values: &[&str]) {
    if ui.button(format!("{title}  {}", values[*index])).clicked() {
        *index = (*index + 1) % values.len();
    }
}

impl Drums {
    fn surface_layers(&mut self, ui: &Ui, p: &Painter, c: Pos2, r: f32) -> Layer {
        let id = self.play.selected;
        let m = &mut self.motion;
        m.tilt_deg = self.kit.pieces[id].plate.tilt_deg;
        let pattern = if metal(self.kit.role(id)) {
            self.kit.pieces[id].holes
        } else {
            0
        };
        for (i, grid) in m
            .grids
            .iter_mut()
            .enumerate()
            .take(1 + usize::from(self.kit.role(id) == HAT))
        {
            grid.set(
                pattern,
                m.plate,
                m.solved.as_ref().map(|s| &s.skin(i == 1).sheet),
            );
        }
        let mut layer = Layer {
            plate: metal(self.kit.role(id)).then_some(self.kit.pieces[id].plate),
            ..Default::default()
        };
        if self.kit.role(id) == HAT {
            let gap = self.playing_kit().pieces[id].open;
            layer.gap = 0.30 * gap.sqrt();
            layer.hat = Some(1);
            self.motion.mesh(ui, p, c, r, layer);
            layer.hat = Some(0);
            p.text(
                p.clip_rect().right_top() + vec2(-9., 8.),
                Align2::RIGHT_TOP,
                format!("Pedal  {:.0}% open", gap * 100.),
                FontId::proportional(14.),
                ui.visuals().text_color(),
            );
        }
        layer
    }
    pub(super) fn closeup(&mut self, ui: &mut Ui, h: f32) {
        let id = self.play.selected;
        let start = ui.cursor().top();
        if self.motion.id != Some(id) {
            self.motion.capture(
                id,
                self.kit.pieces[id],
                &mut self.audio,
                &self.builder.plates,
            );
        }
        self.motion
            .controls(ui, self.kit.role(id), self.kit.label(id));
        if let Some(b) = self.kit.pieces[id].build {
            let frame = self
                .motion
                .frames
                .get(self.motion.cursor as usize)
                .map(|f| f.field);
            let left_h = (h - (ui.cursor().top() - start)).max(166.);
            self.focus_extra(ui, b, left_h, frame);
            return;
        }
        let height = (h - (ui.cursor().top() - start) - 47.).max(150.);
        let (area, res) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
        let p = ui.painter_at(area);
        self.motion.timeline(ui, true);
        p.rect_filled(area, 10., plot_bg(ui));
        let mics = self.motion.show_mics;
        let wires = self.kit.role(id) == SNARE && self.kit.pieces[id].wires > 0;
        let (vertical, offset) = match self.kit.role(id) {
            SNARE if wires => ([0.53, 0.41], [-0.085; 2]),
            KICK => ([0.51; 2], [0.13; 2]),
            HAT => ([0.55, 0.44], [0., 0.06]),
            _ => ([0.69, 0.52], [0., 0.06]),
        };
        let r = (area.width() * 0.45).min(height * vertical[mics as usize]);
        let c = area.center() + vec2(0., offset[mics as usize] * height);
        let layer = self.surface_layers(ui, &p, c, r);
        let nodes = self.motion.mesh(ui, &p, c, r, layer);
        let project = |point: Vec2| grid::Sample::at(point.length(), point.angle()).point(&nodes);
        let frame = self.motion.frames.get(self.motion.cursor as usize);
        let piece = self.playing_kit().pieces[id];
        let hardware = match self.kit.role(id) {
            SNARE if wires => wire_bed(ui, &p, c, r, piece, frame),
            KICK => beater(ui, &p, c, r, piece, frame),
            _ => false,
        };
        if hardware {
            self.inspect_hardware(ui, id);
        }
        if mics {
            self.draw_mics(ui, &p, c, r, layer);
        }
        if !self
            .motion
            .move_pads(ui, &p, c, r, &mut self.kit.pieces[id])
            && let Some(cursor) = res.hover_pos()
            && let Some(delta) = grid::pick((cursor.x - c.x) / r, cursor.y, |pt| project(pt).y)
        {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            let delta = self.contact(id, delta);
            let target = project(delta);
            p.circle_stroke(target, 6., (2., GOLD));
            let travel = res.drag_delta() / vec2(r, r * layer.tilt());
            self.sweep_at(ui, &res, id, delta, travel);
            let res = res
                .on_hover_text("Click to strike · Right-click to damp · Drag pads/mics to adjust");
            if (res.clicked() || res.secondary_clicked()) && !hardware {
                if res.secondary_clicked() {
                    self.trigger(Action::Choke(id));
                } else {
                    self.play.angle[id] = delta.angle();
                    self.play.radius[id] = delta.length().min(1.);
                    self.strike();
                }
            }
        }
    }
}

// The snare response is computed with four finite-difference lanes. Draw
// their actual deflections, separated vertically to expose wire movement.
fn wire_bed(
    ui: &mut Ui,
    p: &Painter,
    c: Pos2,
    r: f32,
    piece: Piece,
    frame: Option<&sound::Snapshot>,
) -> bool {
    let mid = c + vec2(0., r * 0.74);
    let rect = Rect::from_center_size(mid, vec2(r * 1.94, r * 0.41));
    let response = ui.interact(rect, ui.scope_id().with("snare-wires"), Sense::click());
    let wire_color = if piece.wires_engaged() {
        trace_color(ui, GOLD)
    } else {
        ui.visuals().weak_text_color()
    };
    let lanes = frame
        .filter(|_| piece.wires_engaged())
        .and_then(|f| f.wires)
        .unwrap_or_default();
    let count = piece.wires;
    let spacing = (0.18 + count as f32 * 0.004) * r;
    let scale = spacing / (piece.wire_width_mm() + piece.wire_gap);
    let width = 0.83 * r;
    for side in [-1., 1.] {
        let x = mid.x + width * side;
        p.rect_filled(
            Rect::from_center_size(pos2(x, mid.y), vec2(7., spacing + 9.)),
            2.,
            ui.visuals().weak_text_color(),
        );
    }
    for i in 0..count {
        // Interpolate only between lanes in the same group when split.
        let group = if piece.wire_gap > 0. {
            count.div_ceil(2)
        } else {
            count
        };
        let t = if group < count {
            (i / group * 2) as f32 + (i % group) as f32 / (group - 1).max(1) as f32
        } else {
            i as f32 * (lanes.len() - 1) as f32 / (count - 1).max(1) as f32
        };
        let mut lane = lanes[t.floor() as usize];
        for (z, b) in lane.iter_mut().zip(lanes[t.ceil() as usize]) {
            *z += t.fract() * (b - *z);
        }
        let y = mid.y + piece.wire_offset_mm((i as f32 + 0.5) / count as f32 - 0.5) * scale;
        let points = lane
            .iter()
            .enumerate()
            .map(|(j, z)| {
                pos2(
                    mid.x + width * (2. * j as f32 / (lane.len() - 1) as f32 - 1.),
                    y + 0.12 * r * (z * 1.6).tanh(),
                )
            })
            .collect();
        p.add(egui::Shape::line(
            points,
            (
                1.,
                wire_color.gamma_multiply(if response.hovered() { 1. } else { 0.74 }),
            ),
        ));
    }
    p.text(
        rect.center_bottom(),
        Align2::CENTER_TOP,
        format!(
            "{}  ·  {count} strands",
            if piece.wires_engaged() {
                "Snare wires"
            } else {
                "Wires released"
            }
        ),
        FontId::proportional(12.),
        ui.visuals().text_color(),
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Four modeled wire groups · Click to edit the snare response")
        .clicked()
}

// The attack is measured at the beater patch. After separation show the
// outgoing velocity until the beater reaches its illustrative rest angle.
fn beater(
    ui: &mut Ui,
    p: &Painter,
    c: Pos2,
    r: f32,
    piece: Piece,
    frame: Option<&sound::Snapshot>,
) -> bool {
    let point = frame.map_or(Vec2::ZERO, |f| Vec2::angled(f.strike[1]) * f.strike[0]);
    let target = c + vec2(point.x, point.y * 0.45) * r;
    let held = frame.is_some_and(|f| f.held && piece.buried);
    let lift = frame.map_or(1., |f| {
        if held || f.force > 0. {
            0.
        } else {
            (f.tip_speed.abs() * f.tick as f32 / (voice::RATE * 0.14)).min(1.)
        }
    });
    let radius = (r * piece.beater.patch_mm / (25.4 * piece.size)).clamp(7., r.max(80.) * 0.14);
    let ball = target + vec2(-0.1 * lift * r, -radius - 0.36 * r * lift);
    let top = ball + vec2(0.18 * r, -0.27 * r);
    let response = ui.interact(
        Rect::from_two_pos(ball, top).expand(radius),
        ui.scope_id().with("beater"),
        Sense::click(),
    );
    let edge = if response.hovered() || held {
        trace_color(ui, GOLD)
    } else {
        ui.visuals().text_color()
    };
    p.line_segment([ball, top], (5., Color32::from_gray(86)));
    p.line_segment([ball, top], (1.5, edge));
    p.circle_filled(ball, radius, Color32::from_gray(142));
    p.circle_stroke(ball, radius, (2., edge));
    p.text(
        p.clip_rect().right_top() + vec2(-10., 9.),
        Align2::RIGHT_TOP,
        if held {
            "Beater held"
        } else if piece.buried {
            "Bury on impact"
        } else {
            "Rebound"
        },
        FontId::proportional(14.),
        edge,
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Edit kick beater and pedal")
        .clicked()
}

pub fn capsule(p: &Painter, point: Pos2, back: Vec2, color: Color32) {
    let tip = point + back * 7.;
    let end = point + back * 27.;
    p.line_segment([point, end], (12., Color32::from_gray(20)));
    p.line_segment([tip, end], (8., Color32::from_gray(105)));
    p.line_segment([tip + back * 3., tip + back * 6.], (8., color));
    p.circle_filled(point, 7., Color32::from_gray(25));
    p.circle_filled(point, 5., color);
    p.circle_stroke(point, 3., (1., Color32::from_gray(40)));
}
impl Drums {
    fn draw_mics(&mut self, ui: &mut Ui, p: &Painter, c: Pos2, r: f32, layer: Layer) {
        let id = self.play.selected;
        let piece = &mut self.kit.pieces[id];
        let rect = p.clip_rect();
        for bottom in [false, true] {
            if bottom && piece.bottom == 0. {
                continue;
            }
            let mut mic = piece.mic(bottom);
            let dir = Vec2::angled(mic.azimuth.to_radians());
            let radius = mic.radial;
            let below = bottom || mic.inside.is_some();
            let sign = if below { 1. } else { -1. };
            let color = trace_color(ui, if bottom { GOLD } else { AQUA });
            let mic_layer = Layer {
                hat: layer.hat.map(|_| usize::from(bottom)),
                ..layer
            };
            let lift = mic_layer
                .profile(self.motion.solved.as_deref())
                .height(dir * radius)
                .abs()
                * r;
            let anchor =
                c + vec2(dir.x, dir.y * layer.tilt()) * (radius * r) + vec2(0., sign * lift);
            let edge = if below {
                rect.bottom() - 35.
            } else {
                rect.top() + 35.
            };
            let room = (anchor.y - edge).abs().max(20.);
            // For a kick reserve the first half below the batter for
            // the cavity and the rest for the external microphone.
            let (start, space, limit) = match (piece.role(id), bottom, mic.inside) {
                (KICK, true, _) => (room * 0.5, room * 0.5, 100.),
                (KICK, false, Some(_)) => (0., room * 0.5, mic.shell_cm()),
                _ => (0., room, 100.),
            };
            let offset = start + space * (mic.close / limit).sqrt();
            let pos = anchor + vec2(0., sign * offset);
            let aim = vec2(
                if dir.x >= 0. { 1. } else { -1. } * mic.angle.to_radians().sin(),
                sign * mic.angle.to_radians().cos(),
            );
            let end = pos + aim * 27.;
            p.line_segment([pos, anchor], (1., color.gamma_multiply(0.4)));
            p.line_segment(
                [
                    pos,
                    pos - aim * (offset / aim.y.abs().max(0.01)).min(1.3 * r),
                ],
                (1., color),
            );
            capsule(p, pos, aim, color);
            let handle = |key, pt| {
                ui.interact(
                    Rect::from_center_size(pt, vec2(22., 22.)),
                    ui.scope_id().with(("drum-mic", bottom, key)),
                    Sense::drag(),
                )
            };
            let height = handle(0, pos)
                .on_hover_cursor(egui::CursorIcon::ResizeVertical)
                .on_hover_text("Drag vertically to set distance");
            if let Some(pt) = height.interact_pointer_pos().filter(|_| height.dragged()) {
                let travel = ((pt.y - anchor.y) * sign - start) / space;
                let distance = travel.clamp(0., 1.).powi(2) * limit;
                let [near, far] = mic.mic_limits();
                mic.close = distance.clamp(near, far);
            }
            let tilt = handle(1, end)
                .on_hover_cursor(egui::CursorIcon::Grab)
                .on_hover_text("Drag the handle to aim the mic");
            if let Some(pt) = tilt.interact_pointer_pos().filter(|_| tilt.dragged()) {
                mic.angle = (pt.x - pos.x)
                    .abs()
                    .atan2((pt.y - pos.y) * sign)
                    .to_degrees()
                    .clamp(0., 90.);
            }
            p.circle_filled(end, 4., color);
            piece.position_mic(mic, bottom);
            let label = piece.mic_names(id)[usize::from(bottom)];
            p.text(
                if bottom {
                    rect.left_bottom() + vec2(10., -8.)
                } else {
                    rect.left_top() + vec2(10., 8.)
                },
                if bottom {
                    Align2::LEFT_BOTTOM
                } else {
                    Align2::LEFT_TOP
                },
                format!("{label}   {:.1} cm   {:.0}°", mic.close, mic.angle),
                FontId::proportional(13.),
                color,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn opposed_plate_motion_does_not_disappear_and_the_bell_is_clickable() {
        let plate = Plate::factory(HAT);
        let field = std::array::from_fn(|n| [if n.is_multiple_of(2) { 1. } else { -1. }, 0.]);
        let shape = [[1., 0.]; PARTS];
        for n in 0..2 {
            let layer = Layer {
                hat: Some(n),
                plate: Some(plate),
                gap: 0.,
            };
            let motion = layer.displacement(&shape, &field);
            assert_eq!(motion, if n == 0 { 24. } else { -24. });
        }
        let layer = Layer {
            hat: Some(0),
            plate: Some(plate),
            gap: 0.,
        };
        let displaced = |pt: Vec2| layer.tilt() * pt.y - layer.height(pt) + 0.12;
        let uv = grid::pick(0., 0.12 - plate.elevation(0.), displaced).unwrap();
        assert!(uv.length() < 0.001);
        assert!(grid::pick(0., 0.65, displaced).is_none());
    }
}
