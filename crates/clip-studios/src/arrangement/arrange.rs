//! A single time axis. The left column, ruler and editing surface share the
//! same scroll transform. Rendering never opens media.
mod envelope;
mod gestures;
mod paint;
use super::{
    Studio,
    surface::{Axis, Ink, text, timecode},
};
use clip_timeline::{Id, Kind, Track};
use egui::{
    Align, Align2, Layout, PointerButton, Rect, RichText, Sense, Ui, UiBuilder, pos2, vec2,
};
pub(super) use gestures::Drag;

pub(super) const RULER: f32 = 55.;
#[derive(Clone, Copy)]
struct Rows {
    axis: Axis,
    top: f32,
    height: f32,
}
impl Rows {
    fn y(self, index: usize) -> f32 {
        self.top + index as f32 * self.height
    }
    fn lane(self, index: usize) -> Axis {
        self.axis.child(self.y(index) + 2., self.height - 4.)
    }
    fn row(self, y: f32) -> Option<usize> {
        (y >= self.axis.rect.top() && y >= self.top)
            .then(|| ((y - self.top) / self.height) as usize)
    }
}

impl Studio {
    pub(super) fn arrangement(&mut self, ui: &mut Ui, rect: Rect, ink: Ink) {
        if rect.width() < 100. || rect.height() < RULER + 4. {
            return;
        }
        ui.painter().rect_filled(rect, 3, ink.canvas);
        let head = super::surface::gutter(rect.width());
        let mut grid = rect;
        grid.min.x += head;
        if self.view.fit {
            let (a, b) = self.duration();
            self.view.zoom =
                ((grid.width() as f64 - 32.).max(1.) / (b - a).max(0.001)).clamp(0.0001, 2e6);
            self.view.left = a - 9. / self.view.zoom;
            self.view.fit = false;
        }
        let response = ui.interact(
            grid,
            ui.make_persistent_id("timeline-plane"),
            Sense::click_and_drag(),
        );
        self.navigate(ui, grid, &response);
        let full = Axis::new(grid, &self.view);
        let body = full.child(rect.top() + RULER, rect.height() - RULER);
        let count = self.doc.project().tracks.len();
        let max = (self.view.height * count as f32 - body.rect.height()).max(0.);
        self.view.scroll = self.view.scroll.clamp(0., max);
        let rows = Rows {
            axis: body,
            top: body.rect.top() - self.view.scroll,
            height: self.view.height,
        };
        self.interact_rows(ui, &response, rows);
        let mut header = rect;
        header.max = body.rect.left_top();
        self.corner(ui, header, ink);
        let mut lanes = ui.new_child(UiBuilder::new().id_salt("arranger").max_rect(rect));
        lanes.shrink_clip_rect(rect);
        let ticks = full.ticks(&self.doc.project().clock, self.view.step());
        self.ruler(&lanes, full, &ticks, ink);
        lanes.shrink_clip_rect(Rect::from_min_max(
            pos2(rect.left(), body.rect.top()),
            rect.max,
        ));
        self.paint_rows(&mut lanes, rows, &ticks, ink);
        self.overlay(ui, full, ink);
    }
    fn navigate(&mut self, ui: &mut Ui, rect: Rect, r: &egui::Response) {
        if let Some(pos) = r.hover_pos() {
            let (wheel, zoom) = ui.input(|i| (i.smooth_scroll_delta(), i.zoom_delta()));
            let factor = if pos.y < rect.top() + RULER {
                zoom * (wheel.y / 240.).exp()
            } else {
                self.view.scroll -= wheel.y;
                zoom
            };
            if factor != 1. {
                self.view.zoom_at(pos.x - rect.left(), factor as f64);
            }
            self.view.left -= wheel.x as f64 / self.view.zoom;
        }
        if r.dragged_by(PointerButton::Middle) {
            self.view.left -= r.drag_delta().x as f64 / self.view.zoom;
            self.view.scroll -= r.drag_delta().y;
        } else if self.player.is_some() && self.follow && self.drag.is_none() {
            let window = rect.width() as f64 / self.view.zoom;
            if self.cursor > self.view.left + window * 0.96 || self.cursor < self.view.left {
                self.view.left = self.cursor - window * 0.13;
            }
        }
        self.view.left = self
            .view
            .left
            .clamp(-clip_timeline::MAX_TIME, clip_timeline::MAX_TIME);
    }
    fn corner(&mut self, ui: &mut Ui, rect: Rect, ink: Ink) {
        ui.painter().rect_filled(rect, 0, ink.panel);
        let mut bar = ui.new_child(
            UiBuilder::new()
                .max_rect(rect.shrink(5.))
                .layout(Layout::left_to_right(Align::Center)),
        );
        bar.shrink_clip_rect(rect);
        self.add_menu(&mut bar);
        if rect.width() > 165. {
            let mut master = self.doc.project().master;
            if super::inspector::level(&mut bar, &mut master, "Master", 64.) {
                self.doc.edit().project.master = master;
            }
        }
        if let Some(&peak) = self.peaks.get(&0) {
            paint::meter(ui, rect, peak, ink);
        }
    }

    fn paint_rows(&mut self, ui: &mut Ui, rows: Rows, ticks: &[(f32, f64, bool)], ink: Ink) {
        let start = (self.view.scroll / rows.height) as usize;
        let end = start + (rows.axis.rect.height() / rows.height).ceil() as usize + 1;
        let data = self.doc.snapshot();
        for (i, t) in data.project.tracks.iter().enumerate().take(end).skip(start) {
            let lane = rows.lane(i);
            let tint = ink.track(i, t.color);
            let mut header = lane.rect;
            header.min.x = ui.max_rect().left();
            header.max.x = lane.rect.left() - 2.;
            self.track_head(ui, header, t, i, ink);
            let fill = if self.track == Some(t.id) {
                ink.panel.lerp_to_gamma(tint, 0.055)
            } else {
                ink.panel
            };
            let mut grid = ui.new_child(UiBuilder::new().id_salt(t.id).max_rect(lane.rect));
            grid.shrink_clip_rect(lane.rect);
            grid.painter().rect_filled(lane.rect, 0, fill);
            for &(x, _, major) in ticks {
                let line = ink.text.gamma_multiply(if major { 0.19 } else { 0.057 });
                grid.painter().vline(x, lane.rect.y_range(), (1., line));
            }
            self.content(&grid, lane, &data, t, tint, ink);
            self.live.draw(&grid, t.id, lane, self.cursor, ink);
        }
        if data.project.tracks.is_empty() {
            text(
                ui,
                rows.axis.rect,
                Align2::CENTER_CENTER,
                "Add a track or import audio or MIDI",
                15.,
                ink.soft,
            );
        }
    }
    fn track_head(&mut self, ui: &mut Ui, rect: Rect, t: &Track, index: usize, ink: Ink) {
        let tint = ink.track(index, t.color);
        let selected = self.track == Some(t.id);
        let p = ui.painter();
        p.rect_filled(
            rect,
            0,
            if selected {
                ink.raised.lerp_to_gamma(tint, 0.1)
            } else {
                ink.panel
            },
        );
        p.rect_filled(
            Rect::from_min_size(
                rect.min,
                vec2(if selected { 4. } else { 2. }, rect.height()),
            ),
            0,
            self.live.arm_color(t.id, ink).unwrap_or(tint),
        );
        if let Some(&peak) = self.peaks.get(&t.id) {
            paint::meter(ui, rect, peak, ink);
        }
        let id = ui.make_persistent_id(("head", t.id));
        if ui.interact(rect, id, Sense::click()).clicked() {
            self.select_track(t.id);
        }
        let mut h = ui.new_child(
            UiBuilder::new()
                .id_salt(id)
                .max_rect(rect.shrink2(vec2(8., 5.))),
        );
        h.shrink_clip_rect(rect);
        h.spacing_mut().item_spacing = vec2(4., 4.);
        let name = if t.name.is_empty() {
            "Untitled"
        } else {
            &t.name
        };
        h.horizontal(|ui| {
            ui.label(
                RichText::new(format!("{:02}", index + 1))
                    .small()
                    .color(tint),
            );
            if ui
                .add(
                    egui::Label::new(RichText::new(name).strong())
                        .truncate()
                        .sense(Sense::click()),
                )
                .clicked()
            {
                self.select_track(t.id);
            }
        });
        h.horizontal_wrapped(|ui| {
            self.mute_solo(ui, t);
            if rect.width() > 156. {
                let mut gain = t.gain;
                if super::inspector::level(ui, &mut gain, "Level", 64.) {
                    self.modify_track(t.id, |r| r.gain = gain);
                }
            }
        });
        if rect.height() > 84. {
            self.track_summary(&mut h, t, ink);
        }
    }
    fn track_summary(&mut self, h: &mut Ui, t: &Track, ink: Ink) {
        let detail = match t.kind {
            Kind::Instrument => {
                if h.selectable_label(self.roll.active() == Some(t.id), "Piano roll")
                    .clicked()
                {
                    if self.roll.active() == Some(t.id) {
                        self.roll.close();
                    } else {
                        self.open_roll(t.id);
                    }
                }
                return;
            }
            Kind::Audio if t.clips.len() == 1 => "1 region".into(),
            Kind::Audio => format!("{} regions", t.clips.len()),
            Kind::Bus => "Return bus".into(),
        };
        let output = t
            .output
            .and_then(|id| self.doc.project().track(id))
            .map_or("Master", |x| x.name.as_str());
        h.add(
            egui::Label::new(
                RichText::new(format!("{detail}  →  {output}"))
                    .small()
                    .color(ink.soft),
            )
            .truncate(),
        );
    }
    pub(super) fn modify_track(&mut self, id: Id, apply: impl FnOnce(&mut Track)) {
        if let Some(row) = self.doc.track(id) {
            apply(row);
        }
    }
    pub(super) fn mute_solo(&mut self, ui: &mut Ui, t: &Track) {
        for (label, value, hint) in [("M", t.mute, "Mute track"), ("S", t.solo, "Solo track")] {
            if ui
                .add_sized([27., 22.], egui::Button::new(label).selected(value))
                .on_hover_text(hint)
                .clicked()
            {
                self.modify_track(t.id, |r| {
                    if label == "M" {
                        r.mute = !value
                    } else {
                        r.solo = !value
                    }
                });
            }
        }
    }
    fn ruler(&self, ui: &Ui, axis: Axis, ticks: &[(f32, f64, bool)], ink: Ink) {
        let r = axis.child(axis.rect.top(), RULER - 1.).rect;
        let p = ui.painter().with_clip_rect(r);
        p.rect_filled(r, 0, ink.panel);
        let clock = &self.doc.project().clock;
        let mut last = f32::NEG_INFINITY;
        let mut stride = 1.;
        while stride * axis.zoom * 60. / clock.bpm < 66. {
            stride *= 2.;
        }
        for &(x, b, major) in ticks {
            let y = if major { 0. } else { 27. };
            p.vline(
                x,
                r.top() + y..=r.top() + 32.,
                (1., if major { ink.soft } else { ink.dim }),
            );
            if (!major && (b / stride - (b / stride).round()).abs() > 1e-6) || x - last < 64. {
                continue;
            }
            if x + 53. > r.right() {
                continue;
            }
            let (bar, beat) = clock.musical_position(b);
            let label = if (beat - beat.round()).abs() < 1e-7 {
                format!("{bar}.{}", beat.round() as i64)
            } else {
                format!("Bar {bar}")
            };
            p.text(
                pos2(x + 4., r.top() + 1.),
                Align2::LEFT_TOP,
                label,
                egui::FontId::monospace(12.),
                if major { ink.focus } else { ink.text },
            );
            p.text(
                pos2(x + 4., r.top() + 16.),
                Align2::LEFT_TOP,
                timecode(clock.seconds(b)),
                egui::FontId::monospace(10.),
                ink.soft,
            );
            last = x;
        }
        self.markers(ui, axis, ink);
    }
    fn markers(&self, ui: &Ui, axis: Axis, ink: Ink) {
        let r = axis.child(axis.rect.top() + 33., 21.).rect;
        let p = ui.painter().with_clip_rect(r);
        for label in &self.doc.project().labels {
            let x = axis.x(label.start);
            if axis.x(label.end) < r.left() - 200. || x > r.right() {
                continue;
            }
            let end = axis.x(label.end).max(x + 5.);
            p.rect_filled(
                Rect::from_x_y_ranges(x..=end, r.y_range()),
                2,
                ink.warm.gamma_multiply(0.18),
            );
            p.vline(x, r.y_range(), (2., ink.warm));
            p.text(
                pos2(x + 5., r.center().y),
                Align2::LEFT_CENTER,
                &label.title,
                egui::FontId::proportional(12.),
                ink.warm,
            );
        }
    }
    pub(super) fn overlay(&self, ui: &Ui, axis: Axis, ink: Ink) {
        let p = ui.painter().with_clip_rect(axis.rect);
        let y = axis.rect.y_range();
        if let Some((a, b)) = self.selection {
            p.rect_filled(axis.range(a, b), 0, ink.focus.gamma_multiply(0.13));
            for t in [a, b] {
                p.vline(axis.x(t), y, (1., ink.focus));
            }
        }
        let x = axis.x(self.cursor);
        let top = axis.rect.top();
        p.vline(x, y, (1.25, ink.text));
        p.add(egui::Shape::convex_polygon(
            vec![pos2(x - 5., top), pos2(x + 5., top), pos2(x, top + 8.)],
            ink.text,
            egui::Stroke::NONE,
        ));
    }
}
