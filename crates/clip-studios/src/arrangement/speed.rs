//! A rate lane shares the horizontal zoom of the timeline. Audio and notes
//! stay in project time. The output clock integrates this curve.
use super::{
    Studio,
    surface::{self, Axis, Ink},
};
use clip_timeline::{
    MAX_TIME,
    timewarp::{Display, Interpolation, MAX_RATE, MIN_RATE, RatePoint, TimeWarp},
};
use egui::{Align2, DragValue, FontId, Pos2, Rect, RichText, Sense, Stroke, Ui, UiBuilder, pos2};

#[derive(Default)]
pub(super) struct Editor {
    collapsed: bool,
    held: Option<usize>,
    selected: Option<usize>,
}

impl Studio {
    pub(super) fn speed_menu(&mut self, ui: &mut Ui) {
        let exists = self.doc.project().time_warp.is_some();
        let label = if exists {
            "Show time track"
        } else {
            "Add time track"
        };
        if ui
            .add_enabled(!self.live.recording(), egui::Button::new(label))
            .on_hover_text("Change speed and pitch together across the arrangement")
            .clicked()
        {
            if !exists {
                self.doc.edit().project.time_warp = Some(TimeWarp::default());
            }
            self.speed = Editor::default();
            ui.close();
        }
    }

    pub(super) fn speed_toggle(&mut self, ui: &mut Ui) {
        let Some(w) = &self.doc.project().time_warp else {
            return;
        };
        let text = if w.bypassed() {
            "Rate off".into()
        } else {
            format!("{:.2}×", w.rate_at(self.cursor))
        };
        if ui
            .selectable_label(!self.speed.collapsed, text)
            .on_hover_text("Show or hide the time track")
            .clicked()
        {
            self.speed.collapsed = !self.speed.collapsed;
        }
    }

    pub(super) fn speed_lane(&mut self, ui: &mut Ui, rect: Rect, ink: Ink) -> Rect {
        let Some(w) = self.doc.project().time_warp.clone() else {
            return rect;
        };
        if self.speed.collapsed || rect.height() < 360. || rect.width() < 315. {
            return rect;
        }
        let lane = Rect::from_min_size(rect.min, egui::vec2(rect.width(), 104.));
        let gutter = surface::gutter(rect.width());
        let left = Rect::from_min_size(lane.min, egui::vec2(gutter, lane.height()));
        let plot = Axis::new(
            Rect::from_min_max(left.right_top(), lane.max).shrink2(egui::vec2(0., 6.)),
            &self.view,
        );
        ui.painter().rect_filled(lane, 3, ink.panel);
        let r = ui.interact(
            plot.rect,
            ui.make_persistent_id("time track"),
            Sense::click_and_drag(),
        );
        let mut tools = ui.new_child(
            UiBuilder::new()
                .id_salt("time track controls")
                .max_rect(left.shrink(5.)),
        );
        tools.shrink_clip_rect(left);
        let p = ui.painter_at(plot.rect);
        let tint = if w.bypassed() { ink.dim } else { ink.warm };
        let graph = Graph {
            axis: plot,
            display: w.display(),
        };
        p.vline(plot.x(self.cursor), plot.rect.y_range(), (1.5, ink.text));
        graph.paint(&p, &w, tint, ink);
        let mut next = w.clone();
        tools.add_enabled_ui(!self.live.recording(), |ui| {
            self.speed_tools(ui, &mut next, ink)
        });
        if !self.live.recording() {
            self.speed_drag(&r, graph, &mut next, ink);
        }
        if next != w {
            self.doc.edit().project.time_warp = Some(next);
        }
        Rect::from_min_max(lane.left_bottom() + egui::vec2(0., 3.), rect.max)
    }

    fn speed_tools(&mut self, ui: &mut Ui, w: &mut TimeWarp, ink: Ink) {
        ui.spacing_mut().item_spacing = egui::vec2(4., 3.);
        ui.spacing_mut().button_padding = egui::vec2(5., 2.);
        ui.spacing_mut().interact_size.y = 21.;
        ui.horizontal(|ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(&w.display().name)
                        .small()
                        .color(ink.warm)
                        .strong(),
                )
                .truncate(),
            );
        });
        ui.horizontal(|ui| {
            if ui.selectable_label(w.bypassed(), "Bypass").clicked() {
                *w = w.clone().with_bypass(!w.bypassed());
            }
            ui.menu_button("Setup", |ui| {
                if speed_settings(ui, w).is_err() {
                    ui.small("Choose a valid speed range.");
                }
                ui.separator();
                if ui.button("Remove time track").clicked() {
                    self.doc.edit().project.time_warp = None;
                    self.speed = Editor::default();
                    ui.close();
                }
            });
        });
        let Some(i) = self.speed.selected.filter(|&i| i < w.points().len()) else {
            ui.small("Click to add. Drag a handle. Right-click to remove.");
            return;
        };
        let mut point = w.points()[i];
        ui.horizontal_wrapped(|ui| {
            let time = ui
                .add(
                    DragValue::new(&mut point.time)
                        .speed(0.001)
                        .min_decimals(3)
                        .suffix(" s"),
                )
                .on_hover_text("Point time")
                .changed();
            let rate = ui
                .add(
                    DragValue::new(&mut point.rate)
                        .range(MIN_RATE..=MAX_RATE)
                        .speed(0.001)
                        .min_decimals(3)
                        .suffix("×"),
                )
                .on_hover_text("Playback speed")
                .changed();
            if time || rate {
                self.rate_point(w, Some(i), Some(point));
            }
        });
    }

    fn speed_drag(&mut self, r: &egui::Response, g: Graph<'_>, w: &mut TimeWarp, ink: Ink) {
        if !r.dragged() {
            self.speed.held = None;
        }
        let Some(pos) = r.interact_pointer_pos().or_else(|| r.hover_pos()) else {
            return;
        };
        let at = if r.drag_started() {
            pos - r.total_drag_delta().unwrap_or_default()
        } else {
            pos
        };
        let hit = g.nearest(w, at);
        if r.secondary_clicked() {
            if hit.is_some() {
                self.rate_point(w, hit, None);
            }
            return;
        }
        let mut time = g.axis.time(pos.x);
        if !r.ctx.input(|i| i.modifiers.alt) {
            time = self.doc.project().clock.snap(time, self.view.snap);
        }
        let point = RatePoint {
            time,
            rate: g.rate(pos.y),
        };
        if r.clicked() && hit.is_some() {
            self.speed.selected = hit;
        } else if r.clicked() || r.drag_started() {
            self.rate_point(w, hit, Some(point));
            self.speed.held = self.speed.selected;
        } else if r.dragged() && self.speed.held.is_some() {
            self.rate_point(w, self.speed.held, Some(point));
        }
        let show = if r.dragged() { self.speed.held } else { hit };
        if let Some(&pt) = show.and_then(|i| w.points().get(i)) {
            let p = g.position(pt);
            let painter = r.ctx.layer_painter(r.layer_id).with_clip_rect(g.axis.rect);
            painter.circle_filled(p, 5., ink.text);
            painter.text(
                pos2(
                    p.x.clamp(g.axis.rect.left() + 56., g.axis.rect.right() - 56.),
                    (p.y - 18.).max(g.axis.rect.top()),
                ),
                Align2::CENTER_TOP,
                format!("{:.3} s   {:.3}×", pt.time, pt.rate),
                FontId::monospace(11.),
                ink.text,
            );
        }
    }

    fn rate_point(&mut self, w: &mut TimeWarp, i: Option<usize>, point: Option<RatePoint>) {
        let mut data = w.points().to_vec();
        let i = i.filter(|&i| i < data.len());
        if let Some(index) = i {
            data.remove(index);
        }
        self.speed.selected = point.map(|mut pt| {
            pt.time = pt.time.clamp(-MAX_TIME, MAX_TIME);
            let index = i.unwrap_or_else(|| data.partition_point(|p| p.time <= pt.time));
            pt.time = pt.time.clamp(
                index.checked_sub(1).map_or(-MAX_TIME, |i| data[i].time),
                data.get(index).map_or(MAX_TIME, |p| p.time),
            );
            data.insert(index, pt);
            index
        });
        match rebuild(w, w.interpolation(), &data, w.display().clone()) {
            Ok(next) => *w = next,
            Err(e) => self.warning = Some(e),
        }
    }
}

fn rebuild(
    w: &TimeWarp,
    mode: Interpolation,
    points: &[RatePoint],
    display: Display,
) -> Result<TimeWarp, String> {
    TimeWarp::new(mode, points)?
        .with_bypass(w.bypassed())
        .with_display(display)
}

fn speed_settings(ui: &mut Ui, w: &mut TimeWarp) -> Result<(), String> {
    let mut display = w.display().clone();
    let mut mode = w.interpolation();
    ui.label("Rate between handles");
    ui.horizontal(|ui| {
        ui.selectable_value(&mut mode, Interpolation::Linear, "Linear");
        ui.selectable_value(&mut mode, Interpolation::Log, "Logarithmic");
    });
    ui.separator();
    ui.checkbox(&mut display.log, "Logarithmic axis");
    ui.horizontal(|ui| {
        ui.label("Display");
        ui.add(
            DragValue::new(&mut display.range_lower)
                .range(MIN_RATE..=MAX_RATE)
                .speed(0.01)
                .suffix("×"),
        );
        ui.add(
            DragValue::new(&mut display.range_upper)
                .range(MIN_RATE..=MAX_RATE)
                .speed(0.01)
                .suffix("×"),
        );
    });
    if mode != w.interpolation() || display != *w.display() {
        *w = rebuild(w, mode, w.points(), display)?;
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct Graph<'a> {
    axis: Axis,
    display: &'a Display,
}

impl Graph<'_> {
    fn rate(self, y: f32) -> f64 {
        let t = ((self.axis.rect.bottom() - y) / self.axis.rect.height()).clamp(0., 1.) as f64;
        let (lo, hi) = (self.display.range_lower, self.display.range_upper);
        let rate = if self.display.log {
            lo * (hi / lo).powf(t)
        } else {
            lo + (hi - lo) * t
        };
        if (rate - 1.).abs() < 0.015 {
            1.
        } else {
            rate.clamp(lo, hi)
        }
    }
    fn position(self, pt: RatePoint) -> Pos2 {
        let (lo, hi) = (self.display.range_lower, self.display.range_upper);
        let t = if self.display.log {
            (pt.rate / lo).ln() / (hi / lo).ln()
        } else {
            (pt.rate - lo) / (hi - lo)
        };
        pos2(
            self.axis.x(pt.time),
            self.axis.rect.bottom() - self.axis.rect.height() * t.clamp(0., 1.) as f32,
        )
    }
    fn points(self, w: &TimeWarp, left: f32, right: f32) -> std::ops::Range<usize> {
        w.points()
            .partition_point(|p| p.time < self.axis.time(left))
            ..w.points()
                .partition_point(|p| p.time <= self.axis.time(right))
    }
    fn nearest(self, w: &TimeWarp, pos: Pos2) -> Option<usize> {
        self.points(w, pos.x - 9., pos.x + 9.)
            .filter_map(|i| {
                let d = self.position(w.points()[i]).distance(pos);
                (d < 9.).then_some((i, d))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|p| p.0)
    }
    fn paint(self, p: &egui::Painter, w: &TimeWarp, tint: egui::Color32, ink: Ink) {
        let r = self.axis.rect;
        let mut prev = r.bottom() + 16.;
        for rate in [0.1, 0.25, 0.5, 1., 1.5, 2., 3., 4., 6., 8.] {
            if rate < self.display.range_lower || rate > self.display.range_upper {
                continue;
            }
            let y = self.position(RatePoint { time: 0., rate }).y;
            if prev - y < 14. {
                continue;
            }
            prev = y;
            p.hline(
                r.x_range(),
                y,
                if rate == 1. {
                    Stroke::new(1.5, ink.line)
                } else {
                    Stroke::new(0.75, ink.line)
                },
            );
            surface::scale_label(p, r, y, format!("{rate}×"), ink);
        }
        let count = (r.width().ceil() as usize).clamp(2, 2048);
        let line = (0..=count)
            .map(|i| {
                let time = self
                    .axis
                    .time(r.left() + r.width() * i as f32 / count as f32);
                self.position(RatePoint {
                    time,
                    rate: w.rate_at(time),
                })
            })
            .collect();
        p.add(egui::Shape::line(line, (1.9, tint)));
        let points = self.points(w, r.left(), r.right());
        let step = points.len().div_ceil(2048).max(1);
        for index in points.step_by(step) {
            let pos = self.position(w.points()[index]);
            p.circle_filled(pos, 4., ink.panel);
            p.circle_stroke(pos, 3.5, (1.6, tint));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dragging_handles_preserves_order_settings_and_bypass() {
        let mut s = Studio::blank(Default::default());
        let mut w = TimeWarp::default().with_bypass(true);
        let point = |time, rate| Some(RatePoint { time, rate });
        s.rate_point(&mut w, None, point(2., 2.));
        s.rate_point(&mut w, None, point(0., 0.5));
        s.rate_point(&mut w, Some(0), point(4., 1.2));
        assert!(w.bypassed());
        assert_eq!(w.points()[0].time, 2.);
        assert_eq!(w.rate_at(2.), 2.);
        s.rate_point(&mut w, Some(1), None);
        assert_eq!(w.rate_at(2.), 1.2);
        s.doc.edit().project.time_warp = Some(w.clone());
        assert!(s.doc.project().playback_warp().is_none());
        s.doc.edit().project.time_warp = Some(w.with_bypass(false));
        assert_eq!(s.doc.project().playback_warp().unwrap().rate_at(1.), 1.2);
    }
}
