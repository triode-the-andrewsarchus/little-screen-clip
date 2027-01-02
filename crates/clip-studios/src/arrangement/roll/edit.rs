mod actions;
use super::{
    Board, Id, Ink, Note, Roll, Sequence, Studio,
    harmony::{self, Context},
};
use crate::arrangement::{Plan, Playback};
use clip_timeline::{Point, Project, Session};
use egui::{CursorIcon, Modifiers, Pos2, Rect, Response, StrokeKind, Ui};
use std::{collections::BTreeSet, sync::Arc};

#[derive(Clone, Copy, PartialEq)]
enum Grip {
    Head,
    Body,
    Tail,
    Draw,
}

#[derive(Clone, Copy)]
struct Hit<'a> {
    note: &'a Note,
    grip: Grip,
}

impl Context<'_> {
    fn hit<'a>(&self, seq: &'a Sequence, b: Board<'_>, pos: Pos2) -> Option<Hit<'a>> {
        let beat = b.beat(pos.x);
        seq.notes.iter().rev().find_map(|n| {
            if beat < n.beat || beat > n.end() {
                return None;
            }
            let pitch = self.own.pitch(n, beat);
            let y = b.y(self.projection.row(pitch, n.key));
            if (y - pos.y).abs() > b.row * 0.48 {
                return None;
            }
            let (l, r) = (b.x(n.beat), b.x(n.end()));
            let edge = ((r - l) * 0.24).min(7.);
            let grip = if pos.x - l < edge {
                Grip::Head
            } else if r - pos.x < edge {
                Grip::Tail
            } else {
                Grip::Body
            };
            Some(Hit { note: n, grip })
        })
    }
    fn describe(&self, b: Board<'_>, pos: Pos2, current: Option<&Note>) -> String {
        let beat = b.beat(pos.x);
        let key = current.map_or_else(|| b.key(pos.y), |n| n.key);
        let pitch = current.map_or_else(|| self.own.entry(key, beat), |n| self.own.pitch(n, beat));
        let hz = 440. * 2f64.powf((pitch - 69.) / 12.);
        let name = self.own.sounding_name(key, pitch);
        let mut info = format!("{name}   {hz:.2} Hz    ·    Beat {:.3}", beat + 1.);
        if let Some(n) = current {
            info += &format!(
                "    ·    {:.3} beats   ·   vel {:.0}",
                n.length,
                n.velocity * 127.
            );
        }
        if let Some((ref_layer, n)) = self.anchor(current, beat) {
            let ref_pitch = ref_layer.pitch(n, beat);
            let iv = clip_timeline::pitch::Interval::new(ref_pitch, pitch);
            info += &format!(
                "    ·    {}   {:+.1}¢ from {}    ·    Tension {:.0}%",
                iv.label(),
                iv.semitones * 100.,
                ref_layer.sounding_name(n.key, ref_pitch),
                iv.tension * 100.
            );
        }
        info
    }
}

// Test hover and insertion against the same modifiers. The press origin
// stays in effect even on a frame which also includes a fast pointer move.
enum Intent {
    Aim,
    Press(Pos2),
    Erase,
    Continue,
}
impl Intent {
    fn read(response: &Response, pos: Pos2) -> (Self, Modifiers) {
        let down = response.is_pointer_button_down_on()
            || response.clicked()
            || response.secondary_clicked();
        response.ctx.input(|i| {
            let mouse = &i.pointer;
            let intent = if down && mouse.secondary_pressed() {
                Self::Erase
            } else if down && mouse.primary_pressed() {
                Self::Press(mouse.press_origin().unwrap_or(pos))
            } else if response.hovered() && !mouse.any_down() && !mouse.any_released() {
                Self::Aim
            } else {
                Self::Continue
            };
            (intent, i.modifiers)
        })
    }
}

pub(super) enum Gesture {
    Notes(Motion),
    Erase,
    Paint {
        last: (f64, u8),
    },
    Box {
        start: Pos2,
        rect: Rect,
        prior: BTreeSet<Id>,
    },
}

pub(super) struct Motion {
    start: Pos2,
    grip: Grip,
    focus: Note,
    prior: Vec<Note>,
    duplicate: bool,
}
impl Motion {
    fn change(&self, b: Board<'_>, s: &Sequence, pos: Pos2, free: bool) -> (f64, i16) {
        let f = &self.focus;
        let base = if self.grip == Grip::Tail {
            f.end()
        } else {
            f.beat
        };
        let dk = if self.grip == Grip::Body {
            ((self.start.y - pos.y) / b.row).round() as i16
        } else {
            0
        };
        let dk = self.prior.iter().fold(dk, |d, n| {
            d.clamp(-i16::from(n.key), 127 - i16::from(n.key))
        });
        let key = (i16::from(f.key) + dk) as u8;
        let step = if free { 0. } else { b.snap };
        let mut at = base + b.beat(pos.x) - b.beat(self.start.x);
        if self.grip == Grip::Draw {
            let a = b.beat(pos.x);
            at = if step > 0. {
                s.grid.cell(a, step, Some(key)).1
            } else {
                a
            };
            return ((at - f.end()).max(1e-6 - f.length), 0);
        }
        if (self.start.x - pos.x).abs() < 1.5 {
            return (0., dk);
        }
        at = s.grid.snap(at, step, Some(key));
        (at - base, dk)
    }
    fn apply(&self, seq: &mut Sequence, dt: f64, dk: i16) {
        let mut selected = self.prior.iter().peekable();
        for n in &mut seq.notes {
            if selected.peek().is_none_or(|old| old.id != n.id) {
                continue;
            }
            let old = selected.next().unwrap();
            match self.grip {
                Grip::Body => {
                    n.beat = old.beat + dt;
                    n.key = (i16::from(old.key) + dk) as u8;
                }
                Grip::Tail | Grip::Draw => n.length = (old.length + dt).max(1e-6),
                Grip::Head => {
                    n.beat = (old.beat + dt).min(old.end() - 1e-6);
                    n.length = old.end() - n.beat;
                }
            }
        }
    }
}

impl Roll {
    fn preview_note(&self, id: Id, seq: &Sequence, n: &Note, beat: f64) -> Note {
        let bends = self.harmony.bends(id);
        let phase = n.phase(beat);
        let mut strike = Note::new(0, 0., 0.42, n.key, n.velocity);
        // Preview the sound of the clicked position. Keep the original key
        // for velocity layers and the tuning table for microtonal mappings.
        let offset = bends.map_or_else(
            || n.detune(beat),
            |bends| 100. * (bends.pitch(seq, n, beat) - seq.tuning.pitch(n.key)),
        );
        strike.cents = offset.clamp(-9600., 9600.) as f32;
        strike.channel = n.channel;
        strike.release = n.release;
        strike.locks.clone_from(&n.locks);
        for (curve, point) in [
            (&n.pressure, &mut strike.pressure),
            (&n.timbre, &mut strike.timbre),
        ] {
            if !curve.points.is_empty() {
                point.set(Point::new(0., curve.at(phase, 0.)));
            }
        }
        strike
    }
    fn proposal(&self, b: Board<'_>, seq: &Sequence, pos: Pos2, free: bool) -> Note {
        let key = b.key(pos.y);
        let beat = b.beat(pos.x);
        let (a, z) = seq.grid.cell(beat, b.step, Some(key));
        let start = if free || b.snap <= 0. { beat } else { a };
        // Follow the placement order of the next press without allocating a project ID.
        Note::new(
            Id::MAX,
            start,
            ((z - a) * self.gate).max(1e-9),
            key,
            self.velocity,
        )
    }

    pub(in crate::arrangement) fn release(&mut self) {
        self.drag = None;
        self.stroke = None;
    }
    pub(super) fn draw_selection(&self, ui: &Ui, b: Board<'_>, ink: Ink) {
        if let Some(Gesture::Box { rect, .. }) = self.drag {
            ui.painter().rect(
                rect,
                2,
                ink.focus.gamma_multiply(0.11),
                (1., ink.focus),
                StrokeKind::Inside,
            );
        }
        if let Some((a, z)) = self.divisions.range() {
            let r = b.range(a, z);
            if r.is_positive() {
                ui.painter()
                    .rect_filled(r, 0, ink.focus.gamma_multiply(0.052));
            }
        }
    }
    fn touch(&mut self, id: Id, toggle: bool) {
        if toggle && self.selected.remove(&id) {
            self.primary = self.selected.last().copied();
        } else {
            if !toggle && !self.selected.contains(&id) {
                self.selected.clear();
            }
            self.selected.insert(id);
            self.primary = Some(id);
        }
    }
}

impl Studio {
    pub(super) fn edit_notes(
        &mut self,
        ui: &Ui,
        response: &Response,
        b: Board<'_>,
        project: &Project,
    ) -> Option<Note> {
        self.roll.detail.clear();
        let pos = response
            .interact_pointer_pos()
            .or_else(|| response.hover_pos())?;
        let guide = self
            .roll
            .harmony
            .guide(project, b.id, self.live.take_layer(b.id))?;
        let seq = &project.track(b.id).unwrap().sequence;
        let hit = guide.hit(seq, b, pos);
        self.roll.detail = guide.describe(b, pos, hit.map(|h| h.note));
        let cursor = match hit.map(|h| h.grip) {
            Some(Grip::Tail | Grip::Head) => CursorIcon::ResizeHorizontal,
            Some(_) => CursorIcon::Grab,
            None => CursorIcon::Crosshair,
        };
        ui.ctx().set_cursor_icon(cursor);
        let (intent, mods) = Intent::read(response, pos);
        match intent {
            Intent::Aim => {
                return (hit.is_none() && !mods.shift && !mods.command)
                    .then(|| self.roll.proposal(b, seq, pos, mods.alt));
            }
            Intent::Press(origin) => {
                self.start_note(b, origin, guide.hit(seq, b, origin), seq, mods)
            }
            Intent::Erase => self.roll.drag = Some(Gesture::Erase),
            Intent::Continue => (),
        }
        let mut gesture = self.roll.drag.take()?;
        match &mut gesture {
            Gesture::Erase => {
                if let Some(h) = hit {
                    self.erase_note(b.id, h.note.id);
                }
            }
            Gesture::Box { start, rect, prior } => {
                *rect = Rect::from_two_pos(*start, pos);
                self.select_inside(b, project, *rect, prior);
            }
            Gesture::Notes(m) if response.dragged() || response.drag_stopped() => {
                self.move_notes(b, seq, m, pos, mods.alt);
            }
            Gesture::Paint { last } => self.paint_notes(b, seq, pos, last),
            _ => (),
        }
        self.roll.drag = Some(gesture);
        None
    }
    fn start_note(
        &mut self,
        b: Board<'_>,
        pos: Pos2,
        hit: Option<Hit<'_>>,
        seq: &Sequence,
        mods: Modifiers,
    ) {
        if mods.shift
            && let Some(h) = hit
        {
            self.roll.touch(h.note.id, true);
            return;
        }
        if mods.shift || (mods.command && hit.is_none()) {
            let prior = if mods.command {
                self.roll.selected.clone()
            } else {
                BTreeSet::new()
            };
            self.roll.drag = Some(Gesture::Box {
                start: pos,
                rect: Rect::from_two_pos(pos, pos),
                prior,
            });
            return;
        }
        let (focus, prior, grip) = if let Some(h) = hit {
            if mods.command && !self.roll.selected.contains(&h.note.id) {
                self.roll.touch(h.note.id, true);
            } else {
                self.roll.touch(h.note.id, false);
            }
            self.roll.key = h.note.key;
            self.roll.velocity = h.note.velocity;
            let prior = seq
                .notes
                .iter()
                .filter(|n| self.roll.selected.contains(&n.id))
                .cloned()
                .collect();
            (h.note.clone(), prior, h.grip)
        } else {
            let note = self.enter(b, seq, pos, mods.alt);
            self.roll.pick(note.id);
            self.roll.key = note.key;
            (note.clone(), vec![note], Grip::Draw)
        };
        let strike = self.roll.preview_note(b.id, seq, &focus, b.beat(pos.x));
        self.audition_note(b.id, strike);
        self.roll.drag = Some(if grip == Grip::Draw && self.roll.paint {
            Gesture::Paint {
                last: (focus.beat, focus.key),
            }
        } else {
            Gesture::Notes(Motion {
                start: pos,
                grip,
                focus,
                prior,
                duplicate: mods.command,
            })
        });
    }
    fn enter(&mut self, b: Board<'_>, seq: &Sequence, pos: Pos2, free: bool) -> Note {
        let mut n = self.roll.proposal(b, seq, pos, free);
        let p = &mut self.doc.edit().project;
        n.id = p.allocate();
        p.track_mut(b.id).unwrap().sequence.notes.push(n.clone());
        n
    }
    fn paint_notes(&mut self, b: Board<'_>, s: &Sequence, pos: Pos2, last: &mut (f64, u8)) {
        let key = b.key(pos.y);
        let (a, z) = s.grid.cell(b.beat(pos.x), b.step, Some(key));
        if *last == (a, key) {
            return;
        }
        let start = if last.1 == key { last.0 } else { a };
        let lo = a.min(start);
        let hi = z.max(s.grid.cell(start, b.step, Some(key)).1);
        let mut stops = s.grid.stops(lo, hi, b.step, Some(key));
        stops.retain(|&t| t >= lo - 1e-9 && t <= hi + 1e-9);
        self.fill_notes(b.id, key, &stops, false);
        let entry = Note::new(0, a, z - a, key, self.roll.velocity);
        let strike = self.roll.preview_note(b.id, s, &entry, b.beat(pos.x));
        self.audition_note(b.id, strike);
        *last = (a, key);
    }
    fn move_notes(&mut self, b: Board<'_>, s: &Sequence, m: &mut Motion, pos: Pos2, free: bool) {
        let (dt, dk) = m.change(b, s, pos, free);
        if m.duplicate {
            m.duplicate = false;
            self.insert_notes(b.id, &m.prior, 0.);
            let Some(t) = self.doc.project().track(b.id) else {
                return;
            };
            m.prior = t
                .sequence
                .notes
                .iter()
                .filter(|n| self.roll.selected.contains(&n.id))
                .cloned()
                .collect();
        }
        self.modify_track(b.id, |t| m.apply(&mut t.sequence, dt, dk));
        let key = (i16::from(m.focus.key) + dk) as u8;
        if key != self.roll.key {
            self.roll.key = key;
            let mut moved = m.focus.clone();
            moved.beat += dt;
            moved.key = key;
            let strike = self.roll.preview_note(b.id, s, &moved, b.beat(pos.x));
            self.audition_note(b.id, strike);
        }
    }
    fn select_inside(&mut self, b: Board<'_>, p: &Project, r: Rect, prior: &BTreeSet<Id>) {
        let Some(c) = self.roll.harmony.guide(p, b.id, None) else {
            return;
        };
        self.roll.selected.clone_from(prior);
        let (lo, hi) = (b.beat(r.left()), b.beat(r.right()));
        let band = r.expand2(egui::vec2(0., b.row * 0.4)).y_range();
        for n in c
            .own
            .seq
            .notes
            .iter()
            .filter(|n| n.end() >= lo && n.beat <= hi)
        {
            let a = lo.max(n.beat);
            let z = hi.min(n.end());
            let y = |t| b.y(c.projection.row(c.own.pitch(n, t), n.key));
            let mut beats = vec![a, z];
            super::draw::knots(&mut beats, c.own, n, a, z);
            let (min, max) = beats
                .into_iter()
                .map(y)
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, z), y| {
                    (a.min(y), z.max(y))
                });
            if max >= band.min && min <= band.max {
                self.roll.selected.insert(n.id);
            }
        }
        self.roll.primary = self.roll.selected.last().copied();
    }
    fn erase_note(&mut self, id: Id, note: Id) {
        self.modify_track(id, |t| t.sequence.notes.retain(|n| n.id != note));
        self.roll.selected.remove(&note);
        if self.roll.primary == Some(note) {
            self.roll.primary = self.roll.selected.last().copied();
        }
    }

    pub(in crate::arrangement) fn audition_key(&mut self, id: Id, key: u8, velocity: f32) {
        let project = self.doc.project();
        let Some(t) = project.track(id) else {
            return;
        };
        let at = project.clock.beat(self.cursor);
        let note = Note::new(0, at, 1., key, velocity);
        self.audition_note(id, self.roll.preview_note(id, &t.sequence, &note, at));
    }
    fn audition_note(&mut self, id: Id, mut strike: Note) {
        if !self.roll.listen {
            return;
        }
        let src = self.doc.session();
        let Some(t) = src.project.track(id) else {
            return;
        };
        let mut s = Session::new("Audition", src.project.rate);
        let mut layers = t.sequence.layers.clone();
        for layer in &mut layers {
            let Some(source) = src.media.get(&layer.source) else {
                return;
            };
            layer.source = s.project.allocate();
            layer.id = s.project.allocate();
            s.media.insert(layer.source, source.clone());
        }
        let track = s
            .project
            .add_track(clip_timeline::Kind::Instrument, "Audition");
        strike.id = s.project.allocate();
        let mut runtime = super::super::signal::Runtime {
            low_latency: self.runtime.low_latency,
            ..Default::default()
        };
        let rack: Vec<_> = t
            .rack
            .iter()
            .map(|slot| {
                let mut copy = slot.clone();
                copy.id = s.project.allocate();
                if let Some(a) = self.runtime.approved(slot) {
                    runtime.approved.insert(copy.id, a.clone());
                }
                copy.automation.clear();
                copy
            })
            .collect();
        for lock in &mut strike.locks {
            if let Some(i) = t.rack.iter().position(|slot| slot.id == lock.slot) {
                lock.slot = rack[i].id;
            }
        }
        let row = s.project.track_mut(track).unwrap();
        row.rack = rack;
        row.eq = t.eq;
        row.effects = t.effects.clone();
        row.effects.key = None;
        row.pan = t.pan;
        row.sequence.mpe = t.sequence.mpe;
        row.sequence.bend_range = t.sequence.bend_range;
        row.sequence.tuning = t.sequence.tuning.clone();
        row.sequence.layers = layers;
        row.gain = t.gain.min(1.);
        row.sequence.notes.push(strike);
        self.audition = Some(Playback::play(
            Plan {
                session: Arc::new(s),
                runtime,
                range: (0., 0.36),
                repeat: false,
                include_tails: false,
                recording: false,
            },
            0.,
        ));
    }
    pub(in crate::arrangement) fn tick_audition(&mut self) {
        if let Some(p) = self.audition.as_mut() {
            match p.playing() {
                Ok(true) => return,
                Ok(false) => (),
                Err(e) => self.warning = Some(e),
            }
            self.audition = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arrangement::surface::{Axis, View};
    use clip_timeline::{Clock, Kind, Point};
    use egui::{pos2, vec2};

    fn board(clock: &Clock, id: Id) -> Board<'_> {
        let keys = Rect::from_min_size(pos2(0., 0.), vec2(170., 440.));
        let rect = Rect::from_min_size(keys.right_top(), vec2(920., 440.));
        Board {
            id,
            axis: Axis::new(
                rect,
                &View {
                    zoom: 400.,
                    ..Default::default()
                },
            ),
            keys,
            clock,
            center: 60.,
            row: 20.,
            snap: 0.25,
            step: 0.25,
        }
    }

    #[test]
    fn gate_preview_agrees_with_placement_and_cursor_pitch_on_a_bent_channel() {
        let mut studio = Studio::blank(Default::default());
        let p = &mut studio.doc.edit().project;
        let id = p.tracks[1].id;
        p.track_mut(id)
            .unwrap()
            .sequence
            .events
            .push(clip_timeline::Event {
                beat: 0.,
                data: vec![0xe0, 0, 96],
            });
        studio.doc.finish().unwrap();
        let data = studio.doc.snapshot();
        let b = board(&data.project.clock, id);
        let seq = &data.project.track(id).unwrap().sequence;
        let pos = pos2(b.x(0.32), b.y(60.));
        studio.roll.gate = 0.8;
        studio
            .roll
            .harmony
            .refresh(&data.project, id, studio.doc.id());
        let c = studio.roll.harmony.guide(&data.project, id, None).unwrap();
        let mut hint = studio.roll.proposal(b, seq, pos, false);
        assert_eq!(hint.beat, 0.25);
        assert_eq!(hint.length, 0.2);
        assert_eq!(c.own.pitch(&hint, hint.beat), 61.);
        let label = c.describe(b, pos, None);
        assert!(label.contains("C4 (+100.0¢)") && label.contains("277.18 Hz"));
        let n = studio.enter(b, seq, pos, false);
        hint.id = n.id;
        assert_eq!(hint, n);
    }

    #[test]
    fn audition_freezes_both_levels_of_pitch_and_expression_at_the_click() {
        let mut studio = Studio::blank(Default::default());
        let p = &mut studio.doc.edit().project;
        let id = p.tracks[1].id;
        let mut n = Note::new(p.allocate(), -1., 3., 61, 0.8);
        n.cents = 7.;
        n.channel = 3;
        n.pitch.set(Point::new(0., 0.));
        n.pitch.set(Point::new(1., 200.));
        n.pressure.set(Point::new(0., 0.25));
        n.pressure.set(Point::new(1., 0.75));
        n.timbre.set(Point::new(0., 0.8));
        let seq = &mut p.track_mut(id).unwrap().sequence;
        seq.mpe = true;
        seq.tuning = clip_timeline::Tuning::equal(19);
        seq.events.push(clip_timeline::Event {
            beat: 0.,
            data: vec![0xe0, 0, 96],
        });
        seq.notes.push(n.clone());
        studio.doc.finish().unwrap();
        let p = studio.doc.project();
        studio.roll.harmony.refresh(p, id, studio.doc.id());
        let seq = &p.track(id).unwrap().sequence;
        let strike = studio.roll.preview_note(id, seq, &n, 0.5);
        assert_eq!(strike.cents, 207.);
        assert_eq!(strike.key, 61);
        assert_eq!(strike.pressure.at(0., 0.), 0.5);
        assert_eq!(strike.timbre.at(1., 0.), 0.8);
    }

    #[test]
    fn picking_follows_real_pitch_and_ignores_ghosts() {
        let mut studio = Studio::blank(Default::default());
        let p = &mut studio.doc.edit().project;
        let id = p.tracks[1].id;
        let other = p.add_track(Kind::Instrument, "Ghost");
        let mut n = Note::new(p.allocate(), 0., 1., 60, 1.);
        n.pitch.set(Point::new(0., 0.));
        n.pitch.set(Point::new(1., 400.));
        p.track_mut(id).unwrap().sequence.notes.push(n);
        let n = Note::new(p.allocate(), 0., 1., 60, 1.);
        p.track_mut(other).unwrap().sequence.notes.push(n);
        studio.doc.finish().unwrap();
        studio.open_roll(id);
        let h = &mut studio.roll.harmony;
        h.ghosts.insert(other);
        let s = studio.doc.snapshot();
        h.refresh(&s.project, id, studio.doc.id());
        let b = board(&s.project.clock, id);
        let c = h.guide(&s.project, id, None).unwrap();
        let t = pos2(b.x(0.5), b.y(62.));
        assert!(c.hit(c.own.seq, b, pos2(t.x, b.y(60.))).is_none());
        let note = c.hit(c.own.seq, b, t).unwrap().note.id;
        studio.select_inside(
            b,
            &s.project,
            Rect::from_center_size(t, vec2(5., 5.)),
            &BTreeSet::new(),
        );
        assert_eq!(studio.roll.primary, Some(note));
    }
    #[test]
    fn duplicate_and_stretch_a_group_preserve_bends_and_undo_as_one() {
        let mut studio = Studio::blank(Default::default());
        studio.roll.listen = false;
        let p = &mut studio.doc.edit().project;
        let id = p.tracks[1].id;
        let mut n = Note::new(p.allocate(), 0., 1., 60, 1.);
        n.pitch.set(Point::new(1., 50.));
        let mut stacked = n.clone();
        stacked.id = p.allocate();
        stacked.key = 62;
        p.track_mut(id).unwrap().sequence.notes = vec![n.clone(), stacked.clone()];
        studio.doc.finish().unwrap();
        studio.open_roll(id);
        studio.roll.selected.extend([n.id, stacked.id]);
        let s = studio.doc.snapshot();
        let b = board(&s.project.clock, id);
        let seq = &s.project.track(id).unwrap().sequence;
        let c = pos2(b.x(0.5), b.y(60.25));
        studio.start_note(
            b,
            c,
            Some(Hit {
                note: &n,
                grip: Grip::Body,
            }),
            seq,
            Modifiers::COMMAND,
        );
        let Some(Gesture::Notes(mut m)) = studio.roll.drag.take() else {
            panic!("could not grab selected note")
        };
        studio.move_notes(b, seq, &mut m, pos2(b.x(1.5), b.y(61.25)), false);
        m.grip = Grip::Head;
        m.prior = studio.doc.project().track(id).unwrap().sequence.notes[2..].to_vec();
        m.apply(&mut studio.doc.track(id).unwrap().sequence, 0.25, 0);
        studio.doc.finish().unwrap();
        let notes = &studio.doc.project().track(id).unwrap().sequence.notes;
        assert_eq!(notes.len(), 4);
        assert_eq!(
            (notes[2].beat, notes[2].end(), notes[2].key),
            (1.25, 2., 61)
        );
        assert_eq!(notes[3].pitch, n.pitch);
        assert_ne!(notes[2].id, n.id);
        studio.doc.undo();
        assert_eq!(
            studio.doc.project().track(id).unwrap().sequence.notes,
            seq.notes
        );
    }
}
