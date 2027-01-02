use super::{Board, Id, Ink, Note, Sequence, Studio};
use clip_timeline::{Curve, Point, Shape as Interpolation};
use egui::{
    ComboBox, DragValue, PointerButton, Pos2, Rect, Sense, Shape, Ui, UiBuilder, pos2, vec2,
};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Lane {
    Velocity,
    Lift,
    Pitch,
    Pressure,
    Timbre,
}
impl Lane {
    fn title(self) -> &'static str {
        match self {
            Self::Velocity => "Velocity",
            Self::Lift => "Lift",
            Self::Pitch => "Pitch bend",
            Self::Pressure => "Pressure",
            Self::Timbre => "Timbre",
        }
    }
    fn stem(self, n: &Note) -> Option<(f64, f32)> {
        match self {
            Self::Velocity => Some((n.beat, n.velocity)),
            Self::Lift => Some((n.end(), n.release as f32 / 127.)),
            _ => None,
        }
    }
    fn write_value(self, n: &mut Note, value: u8) {
        if self == Self::Lift {
            n.release = value;
        } else {
            n.velocity = value.max(1) as f32 / 127.;
        }
    }
    fn curve(self, n: &Note) -> &Curve {
        match self {
            Self::Pitch => &n.pitch,
            Self::Pressure => &n.pressure,
            Self::Timbre => &n.timbre,
            Self::Velocity | Self::Lift => unreachable!(),
        }
    }
    fn curve_mut(self, n: &mut Note) -> &mut Curve {
        match self {
            Self::Pitch => &mut n.pitch,
            Self::Pressure => &mut n.pressure,
            Self::Timbre => &mut n.timbre,
            Self::Velocity | Self::Lift => unreachable!(),
        }
    }
}
pub(super) struct Stroke {
    note: Id,
    prior: Point,
    handle: bool,
}

#[derive(PartialEq)]
enum Mark {
    Dim,
    Selected,
    Focus,
    Live,
}

struct Plot<'a> {
    b: Board<'a>,
    ink: Ink,
    lane: Lane,
    r: Rect,
    span: f32,
}
impl Plot<'_> {
    fn y(&self, value: f32) -> f32 {
        let t = if self.lane == Lane::Pitch {
            0.5 + value / (self.span * 2.)
        } else {
            value
        };
        self.r.bottom() - self.r.height() * t
    }
    fn value(&self, y: f32) -> f32 {
        let t = ((self.r.bottom() - y) / self.r.height()).clamp(0., 1.);
        if self.lane == Lane::Pitch {
            (2. * t - 1.) * self.span
        } else {
            t
        }
    }
    fn at(&self, n: &Note, p: &Point) -> Pos2 {
        pos2(self.b.x(n.beat + n.length * p.time), self.y(p.value))
    }
    fn line(&self, ui: &Ui, n: &Note, style: Mark) {
        let focus = style == Mark::Focus;
        let r = Rect::from_x_y_ranges(self.b.x(n.beat)..=self.b.x(n.end()), self.r.y_range());
        let p = ui.painter().with_clip_rect(self.r.expand(3.));
        let color = match style {
            Mark::Focus => self.ink.focus,
            Mark::Selected => self.ink.warm,
            Mark::Live => self.ink.red,
            Mark::Dim => self.ink.soft.gamma_multiply(0.46),
        };
        if let Some((beat, amount)) = self.lane.stem(n) {
            let pt = pos2(self.b.x(beat), self.y(amount));
            p.vline(pt.x, pt.y..=r.bottom(), (3., color));
            p.circle_filled(pt, 3.2, color);
            if style != Mark::Dim {
                p.hline(r.x_range(), pt.y, (1., color.gamma_multiply(0.65)));
            }
            return;
        }
        let curve = self.lane.curve(n);
        if focus {
            p.rect_filled(r, 0, color.gamma_multiply(0.095));
            p.vline(r.left(), r.y_range(), (1., color));
            p.vline(r.right(), r.y_range(), (1., color));
        }
        let mut pts = vec![pos2(r.left(), self.y(curve.at(0., 0.)))];
        for point in &curve.points {
            let xy = self.at(n, point);
            if curve.shape == Interpolation::Hold {
                pts.push(pos2(xy.x, pts.last().unwrap().y));
            }
            if focus {
                p.circle_filled(xy, 2.8, color);
            }
            pts.push(xy);
        }
        pts.push(pos2(r.right(), self.y(curve.at(1., 0.))));
        p.add(Shape::line(pts, (if focus { 2. } else { 1. }, color)));
    }
    fn target<'a>(
        &self,
        pos: Pos2,
        s: &'a Sequence,
        selected: Option<&'a Note>,
    ) -> Option<&'a Note> {
        let distance = |n: &Note| {
            if let Some((at, _)) = self.lane.stem(n) {
                (self.b.x(at) - pos.x).abs()
            } else {
                (self.b.x(n.beat) - pos.x)
                    .max(pos.x - self.b.x(n.end()))
                    .max(0.)
            }
        };
        if let Some(n) = selected
            && distance(n) <= 4.
        {
            return Some(n);
        }
        s.notes
            .iter()
            .filter(|n| distance(n) < 8.)
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))
    }
    fn point(&self, n: &Note, pos: Pos2, snap: bool) -> Point {
        let at = n.phase(self.b.beat(pos.x));
        let mut v = self.value(pos.y);
        if self.lane == Lane::Pitch && snap {
            v = (v / 100.).round() * 100.;
        }
        Point::new(at, v)
    }
}

impl Studio {
    pub(super) fn expression(
        &mut self,
        ui: &mut Ui,
        b: Board<'_>,
        s: &Sequence,
        r: Rect,
        ink: Ink,
    ) {
        ui.painter().rect_filled(r, 1, ink.canvas);
        ui.painter().hline(r.x_range(), r.top(), (1., ink.line));
        let controls = Rect::from_x_y_ranges(b.keys.x_range(), r.y_range()).shrink2(vec2(4., 2.));
        self.lane_menu(ui, b.id, s, controls);
        let rect = Rect::from_x_y_ranges(b.axis.rect.x_range(), r.y_range());
        let plot = Plot {
            b,
            ink,
            lane: self.roll.lane,
            r: rect.shrink2(vec2(0., 6.)),
            span: self.roll.bend_view,
        };
        let p = ui.painter();
        p.hline(
            rect.x_range(),
            plot.y(0.),
            (1., ink.soft.gamma_multiply(0.60)),
        );
        let (lo, hi) = b.beats();
        let visible = |n: &&Note| n.end() >= lo && n.beat <= hi;
        for n in s
            .notes
            .iter()
            .filter(visible)
            .filter(|n| Some(n.id) != self.roll.primary)
        {
            let style = if self.roll.selected.contains(&n.id) {
                Mark::Selected
            } else {
                Mark::Dim
            };
            plot.line(ui, n, style);
        }
        if let Some(n) = self.roll.primary(s) {
            plot.line(ui, n, Mark::Focus);
        }
        if let Some((take, _)) = self.live.take_layer(b.id) {
            for note in take.notes.iter().filter(visible) {
                plot.line(ui, note, Mark::Live);
            }
        }
        let resp = ui.interact(
            rect,
            ui.make_persistent_id("expression"),
            Sense::click_and_drag(),
        );
        let Some(pos) = resp.interact_pointer_pos().or_else(|| resp.hover_pos()) else {
            return;
        };
        let active = resp.is_pointer_button_down_on()
            || resp.clicked()
            || resp.drag_stopped()
            || resp.secondary_clicked();
        match plot.lane {
            Lane::Velocity | Lane::Lift => self.velocities(ui, s, &plot, pos, active),
            _ => self.expression_edit(ui, s, &plot, pos, active),
        }
    }
    fn lane_menu(&mut self, ui: &mut Ui, id: Id, s: &Sequence, r: Rect) {
        let mut panel = ui.new_child(UiBuilder::new().max_rect(r).id_salt("lane"));
        panel.shrink_clip_rect(r);
        panel.spacing_mut().item_spacing = vec2(3., 2.);
        panel.spacing_mut().interact_size.y = 20.;
        let lane = &mut self.roll.lane;
        panel.horizontal(|ui| {
            ComboBox::from_id_salt("expression")
                .width(99.)
                .selected_text(lane.title())
                .show_ui(ui, |ui| {
                    for l in [
                        Lane::Velocity,
                        Lane::Lift,
                        Lane::Pitch,
                        Lane::Pressure,
                        Lane::Timbre,
                    ] {
                        ui.selectable_value(lane, l, l.title());
                    }
                })
                .response
                .accessible_name("Note expression lane");
            if !matches!(*lane, Lane::Velocity | Lane::Lift)
                && ui
                    .small_button("Reset")
                    .on_hover_text("Clear this curve on selected notes")
                    .clicked()
            {
                let selected = &self.roll.selected;
                if let Some(t) = self.doc.track(id) {
                    for n in t
                        .sequence
                        .notes
                        .iter_mut()
                        .filter(|n| selected.contains(&n.id))
                    {
                        lane.curve_mut(n).points.clear();
                    }
                }
            }
        });
        if *lane == Lane::Pitch {
            panel
                .add(
                    DragValue::new(&mut self.roll.bend_view)
                        .prefix("View ±")
                        .suffix("¢")
                        .range(10.0..=9600.)
                        .speed(5.),
                )
                .on_hover_text("Zoom bend display. Shift snaps to semitones.");
        }
        let lane = *lane;
        let Some(n) = self.roll.primary(s) else {
            if let Some((take, _)) = self.live.take_layer(id)
                && let Some(latest) = take.notes.last()
            {
                let value = match lane.stem(latest) {
                    Some((_, v)) => format!("{:.0} / 127", 127. * v),
                    None => format!(
                        "{:+.2}{}",
                        lane.curve(latest).at(1., 0.),
                        if lane == Lane::Pitch { "¢" } else { "" }
                    ),
                };
                panel.label(format!("Take   ·   {value}"));
            } else {
                panel.weak("Select a note");
            }
            return;
        };
        self.note_fields(&mut panel, id, n);
    }
    fn note_fields(&mut self, panel: &mut Ui, id: Id, n: &Note) {
        let mut cents = n.cents;
        let lane = self.roll.lane;
        let lift = lane == Lane::Lift;
        let (mut velocity, title, help) = if lift {
            (n.release, "Lift ", "Note-off velocity")
        } else {
            ((n.velocity * 127.).round() as u8, "V ", "Note velocity")
        };
        let mut length = n.length;
        let mut vel_changed = false;
        panel.horizontal_wrapped(|ui| {
            vel_changed = ui
                .add(
                    DragValue::new(&mut velocity)
                        .prefix(title)
                        .range(u8::from(!lift)..=127),
                )
                .on_hover_text(help)
                .changed();
            ui.add(
                DragValue::new(&mut cents)
                    .suffix("¢")
                    .range(-9600.0..=9600.)
                    .speed(0.2),
            )
            .on_hover_text("Independent pitch offset in cents");
            ui.add(
                DragValue::new(&mut length)
                    .prefix("Gate ")
                    .range(0.00001..=99999.)
                    .speed(0.01)
                    .max_decimals(6),
            )
            .on_hover_text("Length in beats");
        });
        if (vel_changed || cents != n.cents || length != n.length)
            && let Some(t) = self.doc.track(id)
        {
            for note in t
                .sequence
                .notes
                .iter_mut()
                .filter(|note| self.roll.selected.contains(&note.id))
            {
                if vel_changed {
                    lane.write_value(note, velocity);
                    if !lift {
                        self.roll.velocity = note.velocity;
                    }
                }
                if cents != n.cents {
                    note.cents = cents;
                    t.sequence.mpe = true;
                }
                if length != n.length {
                    note.length = length;
                }
            }
        }
    }
    fn velocities(&mut self, ui: &Ui, s: &Sequence, plot: &Plot<'_>, pos: Pos2, active: bool) {
        let lift = plot.lane == Lane::Lift;
        let level = plot.value(pos.y);
        let raw = (level * 127.).round() as u8;
        self.roll.detail = format!(
            "{} {}   ·   Sweep stems or hold Shift for the selection",
            if lift {
                "Lift at note end"
            } else {
                "Velocity at onset"
            },
            raw
        );
        if !active {
            return;
        }
        let vel = raw.max(1) as f32 / 127.;
        let (first, all) = ui.input(|i| (i.pointer.primary_pressed(), i.modifiers.shift));
        let target = plot.target(pos, s, self.roll.primary(s));
        if first
            && !all
            && let Some(n) = target
        {
            self.roll.pick(n.id);
        }
        let from = self.roll.stroke.as_ref().map_or(pos.x, |p| p.prior.value);
        let (lo, hi) = (from.min(pos.x), from.max(pos.x));
        if let Some(t) = self.doc.track(plot.b.id) {
            for n in &mut t.sequence.notes {
                let x = plot.b.x(plot.lane.stem(n).unwrap().0);
                let matches = if all {
                    self.roll.selected.contains(&n.id)
                } else {
                    target.is_some_and(|v| v.id == n.id) || (lo < hi && x >= lo && x <= hi)
                };
                if matches {
                    plot.lane.write_value(n, raw);
                }
            }
        }
        if !lift {
            self.roll.velocity = vel;
        }
        self.roll.stroke = Some(Stroke {
            note: 0,
            prior: Point::new(0., pos.x),
            handle: false,
        });
    }
    fn expression_edit(&mut self, ui: &Ui, s: &Sequence, plot: &Plot<'_>, pos: Pos2, active: bool) {
        self.roll.detail="Drag a point or draw a curve. Right-click removes a point. Shift snaps bends to semitones.".into();
        let Some(n) = self
            .roll
            .stroke
            .as_ref()
            .and_then(|g| s.notes.iter().find(|n| n.id == g.note))
            .or_else(|| plot.target(pos, s, self.roll.primary(s)))
        else {
            return;
        };
        let lane = plot.lane;
        let (erase, snap) = ui.input(|i| {
            (
                i.pointer.button_pressed(PointerButton::Secondary),
                i.modifiers.shift,
            )
        });
        let point = plot.point(n, pos, snap);
        let tip = plot.at(n, &point);
        ui.painter().circle_stroke(tip, 4., (1.4, plot.ink.text));
        self.roll.detail = format!(
            "{}   {:+.2}{}    ·    {:.1}% of gate    ·    Right-click erases a point",
            lane.title(),
            point.value,
            if lane == Lane::Pitch { "¢" } else { "" },
            point.time * 100.
        );
        if !active {
            return;
        }
        let existing = &lane.curve(n).points;
        let closest = existing
            .iter()
            .enumerate()
            .filter(|(_, p)| plot.at(n, p).distance(pos) < 6.)
            .min_by(|(_, a), (_, b)| {
                plot.at(n, a)
                    .distance(pos)
                    .total_cmp(&plot.at(n, b).distance(pos))
            });
        if self.roll.primary != Some(n.id) {
            self.roll.pick(n.id);
        }
        let Some(t) = self.doc.track(plot.b.id) else {
            return;
        };
        let Some(note) = t.sequence.notes.iter_mut().find(|m| m.id == n.id) else {
            return;
        };
        let curve = lane.curve_mut(note);
        if erase {
            if let Some((i, _)) = closest {
                curve.points.remove(i);
            }
            return;
        }
        if !ui.input(|i| i.pointer.primary_down() || i.pointer.primary_released()) {
            return;
        }
        t.sequence.mpe = true;
        let stroke = self.roll.stroke.get_or_insert_with(|| Stroke {
            note: n.id,
            handle: closest.is_some(),
            prior: closest.map_or(point, |(_, p)| *p),
        });
        stroke.draw(curve, point);
    }
}
impl Stroke {
    fn draw(&mut self, curve: &mut Curve, point: Point) {
        if curve.points.is_empty() {
            curve.set(Point::new(0., 0.));
            curve.set(Point::new(1., 0.));
        }
        let a = self.prior.time;
        if self.handle {
            curve.points.retain(|p| p.time != a);
        } else {
            curve
                .points
                .retain(|p| p.time <= a.min(point.time) || p.time >= a.max(point.time));
        }
        curve.set(point);
        self.prior = point;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn release_stems_follow_the_gate_end_regardless_of_bends() {
        let mut note = Note::new(123, 1.25, 0.5, 42, 1.);
        note.pitch.set(Point::new(1., 250.));
        note.release = 84;
        assert_eq!(Lane::Lift.stem(&note), Some((1.75, 84. / 127.)));
        note.length = 1.25;
        assert_eq!(Lane::Lift.stem(&note).unwrap().0, 2.5);
        assert_eq!(Lane::Velocity.stem(&note), Some((1.25, 1.)));
        assert_eq!(note.detune(note.end()), 250.);
    }
    #[test]
    fn pencil_replaces_only_the_crossed_segment_and_handle_moves_instead_of_copying() {
        let mut curve = Curve::default();
        let mut stroke = Stroke {
            note: 2,
            prior: Point::new(0.3, 100.),
            handle: false,
        };
        stroke.draw(&mut curve, stroke.prior);
        stroke.draw(&mut curve, Point::new(0.4, 200.));
        stroke.draw(&mut curve, Point::new(0.1, 50.));
        assert_eq!(curve.points.len(), 4);
        stroke.handle = true;
        stroke.draw(&mut curve, Point::new(0.2, 110.));
        assert_eq!(curve.points[1].time, 0.2);
        assert_eq!(curve.at(0.4, 0.), 200.);
        assert_eq!(curve.at(1., 0.), 0.);
    }
}
