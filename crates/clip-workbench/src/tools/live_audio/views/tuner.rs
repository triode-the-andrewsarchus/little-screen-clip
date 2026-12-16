//! Log-frequency history. Pitch averaging happens in cents before choosing a target,
//! so a vibrato crossing a semitone boundary does not wrap the average.
use super::*;

#[derive(Clone, Copy)]
struct Observation {
    at: f32,
    pitch: Option<f32>,
}
#[derive(Clone, Copy)]
struct Point {
    at: f32,
    raw: f32,
    mean: f32,
    connected: bool,
}

pub(in crate::tools::live_audio) struct Trace {
    samples: VecDeque<Observation>,
    window_ms: u32,
    span: u32,
    piano: bool,
    bass: f32,
    treble: f32,
    locked: Option<i32>,
}
impl Default for Trace {
    fn default() -> Self {
        Self {
            samples: Default::default(),
            window_ms: 150,
            span: 6,
            piano: false,
            bass: 25.,
            treble: 30.,
            locked: None,
        }
    }
}
pub(super) fn midi(hz: f32, reference: f32) -> f32 {
    69. + 12. * (hz / reference).log2()
}
pub(super) fn frequency(midi: f32, reference: f32) -> f32 {
    reference * 2f32.powf((midi - 69.) / 12.)
}
pub(super) fn label(n: i32) -> String {
    format!(
        "{}{}",
        little_clip_core::audio::CHROMATIC_NOTE_NAMES[n.rem_euclid(12) as usize],
        n.div_euclid(12) - 1
    )
}
impl Trace {
    fn meter(&self, ui: &mut Ui, active: Option<Point>, n: i32, reference: f32) {
        let target = self.target(n);
        let compact = ui.available_width() < 620.;
        let (r, _) = graph(ui, if compact { 166. } else { 108. });
        let p = ui.painter_at(r);
        let row = if compact { r.top() + 32. } else { r.center().y };
        if let Some(point) = active {
            let cents = (1000. * (point.mean - target)).round() / 10. + 0.;
            let color = if cents.abs() <= 3. {
                trace_color(ui, AQUA)
            } else {
                trace_color(ui, GOLD)
            };
            p.text(
                pos2(r.left() + 14., row),
                Align2::LEFT_CENTER,
                label(n),
                FontId::proportional(if compact { 36. } else { 48. }),
                color,
            );
            p.text(
                r.center_top() + vec2(0., if compact { 76. } else { 23. }),
                Align2::CENTER_CENTER,
                format!(
                    "{:.2} Hz    ·    Target {:.2} Hz",
                    frequency(point.mean, reference),
                    frequency(target, reference)
                ),
                FontId::monospace((r.width() / 23.).clamp(9., 17.)),
                color,
            );
            let (value, font) = if cents.abs() >= 100. {
                (format!("{cents:+.0}"), 23.)
            } else {
                (format!("{cents:+.1}"), 29.)
            };
            p.text(
                pos2(r.right() - 67., row - 9.),
                Align2::CENTER_CENTER,
                value,
                FontId::monospace(font),
                color,
            );
            let status = if cents.abs() <= 3. {
                "IN TUNE"
            } else if cents < 0. {
                "CENTS FLAT"
            } else {
                "CENTS SHARP"
            };
            p.text(
                pos2(r.right() - 67., row + 17.),
                Align2::CENTER_CENTER,
                status,
                FontId::monospace(13.),
                ui.visuals().text_color(),
            );
            needle(ui, r, Some((cents, 100. * (point.raw - target))));
        } else {
            p.text(
                r.center_top() + vec2(0., 21.),
                Align2::CENTER_CENTER,
                if let Some(k) = self.locked.filter(|_| self.piano) {
                    format!("{}   ·   {:.2} Hz", label(k), frequency(target, reference))
                } else {
                    "Play or sing one note".into()
                },
                FontId::proportional(18.),
                ui.visuals().text_color(),
            );
            needle(ui, r, None);
        }
    }

    pub(in crate::tools::live_audio) fn clear(&mut self) {
        self.samples.clear();
    }
    pub(in crate::tools::live_audio) fn push(&mut self, m: &meter::Meter) {
        let at = m.seconds - m.pitch_age;
        // A switch from a short analysis window to a long one can place
        // the new window center just before the previous observation.
        // Replace that overlap without erasing the rest of the phrase.
        while self.samples.back().is_some_and(|s| s.at >= at) {
            self.samples.pop_back();
        }
        let pitch = m.pitch.map(|p| p.0).filter(|v| v.is_finite() && *v > 0.);
        self.samples.push_back(Observation { at, pitch });
        while self.samples.front().is_some_and(|s| s.at < at - 14.) {
            self.samples.pop_front();
        }
    }
    fn points(&self, reference: f32) -> Vec<Point> {
        let mut out = Vec::<Point>::new();
        let mut run = 0;
        for s in &self.samples {
            let Some(hz) = s.pitch else {
                run = out.len();
                continue;
            };
            let raw = midi(hz, reference);
            let previous = out
                .last()
                .filter(|p| s.at - p.at < 0.15 && (p.raw - raw).abs() < 1.5);
            if previous.is_none() {
                run = out.len();
            }
            let connected = run < out.len();
            let mean = average(&out[run..], s.at, raw, self.window_ms as f32 / 1000.);
            out.push(Point {
                at: s.at,
                raw,
                mean,
                connected,
            });
        }
        out
    }
    fn target(&self, n: i32) -> f32 {
        let delta = (n - 69) as f32;
        let cents = if !self.piano {
            0.
        } else if delta < 0. {
            -self.bass * (delta / 48.).powi(2)
        } else {
            self.treble * (delta / 39.).powi(2)
        };
        n as f32 + cents / 100.
    }
    fn nearest(&self, m: f32) -> i32 {
        if !self.piano {
            return m.round() as i32;
        }
        if let Some(n) = self.locked {
            return n;
        }
        (21..=108)
            .min_by(|&a, &b| {
                (m - self.target(a))
                    .abs()
                    .total_cmp(&(m - self.target(b)).abs())
            })
            .unwrap_or(69)
    }
    fn controls(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.piano, false, "Chromatic");
            ui.selectable_value(&mut self.piano, true, "Piano");
            ui.separator();
            ui.label("Average");
            value_slider(ui, "8888 ms", &mut self.window_ms, 150, |val| {
                egui::Slider::new(val, 0..=1500).step_by(25.).suffix(" ms")
            })
            .on_hover_text(
                "Average in cents over the trailing window. Zero follows the raw pitch.",
            );
            if ui
                .small_button("Vibrato")
                .on_hover_text("Average over 600 ms")
                .clicked()
            {
                self.window_ms = 600;
            }
            ui.label("History");
            ui.add(
                egui::DragValue::new(&mut self.span)
                    .min_size(number_size(ui, "88 s"))
                    .range(2..=12)
                    .suffix(" s"),
            );
        });
        if self.piano {
            ui.horizontal_wrapped(|ui| {
                ui.label("Estimated stretch");
                let defaults = Self::default();
                for (label, v, default) in [
                    ("A0 flat", &mut self.bass, defaults.bass),
                    ("C8 sharp", &mut self.treble, defaults.treble),
                ] {
                    let label = ui
                        .add(egui::Label::new(label).sense(egui::Sense::click()))
                        .on_hover_text("Double-click to reset stretch");
                    let r = ui.add(
                        egui::DragValue::new(v)
                            .min_size(number_size(ui, "88.8 cents"))
                            .range(0.0..=80.)
                            .speed(0.2)
                            .suffix(" cents"),
                    );
                    if label.double_clicked() || r.middle_clicked() {
                        *v = default;
                    }
                }
                if ui
                    .selectable_label(self.locked.is_none(), "Auto key")
                    .clicked()
                {
                    self.locked = None;
                }
                if let Some(n) = self.locked {
                    if ui.small_button("−").clicked() {
                        self.locked = Some((n - 1).max(21));
                    }
                    ui.strong(label(n));
                    if ui.small_button("+").clicked() {
                        self.locked = Some((n + 1).min(108));
                    }
                }
            });
        }
    }
    fn keyboard(&mut self, ui: &mut Ui, n: i32, reference: f32) {
        let (r, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 53.), Sense::click_and_drag());
        let step = r.width() / 88.;
        let key = |x: f32| 21 + (((x - r.left()) / step) as i32).clamp(0, 87);
        let p = ui.painter();
        let mut line = Vec::new();
        for k in 21..=108 {
            let x = r.left() + step * (k - 21) as f32;
            let black = matches!(k % 12, 1 | 3 | 6 | 8 | 10);
            let color = if k == n {
                trace_color(ui, AQUA)
            } else if black {
                plot_bg(ui)
            } else {
                plot_grid(ui)
            };
            p.rect_filled(
                Rect::from_min_size(pos2(x, r.top()), vec2(step - 1., r.height())),
                1.,
                color,
            );
            if k % 12 == 0 || k == 21 {
                p.text(
                    pos2(x, r.bottom() - 1.),
                    Align2::LEFT_BOTTOM,
                    label(k),
                    FontId::monospace(11.),
                    ui.visuals().text_color(),
                );
            }
            let dy = (self.target(k) - k as f32) * 100. / self.bass.max(self.treble).max(1.);
            line.push(pos2(x + step / 2., r.top() + 18. - dy * 15.));
        }
        p.add(egui::Shape::line(
            line,
            Stroke::new(2., trace_color(ui, GOLD)),
        ));
        if (response.clicked() || response.dragged())
            && let Some(pos) = response.interact_pointer_pos()
        {
            self.locked = Some(key(pos.x));
        }
        if let Some(pos) = response.hover_pos() {
            let k = key(pos.x);
            response.on_hover_text(format!(
                "{}   {:.2} Hz   {:+.1} cents\nClick to lock this target",
                label(k),
                frequency(self.target(k), reference),
                100. * (self.target(k) - k as f32)
            ));
        }
    }
}
// Trapezoid integration accounts for uneven callback cadence and partial first intervals.
fn average(run: &[Point], now: f32, raw: f32, window: f32) -> f32 {
    if window <= 0. {
        return raw;
    }
    let (mut right, mut y, mut area) = (now, raw, 0.);
    for p in run.iter().rev() {
        let left = p.at.max(now - window);
        let z = p.raw + (y - p.raw) * (left - p.at) / (right - p.at);
        area += (right - left) * (z + y) * 0.5;
        right = left;
        y = z;
        if right <= now - window {
            break;
        }
    }
    if right < now {
        area / (now - right)
    } else {
        raw
    }
}

impl State {
    pub(in crate::tools::live_audio) fn tuner(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.strong(match self.setup.route {
                Route::Tone => "Generated pitch",
                Route::Instrument => "Dry instrument · pre FX",
                Route::Mic if self.setup.assigned(0) => "Mic 1",
                Route::Mic if self.setup.assigned(1) => "Mic 2",
                Route::Mic => "Microphones",
            });
            self.music.reference(ui);
        });
        let reference = self.music.reference_hz;
        let trace = &mut self.trace;
        trace.controls(ui);
        let points = trace.points(reference);
        let last = points.last().copied();
        let n = trace.nearest(last.map_or(69., |p| p.mean));
        if trace.piano {
            trace.keyboard(ui, n, reference);
        }
        let target = trace.target(n);
        let active = self.meter.pitch.and(last);
        trace.meter(ui, active, n, reference);
        ui.horizontal_wrapped(|ui| {
            let detected = self.meter.pitch.map_or_else(
                || "Detected".to_owned(),
                |(hz, _)| format!("Detected {hz:.2} Hz"),
            );
            ui.colored_label(trace_color(ui, BLUE), detected);
            if trace.window_ms > 0 {
                ui.colored_label(
                    trace_color(ui, AQUA),
                    format!("Average · {} ms", trace.window_ms),
                );
            }
            if let Some((_, confidence)) = self.meter.pitch {
                ui.label(format!("{:.0}% clarity", confidence * 100.));
            }
            if trace.piano {
                ui.weak(format!(
                    "{}  {:+.1} cents from equal temperament",
                    label(n),
                    (target - n as f32) * 100.
                ));
            }
        });
        trace.chart(ui, &points, n, reference);
        ui.add_space(6.);
        self.levels(ui);
    }
}
fn needle(ui: &Ui, r: Rect, reading: Option<(f32, f32)>) {
    let p = ui.painter_at(r);
    let span = (r.width() - if r.width() < 620. { 48. } else { 300. }).max(1.);
    let x = |c: f32| r.center().x + c.clamp(-50., 50.) * span / 100.;
    let y = r.bottom() - 49.;
    p.rect_filled(
        Rect::from_min_max(pos2(x(-3.), y - 17.), pos2(x(3.), y + 17.)),
        3.,
        trace_color(ui, AQUA).gamma_multiply(0.2),
    );
    p.hline(x(-50.)..=x(50.), y, (1., plot_grid(ui)));
    for i in -5..=5 {
        let px = x((i * 10) as f32);
        p.vline(px, y - 9.0..=y + 9., (1., ui.visuals().text_color()));
        if span < 300. && i % 5 != 0 {
            continue;
        }
        p.text(
            pos2(px, y + 26.),
            Align2::CENTER_CENTER,
            (i * 10).to_string(),
            FontId::monospace(12.),
            ui.visuals().text_color(),
        );
    }
    let Some((cents, raw)) = reading else {
        return;
    };
    p.circle_filled(pos2(x(raw), y), 4., trace_color(ui, BLUE));
    p.vline(
        x(cents),
        y - 19.0..=y + 19.,
        (
            4.,
            if cents.abs() <= 3. {
                trace_color(ui, AQUA)
            } else {
                trace_color(ui, GOLD)
            },
        ),
    );
}
impl Trace {
    fn pitch_grid(&self, ui: &Ui, chart: Rect, n: i32, min: f32, max: f32, y: impl Fn(f32) -> f32) {
        let p = ui.painter();
        let step = ((max - min) * 26. / chart.height()).ceil().max(1.) as i32;
        for k in min.floor() as i32 - 1..=max.ceil() as i32 + 1 {
            if k != n && ((k - n) % step != 0 || self.piano && !(21..=108).contains(&k)) {
                continue;
            }
            let py = y(self.target(k));
            if py < chart.top() - 1. || py > chart.bottom() + 1. {
                continue;
            }
            let color = if k == n {
                trace_color(ui, AQUA)
            } else {
                ui.visuals().text_color()
            };
            p.hline(
                chart.x_range(),
                py,
                (
                    1.,
                    if k == n {
                        trace_color(ui, AQUA).gamma_multiply(0.45)
                    } else {
                        plot_grid(ui)
                    },
                ),
            );
            p.text(
                pos2(chart.left() - 9., py),
                Align2::RIGHT_CENTER,
                label(k),
                FontId::monospace(13.),
                color,
            );
        }
    }
    fn chart(&self, ui: &mut Ui, points: &[Point], n: i32, reference: f32) {
        let end = self.samples.back().map_or(0., |s| s.at);
        let span = self.span as f32;
        let points = &points[points.partition_point(|p| p.at < end - span)..];
        let (lo, hi) = points
            .iter()
            .fold((self.target(n), self.target(n)), |(a, b), p| {
                (a.min(p.raw), b.max(p.raw))
            });
        let min = lo.floor().min(self.target(n) - 1.);
        let max = hi.ceil().max(self.target(n) + 1.);
        let (r, response) = graph(ui, (ui.available_height() - 100.).clamp(108., 440.));
        let chart = Rect::from_min_max(r.min + vec2(63., 15.), r.max - vec2(25., 30.));
        let x = |at: f32| chart.right() - (end - at) / span * chart.width();
        let y = |note: f32| chart.bottom() - (note - min) / (max - min) * chart.height();
        let p = ui.painter();
        self.pitch_grid(ui, chart, n, min, max, y);
        for i in 0..=self.span {
            let px = x(end - i as f32);
            p.vline(px, chart.y_range(), (1., plot_grid(ui)));
            p.text(
                pos2(px, chart.bottom() + 14.),
                Align2::CENTER_CENTER,
                if i == 0 {
                    "now".into()
                } else {
                    format!("−{i}s")
                },
                FontId::monospace(12.),
                ui.visuals().text_color(),
            );
        }
        let clipped = p.with_clip_rect(chart.expand(2.));
        let [raw, mean] = [BLUE, AQUA].map(|ink| trace_color(ui, ink));
        for pair in points.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if !b.connected {
                continue;
            }
            clipped.line_segment(
                [pos2(x(a.at), y(a.raw)), pos2(x(b.at), y(b.raw))],
                (1.8, raw),
            );
            if self.window_ms > 0 {
                clipped.line_segment(
                    [pos2(x(a.at), y(a.mean)), pos2(x(b.at), y(b.mean))],
                    (2.5, mean),
                );
            }
        }
        if let Some(pos) = response.hover_pos()
            && let Some(point) = points
                .iter()
                .min_by(|a, b| (x(a.at) - pos.x).abs().total_cmp(&(x(b.at) - pos.x).abs()))
            && (x(point.at) - pos.x).abs() < 18.
        {
            let px = x(point.at);
            p.vline(px, chart.y_range(), (1., ui.visuals().text_color()));
            p.circle_filled(pos2(px, y(point.raw)), 4., trace_color(ui, BLUE));
            response.on_hover_text(format!(
                "−{:.2} s   ·   {}\nDetected {:.2} Hz\nAverage {:.2} Hz",
                end - point.at,
                label(self.nearest(point.mean)),
                frequency(point.raw, reference),
                frequency(point.mean, reference)
            ));
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vibrato_does_not_wrap_across_semitone_or_leak_into_next_note() {
        let mut trace = Trace {
            window_ms: 600,
            ..Default::default()
        };
        for i in 0..=120 {
            let at = i as f32 * 0.025;
            let hz = frequency(69.48 + 0.4 * (std::f32::consts::TAU * 5. * at).sin(), 440.);
            trace.samples.push_back(Observation {
                at,
                pitch: Some(hz),
            });
        }
        let points = trace.points(440.);
        assert!(points[40..].iter().all(|p| (p.mean - 69.48).abs() < 0.001));
        trace.samples.push_back(Observation {
            at: 3.04,
            pitch: Some(880.),
        });
        let last = *trace.points(440.).last().unwrap();
        assert_eq!(last.mean, 81.);
        assert!(!last.connected);
    }
    #[test]
    fn longer_analysis_window_preserves_the_previous_phrase() {
        let mut trace = Trace::default();
        for (seconds, pitch_age) in [(1., 0.02), (1.04, 0.02), (1.08, 0.08)] {
            trace.push(&meter::Meter {
                seconds,
                pitch_age,
                pitch: Some((110., 1.)),
                ..Default::default()
            });
        }
        assert_eq!(trace.samples.len(), 2);
        assert!(trace.samples[0].at < trace.samples[1].at);
    }
    #[test]
    fn piano_targets_are_monotonic_and_anchored() {
        let t = Trace {
            piano: true,
            bass: 65.,
            treble: 75.,
            ..Default::default()
        };
        assert_eq!(t.target(69), 69.);
        assert_eq!(t.target(108), 108.75);
        assert!((t.target(21) - 20.35).abs() < 0.001);
        for k in 21..108 {
            assert!(t.target(k) < t.target(k + 1));
            assert_eq!(t.nearest(t.target(k)), k);
        }
    }
}
