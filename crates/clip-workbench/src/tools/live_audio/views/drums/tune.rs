use super::super::super::capture;
use super::*;
use crate::{BackgroundJobs, tools::Task};
use rustfft::{FftPlanner, num_complex::Complex32};
mod listen;

// Estimate the strongest narrow peak near the requested mode after the
// stick transient. Reject unrelated, clipped or broadband captures.
fn measure(data: &[f32], rate: u32, target: f32) -> Result<f32, String> {
    let n = (data.len() * 4).next_power_of_two();
    let mut spectrum = vec![Complex32::default(); n];
    let len = data.len() as f32;
    for (i, &v) in data.iter().enumerate() {
        spectrum[i].re = v * (std::f32::consts::PI * i as f32 / len).sin().powi(2);
    }
    FftPlanner::new().plan_fft_forward(n).process(&mut spectrum);
    let hz = rate as f32 / n as f32;
    let power = |i: usize| spectrum[i].norm_sqr();
    let range = (0.76 * target / hz).ceil() as usize..(1.27 * target / hz) as usize;
    let peak = range
        .clone()
        .max_by(|a, b| power(*a).total_cmp(&power(*b)))
        .ok_or("No peak")?;
    let total: f32 = spectrum[..n / 2].iter().map(|x| x.norm_sqr()).sum();
    if peak == range.start || peak + 1 == range.end || power(peak) < 0.007 * total || total < 0.001
    {
        return Err("No clear pitch near target. Mute the opposite head and tap again.".into());
    }
    let [a, b, c] = [peak - 1, peak, peak + 1].map(|i| power(i).max(1e-18).ln());
    Ok(hz * (peak as f32 + 0.5 * (a - c) / (a - 2. * b + c).min(-1e-9)))
}
fn opposite(lug: usize, count: usize) -> usize {
    let half = count / 2;
    if lug < half {
        lug + half
    } else {
        (lug + 1) % half
    }
}

#[derive(Default)]
pub struct Tuner {
    ports: Vec<String>,
    port: String,
    scan: Option<Task<Result<Vec<String>, String>>>,
    job: Option<listen::Session>,
    advance: bool,
    passed: usize,
    message: String,
    side: usize,
    lug: usize,
    layout: [usize; N],
    measurements: [[[Option<f32>; 12]; 3]; N],
    current: Option<(usize, usize, usize, f32)>,
}
impl Tuner {
    pub fn stop(&mut self) {
        self.scan = None;
        self.job = None;
    }
    fn circle(&mut self, ui: &mut Ui, id: usize, p: &Piece, target: f32) {
        let count = p.lugs;
        let r = ui.available_width().min(320.) * 0.5;
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), r * 2.), Sense::hover());
        let center = rect.center();
        let painter = ui.painter();
        let circ = std::f32::consts::TAU * (r * 0.78);
        let badge_w = (circ / count.max(4) as f32 * 0.86).clamp(32., 46.);
        let badge_h = if badge_w < 38. { 26. } else { 31. };
        let badge_font = (badge_w * 0.32).clamp(11.5, 14.5);
        painter.circle_filled(center, r * 0.77, plot_bg(ui));
        painter.circle_stroke(center, r * 0.76, (3., ui.visuals().weak_text_color()));
        for n in 0..count {
            let a = std::f32::consts::TAU * (n as f32 / count as f32 - 0.25);
            let pos = center + egui::Vec2::angled(a) * r * 0.78;
            let hit = ui.interact(
                Rect::from_center_size(pos, vec2(badge_w, badge_h)),
                ui.scope_id().with(("lug", n)),
                Sense::click(),
            );
            let hit = hit.on_hover_cursor(egui::CursorIcon::PointingHand);
            if hit.clicked() {
                self.lug = n;
            }
            let offset = p.offsets[self.side][n];
            let pitch = p.tap(self.side, n);
            let hit =
                hit.on_hover_text(format!("Lug {} · {pitch:.1} Hz · {offset:+} cents", n + 1));
            let sample = self.measurements[id][self.side][n];
            let color = match sample {
                Some(v) if (v - target).abs() < 2. => AQUA,
                Some(_) => GOLD,
                None => ui.visuals().text_color(),
            };
            let bg = if n == self.lug {
                ui.visuals().selection.bg_fill
            } else {
                ui.visuals().widgets.inactive.bg_fill
            };
            if offset != 0 {
                let direction = egui::Vec2::angled(a);
                let ink = if offset < 0 { BLUE } else { GOLD };
                let base = center + direction * r * 0.54;
                let length = 3. + 16. * (offset as f32 / 300.).abs();
                painter.line_segment(
                    [base, base - direction * length],
                    (5., trace_color(ui, ink)),
                );
            }
            painter.rect_filled(hit.rect, 6., bg);
            painter.text(
                pos,
                Align2::CENTER_CENTER,
                sample.map_or_else(
                    || {
                        if offset == 0 {
                            format!("#{}", n + 1)
                        } else {
                            format!("{offset:+}")
                        }
                    },
                    |v| format!("{v:.1}"),
                ),
                FontId::proportional(badge_font),
                if n == self.lug {
                    ui.visuals().selection.stroke.color
                } else {
                    trace_color(ui, color)
                },
            );
        }
        let label = |dy, text: String, size, color| {
            painter.text(
                center + vec2(0., dy),
                Align2::CENTER_CENTER,
                text,
                FontId::proportional(size),
                color,
            )
        };
        let selected = self.measurements[id][self.side][self.lug];
        let text = ui.visuals().text_color();
        let weak = ui.visuals().weak_text_color();
        label(-34., format!("Lug {}", self.lug + 1), 16., text);
        if let Some(hz) = selected {
            let d = hz - target;
            let ink = if d.abs() < 2. {
                AQUA
            } else if d < 0. {
                BLUE
            } else {
                GOLD
            };
            label(-6., format!("{hz:.1} Hz"), 25., text);
            let difference = if d.abs() < 0.05 {
                "On target".into()
            } else {
                format!("{d:+.1} Hz")
            };
            label(20., difference, 18., trace_color(ui, ink));
            label(44., format!("Target {target:.1}"), 14., weak);
        } else {
            label(0., format!("{target:.1} Hz"), 25., text);
            label(26., "Target".into(), 15., weak);
        }
    }
    fn balance(&mut self, ui: &mut Ui, p: &mut Piece, id: usize) -> bool {
        let side = self.side;
        let n = self.lug;
        ui.horizontal(|ui| {
            ui.label(format!("Lug {}   {:.1} Hz", n + 1, p.tap(side, n)));
            ui.spacing_mut().slider_width = (ui.available_width() - 125.).clamp(65., 310.);
            tension::Guide::new(p, id, side).lug(ui, p, side, n);
        });
        ui.horizontal_wrapped(|ui| {
            let play = ui.button("Hear tap").on_hover_text("Strike the assembled drum near this lug on the playing side").clicked();
            if ui.button("Reset lug").clicked() { p.offsets[side][n] = 0; }
            if ui.button("Even head").clicked() { p.offsets[side].fill(0); }
            let [a,b] = surface::imbalance(p, side, 1);
            let d = a.hypot(b);
            let hz = p.head_pitch(side) * ((1.+d).sqrt() - (1.-d).sqrt());
            ui.weak(format!("Split ≈ {hz:.1} Hz")).on_hover_text("Estimated separation of the first pair of dipole modes on this head alone. Uneven tension can produce audible beats.");
            play
        }).inner
    }
    fn ports(&mut self, ui: &mut Ui) {
        if let Some(result) = self.scan.as_ref().and_then(Task::poll) {
            self.scan = None;
            match result.map_err(|e| e.to_string()).and_then(|v| v) {
                Ok(p) => {
                    self.ports = p;
                    if self.ports.is_empty() {
                        self.message = "No PipeWire inputs".into();
                    }
                }
                Err(e) => self.message = e,
            }
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(self.scan.is_none(), egui::Button::new("Find inputs"))
                .clicked()
            {
                self.scan = Some(Task::start_unbounded(BackgroundJobs::global(), |_| {
                    capture::ports()
                }));
            }
            egui::ComboBox::from_id_salt("tap port")
                .width((ui.available_width() - 8.).max(145.))
                .truncate()
                .selected_text(super::super::port_caption(
                    &self.port,
                    "Choose microphone",
                    ui.available_width(),
                ))
                .show_ui(ui, |ui| {
                    for p in &self.ports {
                        ui.selectable_value(&mut self.port, p.clone(), p);
                    }
                })
                .response
                .on_hover_text(&self.port);
        });
    }
    fn choose_surface(&mut self, ui: &mut Ui, id: usize, p: &Piece) -> f32 {
        if self.layout[id] != p.lugs {
            self.measurements[id] = [[None; 12]; 3];
            self.layout[id] = p.lugs;
            self.job = None;
        }
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.side, 2, "Whole drum");
            if p.two_heads(id) {
                ui.selectable_value(&mut self.side, 0, "Batter");
                ui.selectable_value(&mut self.side, 1, "Resonant");
            } else {
                ui.selectable_value(&mut self.side, 0, "Head");
                if self.side == 1 {
                    self.side = 0;
                }
            }
        });
        let center = self.side == 2;
        self.lug = if center { 0 } else { self.lug % p.lugs };
        if center {
            p.pitch(id)
        } else {
            p.edge[self.side]
        }
    }
    pub fn show(&mut self, ui: &mut Ui, id: usize, p: &mut Piece, setup: &Setup) -> Option<f32> {
        let mut tap = None;
        if self.current.is_none() {
            self.port = setup.ports[0].clone();
        }
        let target = self.choose_surface(ui, id, p);
        if self.side == 2 {
            ui.label(match id {
                TIMP => "Strike about a third of the way in from the rim. Let the kettle ring.",
                _ if p.two_heads(id) => {
                    "Let both heads ring. Tap near the center and keep the room quiet."
                }
                _ => "Tap near the center and let the head ring.",
            });
            ui.heading(format!("Target  {target:.1} Hz"));
        } else {
            self.circle(ui, id, p, target);
            if self.balance(ui, p, id) {
                tap = Some(std::f32::consts::TAU * (self.lug as f32 / p.lugs as f32 - 0.25));
            }
            ui.separator();
            ui.weak("For live measurements, mute any opposite head and tap an inch from the rim. Readings appear in Hz.");
        }
        let key = (id, self.side, self.lug, target);
        if self.current != Some(key) {
            self.current = Some(key);
            self.passed = 0;
            self.job = None;
            self.message.clear();
        }
        let port = self.port.clone();
        self.ports(ui);
        if port != self.port || self.job.as_ref().is_some_and(|j| j.rate != setup.rate) {
            self.passed = 0;
            self.message.clear();
            self.job = None;
        }
        self.listen_controls(ui, id, p, setup.rate, target);
        if self.scan.is_some() || self.job.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(40));
        }
        if self.message.is_empty() {
            self.reading(ui, p, (id, self.side, self.lug, target));
        } else {
            ui.colored_label(ui.visuals().warn_fg_color, &self.message);
        }
        tap
    }
    fn listen_controls(&mut self, ui: &mut Ui, id: usize, p: &Piece, rate: u32, target: f32) {
        self.poll_reading(ui, id, p.lugs, target);
        ui.horizontal_wrapped(|ui| {
            if self.job.is_some() {
                if ui.button("Stop mic").clicked() {
                    self.job = None;
                }
                ui.colored_label(
                    trace_color(ui, AQUA),
                    if self.side == 2 {
                        "Listening · tap the head".into()
                    } else {
                        format!("Listening · tap lug {}", self.lug + 1)
                    },
                );
            } else {
                ui.add_enabled_ui(!self.port.is_empty(), |ui| {
                    for (label, continuous) in [("Listen once", false), ("Keep listening", true)] {
                        if ui.button(label).clicked() {
                            self.message.clear();
                            self.passed = 0;
                            self.job = Some(listen::Session::start(
                                self.port.clone(),
                                rate,
                                target,
                                continuous,
                                self.side == 2 && tom(id) && p.two_heads(id),
                            ));
                        }
                    }
                });
            }
            if ui.button("Clear readings").clicked() {
                self.job = None;
                self.message.clear();
                self.passed = 0;
                self.measurements[id][self.side] = [None; 12];
            }
        });
        if self.side != 2 {
            self.lug_sequence(ui, p.lugs);
        }
    }

    fn poll_reading(&mut self, ui: &Ui, id: usize, lugs: usize, target: f32) {
        if let Some(session) = &self.job {
            let (reading, finished) = session.poll();
            let advance = self.advance && self.side != 2 && session.continuous;
            if finished {
                self.job = None;
            }
            if let Some(value) = reading {
                self.accept(value, id, lugs, target, advance);
                ui.ctx().request_repaint();
            }
        }
    }

    fn lug_sequence(&mut self, ui: &mut Ui, count: usize) {
        ui.horizontal_wrapped(|ui| {
            if ui.button("Next opposite").clicked() {
                self.lug = opposite(self.lug, count);
            }
            let advance = ui.checkbox(&mut self.advance, "Advance on target");
            if advance.on_hover_text("Keep listening moves to the opposite lug after a tap within 2 Hz. Stops after a full pass.").changed() {
                self.passed = 0;
            }
            if self.passed == count {
                ui.colored_label(trace_color(ui, AQUA), "All lugs within 2 Hz");
            } else if self.advance && self.job.as_ref().is_some_and(|s| s.continuous) {
                ui.weak(format!("{} / {count}", self.passed));
            }
        });
    }

    fn accept(
        &mut self,
        reading: Result<f32, String>,
        id: usize,
        count: usize,
        target: f32,
        advance: bool,
    ) {
        let hz = match reading {
            Ok(hz) => hz,
            Err(message) => {
                self.message = message;
                return;
            }
        };
        self.message.clear();
        self.measurements[id][self.side][self.lug] = Some(hz);
        if !advance || (hz - target).abs() >= 2. {
            return;
        }
        self.passed += 1;
        if self.passed == count {
            self.job = None;
        } else {
            self.lug = opposite(self.lug, count);
            self.current = Some((id, self.side, self.lug, target));
        }
    }
    fn reading(&mut self, ui: &mut Ui, p: &mut Piece, key: (usize, usize, usize, f32)) {
        let (id, side, lug, target) = key;
        let center = key.1 == 2;
        if let Some(v) = self.measurements[id][key.1][key.2] {
            let delta = v - target;
            let hint = if delta.abs() < 2. {
                "On target"
            } else if delta < 0. {
                "Tighten slightly"
            } else {
                "Loosen slightly"
            };
            if center {
                let delta = if delta.abs() < 0.05 { 0. } else { delta };
                ui.heading(format!("{v:.1} Hz   {delta:+.1} Hz"));
            }
            ui.label(hint);
            if !center {
                let cents = (1200. * (v / target).log2()).round();
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(cents.abs() <= 300., egui::Button::new("Match this lug"))
                        .on_disabled_hover_text("Reading more than 300 cents from target")
                        .clicked()
                    {
                        p.offsets[side][lug] = cents as i16;
                    }
                    if ui.button("Use as head target").clicked() {
                        p.edge[side] = v.clamp(35., 600.);
                    }
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_pass_requires_a_clear_in_tune_tap_at_every_lug() {
        for count in [4, 6, 8, 10, 12] {
            for first in 0..count {
                let mut tuner = Tuner {
                    lug: first,
                    ..Tuner::default()
                };
                for completed in 0..count {
                    let n = tuner.lug;
                    assert_eq!(tuner.measurements[0][0][n], None);
                    tuner.accept(Ok(210.), 0, count, 220., true);
                    tuner.accept(Err("Clipped".into()), 0, count, 220., true);
                    assert_eq!((tuner.lug, tuner.passed), (n, completed));
                    assert_eq!(tuner.measurements[0][0][n], Some(210.));
                    tuner.accept(Ok(221.), 0, count, 220., true);
                    assert_eq!(tuner.passed, completed + 1);
                    assert!(tuner.message.is_empty());
                    if tuner.passed < count {
                        assert_eq!(tuner.current, Some((0, 0, opposite(n, count), 220.)));
                    }
                }
                assert_eq!(opposite(tuner.lug, count), first);
            }
        }
    }

    #[test]
    fn gated_peak_distinguishes_lug_from_louder_overtone() {
        let data: Vec<_> = (0..12000)
            .map(|i| {
                let t = i as f32 / 48000.;
                (-10. * t).exp()
                    * ((t * 221.4 * std::f32::consts::TAU).sin()
                        + 1.2 * (t * 423. * std::f32::consts::TAU).sin())
            })
            .collect();
        assert!((measure(&data, 48000, 220.).unwrap() - 221.4).abs() < 0.3);
        assert!(measure(&data, 48000, 130.).is_err());
        assert!(measure(&vec![0.; 12000], 48000, 220.).is_err());
    }
}
