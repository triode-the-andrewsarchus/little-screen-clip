use super::{Automation, Rows, Studio, envelope};
use crate::arrangement::{cuts, input::Target};
use clip_timeline::{Clip, Id, Kind, Point, Track};
use egui::{CursorIcon, PointerButton, Pos2, Response, Ui};

pub(in crate::arrangement) enum Drag {
    Range(f64),
    Edit {
        original: Box<Clip>,
        row: Id,
        mode: Handle,
        from: f64,
    },
    Envelope {
        mode: Automation,
        track: Id,
        index: usize,
    },
}

#[derive(Clone, Copy)]
pub(in crate::arrangement) enum Handle {
    Move,
    Slip,
    Trim(bool),
    Stretch(bool),
    Fade(bool),
}
impl Handle {
    fn hit(clip: &Clip, pos: Pos2, lane: super::Axis, shift: bool) -> Self {
        let a = lane.x(clip.start);
        let b = lane.x(clip.end());
        let left = pos.x < (a + b) * 0.5;
        let d = (pos.x - a).min(b - pos.x);
        if d <= 8. && pos.y < lane.rect.top() + 11. && b - a > 23. {
            Self::Fade(left)
        } else if d < 6f32.min((b - a) * 0.23) {
            if shift {
                Self::Stretch(left)
            } else {
                Self::Trim(left)
            }
        } else if shift {
            Self::Slip
        } else {
            Self::Move
        }
    }
    fn cursor(self) -> CursorIcon {
        match self {
            Self::Move => CursorIcon::Grab,
            Self::Slip => CursorIcon::Move,
            Self::Trim(_) | Self::Stretch(_) => CursorIcon::ResizeHorizontal,
            Self::Fade(true) => CursorIcon::ResizeNeSw,
            Self::Fade(false) => CursorIcon::ResizeNwSe,
        }
    }
}

fn clip_at(t: &Track, at: f64) -> Option<&Clip> {
    t.clips.iter().rev().find(|c| c.start <= at && at < c.end())
}

impl Studio {
    fn snap(&self, ui: &Ui, time: f64) -> f64 {
        if ui.input(|i| i.modifiers.alt) {
            time
        } else {
            self.doc.project().clock.snap(time, self.view.snap)
        }
    }

    pub(super) fn interact_rows(&mut self, ui: &mut Ui, r: &Response, rows: Rows) {
        if let Some(pos) = r.hover_pos() {
            self.hover_rows(ui, pos, rows);
        }
        let Some(pos) = r.interact_pointer_pos() else {
            return;
        };
        if r.drag_started_by(PointerButton::Primary) {
            let press = ui.input(|i| i.pointer.press_origin()).unwrap_or(pos);
            self.begin_edit(ui, press, rows);
        }
        if r.dragged_by(PointerButton::Primary) || r.drag_stopped_by(PointerButton::Primary) {
            self.change_edit(ui, pos, rows);
        } else if r.clicked() || r.secondary_clicked() {
            self.click_lane(ui, r, rows, pos);
        }
    }

    fn hover_rows(&mut self, ui: &mut Ui, pos: Pos2, rows: Rows) {
        let time = rows.axis.time(pos.x);
        let row = rows.row(pos.y);
        let track = row.and_then(|i| self.doc.project().tracks.get(i));
        let shift = ui.input(|i| i.modifiers.shift);
        let cursor = if self.automation != Automation::Off {
            if row.zip(track).is_some_and(|(i, t)| {
                self.automation
                    .lane(t)
                    .is_some_and(|c| c.bounds(rows.lane(i)).contains(pos))
            }) {
                CursorIcon::Crosshair
            } else {
                CursorIcon::Default
            }
        } else if let (Some(i), Some(c)) = (row, track.and_then(|t| clip_at(t, time))) {
            if cuts::hit(c, rows.lane(i), pos).is_some() {
                CursorIcon::PointingHand
            } else {
                Handle::hit(c, pos, rows.lane(i), shift).cursor()
            }
        } else {
            CursorIcon::Text
        };
        ui.ctx().set_cursor_icon(cursor);
        if let Some(path) = ui.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_owned())) {
            let target = Target::Tracks {
                time: self.snap(ui, time),
                row: track.map(|t| t.id),
            };
            self.import(path, target);
        }
    }

    fn click_label_lane(
        &mut self,
        ui: &Ui,
        r: &Response,
        axis: super::Axis,
        pos: Pos2,
        time: f64,
    ) -> bool {
        let from_body = axis.rect.top() - pos.y;
        (0. ..=22.).contains(&from_body)
            && self.marker_click(
                ui,
                axis,
                pos.x,
                time,
                r.secondary_clicked() || r.double_clicked(),
            )
    }

    fn click_lane(&mut self, ui: &Ui, r: &Response, rows: Rows, pos: Pos2) {
        let at = rows.axis.time(pos.x);
        let time = self.snap(ui, at);
        if self.click_label_lane(ui, r, rows.axis, pos, time) {
            return;
        }
        let Some((index, track)) = rows
            .row(pos.y)
            .and_then(|i| Some((i, self.doc.project().tracks.get(i)?)))
        else {
            self.selection = None;
            self.clip = None;
            self.seek(time);
            return;
        };
        let id = track.id;
        let clip = clip_at(track, at);
        let hit = clip.map(|c| c.id);
        let cut = clip.and_then(|c| cuts::hit(c, rows.lane(index), pos));
        let instrument = track.kind == Kind::Instrument;
        self.select_track(id);
        if self.automation != Automation::Off {
            if !self.envelope_edit(ui, pos, rows, index, r.secondary_clicked())
                && matches!(self.automation, Automation::Region(_))
                && r.clicked()
            {
                self.clip = hit;
                self.automation = hit.map_or(Automation::Off, Automation::Region);
                self.seek(time);
            }
            self.drag = None;
            return;
        }
        self.clip = hit;
        self.selection = None;
        if r.secondary_clicked() {
            if let Some(c) = hit.and_then(|cid| self.doc.edit().project.clip_mut(cid)) {
                c.muted = !c.muted;
            }
            return;
        }
        if let Some((id, index, position)) = cut {
            self.cut_choice = Some((id, index));
            self.view.inspector = true;
            self.seek(position);
            return;
        }
        self.seek(time);
        if r.double_clicked()
            && let Some(cid) = hit
        {
            self.clip = self.doc.edit().project.split(cid, time).or(hit);
        } else if r.double_clicked() && instrument {
            self.open_roll(id);
        }
    }

    fn begin_edit(&mut self, ui: &Ui, pos: Pos2, rows: Rows) {
        let at = rows.axis.time(pos.x);
        let row = rows.row(pos.y);
        let id = row
            .and_then(|i| self.doc.project().tracks.get(i))
            .map(|t| t.id);
        if let Some(id) = id {
            self.select_track(id);
        }
        if let (Some(index), Some(_)) = (row, id)
            && self.automation != Automation::Off
        {
            self.envelope_edit(ui, pos, rows, index, false);
            return;
        }
        let picked = id.and_then(|id| clip_at(self.doc.project().track(id)?, at).cloned());
        let (shift, copy) = ui.input(|i| (i.modifiers.shift, i.modifiers.command));
        self.selection = None;
        self.drag = if let (Some(mut c), Some(row), Some(index)) = (picked, id, row) {
            let mode = Handle::hit(&c, pos, rows.lane(index), shift);
            if copy && let Some(new) = self.doc.edit().project.duplicate(c.id, c.start, false) {
                c.id = new;
            }
            self.clip = Some(c.id);
            Some(Drag::Edit {
                original: Box::new(c),
                row,
                mode,
                from: at,
            })
        } else {
            self.clip = None;
            Some(Drag::Range(self.snap(ui, at)))
        }
    }

    fn envelope_edit(
        &mut self,
        ui: &Ui,
        pos: Pos2,
        rows: Rows,
        index: usize,
        remove: bool,
    ) -> bool {
        let lane = rows.lane(index);
        let t = &self.doc.project().tracks[index];
        let track = t.id;
        let mode = self.automation;
        let Some(control) = mode.lane(t) else {
            return false;
        };
        if !control
            .bounds(lane)
            .expand2(egui::vec2(4., 0.))
            .contains(pos)
        {
            return false;
        }
        let near = control.nearest(lane, pos);
        if remove {
            if let Some(i) = near {
                mode.edit(&mut self.doc.edit().project, track, |curve| {
                    curve.points.remove(i)
                });
            }
            return true;
        }
        let point = Point::new(
            control.local(self.snap(ui, lane.time(pos.x))),
            control.mapping.value(lane.rect, pos.y),
        );
        let i = near.or_else(|| {
            mode.edit(&mut self.doc.edit().project, track, |curve| {
                envelope::place(curve, point)
            })
        });
        self.drag = i.map(|index| Drag::Envelope { track, mode, index });
        true
    }

    fn draw_point(
        &mut self,
        rows: Rows,
        mode: Automation,
        track: Id,
        index: usize,
        time: f64,
        y: f32,
    ) {
        let Some((i, t)) = self
            .doc
            .project()
            .tracks
            .iter()
            .enumerate()
            .find(|(_, t)| t.id == track)
        else {
            return;
        };
        let Some(control) = mode.lane(t) else {
            return;
        };
        let point = Point::new(
            control.local(time),
            control.mapping.value(rows.lane(i).rect, y),
        );
        mode.edit(&mut self.doc.edit().project, track, |curve| {
            envelope::move_point(&mut curve.points, index, point)
        });
    }
    fn change_edit(&mut self, ui: &Ui, pos: Pos2, rows: Rows) {
        let Some(drag) = self.drag.take() else { return };
        let at = rows.axis.time(pos.x);
        let time = self.snap(ui, at);
        match &drag {
            Drag::Range(start) => {
                let (a, b) = (start.min(time), start.max(time));
                self.selection = (b - a > 1. / self.doc.project().rate as f64).then_some((a, b));
                self.cursor = a;
                self.home = a;
            }
            Drag::Edit {
                row,
                original,
                from,
                mode,
            } => {
                let target = rows
                    .row(pos.y)
                    .and_then(|i| self.doc.project().tracks.get(i))
                    .filter(|t| t.kind == Kind::Audio)
                    .map_or(*row, |t| t.id);
                self.move_clip(ui, original, *mode, target, at - *from);
            }
            Drag::Envelope { track, index, mode } => {
                self.draw_point(rows, *mode, *track, *index, time, pos.y);
            }
        }
        self.drag = Some(drag);
    }
    fn move_clip(&mut self, ui: &Ui, base: &Clip, mode: Handle, target: Id, delta: f64) {
        let left = self.snap(ui, base.start + delta);
        let right = self.snap(ui, base.end() + delta);
        let s = self.doc.edit();
        if matches!(mode, Handle::Move) {
            if s.project.relocate(base.id, target, left) {
                self.track = Some(target);
            }
            return;
        }
        let duration = s.media[&base.source].duration();
        let sample = 1. / s.project.rate as f64;
        let Some(c) = s.project.clip_mut(base.id) else {
            return;
        };
        c.clone_from(base);
        match mode {
            Handle::Trim(edge) => {
                let a = if edge {
                    left.min(c.end() - sample)
                } else {
                    c.start
                };
                let b = if edge {
                    c.end()
                } else {
                    right.max(c.start + sample)
                };
                c.trim(a, b, duration);
            }
            Handle::Stretch(edge) => {
                let end = base.end();
                let length = if edge { end - left } else { right - base.start };
                c.set_stretch(base.stretch * length / base.duration);
                if edge {
                    c.start = end - c.duration;
                }
            }
            Handle::Slip => c.slip(-delta / c.stretch, duration),
            Handle::Fade(edge) => c.fade(edge, if edge { delta } else { -delta }),
            Handle::Move => (),
        }
    }
}
