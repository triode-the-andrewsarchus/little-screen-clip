//! A single strike, recorded before spill, strip EQ and faders. The audio
//! callback only queues scalar samples. Plotting and FFTs run here.
use super::super::spectrum;
use super::*;
use little_clip_core::engineering::analysis::SpectrumWindow;
use sound::{HIT_SAMPLES, Reading};
use voice::RATE;

#[derive(Default, Clone)]
struct Hit {
    id: usize,
    serial: u32,
    wave: Vec<f32>,
    contact: Vec<f32>,
    bins: Vec<f32>,
    peak: Option<(f32, f32)>,
}

impl Hit {
    fn measure(&mut self, plan: &mut meter::Plan) {
        let samples = self.wave.iter().map(|&v| [v; 2]).collect();
        let bins = plan.measure(&samples, 1);
        self.peak = spectrum::strongest_peak(&bins, RATE / HIT_SAMPLES as f32);
        self.bins = spectrum_row(&bins, RATE as u32);
    }
    fn summary(&self) -> String {
        let Some((hz, level)) = self.peak else {
            return "No audible peak".into();
        };
        format!("{hz:.1} Hz  ·  {level:.1} dBFS")
    }
}

#[derive(Default)]
pub(super) struct Comparison {
    current: Option<Hit>,
    pinned: Option<Hit>,
    pending: Hit,
    plan: Option<meter::Plan>,
}

impl Comparison {
    pub(super) fn collect(&mut self, id: usize, audio: &mut Audio) {
        if self.current.as_ref().is_some_and(|hit| hit.id != id) {
            self.current = None;
        }
        let Some(q) = &mut audio.trace else { return };
        while let Ok(r) = q.pop() {
            if r.id == id {
                self.ingest(r);
            }
        }
    }

    fn ingest(&mut self, r: Reading) {
        let h = &mut self.pending;
        if r.tick == 1 {
            h.id = r.id;
            h.serial = r.serial;
            h.wave.clear();
            h.contact.clear();
        }
        // A changed selection, dropped packet or retrigger must never
        // splice the end of one event onto the start of another.
        if h.id != r.id || h.serial != r.serial || h.wave.len() + 1 != r.tick as usize {
            return;
        }
        h.wave.push(r.sample);
        if h.contact.len() < 480 {
            h.contact.push(r.force.max(0.));
        }
        if h.wave.len() == HIT_SAMPLES {
            let fft = self.plan.get_or_insert_with(|| {
                meter::Plan::new(meter::Transform {
                    size: HIT_SAMPLES,
                    window: SpectrumWindow::Hann,
                })
            });
            h.measure(fft);
            self.current = Some(std::mem::take(h));
        }
    }
    fn toolbar(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(self.current.is_some(), egui::Button::new("Pin hit"))
                .on_hover_text("Keep this strike in gold while adjusting the kit")
                .clicked()
            {
                self.pinned.clone_from(&self.current);
            }
            if let Some(hit) = &self.pinned {
                ui.colored_label(
                    trace_color(ui, GOLD),
                    format!("{}  ·  {}", NAMES[hit.id], hit.summary()),
                );
                if ui.button("Unpin").clicked() {
                    self.pinned = None;
                }
            }
        });
    }
    fn traces(&self) -> impl Iterator<Item = (&Hit, Color32)> {
        self.pinned
            .iter()
            .map(|h| (h, GOLD))
            .chain(self.current.iter().map(|h| (h, AQUA)))
    }
    fn timeline(&self, ui: &mut Ui, h: f32, force: bool, tick: usize) {
        let samples: fn(&Hit) -> &[f32] = if force { |h| &h.contact } else { |h| &h.wave };
        let max = self
            .traces()
            .flat_map(|(hit, _)| samples(hit))
            .map(|x| x.abs())
            .fold(1e-6, f32::max);
        ui.horizontal_wrapped(|ui| {
            ui.strong(if force {
                "Contact  ·  10 ms"
            } else {
                "Direct mics  ·  171 ms"
            });
            if let Some(hit) = &self.current {
                let peak = samples(hit).iter().map(|v| v.abs()).fold(0., f32::max);
                let text = if force {
                    format!("≈ {peak:.0} N peak")
                } else {
                    format!("{:.1} dBFS peak", db(peak))
                };
                ui.colored_label(trace_color(ui, AQUA), text);
            }
        });
        let (rect, _) = graph(ui, h);
        let p = ui.painter_at(rect);
        let plot = rect.shrink(8.);
        let n = if force { 480 } else { HIT_SAMPLES };
        let x = |i: usize| plot.left() + plot.width() * i as f32 / (n - 1) as f32;
        let base = if force {
            plot.bottom()
        } else {
            plot.center().y
        };
        let scale = plot.height() / max * if force { 1. } else { 0.5 };
        p.hline(plot.x_range(), base, (1., plot_grid(ui)));
        for (hit, ink) in self.traces() {
            let points = samples(hit)
                .iter()
                .enumerate()
                .map(|(i, v)| pos2(x(i), base - scale * v))
                .collect();
            p.add(egui::Shape::line(points, (1.3, trace_color(ui, ink))));
        }
        if tick > 0 && tick <= n {
            p.vline(x(tick - 1), plot.y_range(), (1., ui.visuals().text_color()));
        }
    }
    fn spectrum(&mut self, ui: &mut Ui, h: f32) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Strongest partial");
            if let Some(hit) = &self.current {
                ui.colored_label(trace_color(ui, AQUA), hit.summary());
            } else {
                ui.weak("Strike the surface or press Space");
            }
            ui.separator();
            ui.weak("Close + under  ·  before bleed and EQ");
            self.toolbar(ui);
        });
        let (r, res) = graph(ui, h);
        let p = ui.painter_at(r);
        let area = r.shrink2(vec2(38., 17.));
        let y = |v: f32| egui::remap_clamp(v, -96.0..=0., area.bottom()..=area.top());
        let label = |pt, anchor, t: String| {
            p.text(
                pt,
                anchor,
                t,
                FontId::monospace(12.),
                ui.visuals().weak_text_color(),
            );
        };
        for d in [-96, -72, -48, -24, 0] {
            let yy = y(d as f32);
            p.hline(area.x_range(), yy, (1., plot_grid(ui)));
            label(
                pos2(area.left() - 4., yy),
                Align2::RIGHT_CENTER,
                d.to_string(),
            );
        }
        for hz in [
            20f32, 50., 100., 200., 500., 1000., 2000., 5000., 10000., 20000.,
        ] {
            let x = area.left() + area.width() * (hz / 20.).log10() / 3.;
            p.vline(x, area.y_range(), (1., plot_grid(ui)));
            label(pos2(x, r.bottom()), Align2::CENTER_BOTTOM, format!("{hz}"));
        }
        for (hit, ink) in self.traces() {
            let points = hit
                .bins
                .iter()
                .enumerate()
                .map(|(i, &v)| {
                    pos2(
                        area.left() + area.width() * (i as f32 + 0.5) / hit.bins.len() as f32,
                        y(v),
                    )
                })
                .collect();
            p.add(egui::Shape::line(points, (1.5, trace_color(ui, ink))));
        }
        if let Some(pt) = res.hover_pos().filter(|p| area.contains(*p)) {
            p.vline(pt.x, area.y_range(), (1., ui.visuals().text_color()));
            let t = (pt.x - area.left()) / area.width();
            res.on_hover_ui(|ui| {
                ui.strong(format!("{:.1} Hz", spectrum::frequency(t)));
                for (hit, ink) in self.traces() {
                    let value = hit.bins[(t * (hit.bins.len() - 1) as f32).round() as usize];
                    ui.colored_label(
                        trace_color(ui, ink),
                        format!("{}   {value:.1} dBFS", NAMES[hit.id]),
                    );
                }
            });
        }
    }
}

impl Drums {
    pub(super) fn focus_view(&mut self, ui: &mut Ui) {
        let mut selected = self.play.selected;
        ui.horizontal_wrapped(|ui| {
            for (id, &name) in NAMES
                .iter()
                .enumerate()
                .filter(|(i, _)| (*i >= TIMP) == self.play.percussion)
            {
                ui.selectable_value(&mut selected, id, name);
            }
        });
        if selected != self.play.selected {
            self.select(selected);
            self.analysis.collect(selected, &mut self.audio);
        }
        let height = (ui.available_height() * 0.57).max(300.);
        ui.columns(2, |cols| {
            self.closeup(&mut cols[0], height);
            let tick = self.motion.tick();
            let metal = metal(selected);
            let chart = if metal {
                height - 38.
            } else {
                height * 0.5 - 38.
            };
            if !metal {
                self.analysis.timeline(&mut cols[1], chart, true, tick);
            }
            self.analysis.timeline(&mut cols[1], chart, false, tick);
        });
        self.perform(ui);
        self.analysis
            .spectrum(ui, (ui.available_height() - 48.).max(125.));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(serial: u32, tick: u32, hz: f32) -> Reading {
        Reading {
            id: SNARE,
            serial,
            tick,
            sample: 0.25 * (tick as f32 * std::f32::consts::TAU * hz / RATE).sin(),
            force: if tick == 30 { 75. } else { 0. },
        }
    }

    #[test]
    fn measured_tone_and_contact_are_independent_of_the_next_strike() {
        let mut view = Comparison::default();
        for tick in 1..=HIT_SAMPLES as u32 {
            view.ingest(sine(1, tick, 142.));
        }
        let h = view.current.as_ref().unwrap();
        assert_eq!(h.contact.len(), 480);
        assert_eq!(h.contact[29], 75.);
        let (hz, level) = h.peak.unwrap();
        assert!(
            (hz - 142.).abs() < 0.15 && (level + 12.).abs() < 0.25,
            "{hz} {level}"
        );
        view.pinned.clone_from(&view.current);
        for tick in 1..=HIT_SAMPLES as u32 {
            view.ingest(sine(2, tick, 267.));
        }
        assert_eq!(view.pinned.unwrap().peak, Some((hz, level)));
        assert!((view.current.unwrap().peak.unwrap().0 - 267.).abs() < 0.15);
    }

    #[test]
    fn missing_samples_or_serial_changes_discard_partial_windows() {
        let mut view = Comparison::default();
        for tick in 1..=HIT_SAMPLES as u32 {
            if tick != 21 {
                view.ingest(sine(1, tick, 200.));
            }
        }
        assert!(view.current.is_none());
        for tick in 1..=HIT_SAMPLES as u32 {
            view.ingest(sine(if tick < 300 { 2 } else { 3 }, tick, 200.));
        }
        assert!(view.current.is_none());
    }
}
