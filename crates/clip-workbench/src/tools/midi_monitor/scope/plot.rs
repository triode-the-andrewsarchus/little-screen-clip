use super::{History, Kind, Lane, Ui, decoder};
use crate::tools::{midi_monitor::chord, view};
use egui::Color32;
mod meter;
mod overlay;
use egui::{Align2, FontId, Painter, Rect, Response, Sense, Stroke, pos2, vec2};

const MINT: Color32 = Color32::from_rgb(88, 223, 189);
const BLUE: Color32 = Color32::from_rgb(102, 183, 255);
const AMBER: Color32 = Color32::from_rgb(255, 189, 105);
const ROSE: Color32 = Color32::from_rgb(255, 134, 142);
const LILAC: Color32 = Color32::from_rgb(185, 157, 255);

/// Resolve the theme and voice colors once per view, never inside a sample loop.
#[derive(Default)]
pub(super) struct Inks {
    pub(super) voices: [Color32; 16],
    bg: Color32,
    grid: Color32,
    text: Color32,
    dim: Color32,
    traces: [Color32; 5],
}

impl Inks {
    pub(super) fn new(ui: &Ui) -> Self {
        Self {
            bg: view::plot_bg(ui),
            grid: view::plot_grid(ui),
            text: ui.visuals().text_color(),
            dim: ui.visuals().weak_text_color(),
            traces: [MINT, BLUE, LILAC, ROSE, AMBER].map(|c| view::trace_color(ui, c)),
            voices: std::array::from_fn(|ch| {
                // Golden angle distinguishes adjacent member channels.
                let hue = (ch as f32 * 0.618_034 + 0.84).fract();
                view::trace_color(ui, egui::epaint::Hsva::new(hue, 0.63, 1., 1.).into())
            }),
        }
    }
    fn trace(&self, kind: Kind) -> Color32 {
        self.traces[match kind {
            Kind::Keys | Kind::Velocity => 0,
            Kind::Bend | Kind::Clock => 1,
            Kind::Pressure | Kind::Poly(_) => 2,
            Kind::Slide | Kind::Pair(_) => 3,
            _ => 4,
        }]
    }
}
impl Kind {
    fn display(self, v: f32) -> String {
        match self {
            Self::Keys => decoder::note(v as u8),
            Self::Bend if v.abs() < 1. => "0".into(),
            Self::Bend => format!("{v:+.0}"),
            Self::Clock => format!("{v:.3} ms"),
            _ => format!("{v:.0}"),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Window {
    pub end: f64,
    pub span: f64,
    pub cursor: Option<f64>,
}
impl Window {
    fn x(self, r: Rect, t: f64) -> f32 {
        r.right() - r.width() * ((self.end - t) / self.span) as f32
    }
}
pub(super) struct Graph<'a> {
    pub inks: &'a Inks,
    pub history: &'a History,
    pub lane: &'a Lane,
    pub peers: &'a [&'a Lane],
    pub merged: bool,
    pub compact: bool,
    pub window: Window,
}
// Focused graphs reserve a shared axis gutter, so inspecting the same x
// coordinate in several lanes always means the same instant.
fn plot_rect(outer: Rect, compact: bool) -> Rect {
    if compact {
        let label = (outer.width() * 0.30).clamp(83., 113.);
        let value = (outer.width() * 0.23).clamp(79., 96.);
        return Rect::from_min_max(outer.min + vec2(label, 4.), outer.max - vec2(value, 4.));
    }
    let detailed = outer.height() > 165.;
    let inset = if detailed && outer.width() >= 430. {
        85.
    } else {
        9.
    };
    Rect::from_min_max(
        outer.min + vec2(inset, 25.),
        outer.max - vec2(9., if detailed { 25. } else { 5. }),
    )
}
impl Graph<'_> {
    fn range_labels(&self, p: &Painter, r: Rect, kind: Kind, lo: f32, hi: f32) {
        if r.left() - p.clip_rect().left() < 78. {
            return;
        }
        let steps = if r.height() >= 200. { 4 } else { 2 };
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let v = egui::lerp(lo..=hi, t);
            let y = egui::lerp(r.bottom()..=r.top(), t);
            p.hline(r.x_range(), y, (1., self.inks.grid));
            p.text(
                pos2(r.left() - 7., y),
                Align2::RIGHT_CENTER,
                kind.display(v),
                FontId::monospace(12.),
                self.inks.dim,
            );
        }
    }
    pub fn hover(&self, response: &Response) -> Option<f64> {
        let r = plot_rect(response.rect, self.compact);
        let x = response.hover_pos()?.x;
        Some(
            self.window.end - self.window.span * ((r.right() - x) / r.width()).clamp(0., 1.) as f64,
        )
    }
    fn members(&self) -> impl Iterator<Item = &Lane> {
        std::iter::once(self.lane).chain(self.peers.iter().copied())
    }
    fn samples(&self, lane: &Lane) -> impl DoubleEndedIterator<Item = (f64, f32)> + '_ {
        let points = &self.history.lanes[lane];
        let first = points.partition_point(|(t, _)| *t < self.window.end - self.window.span);
        let last = points.partition_point(|(t, _)| *t <= self.window.end);
        points.range(first.saturating_sub(1)..last).copied()
    }
    pub fn clock_summary(&self, ui: &mut Ui) {
        let (mut count, mut sum, mut sumsq, mut max) = (0., 0., 0., 0f64);
        for (_, v) in self
            .samples(self.lane)
            .filter(|(t, _)| *t >= self.window.end - self.window.span)
        {
            let x = v as f64;
            count += 1.;
            sum += x;
            sumsq += x * x;
            max = max.max(x);
        }
        if count > 0. {
            let mean = sum / count;
            let sigma = (sumsq / count - mean * mean).max(0.).sqrt();
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("{count} ticks"));
                ui.label(format!("Mean {mean:.3} ms"));
                ui.label(format!("Jitter ±{sigma:.3} ms")).on_hover_text(
                    "Standard deviation of tick intervals within the visible window",
                );
                ui.label(format!("Longest {max:.3} ms"));
            });
        }
    }
    fn row(&self, ui: &mut Ui, h: f32) -> (Rect, Response) {
        let (outer, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
        response.widget_info(|| {
            let mut title = format!("{} · {}", self.lane.source, self.lane.kind.name());
            if self.peers.is_empty()
                && let Some(ch) = self.lane.ch
            {
                title.push_str(&format!(" · Ch {}", ch + 1));
            }
            let mut info = egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), title);
            info.current_text_value = Some(self.readout(self.window.cursor));
            info
        });
        if ui.is_rect_visible(outer) {
            let highlight = response.hovered() || response.has_focus();
            ui.painter().rect_filled(
                outer,
                5.,
                if highlight {
                    self.inks.bg.lerp_to_gamma(self.inks.text, 0.08)
                } else {
                    self.inks.bg
                },
            );
        }
        (outer, response)
    }
    pub fn render(&self, ui: &mut Ui, h: f32) -> Response {
        let (outer, response) = self.row(ui, h);
        if !ui.is_rect_visible(outer) {
            return response;
        }
        let p = ui.painter_at(outer);
        let kind = self.lane.kind;
        let inner = outer.shrink2(vec2(9., 5.));
        let mut r = plot_rect(outer, self.compact);
        if !self.compact && kind == Kind::Keys {
            r.min.y += 15.;
        }
        let cursor = self.hover(&response).or(self.window.cursor);
        self.caption(&p, inner, r, cursor);
        self.grid(&p, r, inner);
        match kind {
            Kind::Keys => self.keys(&p, r),
            Kind::Velocity => {
                if !self.compact {
                    self.range_labels(&p, r, kind, 0., 127.);
                }
                self.velocity(&p.with_clip_rect(r), r);
            }
            _ if self.merged && self.lane.ch.is_some() => self.expression(&p, r),
            _ => self.trace(&p, r),
        }
        let graph = p.with_clip_rect(r);
        if let Some(t) = cursor {
            let x = self.window.x(r, t);
            graph.vline(x, r.y_range(), Stroke::new(1., self.inks.text));
            if response.hovered() {
                response.clone().on_hover_ui(|ui| {
                    self.details(ui, t);
                    ui.weak("Click to toggle focus");
                });
            }
        }
        response.on_hover_cursor(egui::CursorIcon::Crosshair)
    }
    fn grid(&self, p: &Painter, r: Rect, inner: Rect) {
        let ticks = if r.width() < 460. { 3 } else { 6 };
        for i in 0..=ticks {
            let t = i as f32 / ticks as f32;
            let x = egui::lerp(r.x_range(), t);
            p.vline(x, r.y_range(), Stroke::new(1., self.inks.grid));
            if !self.compact && r.bottom() < inner.bottom() {
                let when = self.window.end - self.window.span * (1. - t as f64);
                if when < 0. {
                    continue;
                }
                let align = if i == ticks {
                    Align2::RIGHT_BOTTOM
                } else if i == 0 {
                    Align2::LEFT_BOTTOM
                } else {
                    Align2::CENTER_BOTTOM
                };
                p.text(
                    pos2(x, inner.bottom()),
                    align,
                    format!("{when:.2} s"),
                    FontId::monospace(12.),
                    self.inks.dim,
                );
            }
        }
    }
    fn notes(&self) -> impl DoubleEndedIterator<Item = &super::Note> + Clone {
        self.history.notes.iter().filter(|n| {
            n.source == self.lane.source
                && self.members().any(|l| l.ch == Some(n.ch))
                && n.start <= self.window.end
                && n.stop
                    .is_none_or(|t| t >= self.window.end - self.window.span)
        })
    }
    fn readout(&self, cursor: Option<f64>) -> String {
        let t = cursor.unwrap_or(self.window.end);
        if self.lane.kind == Kind::Keys {
            let active = self
                .notes()
                .rev()
                .filter(|n| n.start <= t && n.stop.is_none_or(|end| end > t));
            let chord = chord::name(active.clone().map(|n| n.key));
            let notes = match active.clone().count() {
                0 => "—".into(),
                count if count <= 3 || (count == 4 && chord.is_some()) => active
                    .map(|n| decoder::note(n.key))
                    .collect::<Vec<_>>()
                    .join(" "),
                count => format!("{count} notes"),
            };
            return match chord {
                Some(symbol) => format!("{symbol}\n{notes}"),
                None => notes,
            };
        }
        let mut values = self
            .members()
            .filter_map(|lane| self.at(lane, t).map(|(_, v)| v));
        let Some(first) = values.next() else {
            return "—".into();
        };
        let (lo, hi) = values.fold((first, first), |(lo, hi), v| (lo.min(v), hi.max(v)));
        if lo == hi {
            self.lane.kind.display(lo)
        } else {
            format!("{lo:.0}…{hi:.0}")
        }
    }
    fn keys(&self, p: &Painter, r: Rect) {
        let notes = self.notes();
        let (lo, hi) = notes.clone().fold((127., 0.), |(lo, hi): (f32, f32), n| {
            (lo.min(n.key as f32), hi.max(n.key as f32))
        });
        let gap = (r.height() / (hi - lo + 1.).max(5.)).min(24.);
        if !self.compact && r.left() - p.clip_rect().left() >= 78. {
            let mut previous = f32::INFINITY;
            for k in lo as u8..=hi as u8 {
                let y = r.center().y - (k as f32 - (lo + hi) * 0.5) * gap;
                if previous - y >= 16. {
                    previous = y;
                    p.hline(r.x_range(), y, (1., self.inks.grid));
                    p.text(
                        pos2(r.left() - 7., y),
                        Align2::RIGHT_CENTER,
                        decoder::note(k),
                        FontId::monospace(12.),
                        self.inks.dim,
                    );
                }
            }
        }
        let p = p.with_clip_rect(r);
        for n in notes {
            let x = self.window.x(r, n.start).max(r.left());
            let stop = self
                .window
                .x(r, n.stop.unwrap_or(self.window.end))
                .min(r.right());
            let y = r.center().y - ((n.key as f32) - (lo + hi) * 0.5) * gap;
            let rect = Rect::from_min_size(
                pos2(x, y - gap * 0.43),
                vec2((stop - x - 1.).max(1.5), (gap * 0.86).max(1.5)),
            );
            p.rect_filled(
                rect,
                2.,
                self.voice_color(n.ch)
                    .gamma_multiply(if gap >= 17. && rect.width() > 37. {
                        1.
                    } else {
                        0.45 + 0.55 * (n.velocity as f32 / 127.)
                    }),
            );
            if gap >= 17. && rect.width() > 37. {
                p.text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    decoder::note(n.key),
                    FontId::monospace(12.),
                    self.inks.bg,
                );
            }
        }
    }
    fn velocity(&self, p: &Painter, r: Rect) {
        for lane in self.members() {
            let ink = self.voice_color(lane.ch.unwrap_or_default());
            for (t, v) in self.samples(lane) {
                let x = self.window.x(r, t);
                let y = r.bottom() - r.height() * v / 127.;
                p.vline(x, y..=r.bottom(), Stroke::new(2., ink));
                p.circle_filled(pos2(x, y), 2., ink);
            }
        }
    }
    fn trace(&self, p: &Painter, r: Rect) {
        let kind = self.lane.kind;
        let (lo, hi) = if kind == Kind::Clock {
            let (a, b) = self
                .samples(self.lane)
                .fold((f32::MAX, 0f32), |(a, b), (_, v)| (a.min(v), b.max(v)));
            if b == 0. {
                return;
            }
            (a - 0.05, b + 0.05)
        } else {
            kind.range()
        };
        if !self.compact {
            self.range_labels(p, r, kind, lo, hi);
        }
        let p = p.with_clip_rect(r);
        let y = |v: f32| r.bottom() - r.height() * (v - lo) / (hi - lo);
        let base = y(0.).clamp(r.top(), r.bottom());
        p.hline(r.x_range(), base, Stroke::new(1., self.inks.dim));
        let mut values = self.samples(self.lane).peekable();
        // A shared mesh avoids anti-aliased seams between adjacent steps.
        let mut fill = egui::Mesh::default();
        let mut paths = Vec::new();
        let mut vertices = Vec::new();
        let positive = self.inks.trace(kind);
        let mut active = positive;
        let mut prev = None;
        while let Some((t, v)) = values.next() {
            let x = self.window.x(r, t).max(r.left());
            let next = values
                .peek()
                .map_or(r.right(), |(next, _)| self.window.x(r, *next));
            let color = if v < 0. {
                self.inks.trace(Kind::Slide)
            } else {
                positive
            };
            let top = y(v);
            if color != active && vertices.len() > 1 {
                paths.push(egui::Shape::line(
                    std::mem::take(&mut vertices),
                    Stroke::new(1.5, active),
                ));
            }
            if let Some(py) = prev
                && vertices.is_empty()
            {
                vertices.push(pos2(x, py));
            }
            active = color;
            vertices.extend([pos2(x, top), pos2(next, top)]);
            prev = Some(top);
            fill.add_colored_rect(
                Rect::from_two_pos(pos2(x, top), pos2(next, base)),
                color.gamma_multiply(0.26),
            );
        }
        p.add(egui::Shape::mesh(fill));
        p.extend(paths);
        if vertices.len() > 1 {
            p.add(egui::Shape::line(vertices, Stroke::new(1.5, active)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chord_count_and_expression_ranges_respect_the_time_and_instrument() {
        let mut h = History::default();
        let lane = |ch, kind| Lane {
            source: "keys".into(),
            ch: Some(ch),
            kind,
        };
        for ch in 1..=6 {
            h.key("keys".into(), ch, 0., 60 + ch as u8, 90);
            h.point(lane(ch, Kind::Pressure), 0., ch as f32 * 10.);
        }
        h.key("keys".into(), 3, 1., 63, 0);
        h.key("bass".into(), 3, 0., 34, 64);
        h.point(lane(6, Kind::Pressure), 1., 95.);
        let read = |kind: Kind, t| {
            let lanes: Vec<_> = h
                .lanes
                .keys()
                .filter(|l| l.kind == kind && l.source.as_ref() == "keys")
                .collect();
            let graph = Graph {
                inks: &Inks::default(),
                history: &h,
                lane: lanes[0],
                peers: &lanes[1..],
                merged: true,
                compact: true,
                window: Window {
                    end: 2.,
                    span: 2.,
                    cursor: None,
                },
            };
            graph.readout(Some(t))
        };
        assert_eq!(read(Kind::Keys, 0.8), "6 notes");
        assert_eq!(read(Kind::Keys, 1.), "5 notes");
        assert_eq!(read(Kind::Pressure, 0.5), "10…60");
        assert_eq!(read(Kind::Pressure, 1.), "10…95");
    }

    #[test]
    fn chord_readout_tracks_note_off_and_silence_instead_of_last_trigger() {
        let mut h = History::default();
        h.key("a".into(), 0, 0., 60, 90);
        h.key("a".into(), 1, 0., 62, 50);
        h.key("a".into(), 0, 0.5, 64, 100);
        h.key("a".into(), 0, 1., 64, 0);
        h.key("a".into(), 0, 1.5, 60, 0);
        let lane = Lane {
            source: "a".into(),
            ch: Some(0),
            kind: Kind::Keys,
        };
        let g = Graph {
            inks: &Inks::default(),
            history: &h,
            lane: &lane,
            peers: &[],
            merged: false,
            compact: false,
            window: Window {
                end: 2.,
                span: 2.,
                cursor: None,
            },
        };
        assert_eq!(g.readout(Some(0.7)), "E4 C4");
        assert_eq!(g.readout(Some(1.)), "C4");
        assert_eq!(g.readout(Some(1.55)), "—");
    }

    #[test]
    fn merged_chord_at_cursor_includes_member_notes_until_manager_releases_pedal() {
        let mut scope = super::super::Scope::default();
        let mut port = decoder::Port::default();
        let source = "keyboard".into();
        for (i, bytes) in [
            [0xb0, 101, 0],
            [0xb0, 100, 6],
            [0xb0, 6, 3],
            [0x91, 60, 95],
            [0x92, 64, 90],
            [0x93, 67, 80],
            [0xb0, 64, 127],
            [0x83, 67, 0],
            [0xb0, 64, 0],
        ]
        .iter()
        .enumerate()
        {
            let d = port.parse(bytes, i as u64);
            scope.track(&source, i as f64, i as u64, bytes, d.channel, &port);
        }
        let h = &scope.history;
        let lanes: Vec<_> = h
            .lanes
            .keys()
            .filter(|lane| lane.kind == Kind::Keys)
            .collect();
        let graph = Graph {
            inks: &Inks::default(),
            history: h,
            lane: lanes[0],
            peers: &lanes[1..],
            merged: true,
            compact: true,
            window: Window {
                end: 9.,
                span: 9.,
                cursor: None,
            },
        };
        assert_eq!(graph.readout(Some(4.5)), "E4 C4");
        assert_eq!(graph.readout(Some(7.5)), "C\nG4 E4 C4");
        assert_eq!(graph.readout(None), "E4 C4");
    }
}
