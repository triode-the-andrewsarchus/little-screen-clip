use super::*;
use clip_ui::ui_ext::fitted_line;
use egui::{Color32, Painter};

mod axis;
mod links;

impl Sheet {
    pub(super) fn paint(
        &self,
        ui: &Ui,
        chart: &Schedule,
        c: WorkbenchColors,
        hover: Option<usize>,
    ) {
        let root = ui.painter_at(self.rect);
        root.rect_filled(self.rect, 5., c.recessed);
        let rail = Rect::from_min_max(self.rect.min, pos2(self.plot.left(), self.rect.bottom()));
        root.rect_filled(rail, 5., c.panel);
        self.axis(&root, &chart.calendar, c);
        let body = root.with_clip_rect(self.body);
        let plot = root.with_clip_rect(self.plot);
        for (i, row) in self.rows.iter().enumerate() {
            let job = &chart.jobs[i];
            if let Some(section) = row.section.filter(|r| self.body.intersects(*r)) {
                self.section(&body, c, chart, section, i);
            }
            if !self.body.intersects(row.bounds) {
                continue;
            }
            let selected = chart.selected == Some(i);
            if selected || hover == Some(i) {
                body.rect_filled(
                    row.bounds,
                    0.,
                    if selected {
                        c.accent.gamma_multiply(0.14)
                    } else {
                        c.hover.gamma_multiply(0.65)
                    },
                );
            }
            body.hline(
                row.bounds.x_range(),
                row.bounds.bottom(),
                Stroke::new(1., c.border_subtle),
            );
            let text = Rect::from_min_max(
                row.bounds.min + vec2(10., 0.),
                pos2(rail.right() - 7., row.bounds.bottom()),
            );
            let y = row.bounds.center().y;
            let detail = chart.brief_date(row.times.stamp(&job.task));
            let ink = if row.times != job.times {
                c.accent
            } else {
                c.text_secondary
            };
            fitted_line(
                Align2::LEFT_CENTER,
                &body,
                text.translate(vec2(0., -8.)),
                job.label(),
                14.,
                c.text_primary,
            );
            fitted_line(
                Align2::LEFT_CENTER,
                &body,
                text.translate(vec2(0., 10.)),
                &format!("{detail}  ·  {}", job.badge),
                11.5,
                ink,
            );
            if selected {
                body.vline(
                    row.bounds.left() + 1.5,
                    y - 17.0..=y + 17.,
                    Stroke::new(3., c.accent),
                );
            }
        }
        for (row, job) in self
            .rows
            .iter()
            .zip(&chart.jobs)
            .filter(|(_, job)| job.task.vert)
        {
            plot.vline(
                row.bar.center().x,
                self.plot.y_range(),
                Stroke::new(2., job.color(c).gamma_multiply(0.8)),
            );
        }
        self.dependencies(&plot, chart, c, hover);
        for (i, row) in self.rows.iter().enumerate() {
            if self.body.intersects(row.bounds) {
                row.paint(&plot, chart, c, i, hover == Some(i));
            }
        }
        if self.body.intersects(self.draw) {
            self.add_row(&body, chart, c);
        }
        if let Some(gesture) = &chart.drag {
            self.ghost(&root, chart, c, gesture);
        }
    }
    fn section(&self, p: &Painter, c: WorkbenchColors, chart: &Schedule, rect: Rect, i: usize) {
        let job = &chart.jobs[i];
        let index = job.task.section_index;
        let group = chart.jobs[i..]
            .iter()
            .take_while(|j| j.task.section_index == index);
        let (done, count) = group.fold((0, 0), |(done, n), j| {
            (done + usize::from(j.task.done), n + 1)
        });
        p.rect_filled(rect, 0., c.raised);
        let mut title = rect.shrink2(vec2(10., 0.));
        if rect.width() > 355. {
            fitted_line(
                Align2::RIGHT_CENTER,
                p,
                title,
                &format!("{done} / {count} done"),
                11.5,
                c.text_secondary,
            );
            title.max.x -= 85.;
        }
        title.max.x = title.max.x.min(self.plot.left() - 6.);
        fitted_line(
            Align2::LEFT_CENTER,
            p,
            title,
            job.task.section.trim(),
            13.,
            c.text_primary,
        );
    }
    fn add_row(&self, p: &Painter, chart: &Schedule, c: WorkbenchColors) {
        let mut title = self.draw.shrink2(vec2(10., 0.));
        title.max.x = self.plot.left() - 6.;
        let editable = chart.calendar.writable();
        fitted_line(
            Align2::LEFT_CENTER,
            p,
            title,
            if editable {
                "Draw a task"
            } else {
                "Custom dates"
            },
            13.,
            c.text_primary,
        );
        let mut area = self.draw.shrink2(vec2(10., 9.));
        area.min.x = self.plot.left() + 10.;
        p.rect_stroke(area, 4., Stroke::new(1., c.border), StrokeKind::Inside);
        let hint = if !editable {
            "Edit dates in Source"
        } else if chart.calendar.clock {
            "+   Drag across the time grid"
        } else {
            "+   Drag across days to schedule"
        };
        if chart.drag.as_ref().and_then(|g| g.draw).is_none() {
            fitted_line(
                Align2::LEFT_CENTER,
                p,
                area.shrink(9.),
                hint,
                12.5,
                c.text_secondary,
            );
        }
    }
}

impl Job {
    fn color(&self, c: WorkbenchColors) -> Color32 {
        match (self.task.crit, self.task.done, self.task.active) {
            (true, ..) => c.danger,
            (_, true, _) => c.success,
            (_, _, true) => c.accent,
            _ => c.link,
        }
    }
}
impl Band {
    fn shape(p: &Painter, r: Rect, milestone: bool, fill: Color32, stroke: Stroke) {
        if milestone {
            p.add(Shape::convex_polygon(
                vec![
                    r.center_top(),
                    r.right_center(),
                    r.center_bottom(),
                    r.left_center(),
                ],
                fill,
                stroke,
            ));
        } else {
            p.rect(r, 4., fill, stroke, StrokeKind::Inside);
        }
    }
    fn paint(&self, p: &Painter, chart: &Schedule, c: WorkbenchColors, i: usize, hover: bool) {
        let job = &chart.jobs[i];
        let selected = chart.selected == Some(i);
        let active = selected || hover;
        let changed = job.times != self.times;
        let color = job.color(c);
        if changed {
            Self::shape(
                p,
                self.original,
                job.task.milestone,
                Color32::TRANSPARENT,
                Stroke::new(1.5, color.gamma_multiply(0.60)),
            );
        }
        let stroke = Stroke::new(
            if selected || changed { 2.5 } else { 1.5 },
            if changed { c.accent } else { color },
        );
        let fill = c
            .recessed
            .lerp_to_gamma(color, if active || changed { 0.34 } else { 0.22 });
        let r = self.bar;
        Self::shape(p, r, job.task.milestone, fill, stroke);
        if !job.task.milestone {
            self.label(p, job, c);
            if job.resizeable(&chart.calendar) {
                p.vline(
                    r.right() - 5.,
                    r.shrink(6.).y_range(),
                    Stroke::new(2., color),
                );
            }
            if active && job.trim_start(&chart.calendar) && r.width() > 19. {
                p.vline(
                    r.left() + 5.,
                    r.shrink(6.).y_range(),
                    Stroke::new(2., color),
                );
            }
        }
        let ink = if active { c.accent } else { c.text_muted };
        p.circle(
            self.pin,
            if active { 5. } else { 3.8 },
            c.recessed,
            Stroke::new(1.5, ink),
        );
    }
    fn label(&self, p: &Painter, job: &Job, c: WorkbenchColors) {
        let span = elapsed(self.times.start, self.times.visible_end);
        let label = self
            .duration
            .as_deref()
            .or_else(|| job.duration())
            .map(str::to_owned)
            .unwrap_or_else(|| interval(span));
        let mut text = self.bar.shrink2(vec2(10., 1.));
        text.min.x = text.min.x.max(p.clip_rect().left() + 4.);
        text.max.x = text.max.x.min(p.clip_rect().right() - 4.);
        if text.width() > label.len() as f32 * 6. {
            fitted_line(Align2::CENTER_CENTER, p, text, &label, 13., c.text_primary);
        }
    }
}

impl Sheet {
    fn ghost(&self, p: &Painter, chart: &Schedule, c: WorkbenchColors, g: &Gesture) {
        let pt = g.point;
        let ink = if g.forecast.error().is_some() {
            c.danger
        } else {
            c.accent
        };
        let stroke = Stroke::new(2., ink);
        let plot = p.with_clip_rect(self.plot);
        if let Drag::Link(i) = g.drag {
            drag_arrow(&plot, self.rows[i].pin, pt, stroke);
            if let Some(target) = self.row(pt) {
                plot.rect_stroke(
                    self.rows[target].bar.expand(4.),
                    4.,
                    stroke,
                    StrokeKind::Outside,
                );
            }
        }
        if let Some(y) = g.drop_line {
            p.hline(self.body.x_range(), y, stroke);
        }
        if let Some((date, duration)) = g.draw {
            let x = elapsed(self.first, date);
            let r = Rect::from_min_max(
                pos2(self.x(x), self.draw.top() + 12.),
                pos2(self.x(x + duration), self.draw.bottom() - 12.),
            );
            plot.rect(r, 4., ink.gamma_multiply(0.24), stroke, StrokeKind::Inside);
        }
        let text = self.tooltip(chart, g);
        let width = (text.chars().count() as f32 * 7. + 20.).min(self.rect.width() - 8.);
        let anchor = pos2(pt.x, pt.y - 34.);
        let size = vec2(width, 25.);
        let label =
            clip_ui::ui_ext::clamp_overlay_rect(anchor - size * 0.5, size, self.rect.shrink(4.));
        p.rect(
            label,
            4.,
            c.raised,
            Stroke::new(1., ink),
            StrokeKind::Inside,
        );
        fitted_line(
            Align2::CENTER_CENTER,
            p,
            label.shrink(4.),
            &text,
            12.5,
            c.text_primary,
        );
    }
    fn tooltip(&self, chart: &Schedule, g: &Gesture) -> String {
        if let Some(error) = g.forecast.error() {
            return error.into();
        }
        if let Some((date, length)) = g.draw {
            return format!(
                "{}   ·   {}",
                chart.calendar.describe(date),
                interval(length)
            );
        }
        let Some(i) = g.forecast.target() else {
            return match g.drag {
                Drag::Reorder(_) => "Drop above or below another row",
                Drag::Link(_) => "Drop on the task that follows",
                _ => "Drag to change dates",
            }
            .into();
        };
        let dates = self.rows[i].times;
        let effect = self
            .rows
            .iter()
            .zip(&chart.jobs)
            .filter(|(r, j)| r.times != j.times)
            .count()
            .saturating_sub(1);
        let mut text = match g.drag {
            Drag::Link(_) => format!("Link to {}", short(chart.jobs[i].label(), 32)),
            Drag::Reorder(_) => format!("Move {}", short(chart.jobs[i].label(), 28)),
            _ => chart.calendar.range(dates.start, dates.visible_end),
        };
        if effect > 0 {
            text.push_str(&format!("   ·   +{effect} linked"));
        }
        text
    }
}
