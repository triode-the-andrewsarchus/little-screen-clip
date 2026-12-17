//! Slow replay of modal displacements captured on the audio clock.
//! Reconstructing them here keeps geometry and painting off the mixer thread.
use super::*;
use egui::{Painter, Pos2, Vec2};
use std::f32::consts::TAU;
use surface::{Field, PARTS, dot};

const RINGS: usize = 22;
const SPOKES: usize = 64;

#[derive(Default)]
pub struct Motion {
    basis: Vec<Field>,
    frames: Vec<sound::Snapshot>,
    id: Option<usize>,
    cursor: f32,
    paused: bool,
    speed: usize,
    gain: usize,
    pub focused: bool,
    pub show_mics: bool,
}
impl Motion {
    pub fn clear(&mut self) {
        self.frames.clear();
        self.cursor = 0.;
        self.paused = false;
    }
    fn capture(&mut self, id: usize, audio: &mut Audio) {
        if self.id != Some(id) {
            self.clear();
            self.id = Some(id);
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
        let Some(rx) = &mut audio.motion else { return };
        while let Ok(f) = rx.pop() {
            if f.id != id {
                continue;
            }
            if self
                .frames
                .last()
                .is_some_and(|last| last.serial != f.serial || f.tick <= last.tick)
            {
                self.clear();
            }
            self.frames.push(f);
        }
    }
    fn controls(&mut self, ui: &mut Ui, id: usize) {
        ui.horizontal_wrapped(|ui| {
            ui.strong(NAMES[id]);
            ui.weak(if metal(id) {
                "Plate motion"
            } else {
                "Head motion"
            });
            if ui
                .selectable_label(
                    self.focused,
                    if self.focused { "Show kit" } else { "Focus" },
                )
                .clicked()
            {
                self.focused = !self.focused;
            }
            ui.toggle_value(&mut self.show_mics, "Mics");
        });
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(!self.frames.is_empty(), |ui| {
                let end = self.frames.len().saturating_sub(1) as f32;
                let label = if self.cursor >= end {
                    "Replay"
                } else if self.paused {
                    "Resume"
                } else {
                    "Pause"
                };
                if ui.button(label).clicked() {
                    if self.cursor >= end {
                        self.cursor = 0.;
                        self.paused = false;
                    } else {
                        self.paused = !self.paused;
                    }
                }
            });
            cycle(ui, "Speed", &mut self.speed, &["1/100", "1/250", "1/40"]);
            cycle(ui, "Motion", &mut self.gain, &["1×", "2×", "½×"]);
        });
    }
    fn timeline(&mut self, ui: &mut Ui, id: usize) {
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
        let label = format!(
            "{:.2} ms  ·  {:.0}% radius  ·  vel {}",
            frame.tick as f32 * 1000. / voice::RATE,
            frame.strike[0] * 100.,
            (frame.strike[2] * 127.).round()
        );
        p.text(
            rect.min,
            Align2::LEFT_TOP,
            label,
            FontId::monospace(12.),
            ui.visuals().text_color(),
        );
        if !metal(id) && rect.width() > 355. {
            let peak = self.frames.iter().map(|f| f.force).fold(0f32, f32::max);
            p.text(
                rect.right_top(),
                Align2::RIGHT_TOP,
                format!("≈ {peak:.0} N peak"),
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
        if !self.paused && self.cursor < end {
            self.cursor = (self.cursor
                + ui.input(|i| i.stable_dt.min(0.05)) * voice::RATE * 0.5
                    / [100., 250., 40.][self.speed])
                .min(end);
            ui.ctx().request_repaint();
        }
    }
    fn mesh(
        &self,
        p: &Painter,
        c: Pos2,
        r: f32,
        plate: Option<Plate>,
        fg: Color32,
        accent: Color32,
    ) {
        let frame = self.frames.get(self.cursor as usize);
        let gain = [1., 2., 0.5][self.gain];
        let tilt = 0.45;
        let scale = if plate.is_some() { 5.5 } else { 0.32 };
        let mut nodes = Vec::with_capacity(self.basis.len());
        for (j, shape) in self.basis.iter().enumerate() {
            let d = frame.map_or(0., |f| {
                shape
                    .iter()
                    .zip(&f.field)
                    .map(|(&a, &b)| dot(a, b))
                    .sum::<f32>()
            });
            let a = TAU * (j % SPOKES) as f32 / SPOKES as f32;
            let uv = Vec2::angled(a) * ((j / SPOKES) as f32 / RINGS as f32);
            let displacement = (d * scale * gain).tanh();
            let elevation = plate.map_or(0., |g| g.elevation(uv.length()));
            let pt = c + vec2(uv.x, tilt * uv.y + 0.30 * displacement - elevation) * r;
            let ink = fg.lerp_to_gamma(accent, (displacement.abs() * 1.65).min(1.));
            nodes.push((pt, ink));
        }
        for j in 0..RINGS * SPOKES {
            let (a, color) = nodes[j];
            let next = (j / SPOKES) * SPOKES + (j + 1) % SPOKES;
            p.line_segment([a, nodes[j + SPOKES].0], (1., color.gamma_multiply(0.7)));
            let (b, color) = nodes[j + SPOKES];
            p.line_segment(
                [b, nodes[next + SPOKES].0],
                (if j / SPOKES == RINGS - 1 { 2. } else { 1. }, color),
            );
        }
        if let Some(f) = frame {
            let j = (f.strike[0] * RINGS as f32).round() as usize;
            let k = (f.strike[1].rem_euclid(TAU) / TAU * SPOKES as f32).round() as usize % SPOKES;
            let pt = nodes[j.min(RINGS) * SPOKES + k].0;
            p.circle_filled(pt, 6., Color32::BLACK);
            p.circle_filled(pt, 4., GOLD);
            p.circle_stroke(pt, 10., (1.5, GOLD));
        }
    }
}

fn cycle(ui: &mut Ui, title: &str, index: &mut usize, values: &[&str]) {
    if ui.button(format!("{title}  {}", values[*index])).clicked() {
        *index = (*index + 1) % values.len();
    }
}

impl Drums {
    pub fn surfaces(&mut self, ui: &mut Ui, h: f32) {
        self.motion.capture(self.play.selected, &mut self.audio);
        if self.motion.focused {
            self.closeup(ui, h);
        } else if ui.available_width() > 825. {
            ui.columns(2, |cols| {
                self.stage(&mut cols[0], h);
                self.closeup(&mut cols[1], h);
            });
        } else {
            self.stage(ui, h * 0.7);
            self.closeup(ui, (h * 0.6).max(330.));
        }
    }
    fn closeup(&mut self, ui: &mut Ui, h: f32) {
        let id = self.play.selected;
        let start = ui.cursor().top();
        self.motion.controls(ui, id);
        let height = (h - (ui.cursor().top() - start) - 47.).max(150.);
        let (area, res) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
        let p = ui.painter_at(area);
        p.rect_filled(area, 10., plot_bg(ui));
        let mics = self.motion.show_mics;
        let r = (area.width() * 0.45).min(height * if mics { 0.52 } else { 0.69 });
        let c = area.center() + vec2(0., if mics { 0.06 * height } else { 0. });
        self.motion.mesh(
            &p,
            c,
            r,
            metal(id).then_some(self.kit.pieces[id].plate),
            trace_color(ui, AQUA),
            trace_color(ui, GOLD),
        );
        if mics {
            self.draw_mics(ui, &p, c, r);
        }
        if let Some(cursor) = res.hover_pos() {
            let delta = (cursor - c) / vec2(r, 0.45 * r);
            if delta.length() <= 1. {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
                p.circle_stroke(cursor, 6., (2., GOLD));
                if res.clicked() {
                    self.play.angle = delta.angle();
                    self.play.radius = delta.length();
                    self.strike();
                }
            }
        }
        self.motion.timeline(ui, id);
    }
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
    fn draw_mics(&mut self, ui: &mut Ui, p: &Painter, c: Pos2, r: f32) {
        let id = self.play.selected;
        let piece = &mut self.kit.pieces[id];
        let dir = Vec2::angled(piece.azimuth.to_radians());
        let rect = p.clip_rect();
        for bottom in [false, true] {
            if bottom && piece.bottom == 0. {
                continue;
            }
            let (radius, distance, angle) = if bottom {
                (
                    piece.under.radial,
                    &mut piece.under.distance,
                    &mut piece.under.angle,
                )
            } else {
                (piece.radial, &mut piece.close, &mut piece.angle)
            };
            let sign = if bottom { 1. } else { -1. };
            let color = trace_color(ui, if bottom { GOLD } else { AQUA });
            let anchor = c + vec2(dir.x, dir.y * 0.45) * (radius * r);
            let edge = if bottom {
                rect.bottom() - 35.
            } else {
                rect.top() + 35.
            };
            let space = (anchor.y - edge).abs().max(20.);
            let offset = space * (*distance / 100.).sqrt();
            let pos = anchor + vec2(0., sign * offset);
            let aim = vec2(
                if dir.x >= 0. { 1. } else { -1. } * angle.to_radians().sin(),
                sign * angle.to_radians().cos(),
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
                *distance =
                    (((pt.y - anchor.y) * sign / space).clamp(0., 1.).powi(2) * 100.).max(2.);
            }
            let tilt = handle(1, end)
                .on_hover_cursor(egui::CursorIcon::Grab)
                .on_hover_text("Drag the handle to aim the mic");
            if let Some(pt) = tilt.interact_pointer_pos().filter(|_| tilt.dragged()) {
                *angle = (pt.x - pos.x)
                    .abs()
                    .atan2((pt.y - pos.y) * sign)
                    .to_degrees()
                    .clamp(0., 90.);
            }
            p.circle_filled(end, 4., color);
            let label = if bottom { "Under" } else { "Top" };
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
                format!("{label}   {distance:.0} cm   {angle:.0}°"),
                FontId::proportional(13.),
                color,
            );
        }
    }
}
