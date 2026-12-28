//! Scrolling content uses one continuous millisecond scale. The name column and
//! date header stay in viewport coordinates, including their hit targets.
use super::*;
use clip_ui::ui_ext::PlotAxis;
const HEADER: f32 = 50.;
const ROW: f32 = 54.;
const SECTION: f32 = 27.;

pub(super) struct Band {
    pub bounds: Rect,
    pub section: Option<Rect>,
    pub bar: Rect,
    pub original: Rect,
    pub pin: Pos2,
    pub times: Window,
    pub duration: Option<String>,
}

pub(super) struct Sheet {
    pub rect: Rect,
    pub body: Rect,
    pub plot: Rect,
    pub axis: PlotAxis,
    pub first: Stamp,
    pub rows: Vec<Band>,
    pub draw: Rect,
    pub step: i64,
}

fn preferred_step(ms: f64) -> i64 {
    [
        1,
        10,
        100,
        SECOND,
        5 * SECOND,
        15 * SECOND,
        30 * SECOND,
        MINUTE,
        5 * MINUTE,
        15 * MINUTE,
        30 * MINUTE,
        HOUR,
        2 * HOUR,
        6 * HOUR,
        12 * HOUR,
    ]
    .into_iter()
    .find(|&tick| tick as f64 >= ms)
    .unwrap_or(DAY)
}

impl Schedule {
    fn span(&self) -> i64 {
        let duration = elapsed(self.first, self.last);
        if self.calendar.clock {
            let min = if duration == 0 {
                6 * HOUR
            } else {
                5 * self.calendar.grain.min(MINUTE)
            };
            duration.max(min) * 6 / 5
        } else {
            duration.max(5 * DAY) + 2 * DAY
        }
    }
    pub(in crate::text_editor::builder::schedule) fn zoom_task(
        &mut self,
        view: &mut View,
        index: usize,
    ) {
        let window = self.jobs[index].times;
        // Give very short tasks a useful editing width while leaving their
        // neighbors in view. Milestones get context on both sides of the date.
        let duration = elapsed(window.start, window.visible_end).max(self.calendar.grain);
        let ratio = self.span() as f64 * 0.35 / duration as f64;
        view.steps = ratio.log(1.6).ceil().clamp(0., 14.) as i8;
        self.scroll_to = Some(index);
    }
}

impl Sheet {
    pub fn layout(ui: &mut Ui, chart: &Schedule, viewport: Rect, zoom: i8) -> (Self, Response) {
        let width = viewport.width().max(200.);
        let names = (width * 0.27).clamp(89., 175.);
        let range = chart.span();
        // Leave the last task's connector clickable even on multi-year
        // overviews where the two trailing days are less than a pixel.
        let size = (width - names - 44.) * 1.6f32.powi(zoom.into());
        let height = chart
            .jobs
            .iter()
            .filter(|j| j.task.section_index.is_some())
            .map(|j| j.task.section_index)
            .collect::<std::collections::HashSet<_>>()
            .len() as f32
            * SECTION
            + (chart.jobs.len() + 1) as f32 * ROW
            + HEADER;
        let w = width.max(names + size + 43.);
        let (content, response) = ui.allocate_exact_size(vec2(w, height), Sense::click_and_drag());
        let rect = viewport.translate(content.min.to_vec2()).intersect(content);
        let body = Rect::from_min_max(rect.min + vec2(0., HEADER), rect.max);
        let plot = Rect::from_min_max(body.min + vec2(names, 0.), body.max);
        let x = content.left() + names + 14.;
        let axis = PlotAxis::new([0., range as f64], [x, x + size]);
        let step = if chart.calendar.clock {
            preferred_step(range as f64 * 10. / size as f64)
        } else {
            DAY
        };
        let mut rows = Vec::new();
        let mut top = content.top() + HEADER;
        let mut section = None;
        let row = |top, h| Rect::from_min_size(pos2(rect.left(), top), vec2(rect.width(), h));
        for job in &chart.jobs {
            let heading = if section != job.task.section_index {
                section = job.task.section_index;
                let header = row(top, SECTION);
                top += SECTION;
                Some(header)
            } else {
                None
            };
            let mut band = Band {
                bounds: row(top, ROW),
                section: heading,
                bar: Rect::NOTHING,
                original: Rect::NOTHING,
                pin: Pos2::ZERO,
                times: job.times,
                duration: None,
            };
            band.place(axis, chart.first, job.times, &job.task);
            band.original = band.bar;
            rows.push(band);
            top += ROW;
        }
        let draw = row(top, ROW);
        (
            Self {
                rect,
                body,
                plot,
                axis,
                first: chart.first,
                rows,
                draw,
                step,
            },
            response,
        )
    }
    pub fn x(&self, ms: i64) -> f32 {
        self.axis.screen_at(ms as f64)
    }
    pub fn time(&self, x: f32) -> i64 {
        self.axis.value_at(x).round() as i64
    }
    pub fn row(&self, pt: Pos2) -> Option<usize> {
        if !self.body.contains(pt) {
            return None;
        }
        self.rows.iter().position(|band| band.bounds.contains(pt))
    }
    pub fn focus(&self, ui: &Ui, i: usize) {
        let r = self.rows[i].bar.expand(16.);
        if !self.plot.contains_rect(r) {
            // ScrollArea centers in the whole viewport, including the pinned rails.
            let shift = self.plot.center() - self.rect.center();
            let target = Rect::from_center_size(r.center() - shift, Vec2::splat(1.));
            ui.scroll_to_rect_animation(
                target,
                Some(egui::Align::Center),
                egui::style::ScrollAnimation::none(),
            );
        }
    }
    pub fn hit(&self, chart: &Schedule, pt: Pos2) -> Option<Drag> {
        if !self.body.contains(pt) {
            return None;
        }
        if self.draw.contains(pt) && chart.calendar.writable() && self.plot.contains(pt) {
            return Some(Drag::Draw(self.slot(pt.x, chart)));
        }
        let i = self.row(pt)?;
        let row = &self.rows[i];
        if !self.plot.contains(pt) {
            return Some(Drag::Reorder(i));
        }
        let job = &chart.jobs[i];
        if pt.distance(row.pin) <= 9. {
            return Some(Drag::Link(i));
        }
        if !row.bar.expand(3.).contains(pt) {
            return None;
        }
        let handle = (row.bar.width() * 0.25).clamp(4., 9.);
        let edge = if pt.x >= row.bar.right() - handle && job.resizeable(&chart.calendar) {
            Edge::Finish
        } else if pt.x <= row.bar.left() + handle && job.trim_start(&chart.calendar) {
            Edge::Start
        } else if job.movable(&chart.calendar) {
            Edge::Move
        } else {
            return None;
        };
        Some(Drag::Time(i, edge))
    }
    fn slot(&self, x: f32, chart: &Schedule) -> i64 {
        self.time(x).max(0) / self.step.max(chart.calendar.grain)
    }
    pub fn creation(&self, chart: &Schedule, start: i64, x: f32) -> Option<(Stamp, i64)> {
        let step = self.step.max(chart.calendar.grain);
        let end = self.slot(x, chart);
        let first = shift(self.first, start.min(end).checked_mul(step)?)?;
        let raw = (start.abs_diff(end) as i64 + 1).checked_mul(step)?;
        Some((first, raw))
    }
    /// A relative length can have finer precision than a fixed calendar
    /// date. Use the same grid increment for grips and the keyboard.
    pub fn increment(&self, chart: &Schedule, i: usize, edge: Edge) -> i64 {
        if edge == Edge::Finish && chart.jobs[i].duration().is_some() {
            self.step
        } else {
            self.step.max(chart.calendar.grain)
        }
    }
    pub fn delta(&self, chart: &Schedule, i: usize, edge: Edge, raw: i64) -> i64 {
        let tick = self.increment(chart, i, edge);
        (raw as f64 / tick as f64).round() as i64 * tick
    }
}

impl Band {
    pub fn place(&mut self, axis: PlotAxis, first: Stamp, times: Window, task: &GanttTask) {
        let x = axis.screen_at(elapsed(first, times.stamp(task)) as f64);
        let (center, size) = if task.milestone {
            (x, Vec2::splat(22.))
        } else if task.vert {
            (x, vec2(12., 26.))
        } else {
            let end = axis.screen_at(elapsed(first, times.visible_end) as f64);
            ((x + end) * 0.5, vec2((end - x).max(12.), 26.))
        };
        self.bar = Rect::from_center_size(pos2(center, self.bounds.center().y), size);
        self.pin = self.bar.right_center() + vec2(13., 0.);
        self.times = times;
    }
}
