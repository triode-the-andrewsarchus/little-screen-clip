//! Expression traces overlay one another without mixing samples between
//! channels. The same voice color follows a note, its velocity and expression.
use super::*;

impl Kind {
    fn short(self) -> String {
        match self {
            Self::Cc(1) => "CC 1 · Mod".into(),
            Self::Cc(11) => "CC 11 · Expr".into(),
            Self::Cc(n) => format!("CC {n}"),
            Self::Slide => "CC 74".into(),
            Self::Clock => "Clock".into(),
            Self::Poly(n) => format!("PP {}", decoder::note(n)),
            _ => self.name(),
        }
    }
}
impl Graph<'_> {
    pub(super) fn at(&self, lane: &Lane, t: f64) -> Option<(f64, f32)> {
        let points = &self.history.lanes[lane];
        let i = points.partition_point(|(when, _)| *when <= t);
        i.checked_sub(1).map(|index| points[index])
    }

    pub(super) fn caption(&self, p: &Painter, inner: Rect, r: Rect, cursor: Option<f64>) {
        let kind = self.lane.kind;
        let readout = self.readout(cursor);
        let (chord, display) = readout
            .split_once('\n')
            .map_or((None, readout.as_str()), |(symbol, notes)| {
                (Some(symbol), notes)
            });
        if self.compact {
            let left = inner.with_max_x(r.left() - 3.);
            let right = inner.with_min_x(r.right() + 3.);
            let font = FontId::proportional(12.5);
            let full = p.layout_no_wrap(kind.name(), font.clone(), self.inks.trace(kind));
            let label = if full.size().x <= left.width() {
                full
            } else {
                p.layout_no_wrap(kind.short(), font, self.inks.trace(kind))
            };
            let pos = Align2::LEFT_CENTER
                .anchor_size(left.left_center(), label.size())
                .min;
            p.with_clip_rect(left)
                .galley(pos, label, self.inks.trace(kind));
            let size = (right.width() / (0.62 * display.chars().count() as f32)).min(11.5);
            let mut anchor = right.right_center();
            let p = p.with_clip_rect(right);
            if let Some(symbol) = chord {
                p.text(
                    anchor - vec2(0., 9.),
                    Align2::RIGHT_CENTER,
                    symbol,
                    FontId::proportional(15.),
                    self.inks.trace(kind),
                );
                anchor.y += 9.;
            }
            p.text(
                anchor,
                Align2::RIGHT_CENTER,
                display,
                FontId::monospace(size),
                self.inks.text,
            );
        } else {
            let text = if self.peers.is_empty() {
                kind.name()
            } else {
                format!("{}  ·  {} channels", kind.name(), self.peers.len() + 1)
            };
            let width = display.chars().count() as f32 * 9. + 9.;
            p.with_clip_rect(inner.with_max_x(inner.right() - width))
                .text(
                    inner.left_top(),
                    Align2::LEFT_TOP,
                    text,
                    FontId::proportional(14.),
                    self.inks.trace(kind),
                );
            let mut anchor = inner.right_top();
            if let Some(symbol) = chord {
                p.text(
                    anchor,
                    Align2::RIGHT_TOP,
                    symbol,
                    FontId::proportional(15.),
                    self.inks.trace(kind),
                );
                anchor.y += 16.;
            }
            p.text(
                anchor,
                Align2::RIGHT_TOP,
                display,
                FontId::monospace(14.),
                self.inks.text,
            );
        }
    }

    pub(super) fn voice_color(&self, ch: usize) -> Color32 {
        if !self.merged {
            return self.inks.trace(self.lane.kind);
        }
        self.inks.voices[ch]
    }

    pub(super) fn details(&self, ui: &mut Ui, t: f64) {
        ui.strong(format!("{}   ·   {t:.3} s", self.lane.kind.name()));
        if self.lane.kind == Kind::Keys {
            if let Some((symbol, _)) = self.readout(Some(t)).split_once('\n') {
                ui.strong(format!("Chord · {symbol}"));
            }
            for note in self
                .notes()
                .filter(|n| n.start <= t && n.stop.is_none_or(|end| end > t))
                .take(16)
            {
                ui.colored_label(
                    self.voice_color(note.ch),
                    format!(
                        "Ch {}    {}    velocity {}",
                        note.ch + 1,
                        decoder::note(note.key),
                        note.velocity
                    ),
                );
            }
        } else {
            for lane in self.members() {
                if let (Some(ch), Some((_, v))) = (lane.ch, self.at(lane, t)) {
                    ui.colored_label(
                        self.voice_color(ch),
                        format!("Ch {}    {}", ch + 1, lane.kind.display(v)),
                    );
                }
            }
        }
        if matches!(self.lane.kind, Kind::Parameter(..) | Kind::Pair(_)) {
            ui.weak("14-bit range   0–16383");
        }
    }

    pub(super) fn expression(&self, p: &Painter, r: Rect) {
        let kind = self.lane.kind;
        let (lo, hi) = kind.range();
        if !self.compact {
            self.range_labels(p, r, kind, lo, hi);
        }
        let p = p.with_clip_rect(r);
        let y = |v| egui::remap_clamp(v, lo..=hi, r.bottom()..=r.top());
        if lo < 0. {
            p.hline(r.x_range(), y(0.), (1., self.inks.dim));
        }
        for lane in self.members() {
            let mut path = Vec::new();
            let mut prev = None;
            for (t, v) in self.samples(lane) {
                let x = self.window.x(r, t).max(r.left());
                if let Some(old) = prev {
                    path.push(pos2(x, y(old)));
                }
                path.push(pos2(x, y(v)));
                prev = Some(v);
            }
            if let Some(last) = prev {
                path.push(pos2(r.right(), y(last)));
                p.add(egui::Shape::line(
                    path,
                    Stroke::new(1.5, self.voice_color(lane.ch.unwrap_or_default())),
                ));
            }
        }
    }
}
