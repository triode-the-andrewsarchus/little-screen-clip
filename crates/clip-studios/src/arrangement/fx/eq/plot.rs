use super::{
    Band, Controls, Equalizer, Graph, Ink,
    Target::*,
    Tuning,
    canvas::{Axis, Gesture, nearest},
};
use crate::arrangement::{fx::monitor::Traces, roll::key_name};
use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Stroke, StrokeKind, Ui, pos2};

pub(super) fn trace_color(ink: Ink, i: usize) -> Color32 {
    [ink.soft, ink.focus, ink.warm][i]
}

pub(super) struct Plot<'a> {
    pub axis: Axis,
    pub rect: Rect,
    pub ink: Ink,
    pub rate: u32,
    pub tuning: &'a Tuning,
    pub hover: Option<Pos2>,
}

fn text(p: &Painter, at: Pos2, align: Align2, s: impl ToString, ink: Color32) {
    p.text(at, align, s, FontId::monospace(10.5), ink);
}
fn response(band: Band, rate: u32, grid: &[f32]) -> impl Iterator<Item = (f32, f32)> + '_ {
    let design = band.design(rate);
    grid.iter().map(move |&hz| {
        let (a, b) = design.response(f64::from(hz));
        (hz, (10. * (a * a + b * b).max(1e-16).log10()) as f32)
    })
}
fn signal(b: &Band, i: usize, c: &Controls<'_>, rate: u32) -> Band {
    Band {
        hz: (b.hz * c.delta(Frequency(i)).exp2()).clamp(1., rate as f32 * 0.49999),
        gain_db: (b.gain_db + c.delta(BandGain(i)) + c.levels.meters[i]).clamp(-48., 48.),
        q: (b.q * c.delta(Resonance(i)).exp2()).clamp(0.025, b.shape.max_q()),
        ..*b
    }
}

impl Plot<'_> {
    pub fn draw(&self, ui: &Ui, graph: &Graph, eq: &Equalizer, c: &Controls<'_>, traces: &Traces) {
        let p = ui.painter().with_clip_rect(self.rect);
        let a = self.axis;
        let r = a.bounds;
        p.rect_filled(self.rect, 5., self.ink.canvas);
        self.grid(&p, graph.snap);
        self.traces(&p, graph, traces);
        let size = (r.width().ceil() as usize).clamp(128, 800);
        let grid: Vec<_> = (0..=size)
            .map(|n| a.hz(egui::lerp(r.x_range(), n as f32 / size as f32)))
            .collect();
        let mut live = eq.clone();
        for (i, b) in eq.bands.iter().enumerate() {
            let color = self.ink.track(i, None);
            if b.enabled {
                self.band(&p, *b, color, &grid, graph.selection.has(i));
            }
            live.bands[i] = signal(b, i, c, self.rate);
        }
        self.total(&p, &live, &grid, self.ink.text);
        self.ghost(&p, graph, &live, &grid);
        for (i, b) in eq.bands.iter().enumerate() {
            self.handle(&p, i, *b, live.bands[i], graph);
        }
        if let Some(cursor) = self.hover
            && r.contains(cursor)
        {
            self.cursor(&p, cursor, graph);
        }
    }
    fn grid(&self, p: &Painter, tuned: bool) {
        let a = self.axis;
        let r = a.bounds;
        let ink = self.ink;
        let n = if r.height() > 216. { 4 } else { 2 };
        for i in -n..=n {
            let db = a.range * i as f32 / n as f32;
            let y = a.pts(10., db).y;
            p.hline(
                r.x_range(),
                y,
                (
                    1.,
                    if i == 0 {
                        ink.dim
                    } else {
                        ink.line.gamma_multiply(0.6)
                    },
                ),
            );
            text(
                p,
                pos2(r.right() + 3., y),
                Align2::LEFT_CENTER,
                format!("{db:.1}").trim_end_matches(".0"),
                ink.soft,
            );
            let level = -48. + 48. * i as f32 / n as f32;
            text(
                p,
                pos2(r.left() - 3., y),
                Align2::RIGHT_CENTER,
                format!("{level:.0}"),
                ink.dim,
            );
        }
        if tuned {
            for i in 0..=127 {
                let hz = self.tuning.hz(i, 0.) as f32;
                if (10.0..a.top).contains(&hz) {
                    p.vline(a.x(hz), r.y_range(), (0.6, ink.focus.gamma_multiply(0.16)));
                }
            }
        }
        let mut right = r.left() - 36.;
        for hz in [
            10., 20., 30., 40., 50., 60., 80., 100., 200., 300., 400., 500., 600., 800., 1000.,
            2000., 3000., 4000., 5000., 6000., 8000., 10000., 20000., 30000., 40000.,
        ] {
            if hz > a.top {
                break;
            }
            let x = a.x(hz);
            let major = [
                10., 20., 50., 100., 200., 500., 1000., 2000., 5000., 10000., 20000., 40000.,
            ]
            .contains(&hz);
            p.vline(
                x,
                r.y_range(),
                (1., ink.line.gamma_multiply(if major { 0.65 } else { 0.23 })),
            );
            if !major || x - right < 31. {
                continue;
            }
            right = x;
            let label = if hz >= 1000. {
                format!("{}k", hz / 1000.)
            } else {
                hz.to_string()
            };
            text(
                p,
                pos2(x, r.bottom() + 3.),
                Align2::CENTER_TOP,
                label,
                ink.soft,
            );
        }
    }
    fn traces(&self, p: &Painter, graph: &Graph, traces: &Traces) {
        let a = self.axis;
        let r = a.bounds;
        for (i, v) in traces.power.iter().enumerate() {
            if !graph.show[i] || v.len() < 2 || traces.rate == 0 {
                continue;
            }
            let step = 0.5 * traces.rate as f32 / (v.len() - 1) as f32;
            let mut line: Vec<Pos2> = vec![];
            for (n, &power) in v.iter().enumerate().skip(1) {
                let hz = n as f32 * step;
                if hz < 10. || hz > a.top {
                    continue;
                }
                let db = 10. * power.max(1e-10).log10();
                let y = egui::remap_clamp(db, -96.0..=0., r.bottom()..=r.top());
                let x = a.x(hz);
                if let Some(prev) = line.last_mut()
                    && x - prev.x < 1.
                {
                    prev.y = prev.y.min(y);
                } else {
                    line.push(pos2(x, y));
                }
            }
            let color = trace_color(self.ink, i);
            if i == 1 {
                for sample in &line {
                    p.vline(
                        sample.x,
                        sample.y..=r.bottom(),
                        (1., color.gamma_multiply(0.09)),
                    );
                }
            }
            p.add(egui::Shape::line(
                line,
                Stroke::new(1.3, color.gamma_multiply(0.8)),
            ));
        }
    }
    fn band(&self, p: &Painter, b: Band, color: Color32, grid: &[f32], selected: bool) {
        let a = self.axis;
        if selected {
            let mut alt = b;
            alt.gain_db = (b.gain_db + b.dynamics.range_db).clamp(-48., 48.);
            let other = response(alt, self.rate, grid);
            for ((hz, db), (_, limit)) in response(b, self.rate, grid).zip(other) {
                let y0 = a.pts(hz, db);
                let y1 = a.pts(hz, if b.dynamic() { limit } else { 0. });
                p.line_segment(
                    [y0, y1],
                    (
                        1.5,
                        color.gamma_multiply(if b.dynamic() { 0.24 } else { 0.09 }),
                    ),
                );
            }
        }
        let line = response(b, self.rate, grid)
            .map(|(f, y)| a.pts(f, y))
            .collect();
        let stroke = if selected {
            Stroke::new(1.5, color)
        } else {
            Stroke::new(1., color.gamma_multiply(0.56))
        };
        p.add(egui::Shape::line(line, stroke));
    }
    fn total(&self, p: &Painter, eq: &Equalizer, grid: &[f32], color: Color32) {
        let bank = eq.designs(self.rate);
        let line = grid
            .iter()
            .map(|&hz| {
                let power = eq.phase.power(&bank, f64::from(hz));
                let db = (10. * power.max(1e-16).log10()) as f32;
                self.axis.pts(hz, db)
            })
            .collect();
        p.add(egui::Shape::line(line, Stroke::new(2., color)));
    }
    fn ghost(&self, p: &Painter, graph: &Graph, eq: &Equalizer, grid: &[f32]) {
        let v = if let Some(Gesture::Sketch(v)) = &graph.drag {
            v
        } else {
            &graph.fit.points
        };
        if !v.is_empty() {
            let line = v.iter().map(|&(f, y)| self.axis.pts(f, y)).collect();
            p.add(egui::Shape::line(
                line,
                (1.5, self.ink.warm.gamma_multiply(0.65)),
            ));
        }
        if let Some(result) = &graph.fit.draft {
            let mut draft = eq.clone();
            draft.bands.extend(result.iter().map(|b| Band {
                gain_db: b.gain_db * graph.fit.mix,
                ..*b
            }));
            self.total(p, &draft, grid, self.ink.warm);
        }
        if let Some(Gesture::Select { start, .. }) = graph.drag
            && let Some(end) = self.hover
        {
            let rect = Rect::from_two_pos(start, end);
            p.rect_filled(rect, 2., self.ink.focus.gamma_multiply(0.1));
            p.rect_stroke(rect, 2., (1., self.ink.focus), StrokeKind::Inside);
        }
    }
    fn handle(&self, p: &Painter, i: usize, b: Band, live: Band, graph: &Graph) {
        let selected = graph.selection.has(i);
        let color = if b.enabled {
            self.ink.track(i, None)
        } else {
            self.ink.dim
        };
        let center = self.axis.pts(b.hz, b.gain_db);
        let active = self.axis.pts(live.hz, live.gain_db);
        if center.distance(active) > 1. {
            p.line_segment([center, active], (1.4, color));
            p.circle_filled(active, 4., color);
        }
        let r = if selected { 9. } else { 7.5 };
        p.circle_filled(center, r + 1., self.ink.canvas);
        p.circle_stroke(center, r, (if selected { 2.4 } else { 1.3 }, color));
        text(
            p,
            center,
            Align2::CENTER_CENTER,
            i + 1,
            if b.enabled {
                self.ink.text
            } else {
                self.ink.dim
            },
        );
    }
    fn cursor(&self, p: &Painter, pos: Pos2, graph: &Graph) {
        let a = self.axis;
        let (f, db) = a.point(pos);
        let (key, hz) = nearest(self.tuning, f);
        let pitch = key_name(self.tuning, key);
        let d = 1200. * (f / hz).log2();
        let x = if graph.snap { a.x(hz) } else { pos.x };
        p.vline(
            x,
            a.bounds.y_range(),
            (1., self.ink.soft.gamma_multiply(0.42)),
        );
        let label = format!("{f:.1} Hz   {pitch} {d:+.0}¢    {db:+.1} dB");
        text(
            p,
            pos2(a.bounds.center().x, self.rect.top() + 3.),
            Align2::CENTER_TOP,
            label,
            self.ink.text,
        );
    }
}
