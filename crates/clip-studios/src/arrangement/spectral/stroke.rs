//! A single gesture is a time-ordered contour. Crossing a previous part
//! of the stroke redraws that passage and keeps the untouched tail.
use super::{Action, Edit, Ink, Plane, map::Cache};
use clip_timeline::{Point, equalizer::Channel, spectral::MAX_POINTS};
use egui::{DragValue, Pos2, Rect, StrokeKind, Ui, pos2};

pub(super) struct Pencil {
    pub active: bool,
    width: f32,
    snap: bool,
    apply: bool,
    action: Action,
    partials: u8,
    channel: Channel,
    points: Vec<Point>,
    last: Option<Point>,
}

impl Default for Pencil {
    fn default() -> Self {
        Self {
            active: false,
            width: 160.,
            snap: false,
            apply: false,
            action: Action::Gain(-9.),
            partials: 1,
            channel: Channel::Stereo,
            points: Vec::new(),
            last: None,
        }
    }
}

impl Pencil {
    pub fn header(&mut self, ui: &mut Ui, top: f32) {
        ui.toggle_value(&mut self.active, "Brush")
            .on_hover_text("Trace a pitch across time  ·  B");
        if !self.active {
            return;
        }
        ui.add(
            DragValue::new(&mut self.width)
                .suffix(" Hz")
                .speed(2.)
                .range(1.0..=top)
                .max_decimals(1),
        )
        .on_hover_text("Full width of the next stroke in Hz  ·  Alt + wheel over the spectrum");
        ui.toggle_value(&mut self.snap, "Snap")
            .on_hover_text("Follow the strongest nearby ridge in the source");
        let label = match self.action {
            Action::Gain(g) => format!("{g:+.1} dB"),
            Action::Delete => "Delete".into(),
            Action::Repair => "Repair".into(),
            Action::Isolate => "Isolate".into(),
        };
        ui.toggle_value(&mut self.apply, format!("Paint {label}"))
            .on_hover_text(
                "Apply the last treatment on release. Leave off to audition each selection first.",
            );
    }

    pub fn remember(&mut self, edit: &Edit) {
        self.action = edit.action;
        self.partials = edit.brush.partials;
        self.channel = edit.brush.channel;
    }

    pub fn hover(&mut self, ui: &Ui, p: Plane, at: Pos2, cache: &Cache, ink: Ink) -> Pos2 {
        let top = p.rate as f32 / 2.;
        let scale = ui.input(|i| {
            if i.modifiers.alt {
                (i.smooth_scroll_delta().y / 220.).exp()
            } else {
                1.
            }
        });
        self.width = (self.width * scale).clamp(1., top);
        let point = self.point(p, at, cache);
        let half = self.width * 0.5;
        let hz = point.value.clamp(half, top - half);
        let painter = ui.painter_at(p.axis.rect);
        for k in 1..=self.partials {
            let center = hz * f32::from(k);
            if center - half > top {
                break;
            }
            let a = pos2(at.x - 4., p.y(center + half));
            let b = pos2(at.x + 4., p.y(center - half).max(a.y + 2.));
            painter.rect(
                Rect::from_min_max(a, b),
                2,
                ink.focus.gamma_multiply(0.35),
                (1., ink.text),
                StrokeKind::Inside,
            );
        }
        pos2(at.x, p.y(hz))
    }

    fn point(&self, p: Plane, at: Pos2, cache: &Cache) -> Point {
        let mut pt = Point::new(p.t(at.x), p.hz(at.y));
        if self.snap
            && let Some(hz) = cache.peak(pt.time, pt.value, 11.)
        {
            pt.value = hz;
        }
        pt
    }

    pub fn start(&mut self, p: Plane, at: Pos2, cache: &Cache) {
        self.cancel();
        self.add(self.point(p, at, cache));
    }

    fn add(&mut self, pt: Point) {
        let last = self.last.replace(pt).unwrap_or(pt);
        if pt == last && !self.points.is_empty() {
            return;
        }
        let first = self
            .points
            .partition_point(|p| p.time < last.time.min(pt.time));
        let end = self
            .points
            .partition_point(|p| p.time <= last.time.max(pt.time));
        if pt.time == last.time {
            self.points.splice(first..end, [pt]);
        } else if pt.time > last.time {
            self.points.splice(first..end, [last, pt]);
        } else {
            self.points.splice(first..end, [pt, last]);
        }
        if self.points.len() > MAX_POINTS {
            // Preserve both ends and the current point, thin interior samples.
            let n = self.points.len();
            let mut k = 0;
            self.points.retain(|p| {
                k += 1;
                k == n || k % 2 == 1 || p.time == pt.time
            });
        }
    }

    pub fn draw(&mut self, p: Plane, at: Pos2, cache: &Cache) -> Option<Edit> {
        // Sample between input events so a fast sweep follows bends even
        // at a low frame rate. Stay in screen space on the log axis.
        if let Some(last) = self.last {
            let from = pos2(p.axis.x(last.time), p.y(last.value));
            let steps = ((at.x - from.x).abs() / 6.).ceil().clamp(1., 256.) as u32;
            for i in 1..steps {
                let mid = from.lerp(at, i as f32 / steps as f32);
                self.add(self.point(p, mid, cache));
            }
        }
        self.add(self.point(p, at, cache));
        let mut e = Edit::stroke(&self.points, self.width, p.rate as f32 * 0.5)?;
        e.action = self.action;
        e.brush.channel = self.channel;
        e.brush.partials = self.partials;
        (e.end - e.start >= 1. / f64::from(p.rate)).then_some(e)
    }

    pub fn drawing(&self) -> bool {
        self.last.is_some()
    }
    pub fn cancel(&mut self) {
        self.last = None;
        self.points.clear();
    }
    pub fn finish(&mut self) -> bool {
        self.cancel();
        self.apply
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn backtracking_redraws_only_the_crossed_times_and_long_strokes_fit() {
        let mut tool = Pencil::default();
        for t in [8., 6., 4., 2., 1.] {
            tool.add(Point::new(t, 300.));
        }
        tool.add(Point::new(5., 450.));
        tool.add(Point::new(5., 500.));
        assert_eq!(
            tool.points,
            [
                Point::new(1., 300.),
                Point::new(5., 500.),
                Point::new(6., 300.),
                Point::new(8., 300.)
            ]
        );
        for i in 9..3000 {
            tool.add(Point::new(f64::from(i), 220.));
        }
        let e = Edit::stroke(&tool.points, tool.width, 24000.).unwrap();
        assert_eq!((e.start, e.end), (1., 2999.));
    }
}
