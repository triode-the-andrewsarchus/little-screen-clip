use super::{
    Align2, Board, Ink, Studio,
    harmony::{self, Context, Layer},
};
use clip_timeline::{Note, Project};
use egui::{Mesh, Rect, Sense, Shape, Stroke, Ui, UiBuilder, pos2, vec2};

impl Studio {
    pub(super) fn draw_roll(
        &mut self,
        ui: &mut Ui,
        b: Board<'_>,
        project: &Project,
        ink: Ink,
        proposal: Option<&Note>,
    ) {
        let Some(c) = self
            .roll
            .harmony
            .guide(project, b.id, self.live.take_layer(b.id))
        else {
            return;
        };
        let axis = b.axis;
        let mut plane = ui.new_child(UiBuilder::new().id_salt("note-body").max_rect(axis.rect));
        plane.shrink_clip_rect(axis.rect);
        let hover = ui
            .input(|i| i.pointer.hover_pos())
            .filter(|p| axis.rect.contains(*p));
        let time = hover.map_or_else(|| b.clock.beat(self.cursor), |p| b.beat(p.x));
        let mut touched = None;
        let h = hover.map(|p| b.key(p.y));
        let (lo, hi) = b.beats();
        let general = c.own.seq.grid.stops(lo, hi, b.step, None);
        for key in b.key(b.keys.bottom())..=b.key(b.keys.top()) {
            let row = Row {
                b,
                key,
                ink,
                guide: &c,
                time,
                hover: h == Some(key),
            };
            row.grid(&plane, &general);
            let r = ui.interact(
                row.rect().intersect(b.keys),
                ui.make_persistent_id(("piano-key", key)),
                Sense::click(),
            );
            row.key(ui, key == self.roll.key, r.hovered());
            if r.clicked() || r.secondary_clicked() {
                touched = Some((key, r.secondary_clicked()));
            }
        }
        for &id in &self.roll.harmony.ghosts {
            if id == b.id {
                continue;
            }
            if let Some(layer) = self.roll.harmony.layer(project, id) {
                self.ribbons(
                    &plane,
                    &Score {
                        b,
                        c: &c,
                        layer,
                        ink,
                        ghost: Some(if c.reference == harmony::Reference::Track(id) {
                            ink.focus.gamma_multiply(0.40)
                        } else {
                            ink.soft.gamma_multiply(0.30)
                        }),
                    },
                );
            }
        }
        let score = Score {
            b,
            c: &c,
            layer: c.own,
            ink,
            ghost: None,
        };
        self.ribbons(&plane, &score);
        if let Some(note) = proposal
            && note.end() > lo
            && note.beat < hi
        {
            score.note(&plane, note, Style::Proposal, &mut 4096);
        }
        if let Some(layer) = c.recording {
            self.ribbons(
                &plane,
                &Score {
                    b,
                    c: &c,
                    layer,
                    ink,
                    ghost: None,
                },
            );
        }
        self.roll.draw_selection(&plane, b, ink);
        if let Some((key, right)) = touched {
            self.roll.key = key;
            if right {
                self.modify_track(b.id, |t| {
                    let steps = t.sequence.tuning.cents.len() - 1;
                    let degree = t.sequence.scale.degree(key.into(), steps);
                    super::controls::toggle_degree(&mut t.sequence.scale, degree, steps);
                });
            } else {
                self.audition_key(b.id, key, self.roll.velocity);
            }
        }
    }

    fn ribbons(&self, ui: &Ui, score: &Score<'_>) {
        let (lo, hi) = score.b.beats();
        let mut budget = 160_000usize;
        for n in &score.layer.seq.notes {
            let release = score.layer.guide.bends.release(n);
            if release <= lo || n.beat >= hi || budget == 0 || score.offscreen(n, lo) {
                continue;
            }
            if release > n.end() && n.end() < hi {
                score.note(ui, n, Style::Pedal, &mut budget);
            }
            if n.end() <= lo {
                continue;
            }
            let selected = score.ghost.is_none() && self.roll.selected.contains(&n.id);
            score.note(
                ui,
                n,
                if selected {
                    Style::Selected
                } else {
                    Style::Normal
                },
                &mut budget,
            );
        }
    }
}

struct Row<'a> {
    b: Board<'a>,
    key: u8,
    ink: Ink,
    guide: &'a Context<'a>,
    time: f64,
    hover: bool,
}
impl Row<'_> {
    fn rect(&self) -> Rect {
        Rect::from_center_size(
            pos2(self.b.keys.center().x, self.b.y(self.key as f64)),
            vec2(self.b.keys.width(), self.b.row),
        )
    }
    fn role(&self) -> (bool, bool) {
        let seq = self.guide.own.seq;
        let steps = seq.tuning.cents.len() - 1;
        let root = self.guide.show_scale && seq.scale.degree(self.key.into(), steps) == 0;
        (root, self.guide.scale_weight(self.key as f64) > 0.)
    }
    fn key(&self, ui: &Ui, picked: bool, over: bool) {
        let s = self.guide.own.seq;
        let (root, active) = self.role();
        let p = ui.painter().with_clip_rect(self.b.keys);
        let r = self.rect().shrink2(vec2(0., 0.45));
        let black = s.tuning.cents.len() == 13 && matches!(self.key % 12, 1 | 3 | 6 | 8 | 10);
        let tint = if black {
            self.ink.canvas
        } else {
            self.ink.raised
        };
        let fill = if over || self.hover || picked {
            tint.lerp_to_gamma(self.ink.focus, 0.3)
        } else if root {
            tint.lerp_to_gamma(self.ink.focus, 0.14)
        } else {
            tint
        };
        p.rect_filled(r, 1, fill);
        let color = if root {
            self.ink.focus
        } else if active {
            self.ink.text
        } else {
            self.ink.dim
        };
        if r.intersect(self.b.keys).height() < 13. {
            return;
        }
        let key = harmony::name(&s.tuning, self.key);
        let name = s
            .layers
            .iter()
            .find(|l| l.root == self.key)
            .map(|l| format!("{key}  {}", l.name));
        let mut label = r.shrink2(vec2(7., 0.));
        let pitch = self.guide.own.entry(self.key, self.time);
        if let Some(iv) = self.guide.interval(None, self.time, pitch) {
            let row = self.guide.projection.row(pitch, self.key);
            let tint = self.guide.color(self.ink, Some(iv), row);
            let end = label.max.x;
            label.max.x = label.max.x.min((label.min.x + 38.).max(end - 98.));
            let guide = Rect::from_x_y_ranges(label.right() + 2.0..=end, label.y_range());
            p.with_clip_rect(guide).text(
                guide.right_center(),
                Align2::RIGHT_CENTER,
                iv.label(),
                egui::FontId::monospace(10.5),
                crate::ui_ext::trace_ink(fill, tint),
            );
            p.vline(r.right() - 2., r.y_range(), (3., tint));
        }
        p.with_clip_rect(label).text(
            label.left_center(),
            Align2::LEFT_CENTER,
            name.unwrap_or(key),
            egui::FontId::proportional(12.),
            crate::ui_ext::trace_ink(fill, color),
        );
    }
    fn grid(&self, ui: &Ui, general: &[f64]) {
        let (root, in_scale) = self.role();
        let r = Rect::from_x_y_ranges(self.b.axis.rect.x_range(), self.rect().y_range());
        let p = ui.painter();
        let mut fill = if root {
            self.ink.canvas.lerp_to_gamma(self.ink.focus, 0.19)
        } else if in_scale {
            self.ink.panel.lerp_to_gamma(self.ink.text, 0.028)
        } else {
            self.ink.canvas
        };
        if self.hover {
            let pitch = self.guide.own.entry(self.key, self.time);
            fill = fill.lerp_to_gamma(
                self.guide.color(
                    self.ink,
                    self.guide.interval(None, self.time, pitch),
                    self.guide.projection.row(pitch, self.key),
                ),
                0.23,
            );
        }
        p.rect_filled(r.shrink2(vec2(0., 0.35)), 0, fill);
        let grid = &self.guide.own.seq.grid;
        let own;
        let stops = if grid.groups().iter().any(|g| g.key == Some(self.key)) {
            let (lo, hi) = self.b.beats();
            own = grid.stops(lo, hi, self.b.step, Some(self.key));
            &own
        } else {
            general
        };
        let mut last = f32::NEG_INFINITY;
        for &beat in stops {
            let x = self.b.x(beat);
            if x <= last + 2. {
                continue;
            }
            let major = (beat - beat.round()).abs() < 1e-7;
            let line = self
                .ink
                .text
                .gamma_multiply(if major { 0.22 } else { 0.081 });
            p.vline(x, r.y_range(), (1., line));
            last = x;
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Style {
    Normal,
    Selected,
    Proposal,
    Pedal,
}

struct Score<'a> {
    b: Board<'a>,
    c: &'a Context<'a>,
    layer: Layer<'a>,
    ink: Ink,
    ghost: Option<egui::Color32>,
}
impl Score<'_> {
    fn y(&self, n: &Note, time: f64) -> f32 {
        let pitch = self.layer.pitch(n, time);
        self.b.y(self.c.projection.row(pitch, n.key))
    }

    fn offscreen(&self, n: &Note, lo: f64) -> bool {
        n.pitch.points.is_empty()
            && n.sustained.is_empty()
            && self.layer.guide.bends.breakpoints(n.channel).is_empty()
            && self.layer.guide.bends.breakpoints(0).is_empty()
            && !self
                .b
                .axis
                .rect
                .expand(self.b.row)
                .y_range()
                .contains(self.y(n, n.beat.max(lo)))
    }

    /// Sample both bends in physical pitch, with explicit stops at curve
    /// knots, note changes and channel events. Two sides of a step may have
    /// different colors even at the same horizontal position.
    fn times(&self, n: &Note, limit: usize, style: Style) -> Vec<f64> {
        let (a, b) = self.b.beats();
        let (lo, hi) = if style == Style::Pedal {
            (
                n.end().next_down().max(a),
                self.layer.guide.bends.release(n).min(b),
            )
        } else {
            (n.beat.max(a), n.end().min(b))
        };
        let count = (((self.b.x(hi) - self.b.x(lo)) / 4.).ceil() as usize)
            .clamp(1, 4096)
            .min(limit.max(1));
        let mut times: Vec<_> = (0..=count)
            .map(|i| lo + (hi - lo) * i as f64 / count as f64)
            .collect();
        knots(&mut times, self.layer, n, lo, hi);
        if self.ghost.is_none()
            && let Some(other) = self.c.other
        {
            let mut at = lo;
            for stop in other.guide.transitions(lo, hi).take(2048).chain([hi]) {
                if let Some(idx) = other.guide.sounding(at) {
                    knots(&mut times, other, &other.seq.notes[idx], at, stop);
                }
                if stop != hi {
                    times.extend([stop.next_down(), stop]);
                }
                at = stop;
            }
        } else if self.ghost.is_none()
            && let Some((layer, note)) = self.c.anchor(Some(n), lo)
        {
            knots(&mut times, layer, note, lo, hi);
        }
        times.sort_unstable_by(f64::total_cmp);
        times.dedup();
        times
    }
    fn note(&self, ui: &Ui, n: &Note, style: Style, budget: &mut usize) {
        let mut path = Mesh::default();
        let mut top = vec![];
        let mut bottom = vec![];
        let mut line = vec![];
        let d = self.b.row
            * match style {
                Style::Pedal => 0.11,
                _ if self.ghost.is_some() => 0.26,
                _ => 0.39,
            };
        let outline = matches!(style, Style::Proposal | Style::Selected);
        let times = self.times(n, *budget, style);
        *budget = budget.saturating_sub(times.len());
        for (i, &beat) in times.iter().enumerate() {
            let pitch = self.layer.pitch(n, beat);
            let row = self.c.projection.row(pitch, n.key);
            let center = pos2(self.b.x(beat), self.b.y(row));
            let (color, half) = if let Some(ghost) = self.ghost {
                (ghost, d)
            } else {
                let interval = self.c.interval(Some(n), beat, pitch);
                (
                    self.c.color(self.ink, interval, row),
                    d - self.c.inset(interval, d),
                )
            };
            let a = center - vec2(0., half);
            let b = center + vec2(0., half);
            path.colored_vertex(a, color);
            path.colored_vertex(b, color);
            let k = 2 * i as u32;
            if i > 0 {
                path.add_triangle(k - 2, k - 1, k);
                path.add_triangle(k - 1, k, k + 1);
            }
            if outline {
                top.push(a);
                bottom.push(b);
            }
            line.push(center);
        }
        connect_bends(&mut path, &line, d);
        if matches!(style, Style::Proposal | Style::Pedal) {
            let opacity = if style == Style::Pedal { 0.67 } else { 0.48 };
            for v in &mut path.vertices {
                v.color = v.color.gamma_multiply(opacity);
            }
        }
        let onset = path.vertices[0].color;
        let first_half = line[0].y - path.vertices[0].pos.y;
        ui.painter().add(Shape::mesh(path));
        if self.ghost.is_some() || style == Style::Pedal {
            return;
        }
        if outline {
            top.extend(bottom.into_iter().rev());
            if style == Style::Proposal {
                ui.painter().add(Shape::closed_line(
                    top,
                    Stroke::new(1., self.ink.text.gamma_multiply(0.78)),
                ));
                return;
            }
            ui.painter()
                .add(Shape::closed_line(top, Stroke::new(1.4, self.ink.text)));
        }
        self.detail(ui, n, line, first_half, onset);
    }
    fn detail(&self, ui: &Ui, n: &Note, line: Vec<egui::Pos2>, half: f32, onset: egui::Color32) {
        let p = ui.painter();
        let start = line[0];
        let end = line.last().unwrap().x;
        let has_curve =
            !n.pitch.points.is_empty() || line.iter().any(|p| (p.y - start.y).abs() > 0.2);
        let dark = self.ink.canvas;
        if has_curve {
            p.add(Shape::line(
                line,
                Stroke::new(1., dark.gamma_multiply(0.78)),
            ));
        } else if end - start.x > 35. && self.b.row >= 16. {
            p.text(
                start + vec2(6., 0.),
                Align2::LEFT_CENTER,
                harmony::name(&self.layer.seq.tuning, n.key),
                egui::FontId::monospace(10.5),
                crate::ui_ext::trace_ink(onset, dark),
            );
        }
        if end - start.x > 5. {
            let amplitude = 2. * half * n.velocity;
            p.vline(
                start.x + 2.,
                start.y + half - amplitude..=start.y + half,
                (2., dark.gamma_multiply(0.74)),
            );
        }
    }
}

// A stepped channel bend gives two vertices the same x. The triangles
// between those samples have zero area. Draw a narrow spine, leaving the
// note edges and the time of the jump unchanged.
fn connect_bends(path: &mut Mesh, line: &[egui::Pos2], half: f32) {
    for (i, pair) in line.windows(2).enumerate() {
        let [a, b] = [pair[0], pair[1]];
        if (b.x - a.x).abs() > 1. || (b.y - a.y).abs() < half {
            continue;
        }
        let x = (a.x + b.x) * 0.5;
        let width = (half * 0.3).clamp(1., 2.5);
        let color = path.vertices[2 * i + 2].color;
        path.add_colored_rect(
            Rect::from_two_pos(pos2(x - width, a.y), pos2(x + width, b.y)),
            color,
        );
    }
}

pub(super) fn knots(out: &mut Vec<f64>, layer: Layer<'_>, note: &Note, lo: f64, hi: f64) {
    if out.len() > 8192 {
        return;
    }
    for p in &note.pitch.points {
        let beat = note.beat + note.length * p.time;
        if beat > lo && beat <= hi {
            // The stored phase and beat need not round-trip, particularly
            // across beat zero. Resolve both sides of each held controller.
            if note.pitch.shape == clip_timeline::Shape::Hold {
                let margin = 4. * f64::EPSILON * (note.beat.abs() + note.length);
                out.extend([(beat - margin).max(lo), (beat + margin).min(hi)]);
            } else {
                out.push(beat);
            }
        }
        if out.len() > 8192 {
            break;
        }
    }
    if !note.sustained.is_empty() && hi >= note.end() {
        let from = note
            .sustained
            .partition_point(|p| note.end() + p.after <= lo);
        let end = hi.min(layer.guide.bends.release(note));
        for p in note.sustained[from..]
            .iter()
            .take_while(|p| note.end() + p.after < end)
            .take(2048)
        {
            let at = note.end() + p.after;
            out.extend([at.next_down(), at]);
        }
    }
    for channel in [
        Some(note.channel),
        (layer.seq.mpe && note.channel != 0).then_some(0),
    ]
    .into_iter()
    .flatten()
    {
        let points = layer.guide.bends.breakpoints(channel);
        let left = points.partition_point(|p| p.time <= lo);
        for point in points[left..].iter().take_while(|p| p.time < hi).take(2048) {
            out.extend([point.time.next_down(), point.time]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_member_pitch_samples_both_sides_of_the_actual_jump() {
        use clip_timeline::{Point, Sequence, pitch::Guide};
        let seq = Sequence::default();
        let guide = Guide::new(&seq);
        let layer = Layer {
            seq: &seq,
            guide: &guide,
        };
        let mut note = Note::new(1, -1., 3., 60, 0.8);
        note.pitch.shape = clip_timeline::Shape::Hold;
        note.pitch.set(Point::new(0., 0.));
        note.pitch.set(Point::new(1. / 3., 118.));
        let mut times = vec![];
        knots(&mut times, layer, &note, -0.5, 1.);
        assert_eq!(times.len(), 2);
        assert!(times[1] - times[0] < 1e-10);
        assert_eq!(layer.pitch(&note, times[0]), 60.);
        assert_eq!(layer.pitch(&note, times[1]), 61.18);
    }

    #[test]
    fn stepped_channel_bends_stay_connected_without_widening_the_whole_note() {
        let mut mesh = Mesh::default();
        let line = [
            pos2(0., 12.),
            pos2(35., 12.),
            pos2(35., 48.),
            pos2(60., 21.),
        ];
        for p in line {
            for dy in [-5., 5.] {
                mesh.colored_vertex(p + vec2(0., dy), egui::Color32::RED);
            }
        }
        connect_bends(&mut mesh, &line, 5.);
        let bridge = &mesh.vertices[8..];
        assert_eq!(bridge.len(), 4);
        assert!(bridge.iter().all(|v| (v.pos.x - 35.).abs() <= 1.5));
        assert!(bridge.iter().any(|v| v.pos.y == 12.));
        assert!(bridge.iter().any(|v| v.pos.y == 48.));
    }
}
