//! Direct mic envelope. Normalize each trace independently so changing the
//! striking force or mic distance doesn't hide a difference in sustain.
use super::*;

#[derive(Default, Clone)]
pub(super) struct Tail {
    levels: Vec<f32>,
    peak: f32,
}

impl Tail {
    pub(super) fn append(&mut self, block: usize, rms: f32) {
        if block == self.levels.len() {
            self.levels.push(rms);
            self.peak = self.peak.max(rms);
        }
    }

    fn crossing(&self, drop: f32) -> Option<usize> {
        self.levels.iter().rposition(|&amp| amp > self.peak * drop)
    }

    fn elapsed(&self, drop: f32) -> String {
        let Some(i) = self.crossing(drop) else {
            return "—".to_string();
        };
        let prefix = if i + 1 == self.levels.len() {
            "≥"
        } else {
            ""
        };
        format!("{prefix}{} ms", i * 10)
    }

    pub(super) fn summary(&self) -> String {
        if self.peak < 1e-6 {
            return "No signal".into();
        }
        format!("−20  {}    −40  {}", self.elapsed(0.1), self.elapsed(0.01))
    }
    fn relative(&self, rms: f32) -> f32 {
        db(rms / self.peak.max(1e-6))
    }
}

impl Comparison {
    pub(in super::super) fn last_decay(&self, id: usize) -> Option<String> {
        let hit = self
            .current
            .as_ref()
            .filter(|h| h.id == id && h.tail.peak >= 1e-6)?;
        Some(hit.tail.elapsed(0.01))
    }
    pub(super) fn decay_plot(&self, ui: &mut Ui, h: f32) {
        let (r, response) = graph(ui, h);
        let p = ui.painter_at(r);
        let area = r.shrink2(vec2(36., 18.));
        let last = self
            .traces()
            .filter_map(|(hit, _)| hit.tail.crossing(0.001))
            .max()
            .unwrap_or(0);
        let span = [50, 100, 200, 400, 600, 800, 1000]
            .into_iter()
            .find(|&n| n >= last + 5)
            .unwrap_or(1000);
        let x = |i: usize| area.left() + area.width() * i as f32 / span as f32;
        let y = |v: f32| egui::remap_clamp(v, -60.0..=0., area.bottom()..=area.top());
        let label = |point, anchor, text: String| {
            p.text(
                point,
                anchor,
                text,
                FontId::monospace(12.),
                ui.visuals().weak_text_color(),
            );
        };
        for d in [0, -20, -40, -60] {
            let yy = y(d as f32);
            p.hline(area.x_range(), yy, (1., plot_grid(ui)));
            label(
                pos2(area.left() - 5., yy),
                Align2::RIGHT_CENTER,
                d.to_string(),
            );
        }
        for i in 0..=4 {
            let xx = area.left() + area.width() * i as f32 / 4.;
            p.vline(xx, area.y_range(), (1., plot_grid(ui)));
            label(
                pos2(xx, r.bottom()),
                Align2::CENTER_BOTTOM,
                format!("{} ms", span * 10 * i / 4),
            );
        }
        for (hit, ink) in self.traces() {
            let tail = &hit.tail;
            let points = tail
                .levels
                .iter()
                .take(span + 1)
                .enumerate()
                .map(|(i, &amp)| pos2(x(i), y(tail.relative(amp))))
                .collect();
            let color = trace_color(ui, ink);
            p.add(egui::Shape::line(points, (1.6, color)));
            for threshold in [0.1, 0.01] {
                if let Some(i) = tail.crossing(threshold)
                    && i + 1 < tail.levels.len()
                {
                    p.circle_filled(pos2(x(i), y(tail.relative(tail.levels[i]))), 3.5, color);
                }
            }
        }
        if let Some(pt) = response.hover_pos().filter(|p| area.contains(*p)) {
            let i = ((pt.x - area.left()) / area.width() * span as f32).round() as usize;
            p.vline(x(i), area.y_range(), (1., ui.visuals().text_color()));
            response.on_hover_ui(|ui| {
                ui.strong(format!("{}–{} ms", i * 10, (i + 1) * 10));
                for (hit, ink) in self.traces() {
                    if let Some(&amp) = hit.tail.levels.get(i) {
                        ui.colored_label(
                            trace_color(ui, ink),
                            format!(
                                "{}   {:.1} dB relative   ·   {:.1} dBFS RMS",
                                hit.label(),
                                hit.tail.relative(amp),
                                db(amp)
                            ),
                        );
                    }
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follow_the_last_crossing_and_keep_gaps_out_of_decay_times() {
        let mut t = Tail::default();
        for (i, amp) in [0.1, 1., 0.005, 0.15, 0.02].into_iter().enumerate() {
            t.append(i, amp);
        }
        assert_eq!(t.elapsed(0.1), "30 ms");
        assert_eq!(t.elapsed(0.01), "≥40 ms");
        t.append(6, 1.);
        assert_eq!(t.levels.len(), 5);
        t.append(5, 0.);
        assert_eq!(t.elapsed(0.01), "40 ms");
    }
    #[test]
    fn pin_finishes_its_tail_but_does_not_collect_a_new_hit_with_reused_serial() {
        let mut view = Comparison::default();
        let attack = |tick| Reading {
            instrument: NAMES[SNARE],
            raw: false,
            pair: [0.; 2],
            tuning: 180.,
            end: tick == HIT_SAMPLES as u32,
            id: SNARE,
            serial: 1,
            tick,
            sample: 0.5,
            force: 0.,
        };
        for tick in 1..=HIT_SAMPLES as u32 {
            view.ingest(attack(tick));
            if tick % 480 == 0 {
                view.level(SNARE, 1, (tick / 480 - 1) as usize, 0.5);
            }
        }
        view.pinned.clone_from(&view.current);
        view.follow_pin = true;
        view.level(SNARE, 1, 17, 0.3);
        view.level(SNARE, 2, 18, 0.17);
        view.ingest(attack(1));
        view.level(SNARE, 1, 0, 0.4);
        assert_eq!(view.pinned.unwrap().tail.levels.len(), 18);
        assert_eq!(view.pending.tail.levels, vec![0.4]);
    }
}
