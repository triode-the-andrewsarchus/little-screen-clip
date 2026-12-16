use super::{
    Instant, Page, Ui,
    chart::{BLUE, Chart, GREEN, ORANGE, Series, Style},
    links::Links,
    probe::Stream,
};
use crate::tools::view::number_size;
use egui::{DragValue, TextEdit};

pub(super) struct Monitor {
    targets: [String; 2],
    streams: Vec<Stream>,
    period: u64,
    payload: usize,
    ceiling: f32,
    window: f32,
    threshold: f32,
    frozen: Option<Instant>,
}
impl Default for Monitor {
    fn default() -> Self {
        Self {
            targets: Default::default(),
            streams: Vec::new(),
            period: 50,
            payload: 32,
            ceiling: 0.,
            window: 30.,
            threshold: 5.,
            frozen: None,
        }
    }
}
impl Monitor {
    pub(super) fn frozen(&self) -> bool {
        self.frozen.is_some()
    }
    pub fn stop(&mut self) {
        if self.streams.iter().any(Stream::running) {
            self.frozen = Some(Instant::now());
        }
        for s in &mut self.streams {
            s.stop();
        }
    }
    fn start(&mut self, page: Page, links: &Links) {
        let mut targets: Vec<_> = self
            .targets
            .iter()
            .take(if page == Page::Latency { 2 } else { 1 })
            .map(|s| s.trim())
            .collect();
        if page != Page::Health && targets.iter().all(|s| s.is_empty()) {
            targets[0] = links.gateway();
        }
        let period = if page == Page::Health {
            1000
        } else {
            self.period
        };
        self.streams.clear();
        self.frozen = None;
        if page == Page::Health {
            if !links.gateway().is_empty() {
                self.streams
                    .push(Stream::start(Some(links.gateway().into()), period, 32));
            }
            self.streams.push(Stream::start(None, period, 0));
        }
        for target in targets.into_iter().filter(|s| !s.is_empty()) {
            self.streams
                .push(Stream::start(Some(target.into()), period, self.payload));
        }
    }
    fn ready(&self, page: Page, links: &Links) -> bool {
        page == Page::Health
            || !links.gateway().is_empty()
            || !self.targets[0].trim().is_empty()
            || (page == Page::Latency && !self.targets[1].trim().is_empty())
    }
    fn target_fields(&mut self, ui: &mut Ui, page: Page, links: &Links) -> bool {
        let hint = if page == Page::Health {
            "Optional internet target"
        } else if links.gateway().is_empty() {
            "Host, IP or URL"
        } else {
            links.gateway()
        };
        let target = ui.add(
            TextEdit::singleline(&mut self.targets[0])
                .desired_width(225.)
                .char_limit(512)
                .hint_text(hint),
        );
        let mut enter = target.lost_focus();
        if page == Page::Latency {
            enter |= ui
                .add(
                    TextEdit::singleline(&mut self.targets[1])
                        .desired_width(210.)
                        .char_limit(512)
                        .hint_text("Second target (optional)"),
                )
                .lost_focus();
        }
        enter && self.ready(page, links) && ui.input(|i| i.key_pressed(egui::Key::Enter))
    }

    fn controls(&mut self, ui: &mut Ui, page: Page, links: &mut Links) {
        let running = self.streams.iter().any(Stream::running);
        ui.horizontal_wrapped(|ui| {
            ui.heading(match page {
                Page::Ping => "Ping",
                Page::Latency => "Latency",
                _ => "Latency checks",
            });
            let submitted = ui
                .add_enabled_ui(!running, |ui| self.target_fields(ui, page, links))
                .inner;
            if running {
                if ui.button("Stop").clicked() {
                    self.stop();
                }
            } else if ui
                .add_enabled(self.ready(page, links), egui::Button::new("Start"))
                .clicked()
                || submitted
            {
                self.start(page, links);
            }
            if !running && !self.streams.is_empty() && ui.button("Clear").clicked() {
                self.streams.clear();
                self.frozen = None;
            }
        });
        if page != Page::Health {
            self.settings(ui, page, links, running);
        }
    }

    fn window_control(&mut self, ui: &mut Ui) {
        ui.label("History");
        ui.add(
            DragValue::new(&mut self.window)
                .min_size(number_size(ui, "888 s"))
                .range(5.0..=120.)
                .suffix(" s"),
        );
    }
    fn settings(&mut self, ui: &mut Ui, page: Page, links: &mut Links, running: bool) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Interval");
            ui.add_enabled(
                !running,
                DragValue::new(&mut self.period)
                    .min_size(number_size(ui, "8888 ms"))
                    .range(10..=2000)
                    .suffix(" ms"),
            );
            if page == Page::Ping {
                ui.label("ICMP payload");
                ui.add_enabled(
                    !running,
                    DragValue::new(&mut self.payload)
                        .min_size(number_size(ui, "8888 B"))
                        .range(0..=1400)
                        .suffix(" B"),
                );
            }
            ui.label("Y limit");
            let mut auto = self.ceiling == 0.;
            if ui.toggle_value(&mut auto, "Auto").changed() {
                self.ceiling = if auto {
                    0.
                } else {
                    self.streams
                        .iter()
                        .map(|s| s.max_ms.ceil())
                        .fold(50., f32::max)
                };
            }
            if !auto {
                ui.add(
                    DragValue::new(&mut self.ceiling)
                        .min_size(number_size(ui, "8888.8 ms"))
                        .range(0.1..=5000.)
                        .suffix(" ms"),
                );
            }
            self.window_control(ui);
            if page == Page::Latency {
                ui.label("Traffic");
                links.select(ui);
            }
        });
    }
    fn latency_chart(&self, ui: &Ui, page: Page, end: Instant) -> (Chart, egui::Color32) {
        let available = ui.available_height();
        let count = self.streams.len() as f32;
        let (style, height, ink) = match page {
            Page::Ping => (
                Style::Bars,
                (available - 108.).clamp(154., 520.),
                egui::Color32::from_gray(if ui.visuals().dark_mode { 150 } else { 105 }),
            ),
            Page::Latency => (
                Style::Dots,
                ((available - 120. - 46. * count) / 2.).clamp(101., 270.),
                GREEN,
            ),
            _ => (
                Style::Line,
                (available - 39. - 38. * count).clamp(105., 330.),
                GREEN,
            ),
        };
        (
            Chart {
                end,
                seconds: self.window,
                height,
                style,
                ceiling: self.ceiling,
            },
            ink,
        )
    }

    pub fn show(&mut self, ui: &mut Ui, page: Page, links: &mut Links) {
        if page == Page::Health {
            ui.horizontal_wrapped(|ui| {
                ui.heading("Network traffic");
                self.window_control(ui);
                ui.weak("All interfaces except loopback")
                    .on_hover_text("Includes virtual links, which may count traffic again.");
            });
            let traffic = Chart {
                end: Instant::now(),
                seconds: self.window,
                height: ((ui.available_height() - 180.) / 2.).clamp(117., 330.),
                style: Style::Traffic,
                ceiling: 0.,
            };
            links.global(ui, &traffic);
            links.signal(ui, &traffic);
            ui.separator();
        }
        self.controls(ui, page, links);
        for stream in &mut self.streams {
            stream.poll(ui);
        }
        if self.streams.is_empty() {
            probe_hint(ui, page, links.gateway());
        }
        if page == Page::Ping {
            ping_metrics(ui, self.streams.first());
        }
        let end = self.frozen.unwrap_or_else(Instant::now);
        let (mut chart, primary) = self.latency_chart(ui, page, end);
        let lines: Vec<_> = self
            .streams
            .iter()
            .zip([primary, BLUE, ORANGE])
            .map(|(s, c)| (s.name.as_str(), c, &s.samples))
            .collect();
        if lines.is_empty() && self.ready(page, links) {
            chart.waiting(ui, "ms", "Press Start to measure latency");
        } else {
            chart.draw(ui, "ms", &lines);
        }

        for (s, ink) in self.streams.iter().zip([primary, BLUE, ORANGE]) {
            ui.horizontal_wrapped(|ui| {
                if page != Page::Ping {
                    ui.colored_label(
                        crate::tools::view::trace_color(ui, ink),
                        format!("● {} probes", s.total),
                    );
                }
                if s.missed > 0 {
                    ui.colored_label(
                        ui.visuals().error_fg_color,
                        format!(
                            "{} missed ({:.2}%)",
                            s.missed,
                            100. * s.missed as f64 / s.total as f64
                        ),
                    );
                }
                ui.monospace(summary(&s.samples, end, self.window));
            });
            if let Some(e) = &s.error {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
        }
        if page == Page::Ping
            && let Some(stream) = self.streams.first()
        {
            ping_detail(ui, stream, end, self.window);
        }
        if page == Page::Latency {
            chart.style = Style::Traffic;
            chart.height = (chart.height * 0.89).max(94.);
            chart.ceiling = 0.;
            links.bandwidth(ui, &chart);
            ui.horizontal_wrapped(|ui| {
                ui.strong("Bufferbloat");
                ui.label("Loaded above");
                ui.add(
                    DragValue::new(&mut self.threshold)
                        .min_size(number_size(ui, "888888.8 Mbps"))
                        .range(0.1..=100000.)
                        .suffix(" Mbps"),
                );
                ui.weak("Compare idle and busy periods during real transfers.");
            });
            for (stream, ink) in self.streams.iter().zip([GREEN, BLUE]) {
                ui.colored_label(
                    crate::tools::view::trace_color(ui, ink),
                    loaded_latency(&stream.samples, links, self.threshold, end, self.window),
                );
            }
        }
    }
}

fn ping_metrics(ui: &mut Ui, stream: Option<&Stream>) {
    let s = stream.filter(|s| s.total > 0);
    let values = [
        (
            "Latest",
            s.and_then(|s| s.samples.back()?.1)
                .map(|ms| format!("{ms:.2} ms")),
        ),
        ("Probes", s.map(|s| s.total.to_string())),
        (
            "Packet loss",
            s.map(|s| format!("{:.2}%", 100. * s.missed as f64 / s.total as f64)),
        ),
        (
            "Biggest interval",
            s.filter(|s| s.total - s.missed >= 2)
                .map(|s| format!("{:.2} ms", s.max_gap.as_secs_f32() * 1000.)),
        ),
        (
            "Peak latency",
            s.filter(|s| s.total > s.missed)
                .map(|s| format!("{:.2} ms", s.max_ms)),
        ),
    ];
    super::metrics(ui, &values);
}

fn ping_detail(ui: &mut Ui, stream: &Stream, end: Instant, window: f32) {
    let recent = stream
        .samples
        .iter()
        .rev()
        .take_while(|(t, _)| end.saturating_duration_since(*t).as_secs_f32() <= window);
    let count = recent.clone().count();
    let replies: Vec<_> = recent.filter_map(|(_, ms)| *ms).collect();
    let loss = 100. * (count - replies.len()) as f32 / count.max(1) as f32;
    ui.horizontal_wrapped(|ui| {
        ui.label(format!("Window loss {loss:.1}%"));
        if !replies.is_empty() {
            let avg = replies.iter().sum::<f32>() / replies.len() as f32;
            let sigma = (replies.iter().map(|ms| (ms - avg).powi(2)).sum::<f32>()
                / replies.len() as f32)
                .sqrt();
            ui.colored_label(
                crate::tools::view::trace_color(ui, ORANGE),
                format!("Mean  {avg:.2} ms"),
            );
            ui.colored_label(
                crate::tools::view::trace_color(ui, BLUE),
                format!("±1 standard deviation  {sigma:.2} ms"),
            );
        }
    });
    if !stream.failures.is_empty() {
        ui.collapsing("Recent missed probes", |ui| {
            for entry in &stream.failures {
                ui.monospace(entry);
            }
        });
    }
}

fn summary(series: &Series, end: Instant, window: f32) -> String {
    let mut v: Vec<_> = series
        .iter()
        .rev()
        .take_while(|(at, _)| end.saturating_duration_since(*at).as_secs_f32() <= window)
        .filter_map(|(_, x)| *x)
        .collect();
    if v.is_empty() {
        return "No replies in window".into();
    }
    let jitter =
        v.windows(2).map(|w| (w[0] - w[1]).abs()).sum::<f32>() / (v.len() - 1).max(1) as f32;
    let avg = v.iter().sum::<f32>() / v.len() as f32;
    v.sort_unstable_by(f32::total_cmp);
    format!(
        "min {:.2}   avg {avg:.2}   p95 {:.2}   max {:.2}   jitter {jitter:.2} ms",
        v[0],
        v[(v.len() * 95).div_ceil(100) - 1],
        v[v.len() - 1]
    )
}
fn loaded_latency(
    series: &Series,
    links: &Links,
    threshold: f32,
    end: Instant,
    window: f32,
) -> String {
    let mut groups = [Vec::new(), Vec::new()];
    for &(at, ms) in series
        .iter()
        .rev()
        .take_while(|(at, _)| end.saturating_duration_since(*at).as_secs_f32() <= window)
    {
        if let (Some(ms), Some(load)) = (ms, links.load_at(at)) {
            groups[usize::from(load >= threshold)].push(ms);
        }
    }
    if groups.iter().any(|v| v.len() < 3) {
        return "Waiting for idle and loaded samples…".into();
    }
    let [idle, busy] = groups.map(median);
    format!(
        "Median latency · idle {idle:.2} ms   loaded {busy:.2} ms   change {:+.2} ms",
        busy - idle
    )
}

#[test]
fn latency_window_excludes_old_and_missing_samples() {
    let now = Instant::now();
    let series = Series::from([
        (now - std::time::Duration::from_secs(6), Some(900.)),
        (now, Some(2.)),
        (now, None),
        (now, Some(4.)),
    ]);
    let text = summary(&series, now, 5.);
    assert!(text.contains("avg 3.00"));
    assert!(text.contains("p95 4.00"));
    assert!(text.contains("jitter 2.00"));
}

fn median(mut values: Vec<f32>) -> f32 {
    let n = values.len();
    let (left, center, _) = values.select_nth_unstable_by(n / 2, f32::total_cmp);
    if n.is_multiple_of(2) {
        center.midpoint(left.iter().copied().fold(f32::NEG_INFINITY, f32::max))
    } else {
        *center
    }
}
#[test]
fn bufferbloat_median_averages_the_middle_pair() {
    assert_eq!(median(vec![4., 1., 3., 6.]), 3.5);
    assert_eq!(median(vec![40., 2., 10.]), 10.);
}

fn probe_hint(ui: &mut Ui, page: Page, gateway: &str) {
    if page == Page::Health {
        let local = if gateway.is_empty() {
            String::new()
        } else {
            format!("gateway {gateway} and ")
        };
        ui.label(format!(
            "Start checks the {local}system DNS resolver. Add a target to measure internet latency."
        ));
    } else {
        let fallback = if gateway.is_empty() {
            ""
        } else {
            "   ·   Leave blank for the gateway"
        };
        ui.label(format!(
            "ICMP for hosts and IPs   ·   HEAD for HTTP(S) URLs{fallback}"
        ));
    }
}
