//! Select and edit the actual source spectrum on the arrangement's time axis.
mod controls;
mod map;
mod noise;
mod selection;
mod stroke;
#[cfg(test)]
mod tests;

use super::{
    Ink, Plan, Playback, Studio,
    surface::{self, Axis, timecode},
};
use crate::icons::Icon;
use clip_timeline::{
    Id, Kind, Track,
    spectral::{Action, Edit, MAX_EDITS, analysis::Scale},
};
use egui::{
    Align2, Color32, Context, DragValue, Key, Modifiers, PointerButton, Rect, RichText, Sense, Ui,
    UiBuilder, pos2, vec2,
};
use selection::{Drag, Plane};

pub(super) struct Spectrum {
    pub open: bool,
    track: Option<Id>,
    selected: Option<usize>,
    draft: Option<Edit>,
    drag: Option<Drag>,
    pencil: stroke::Pencil,
    cache: map::Cache,
    reduction: noise::Panel,
    log: bool,
    floor: i32,
    scope: Option<(f32, f32)>,
    fraction: f32,
    expanded: bool,
}

impl Default for Spectrum {
    fn default() -> Self {
        Self {
            open: false,
            track: None,
            selected: None,
            draft: None,
            drag: None,
            pencil: Default::default(),
            cache: Default::default(),
            reduction: Default::default(),
            log: true,
            floor: 90,
            scope: None,
            fraction: 0.61,
            expanded: false,
        }
    }
}

impl Spectrum {
    fn focus(&mut self, id: Id) {
        if self.track != Some(id) {
            self.selected = None;
            self.draft = None;
            self.drag = None;
            self.pencil = Default::default();
            self.scope = None;
            self.reduction = Default::default();
            self.track = Some(id);
        }
    }
    fn current(&self, t: &Track) -> Option<Edit> {
        self.selected
            .and_then(|i| t.spectral.edits.get(i).cloned())
            .or_else(|| self.draft.clone())
    }
    fn select(&mut self, index: Option<usize>) {
        self.draft = None;
        self.selected = index;
    }
    fn range(&self, rate: u32) -> Scale {
        let (low, high) = self.scope.unwrap_or((0., rate as f32 / 2.));
        let scale = Scale {
            low,
            high,
            log: self.log,
        };
        if scale.valid(rate) {
            scale
        } else {
            Scale {
                low: 0.,
                high: rate as f32 / 2.,
                log: self.log,
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Listen {
    Source,
    Band,
    Result,
    Removed,
    Noise,
    Clean,
    Raw,
}

fn center(ui: &Ui, r: Rect, label: &str, color: Color32) {
    surface::text(ui, r, Align2::CENTER_CENTER, label, 13., color);
}

impl Studio {
    pub(super) fn toggle_spectrum(&mut self) {
        if self.spectrum.open {
            self.close_spectrum();
        } else if let Some(t) = self
            .track
            .and_then(|id| self.doc.project().track(id))
            .filter(|t| t.kind == Kind::Audio)
        {
            self.spectrum.focus(t.id);
            self.roll.close();
            self.spectrum.open = true;
        } else {
            self.warning = Some("Select an audio track for spectral editing".into());
        }
    }

    pub(super) fn recall_band(&mut self, start: f64, end: f64, band: [Option<f64>; 2]) {
        if band == [None; 2] || end <= start {
            return;
        }
        let Some(t) = self
            .track
            .and_then(|id| self.doc.project().track(id))
            .filter(|t| t.kind == Kind::Audio)
        else {
            return;
        };
        let high = self.doc.project().rate as f32 / 2.;
        let edit = Edit::rectangle(
            start,
            end,
            band[0].unwrap_or_default() as f32,
            band[1].map_or(high, |v| v as f32).min(high),
        );
        if !edit.valid() {
            return;
        }
        self.spectrum.focus(t.id);
        self.roll.close();
        self.spectrum.open = true;
        self.spectrum.select(None);
        self.spectrum.scope = None;
        self.spectrum.draft = Some(edit);
    }
    pub(super) fn close_spectrum(&mut self) {
        if self.spectrum.open {
            self.spectrum.open = false;
            self.spectrum.drag = None;
            self.spectrum.pencil.cancel();
            self.spectrum.cache = Default::default();
            self.spectrum.reduction = Default::default();
            self.audition = None;
        }
    }

    pub(super) fn spectrum_keys(&mut self, ctx: &Context) {
        let key = |k| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, k));
        let delete = key(Key::Delete) || key(Key::Backspace);
        if self.spectrum.reduction.open
            || self.spectrum.drag.is_some()
            || self.spectrum.pencil.drawing()
        {
            return;
        }
        if key(Key::B) {
            self.spectrum.pencil.active ^= true;
        }
        if delete {
            if self.spectrum.selected.is_some() {
                self.remove_mask();
            } else {
                self.apply_mask(Action::Delete);
            }
        }
        if key(Key::Enter) {
            self.listen_mask(Listen::Band);
        }
    }

    pub(super) fn spectrum_view(&mut self, ui: &mut Ui, rect: Rect, ink: Ink) {
        let s = self.doc.snapshot();
        let track = self
            .track
            .and_then(|id| s.project.track(id))
            .filter(|t| t.kind == Kind::Audio);
        let Some(t) = track else {
            self.close_spectrum();
            return self.arrangement(ui, rect, ink);
        };
        self.spectrum.focus(t.id);
        self.poll_noise(ui, t);
        self.spectrum.selected = self
            .spectrum
            .selected
            .filter(|&i| i < t.spectral.edits.len());
        let mut split = (self.spectrum.fraction, self.spectrum.expanded);
        let pane = self.split_lane(ui, rect, ink, &mut split);
        (self.spectrum.fraction, self.spectrum.expanded) = split;
        if self.track != Some(t.id) || !self.spectrum.open || pane.height() < 112. {
            return;
        }
        ui.painter().rect_filled(pane, 3, ink.panel);
        let mut header = ui.new_child(
            UiBuilder::new()
                .max_rect(pane.shrink(6.))
                .id_salt("spectrum tools"),
        );
        header.shrink_clip_rect(pane);
        self.spectrum_header(&mut header, t, ink);
        let y = header.min_rect().bottom() + 6.;
        let plot = Rect::from_min_max(
            pos2(pane.left() + surface::gutter(pane.width()), y),
            pane.max,
        );
        if !plot.is_positive() {
            return;
        }
        let left = Rect::from_min_max(pos2(pane.left(), y), plot.left_bottom());
        self.mask_controls(ui, left, t, ink);
        let plane = Plane {
            axis: Axis::new(plot, &self.view),
            scale: self.spectrum.range(s.project.rate),
            rate: s.project.rate,
        };
        let source = map::Source {
            session: s.clone(),
            track: t.id,
            floor: self.spectrum.floor,
            moving: self.doc.editing()
                || self.spectrum.drag.is_some()
                || self.spectrum.pencil.drawing(),
        };
        self.spectrum
            .cache
            .draw(ui, plane.axis, plane.scale, source, ink);
        self.mask_gestures(ui, plane, t, ink);
        for (i, edit) in t.spectral.edits.iter().enumerate() {
            plane.draw(ui, edit, self.spectrum.selected == Some(i), false, ink);
        }
        if let Some(draft) = &self.spectrum.draft {
            plane.draw(ui, draft, true, true, ink);
        }
        let time = self.audition.as_ref().map_or(self.cursor, Playback::cursor);
        ui.painter_at(plot)
            .vline(plane.axis.x(time), plot.y_range(), (1.4, ink.warm));
        plane.grid(ui, ink);
        if self.spectrum.cache.busy() {
            surface::text(
                ui,
                plot.shrink(8.),
                Align2::RIGHT_TOP,
                "Analyzing…",
                12.,
                ink.soft,
            );
        }
    }

    fn spectrum_header(&mut self, ui: &mut Ui, t: &Track, ink: Ink) {
        ui.horizontal_wrapped(|ui| {
            if ink
                .icon(
                    ui,
                    Icon::Close,
                    "Close spectral editing  ·  Esc",
                    false,
                    true,
                )
                .clicked()
            {
                self.close_spectrum();
            }
            ui.label(RichText::new("Spectrum").color(ink.focus).strong());
            let mut window = t.spectral.window;
            egui::ComboBox::from_id_salt("fft")
                .width(86.)
                .selected_text(format!("FFT {window}"))
                .show_ui(ui, |ui| {
                    for n in [256, 512, 1024, 2048, 4096, 8192, 16384, 32768] {
                        ui.selectable_value(&mut window, n, format!("{n} samples"));
                    }
                    ui.small("Longer for nearby pitches, shorter for attacks.");
                });
            if window != t.spectral.window {
                self.modify_track(t.id, |r| r.spectral.window = window);
            }
            ui.toggle_value(&mut self.spectrum.log, "Log")
                .on_hover_text("Logarithmic frequency axis");
            ui.add(
                DragValue::new(&mut self.spectrum.floor)
                    .speed(1.)
                    .range(30..=120)
                    .suffix(" dB"),
            )
            .on_hover_text("Display range below 0 dBFS");
            self.zoom_band(ui, t);
            let noise = if t.spectral.noise.as_ref().is_some_and(|n| n.enabled) {
                "Noise reduction •"
            } else {
                "Noise reduction"
            };
            ui.toggle_value(&mut self.spectrum.reduction.open, noise)
                .on_hover_text("Learn background noise and reduce it across this track");
            if !self.spectrum.reduction.open {
                self.spectrum
                    .pencil
                    .header(ui, self.doc.project().rate as f32 / 2.);
            }
            if ui.available_width() > 170. {
                ui.small("Source before edits");
            }
        });
    }

    fn zoom_band(&mut self, ui: &mut Ui, t: &Track) {
        if self.spectrum.scope.is_some() {
            if ui.button("Full range").clicked() {
                self.spectrum.scope = None;
            }
            return;
        }
        let edit = self.spectrum.current(t);
        let zoom = ui.add_enabled(edit.is_some(), egui::Button::new("Zoom band"));
        if let Some(e) = edit
            && zoom.clicked()
        {
            let top = self.doc.project().rate as f32 / 2.;
            let hi = (e.high_hz * f32::from(e.brush.partials)).min(top);
            let margin = (hi - e.low_hz).max(4.) * 0.25;
            self.spectrum.scope = Some(((e.low_hz - margin).max(0.), (hi + margin).min(top)));
        }
    }

    fn mask_gestures(&mut self, ui: &mut Ui, p: Plane, t: &Track, ink: Ink) {
        let r = ui.interact(
            p.axis.rect,
            ui.make_persistent_id(("spectrum", t.id)),
            Sense::click_and_drag(),
        );
        if let Some(pos) = r.hover_pos() {
            self.hover_spectrum(ui, p, t, pos, ink);
        }
        if r.dragged_by(PointerButton::Middle) {
            self.view.left -= r.drag_delta().x as f64 / self.view.zoom;
        }
        if let Some(pos) = r.interact_pointer_pos() {
            let force_new = self.spectrum.reduction.open || ui.input(|i| i.modifiers.shift);
            self.edit_gesture(&r, p, t, pos, force_new);
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.spectrum.drag = None;
            if self.spectrum.pencil.drawing() {
                let apply = self.spectrum.pencil.finish();
                if apply
                    && r.drag_stopped_by(PointerButton::Primary)
                    && let Some(e) = self.spectrum.draft.clone()
                {
                    self.put_mask(t.id, e);
                }
            }
        }
    }

    fn hover_spectrum(&mut self, ui: &Ui, p: Plane, t: &Track, pos: egui::Pos2, ink: Ink) {
        let brush = self.spectrum.pencil.active && !self.spectrum.reduction.open;
        if !self.spectrum.pencil.drawing() && self.spectrum.drag.is_none() {
            let zoom = ui.input(|i| {
                if brush && i.modifiers.alt {
                    1.
                } else {
                    i.zoom_delta() * (i.smooth_scroll_delta().y / 240.).exp()
                }
            });
            if zoom != 1. {
                self.view.zoom_at(pos.x - p.axis.rect.left(), zoom as f64);
            }
        }
        let mut pointer = pos;
        let cursor = if brush {
            pointer = self
                .spectrum
                .pencil
                .hover(ui, p, pos, &self.spectrum.cache, ink);
            egui::CursorIcon::Crosshair
        } else {
            Drag::new(p, pos, self.spectrum.current(t)).cursor()
        };
        ui.ctx().set_cursor_icon(cursor);
        paint_readout(ui, p, pointer, ink);
    }

    fn start_spectrum_drag(&mut self, p: Plane, t: &Track, start: egui::Pos2, force_new: bool) {
        if self.spectrum.pencil.active && !self.spectrum.reduction.open {
            self.spectrum.select(None);
            self.spectrum.pencil.start(p, start, &self.spectrum.cache);
            return;
        }
        let hit = (!force_new)
            .then(|| p.hit(&t.spectral.edits, start))
            .flatten();
        if hit.is_some() {
            self.spectrum.select(hit);
        }
        let current = if force_new {
            None
        } else {
            self.spectrum.current(t)
        };
        let drag = Drag::new(p, start, current);
        if drag.cursor() == egui::CursorIcon::Crosshair {
            self.spectrum.select(None);
        }
        self.spectrum.drag = Some(drag);
    }

    fn edit_gesture(
        &mut self,
        r: &egui::Response,
        p: Plane,
        t: &Track,
        pos: egui::Pos2,
        force_new: bool,
    ) {
        if r.clicked() {
            let hit = p.hit(&t.spectral.edits, pos);
            self.spectrum.select(hit);
            if hit.is_none() {
                self.seek(p.t(pos.x));
            }
        }
        if r.drag_started_by(PointerButton::Primary) {
            let start = pos - r.total_drag_delta().unwrap_or_default();
            self.start_spectrum_drag(p, t, start, force_new);
        }
        if self.spectrum.pencil.drawing() {
            self.spectrum.draft = self.spectrum.pencil.draw(p, pos, &self.spectrum.cache);
            return;
        }
        if let Some(drag) = &self.spectrum.drag
            && let Some(edit) = drag.value(p, pos)
        {
            if let Some(i) = self.spectrum.selected {
                if t.spectral.edits.get(i).is_some_and(|v| *v != edit) {
                    self.put_mask(t.id, edit);
                }
            } else {
                self.spectrum.draft = Some(edit);
            }
        }
    }

    fn apply_mask(&mut self, action: Action) {
        let Some(t) = self
            .spectrum
            .track
            .and_then(|id| self.doc.project().track(id))
        else {
            return;
        };
        let Some(mut e) = self.spectrum.current(t) else {
            return;
        };
        e.action = action;
        self.put_mask(t.id, e);
    }
    fn put_mask(&mut self, id: Id, e: Edit) {
        if !e.valid() {
            return;
        }
        if self.spectrum.pencil.active {
            self.spectrum.pencil.remember(&e);
        }
        if let Some(i) = self.spectrum.selected {
            self.modify_track(id, |t| {
                if let Some(v) = t.spectral.edits.get_mut(i) {
                    *v = e;
                }
            });
        } else if let Some(t) = self.doc.project().track(id) {
            let next = t.spectral.edits.len();
            if next >= MAX_EDITS {
                self.warning =
                    Some("This track has reached its limit of 256 spectral edits".into());
                return;
            }
            self.modify_track(id, |t| t.spectral.edits.push(e));
            self.spectrum.select(Some(next));
        }
    }

    fn remove_mask(&mut self) {
        if let (Some(id), Some(i)) = (self.spectrum.track, self.spectrum.selected) {
            self.modify_track(id, |t| {
                if i < t.spectral.edits.len() {
                    t.spectral.edits.remove(i);
                }
            });
            self.spectrum.select(None);
        }
    }

    fn listen_mask(&mut self, mode: Listen) {
        if self.live.recording() {
            return;
        }
        let Some(track) = self
            .spectrum
            .track
            .and_then(|id| self.doc.project().track(id))
        else {
            return;
        };
        let edit = self.spectrum.current(track);
        let range = edit
            .as_ref()
            .map(|e| (e.start, e.end))
            .or(self.selection)
            .unwrap_or_else(|| {
                (
                    track
                        .clips
                        .iter()
                        .map(|c| c.start)
                        .min_by(f64::total_cmp)
                        .unwrap_or(0.),
                    track.end(),
                )
            });
        if range.0 >= range.1 {
            return;
        }
        let id = track.id;
        let mut source = self.doc.session().clone();
        let p = &mut source.project;
        p.tracks.retain(|t| t.id == id);
        p.labels.clear();
        p.label_tracks.clear();

        p.master_effects = Default::default();
        p.master = 1.;
        let t = &mut p.tracks[0];
        t.effects = Default::default();
        t.rack.clear();
        t.sends.clear();
        t.output = None;
        t.mute = false;
        t.eq = [0.; 3];
        t.gain = 1.;
        t.pan = 0.;
        t.volume = Default::default();
        t.spectral.edits.clear();
        if matches!(mode, Listen::Clean | Listen::Noise) {
            let Some(n) = &mut t.spectral.noise else {
                return;
            };
            n.enabled = true;
            if n.settings.reduction_db == 0. && matches!(mode, Listen::Noise) {
                return;
            }
        } else {
            t.spectral.noise = None;
            if !matches!(mode, Listen::Source | Listen::Raw) {
                let Some(mut e) = edit else {
                    return;
                };
                if matches!(mode, Listen::Band) {
                    // Listen to what a deletion removes. This also silences
                    // the unselected channel and respects both edge fades.
                    e.action = Action::Delete;
                }
                if matches!(mode, Listen::Removed) && e.action == Action::Gain(0.) {
                    return;
                }
                e.enabled = true;
                t.spectral.edits.push(e);
            }
        }
        p.time_warp = None;
        source.release_unused_media();
        let mut runtime = super::signal::Runtime::default();
        if matches!(mode, Listen::Band | Listen::Removed | Listen::Noise) {
            runtime.removed = Some(id);
        }
        let plan = Plan {
            session: source.into(),
            runtime,
            range,
            repeat: false,
            recording: false,
            include_tails: false,
        };
        self.stop();
        self.audition = Some(Playback::play(plan, range.0));
    }
}

fn paint_readout(ui: &Ui, p: Plane, pos: egui::Pos2, ink: Ink) {
    let area = p.axis.rect.shrink(4.);
    let painter = ui.painter_at(area);
    painter.hline(area.x_range(), pos.y, (0.7, ink.soft.gamma_multiply(0.55)));
    painter.vline(pos.x, area.y_range(), (0.7, ink.soft.gamma_multiply(0.55)));
    let origin = pos2(
        (pos.x + 9.).min(area.right() - 157.),
        (pos.y - 25.).max(area.top()),
    );
    let tag = Rect::from_min_size(origin, vec2(157., 20.));
    painter.rect_filled(tag, 4, ink.panel);
    center(
        ui,
        tag,
        &format!("{}    {:.1} Hz", timecode(p.t(pos.x)), p.hz(pos.y)),
        ink.text,
    );
}
