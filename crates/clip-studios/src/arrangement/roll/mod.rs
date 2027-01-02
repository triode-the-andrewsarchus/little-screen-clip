//! The piano roll opens under the same transport and ruler. All beats are
//! absolute arrangement beats. A local division only refines snap positions.
mod controls;
mod draw;
mod edit;
mod expression;
mod harmony;
mod nesting;
pub(super) use harmony::name as key_name;

use super::{
    Ink, Studio,
    surface::{Axis, text},
};
use clip_timeline::{Clock, Id, Kind, Note, Sequence};
use egui::{Align2, PointerButton, Rect, Response, Sense, Ui, UiBuilder, pos2, vec2};
use expression::Lane;
use harmony::Harmony;
use nesting::Subdivision;
use std::collections::BTreeSet;

pub(super) struct Roll {
    active: Option<Id>,
    expanded: bool,
    fraction: f32,
    center: f32,
    row: f32,
    pub key: u8,
    pub velocity: f32,
    gate: f64,
    pub selected: BTreeSet<Id>,
    primary: Option<Id>,
    paint: bool,
    listen: bool,
    drag: Option<edit::Gesture>,
    clipboard: Vec<Note>,
    harmony: Harmony,
    divisions: Subdivision,
    lane: Lane,
    bend_view: f32,
    stroke: Option<expression::Stroke>,
    detail: String,
}
impl Default for Roll {
    fn default() -> Self {
        Self {
            active: None,
            expanded: false,
            fraction: 0.70,
            center: 63.,
            row: 18.,
            key: 60,
            velocity: 0.8,
            gate: 0.90,
            selected: Default::default(),
            primary: None,
            paint: false,
            listen: true,
            drag: None,
            clipboard: vec![],
            harmony: Default::default(),
            divisions: Default::default(),
            lane: Lane::Velocity,
            bend_view: 200.,
            stroke: None,
            detail: String::new(),
        }
    }
}

impl Roll {
    pub fn focus_key(&mut self, key: u8) {
        if self.key != key {
            self.primary = None;
            self.selected.clear();
            self.key = key;
        }
        self.center = (key as f32 + 1.).min(127.);
    }
    pub fn active(&self) -> Option<Id> {
        self.active
    }
    pub fn close(&mut self) {
        self.active = None;
        self.drag = None;
        self.detail.clear();
    }
    fn focus(&mut self, id: Id, s: &Sequence) {
        if self.active != Some(id) {
            self.active = Some(id);
            self.primary = None;
            self.selected.clear();
            self.drag = None;
            self.divisions = Default::default();
            let key = s
                .notes
                .first()
                .map(|n| n.key)
                .or_else(|| s.layers.first().map(|l| l.root))
                .unwrap_or(60);
            self.key = key;
            self.center = (f32::from(key) + 2.).min(127.);
        }
    }
    fn pick(&mut self, id: Id) {
        self.primary = Some(id);
        self.selected.clear();
        self.selected.insert(id);
    }
    fn primary<'a>(&self, s: &'a Sequence) -> Option<&'a Note> {
        let id = self.primary?;
        s.notes.iter().find(|n| n.id == id)
    }
    pub fn hint(&self) -> Option<&str> {
        self.active.map(|_|if self.detail.is_empty(){
            "Draw or drag notes   ·   Right drag erases   ·   Shift drag selects   ·   Drag a bracket to subdivide"
        }else{self.detail.as_str()})
    }
}

#[derive(Clone, Copy)]
struct Board<'a> {
    id: Id,
    axis: Axis,
    keys: Rect,
    clock: &'a Clock,
    center: f32,
    row: f32,
    snap: f64,
    step: f64,
}
impl Board<'_> {
    fn y(self, key: f64) -> f32 {
        self.keys.center().y
            + ((self.center as f64 - key) * self.row as f64).clamp(-1e7, 1e7) as f32
    }
    fn key(self, y: f32) -> u8 {
        (self.center + (self.keys.center().y - y) / self.row)
            .round()
            .clamp(0., 127.) as u8
    }
    fn x(self, beat: f64) -> f32 {
        self.axis.bx(self.clock, beat)
    }
    fn beat(self, x: f32) -> f64 {
        self.axis.beat(self.clock, x)
    }
    fn beats(self) -> (f64, f64) {
        (
            self.beat(self.axis.rect.left()),
            self.beat(self.axis.rect.right()),
        )
    }
    fn range(self, a: f64, b: f64) -> Rect {
        Rect::from_x_y_ranges(self.x(a)..=self.x(b), self.axis.rect.y_range())
            .intersect(self.axis.rect)
    }
}
impl Studio {
    pub(super) fn open_roll(&mut self, id: Id) {
        if let Some(t) = self
            .doc
            .project()
            .track(id)
            .filter(|t| t.kind == Kind::Instrument)
        {
            self.roll.focus(id, &t.sequence);
            self.track = Some(id);
            self.clip = None;
            self.automation = super::Automation::Off;
            self.selection = None;
            self.status.clear();
        }
    }
    pub(super) fn arrange_and_roll(&mut self, ui: &mut Ui, rect: Rect, ink: Ink) {
        let Some(id) = self.roll.active() else {
            return self.arrangement(ui, rect, ink);
        };
        if !self
            .doc
            .project()
            .track(id)
            .is_some_and(|t| t.kind == Kind::Instrument)
            || rect.height() < 230.
        {
            self.roll.close();
            return self.arrangement(ui, rect, ink);
        }
        let h = rect.height();
        let top = if self.roll.expanded || h < 450. {
            super::arrange::RULER + 5.
        } else {
            (h * (1. - self.roll.fraction)).clamp(90., h - 284.)
        };
        let mut upper = rect;
        upper.max.y = rect.top() + top;
        self.arrangement(ui, upper, ink);
        let grip = Rect::from_min_size(upper.left_bottom(), vec2(rect.width(), 6.));
        let handle = ui
            .interact(grip, ui.make_persistent_id("roll_height"), Sense::drag())
            .on_hover_cursor(egui::CursorIcon::ResizeVertical);
        if handle.dragged() {
            self.roll.fraction = (self.roll.fraction - handle.drag_delta().y / h).clamp(0.26, 0.9);
        }
        if handle.double_clicked() {
            self.roll.expanded = !self.roll.expanded;
        }
        ui.painter().hline(
            grip.x_range(),
            grip.center().y,
            (
                2.,
                if handle.hovered() {
                    ink.focus
                } else {
                    ink.line
                },
            ),
        );
        if self.roll.active() != Some(id) {
            return;
        }
        let pane = Rect::from_min_max(grip.left_bottom(), rect.max);
        self.piano(ui, pane, id, ink);
    }
    fn piano(&mut self, ui: &mut Ui, rect: Rect, id: Id, ink: Ink) {
        let data = self.doc.snapshot();
        let project = &data.project;
        let Some(track) = project.track(id) else {
            return;
        };
        self.roll.harmony.refresh(project, id, self.doc.id());
        let mut panel = ui.new_child(UiBuilder::new().id_salt(("roll", id)).max_rect(rect));
        panel.shrink_clip_rect(rect);
        panel.painter().rect_filled(rect, 2, ink.canvas);
        self.roll_controls(&mut panel, track, ink);
        if self.roll.active() != Some(id) {
            return;
        }
        let top = panel.cursor().top() + 2.;
        let h = rect.bottom() - top;
        if h < 78. {
            return;
        }
        let width = super::surface::gutter(rect.width());
        let header = self
            .roll
            .divisions
            .height(&track.sequence, self.roll.key)
            .min(h * 0.32);
        let lane_h = if h < 155. {
            0.
        } else {
            (h * 0.24).clamp(58., 126.)
        };
        let r = Rect::from_min_max(pos2(rect.left(), top), rect.right_bottom());
        let keys = Rect::from_min_max(
            pos2(rect.left(), top + header),
            pos2(rect.left() + width, r.bottom() - lane_h),
        );
        let body = Rect::from_min_max(keys.right_top(), pos2(rect.right(), keys.bottom()));
        let response = panel.interact(
            body,
            panel.make_persistent_id("keys_plane"),
            Sense::click_and_drag(),
        );
        self.pan_notes(&panel, &response);
        let b = Board {
            id,
            axis: Axis::new(body, &self.view),
            clock: &project.clock,
            keys,
            center: self.roll.center,
            row: self.roll.row,
            snap: self.view.snap,
            step: self.view.step(),
        };
        let top_rect = Rect::from_min_max(r.min, body.right_top());
        self.subdivisions(&mut panel, b, &track.sequence, top_rect, ink);
        let proposal = self.edit_notes(&panel, &response, b, project);
        self.draw_roll(&mut panel, b, project, ink, proposal.as_ref());
        if lane_h > 0. {
            let lane_rect = Rect::from_min_max(keys.left_bottom(), rect.max);
            self.expression(&mut panel, b, &track.sequence, lane_rect, ink);
        }
        let axis = b.axis.child(top, rect.bottom() - top);
        self.overlay(&panel, axis, ink);
    }
    fn pan_notes(&mut self, ui: &Ui, response: &Response) {
        if let Some(pos) = response.hover_pos() {
            let (wheel, zoom) = ui.input(|i| (i.smooth_scroll_delta(), i.zoom_delta()));
            self.roll.center = (self.roll.center + wheel.y / self.roll.row).clamp(0., 127.);
            self.view.left -= wheel.x as f64 / self.view.zoom;
            if zoom != 1. {
                self.view.zoom_at(pos.x - response.rect.left(), zoom as f64);
            }
        }
        if response.dragged_by(PointerButton::Middle) {
            let delta = response.drag_delta();
            self.roll.center = (self.roll.center + delta.y / self.roll.row).clamp(0., 127.);
            self.view.left -= delta.x as f64 / self.view.zoom;
        }
    }
}
