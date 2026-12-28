//! Use one polar projection for the handles, the previews and the hit test.
use super::*;
use egui::CursorIcon;
use std::f32::consts::{FRAC_PI_2, TAU};

mod ink;
mod table;
#[cfg(test)]
mod tests;

pub(super) struct Dial {
    rect: Rect,
    center: Pos2,
    radius: f32,
    directions: Vec<Vec2>,
    labels: Vec<Rect>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    Score(Point),
    Axis(usize),
}

impl Dial {
    pub(super) fn fit(rect: Rect, count: usize, selected: usize) -> Self {
        let center = rect.center();
        let width = (rect.width() * 0.21).clamp(52., 116.);
        let radius = (rect.width() * 0.5 - width - 12.)
            .min(rect.height() * 0.5 - 51.)
            .max(16.);
        let directions: Vec<_> = (0..count)
            .map(|i| Vec2::angled(TAU * i as f32 / count as f32 - FRAC_PI_2))
            .collect();
        let mut labels = vec![Rect::NOTHING; count];
        let dense = count > 10 || radius < 90.;
        let height = if dense { 24. } else { 37. };
        let distance = vec2(radius + width * 0.61, radius + height * 0.7);
        for step in 0..count {
            let i = (selected + step) % count;
            let at = center + directions[i] * distance;
            let w = width.min(2. * (at.x - rect.left()).min(rect.right() - at.x) - 6.);
            let area = Rect::from_center_size(at, vec2(w, height));
            if w > 20. && !labels.iter().any(|x| x.intersects(area.expand(1.))) {
                labels[i] = area;
            }
        }
        Self {
            rect,
            center,
            radius,
            directions,
            labels,
        }
    }

    pub(super) fn at(&self, axis: usize, t: f32) -> Pos2 {
        self.center + self.directions[axis] * self.radius * t.clamp(0., 1.)
    }

    fn hit(&self, radar: &Radar, at: Pos2) -> Option<Hit> {
        if let Some(index) = self.labels.iter().position(|r| r.contains(at)) {
            if let Some((point, _)) = radar
                .readouts(index, self.labels[index])
                .find(|(_, rect)| rect.contains(at))
            {
                return Some(Hit::Score(point));
            }
            return Some(Hit::Axis(index));
        }
        let mut best = None;
        let mut distance = 12.;
        let active = radar.selected;
        // Coincident points prefer the current series, then the chosen spoke.
        for offset in 0..radar.doc.curves.len() {
            let series = (offset + active.series) % radar.doc.curves.len();
            let n = self.directions.len();
            for i in 0..n {
                let axis = (i + active.axis) % n;
                let point = Point { series, axis };
                let t = radar.doc.extent.fraction(radar.doc.score(point));
                let d = at.distance(self.at(axis, t));
                if d < distance {
                    distance = d;
                    best = Some(Hit::Score(point));
                }
            }
        }
        best
    }

    fn drop_axis(&self, at: Pos2) -> Option<usize> {
        if let Some(i) = self.labels.iter().position(|r| r.contains(at)) {
            return Some(i);
        }
        let offset = at - self.center;
        if offset.length() < 0.70 * self.radius || !self.rect.contains(at) {
            return None;
        }
        self.directions
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a.dot(offset).total_cmp(&b.dot(offset)))
            .map(|(index, _)| index)
    }
}

impl Document {
    fn step(&self, fine: bool) -> f64 {
        let span = self.maximum - self.data.options.min;
        let power = (span / 80.).log10().round() - f64::from(u8::from(fine));
        10f64.powf(power)
    }

    fn snap(&self, v: f64, fine: bool) -> f64 {
        let step = self.step(fine);
        if step < 1. {
            let precision = (1. / step).round();
            (v * precision).round() / precision
        } else {
            (v / step).round() * step
        }
    }

    fn dragged_score(&self, original: f64, shift: f32, fine: bool) -> f64 {
        // Sliding across a spoke should not round an authored score, even
        // if it has more precision than the handle or lies off the grid.
        if shift.abs() < 1e-6 {
            return original;
        }
        let t = self.extent.fraction(original).clamp(0., 1.) + shift;
        let min = self.data.options.min;
        if t >= 1. {
            self.maximum
        } else if t <= 0. {
            min
        } else {
            self.snap(self.extent.value(t), fine)
                .clamp(min, self.maximum)
        }
    }
}

impl Radar {
    // A printed score is also a direct target for its series, including
    // when that point is underneath a coincident point on the spoke.
    fn readouts(&self, axis: usize, area: Rect) -> impl Iterator<Item = (Point, Rect)> {
        let n = self.doc.curves.len();
        let group = n <= 3 && area.width() / n as f32 >= 33.;
        let count = if area.height() <= 28. {
            0
        } else if group {
            n
        } else {
            1
        };
        let width = if group {
            ((area.width() - 4.) / n as f32).min(47.)
        } else {
            area.width() - 4.
        };
        let active = self.selected.series;
        (0..count).map(move |i| {
            let series = if group { i } else { active };
            let x = width * (i as f32 - (count - 1) as f32 * 0.5);
            let at = area.center() + vec2(x, 9.);
            (
                Point { series, axis },
                Rect::from_center_size(at, vec2(width, 16.)),
            )
        })
    }

    pub(super) fn dial(&mut self, ui: &mut Ui, view: &View, p: &AppPalette) -> Option<Edit> {
        let (rect, response) = drawing::canvas(ui, view);
        let dial = Dial::fit(rect, self.doc.axes.len(), self.selected.axis);
        if let Some(at) = drawing::press(ui, &response)
            && let Some(hit) = dial.hit(self, at)
        {
            self.begin(hit, at, &response);
        }
        let edit = self.gesture(ui, &response, Some(&dial));
        let edit = if self.drag.is_none() && edit.is_none() {
            self.keyboard(ui, &response, false)
        } else {
            edit
        };
        let hover = response.hover_pos().and_then(|at| dial.hit(self, at));
        dial.paint(&ui.painter_at(rect), p, self, hover);
        if self.drag.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        } else if let Some(hit) = hover {
            self.tooltip(response, hit);
        }
        edit
    }

    fn begin(&mut self, hit: Hit, at: Pos2, response: &Response) {
        let drag = match hit {
            Hit::Score(point) => {
                self.select(point);
                self.fields.focus_score = response.double_clicked();
                Drag::Score {
                    origin: at,
                    value: self.doc.score(point),
                }
            }
            Hit::Axis(axis) => {
                self.select(Point {
                    axis,
                    ..self.selected
                });
                self.fields.rename = response.double_clicked().then_some(Part::Axis);
                Drag::Axis {
                    location: at,
                    over: None,
                }
            }
        };
        if response.drag_started_by(egui::PointerButton::Primary) {
            self.drag = Some(drag);
        }
    }

    fn gesture(&mut self, ui: &Ui, response: &Response, dial: Option<&Dial>) -> Option<Edit> {
        let drag = self.drag.as_mut()?;
        let axis = self.selected.axis;
        let initial = self.doc.score(self.selected);
        if let Some(pt) = response.interact_pointer_pos() {
            match drag {
                Drag::Axis { location, over } => {
                    *location = pt;
                    *over = dial.and_then(|d| d.drop_axis(pt)).filter(|&a| a != axis);
                }
                Drag::Score { origin, value } => {
                    let delta = pt - *origin;
                    let shift = match dial {
                        Some(dial) => delta.dot(dial.directions[axis]) / dial.radius,
                        None => delta.x / response.rect.width().max(1.),
                    };
                    *value =
                        self.doc
                            .dragged_score(initial, shift, ui.input(|i| i.modifiers.shift));
                }
            }
        }
        if ui.input(|i| i.pointer.primary_down()) {
            return None;
        }
        ui.ctx().request_repaint();
        match self.drag.take()? {
            Drag::Axis { over, .. } => over.map(Edit::Swap),
            Drag::Score { value, .. } => (value != initial).then_some(Edit::Score(value)),
        }
    }

    fn tooltip(&self, response: Response, hit: Hit) {
        let text = match hit {
            Hit::Axis(axis) => format!(
                "{}\nDrag to exchange axes. Double-click to rename.",
                self.doc.data.axes[axis].label
            ),
            Hit::Score(pt) => format!(
                "{} · {}    {}\nDrag along the spoke. Double-click for an exact score.",
                self.doc.data.curves[pt.series].label,
                self.doc.data.axes[pt.axis].label,
                self.doc.score(pt)
            ),
        };
        response
            .on_hover_cursor(CursorIcon::Grab)
            .on_hover_text_at_pointer(text);
    }

    fn keyboard(&mut self, ui: &Ui, response: &Response, table: bool) -> Option<Edit> {
        if !response.has_focus() {
            return None;
        }
        drawing::lock_arrows(ui, response.id);
        let key = ui.input_mut(|i| {
            [
                Key::ArrowRight,
                Key::ArrowLeft,
                Key::ArrowUp,
                Key::ArrowDown,
                Key::Plus,
                Key::Minus,
                Key::Equals,
                Key::Enter,
            ]
            .into_iter()
            .find(|&key| i.consume_key(egui::Modifiers::NONE, key))
        })?;
        let mut next = self.selected;
        let axes = (&mut next.axis, self.doc.axes.len());
        let series = (&mut next.series, self.doc.curves.len());
        let ((x, width), (y, height)) = if table {
            (series, axes)
        } else {
            (axes, series)
        };
        match key {
            Key::ArrowRight => *x = (*x + 1) % width,
            Key::ArrowLeft => *x = (*x + width - 1) % width,
            Key::ArrowDown => *y = (*y + 1) % height,
            Key::ArrowUp => *y = (*y + height - 1) % height,
            Key::Enter => {
                self.fields.focus_score = true;
                return None;
            }
            _ => {
                let fine = ui.input(|i| i.modifiers.shift);
                let direction = if key == Key::Minus { -1. } else { 1. };
                let next = self.doc.score(next) + direction * self.doc.step(fine);
                return Some(Edit::Score(self.doc.snap(next, fine).clamp(0., MAX_VALUE)));
            }
        }
        self.select(next);
        self.fields.focus_cell = table;
        ui.ctx().request_repaint();
        None
    }

    pub(super) fn hint(&self, ui: &mut Ui, table: bool) {
        if let Some(notice) = &self.notice {
            ui.colored_label(ui.visuals().warn_fg_color, notice);
            return;
        }
        let text = match self.drag {
            Some(Drag::Score {value, ..}) => format!(
                "Score    {}  →  {value}      ·      Shift for finer steps      ·      Esc to cancel",
                self.doc.score(self.selected)),
            Some(Drag::Axis {over: Some(target), ..}) => format!(
                "Exchange {} and {}    ·    Esc to cancel",
                short(&self.fields.axis, 20), short(&self.doc.data.axes[target].label, 20)),
            Some(Drag::Axis {..}) => "Drop on another spoke to exchange axes    ·    Esc to cancel".into(),
            None if table => "Drag a score horizontally    ·    Double-click for exact entry".into(),
            None => "Drag points along spokes    ·    Drag labels to exchange axes    ·    Shift for finer steps".into(),
        };
        ui.small(text);
    }
}
