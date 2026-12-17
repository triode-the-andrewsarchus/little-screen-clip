use super::super::super::capture;
use super::*;
use crate::{BackgroundJobs, tools::Task};
use rustfft::{FftPlanner, num_complex::Complex32};
use std::sync::atomic::AtomicBool;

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
fn listen(port: String, rate: u32, target: f32, cancel: &AtomicBool) -> Result<f32, String> {
    let mut data = Vec::new();
    let mut elapsed = 0;
    let mut floor = 0_f32;
    let mut start = None;
    let count = rate as usize;
    capture::run(&port, None, rate, cancel, |[v, _]| {
        elapsed += 1;
        if elapsed < count / 4 {
            floor = floor.max(v.abs());
        } else if start.is_none() && v.abs() > (floor * 2.2).max(0.015) {
            start = Some(elapsed);
        }
        if start.is_some_and(|s| elapsed >= s + count / 80) {
            data.push(v);
        }
        elapsed < 8 * count && data.len() < count / 4
    })?;
    if data.len() < count / 4 {
        return Err("No tap detected. Check the input and try again.".into());
    }
    if data.iter().filter(|v| v.abs() > 0.996).count() > 4 {
        return Err("Input clipped. Lower the mic gain.".into());
    }
    measure(&data, rate, target)
}
#[derive(Default)]
pub struct Tuner {
    ports: Vec<String>,
    port: String,
    scan: Option<Task<Result<Vec<String>, String>>>,
    job: Option<Task<Result<f32, String>>>,
    message: String,
    side: usize,
    lug: usize,
    measurements: [[[Option<f32>; 12]; 3]; N],
    current: Option<(usize, usize, usize, f32)>,
}
impl Tuner {
    pub fn stop(&mut self) {
        self.scan = None;
        self.job = None;
    }
    fn circle(&mut self, ui: &mut Ui, id: usize, count: usize, target: f32) {
        let r = ui.available_width().min(335.) * 0.5;
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), r * 2.), Sense::hover());
        let center = rect.center();
        let painter = ui.painter();
        painter.circle_filled(center, r * 0.77, plot_bg(ui));
        painter.circle_stroke(center, r * 0.76, (3., ui.visuals().weak_text_color()));
        for n in 0..count {
            let a = std::f32::consts::TAU * (n as f32 / count as f32 - 0.25);
            let pos = center + egui::Vec2::angled(a) * r * 0.78;
            let hit = ui.interact(
                Rect::from_center_size(pos, vec2(47., 34.)),
                ui.scope_id().with(("lug", n)),
                Sense::click(),
            );
            if hit.clicked() {
                self.lug = n;
            }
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
            painter.rect_filled(hit.rect, 7., bg);
            painter.text(
                pos,
                Align2::CENTER_CENTER,
                sample.map_or_else(|| format!("#{}", n + 1), |v| format!("{v:.0}")),
                FontId::proportional(15.),
                if n == self.lug {
                    ui.visuals().selection.stroke.color
                } else {
                    trace_color(ui, color)
                },
            );
        }
        painter.text(
            center - vec2(0., 12.),
            Align2::CENTER_CENTER,
            format!("{target:.1} Hz"),
            FontId::proportional(24.),
            ui.visuals().text_color(),
        );
        painter.text(
            center + vec2(0., 16.),
            Align2::CENTER_CENTER,
            format!("Target · lug {}", self.lug + 1),
            FontId::proportional(15.),
            ui.visuals().weak_text_color(),
        );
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
    pub fn show(&mut self, ui: &mut Ui, id: usize, p: &mut Piece, setup: &Setup) {
        if self.current.is_none() {
            self.port = setup.ports[0].clone();
        }
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.side, 2, "Whole drum");
            if p.two_heads(id) {
                ui.selectable_value(&mut self.side, 0, "Batter");
                ui.selectable_value(&mut self.side, 1, "Resonant");
            } else {
                self.side = 2;
            }
        });
        let center = self.side == 2;
        self.lug = if center { 0 } else { self.lug % p.lugs };
        let target = if center {
            p.pitch(id)
        } else {
            p.edge[self.side]
        };
        if center {
            ui.label(match id {
                TIMP => "Strike about a third of the way in from the rim. Let the kettle ring.",
                _ if p.two_heads(id) => {
                    "Let both heads ring. Tap near the center and keep the room quiet."
                }
                _ => "Tap near the center and let the head ring.",
            });
            ui.heading(format!("Target  {target:.1} Hz"));
        } else {
            ui.label("Mute the opposite head. Tap about an inch from the rim at the marked lug. Work in opposite pairs.");
            self.circle(ui, id, p.lugs, target);
        }
        let key = (id, self.side, self.lug, target);
        if self.current != Some(key) {
            self.current = Some(key);
            self.job = None;
            self.message.clear();
        }
        let port = self.port.clone();
        self.ports(ui);
        if port != self.port {
            self.job = None;
        }
        self.listen_controls(ui, id, p, setup.rate, target);
        if self.scan.is_some() || self.job.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(40));
        }
        if !self.message.is_empty() {
            ui.colored_label(ui.visuals().warn_fg_color, &self.message);
        }
        self.reading(ui, p, key);
    }
    fn listen_controls(&mut self, ui: &mut Ui, id: usize, p: &Piece, rate: u32, target: f32) {
        let center = self.side == 2;
        if let Some(v) = self.job.as_ref().and_then(Task::poll) {
            self.job = None;
            match v.map_err(|e| e.to_string()).and_then(|v| v) {
                Ok(hz) => self.measurements[id][self.side][self.lug] = Some(hz),
                Err(e) => self.message = e,
            }
        }
        ui.horizontal_wrapped(|ui| {
            if self.job.is_some() {
                if ui.button("Cancel").clicked() {
                    self.job = None;
                }
                ui.label("Tap once…");
            } else if ui
                .add_enabled(!self.port.is_empty(), egui::Button::new("Listen for tap"))
                .clicked()
            {
                let port = self.port.clone();
                self.message.clear();
                self.job = Some(Task::start(
                    BackgroundJobs::global(),
                    Duration::from_secs(12),
                    move |cancel| listen(port, rate, target, cancel),
                ));
            }
            if !center && ui.button("Next opposite").clicked() {
                self.lug = if self.lug < p.lugs / 2 {
                    self.lug + p.lugs / 2
                } else {
                    (self.lug + 1) % (p.lugs / 2)
                };
            }
            if ui.button("Clear readings").clicked() {
                self.job = None;
                self.measurements[id][self.side] = [None; 12];
            }
        });
    }
    fn reading(&mut self, ui: &mut Ui, p: &mut Piece, key: (usize, usize, usize, f32)) {
        let (id, _, _, target) = key;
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
            ui.heading(format!("{v:.1} Hz   {delta:+.1} Hz"));
            ui.label(hint);
            if !center && ui.button("Use measured pitch as head target").clicked() {
                p.edge[self.side] = v.clamp(35., 600.);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
