use super::*;
use crate::text_editor::builder::drawing::drag_arrow;

impl Sheet {
    pub(super) fn paint(
        &self,
        ui: &Ui,
        schedule: &Schedule,
        c: WorkbenchColors,
        hover: Option<usize>,
    ) {
        let p = ui.painter_at(self.rect);
        p.rect_filled(self.rect, 5., c.recessed);
        let rail = Rect::from_min_max(self.rect.min, pos2(self.origin - 9., self.rect.bottom()));
        p.rect_filled(rail, 5., c.panel);
        p.text(
            rail.min + vec2(10., 15.),
            Align2::LEFT_TOP,
            schedule.first.format("%B %Y"),
            FontId::proportional(15.),
            c.text_primary,
        );
        self.axis(&p, schedule.first, &c);
        for (i, (job, band)) in schedule.jobs.iter().zip(&self.rows).enumerate() {
            if let Some(section) = band.section {
                p.rect_filled(section, 0., c.raised);
                p.text(
                    section.left_center() + vec2(10., 0.),
                    Align2::LEFT_CENTER,
                    short(&job.task.section, 42),
                    FontId::proportional(13.),
                    c.text_primary,
                );
            }
            if !ui.is_rect_visible(band.bounds) {
                continue;
            }
            let selected = schedule.selected == Some(i);
            if selected || hover == Some(i) {
                let fill = if selected {
                    c.accent.gamma_multiply(0.14)
                } else {
                    c.hover.gamma_multiply(0.65)
                };
                p.rect_filled(band.bounds, 0., fill);
            }
            p.hline(
                band.bounds.x_range(),
                band.bounds.bottom(),
                Stroke::new(1., c.border_subtle),
            );
            let title = band.bounds.left_center() + vec2(10., -8.);
            let count = ((self.origin - title.x - 12.) / 8.).max(5.) as usize;
            p.text(
                title,
                Align2::LEFT_CENTER,
                short(job.label(), count),
                FontId::proportional(14.),
                c.text_primary,
            );
            p.text(
                title + vec2(0., 18.),
                Align2::LEFT_CENTER,
                short(&job.caption(), count + 2),
                FontId::proportional(11.5),
                c.text_secondary,
            );
        }
        self.dependencies(&p, schedule, &c);
        for (i, (job, band)) in schedule.jobs.iter().zip(&self.rows).enumerate() {
            if ui.is_rect_visible(band.bounds) {
                band.paint(
                    &p,
                    job,
                    &c,
                    schedule.selected == Some(i),
                    hover == Some(i),
                    schedule.iso && job.resizeable(schedule.calendar),
                );
            }
        }
        self.new_row(&p, schedule, &c);
    }
    fn axis(&self, p: &egui::Painter, first: Date, c: &WorkbenchColors) {
        let clip = p.clip_rect().intersect(self.rect);
        let first_day = self.day(clip.left()).max(0);
        let end = self.day(clip.right()).saturating_add(1);
        let interval = if self.step >= 30. {
            1
        } else {
            (62. / self.step).ceil() as i64
        };
        let stride = if self.step >= 4. { 1 } else { interval };
        for day in ((first_day / stride * stride)..end).step_by(stride as usize) {
            let Some(date) = shift(first, day) else {
                continue;
            };
            let x = self.origin + day as f32 * self.step;
            let top = self.rect.top();
            if self.step >= 4. && date.weekday().number_from_monday() > 5 {
                let weekend =
                    Rect::from_min_size(pos2(x, top), vec2(self.step, self.rect.height()));
                p.rect_filled(weekend, 0., c.hover.gamma_multiply(0.4));
            }
            if self.step > 10. || day % interval == 0 {
                p.vline(x, self.rect.y_range(), Stroke::new(1., c.border_subtle));
            }
            if day % interval != 0 {
                continue;
            }
            let dayname = if interval == 1 && date.day() != 1 {
                "%a"
            } else {
                "%b"
            };
            let point = pos2(x + (self.step * interval as f32).min(66.) * 0.5, top + 14.);
            p.text(
                point,
                Align2::CENTER_CENTER,
                date.format(dayname),
                FontId::proportional(11.5),
                c.text_secondary,
            );
            p.text(
                point + vec2(0., 19.),
                Align2::CENTER_CENTER,
                date.day().to_string(),
                FontId::proportional(14.),
                c.text_primary,
            );
        }
    }
    fn new_row(&self, p: &egui::Painter, schedule: &Schedule, c: &WorkbenchColors) {
        let prompt = if schedule.iso {
            "Draw a task"
        } else {
            "Source dates"
        };
        p.text(
            self.draw.left_center() + vec2(10., 0.),
            Align2::LEFT_CENTER,
            prompt,
            FontId::proportional(13.),
            c.text_secondary,
        );
        if schedule.iso {
            let area = Rect::from_min_max(
                pos2(self.origin, self.draw.top() + 10.),
                self.draw.max - vec2(10., 10.),
            );
            p.rect_stroke(area, 5., Stroke::new(1., c.border), StrokeKind::Inside);
            p.text(
                area.left_center() + vec2(12., 0.),
                Align2::LEFT_CENTER,
                "+  Drag across days to schedule",
                FontId::proportional(13.),
                c.text_secondary,
            );
        }
    }
    fn dependencies(&self, p: &egui::Painter, schedule: &Schedule, c: &WorkbenchColors) {
        for (i, (job, row)) in schedule.jobs.iter().zip(&self.rows).enumerate() {
            for (k, &from) in job.depends.iter().enumerate() {
                let color = if schedule.selected == Some(i) || schedule.selected == Some(from) {
                    c.accent
                } else {
                    c.text_muted
                };
                let end = k >= job.incoming().len();
                let prior = &self.rows[from];
                let step = (row.bounds.center().y - prior.bounds.center().y).signum();
                let a = if end {
                    prior.bar.left_center()
                } else {
                    prior.bar.right_center()
                };
                let b = if end {
                    row.bar.right_center()
                } else {
                    row.bar.left_center()
                };
                let edge = if end { -1. } else { 1. };
                let stem = pos2(a.x + edge * 13., a.y);
                let y = b.y - step * (19. + (k % 3) as f32 * 3.);
                let tip = b - vec2(10. * edge, 0.);
                p.add(Shape::line(
                    vec![a, stem, pos2(stem.x, y), pos2(tip.x, y), tip],
                    Stroke::new(1.5, color),
                ));
                p.arrow(tip, b - tip, Stroke::new(1.5, color));
            }
        }
    }
}

impl Job {
    fn caption(&self) -> String {
        let text = if self.task.milestone {
            "Milestone"
        } else if self.task.done {
            "Done"
        } else if self.task.active {
            "Active"
        } else if self.task.crit {
            "Critical"
        } else {
            "Planned"
        };
        format!("{}   ·   {text}", self.start.format("%b %-d"))
    }
}

impl Band {
    fn paint(
        &self,
        p: &egui::Painter,
        job: &Job,
        c: &WorkbenchColors,
        selected: bool,
        hover: bool,
        resize: bool,
    ) {
        let color = match (job.task.crit, job.task.done, job.task.active) {
            (true, ..) => c.danger,
            (_, true, _) => c.success,
            (_, _, true) => c.accent,
            _ => c.link,
        };
        let stroke = Stroke::new(
            if selected { 2.5 } else { 1.5 },
            if selected { c.accent } else { color },
        );
        let fill = c
            .recessed
            .lerp_to_gamma(color, if hover || selected { 0.4 } else { 0.24 });
        let r = self.bar;
        if job.task.milestone {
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
            if resize {
                let x = r.right() - 5.;
                p.vline(x, r.shrink(6.).y_range(), Stroke::new(2., color));
            }
            if r.width() > 46. {
                let duration = job.duration().map_or_else(
                    || format!("{}d", (job.finish - job.start).num_days()),
                    |d| format!("{d}d"),
                );
                p.text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    duration,
                    FontId::proportional(13.),
                    c.text_primary,
                );
            }
        }
        let pin = if selected || hover {
            c.accent
        } else {
            c.text_muted
        };
        p.circle(
            self.pin,
            if selected || hover { 5. } else { 3.8 },
            c.recessed,
            Stroke::new(1.5, pin),
        );
    }
}

impl Sheet {
    pub(super) fn ghost(&self, ui: &Ui, schedule: &Schedule, drag: Drag, pt: Pos2, delta: i64) {
        let p = ui.painter_at(self.rect);
        let ink = ui.visuals().selection.stroke.color;
        let stroke = Stroke::new(2., ink);
        let (r, tip) = match drag {
            Drag::Link(i) => {
                let a = self.rows[i].pin;
                drag_arrow(&p, a, pt, stroke);
                if let Some(target) = self.row(pt) {
                    p.rect_stroke(
                        self.rows[target].bar.expand(3.),
                        4.,
                        stroke,
                        StrokeKind::Outside,
                    );
                }
                return;
            }
            Drag::Draw(start) => {
                let (day, count) = self.creation(start, pt.x);
                let x = self.origin + day as f32 * self.step;
                let r = Rect::from_min_size(
                    pos2(x, self.draw.center().y - 13.),
                    vec2(count as f32 * self.step, 26.),
                );
                let date = shift(schedule.first, day).unwrap_or(schedule.first);
                (r, format!("{date}   ·   {count}d"))
            }
            Drag::Shift(i) => {
                let bar = self.rows[i]
                    .bar
                    .translate(vec2(delta as f32 * self.step, 0.));
                let start = schedule.jobs[i].start;
                (bar, shift(start, delta).unwrap_or(start).to_string())
            }
            Drag::End(i) => {
                let mut r = self.rows[i].bar;
                let job = &schedule.jobs[i];
                let days = (job.finish - job.start).num_days();
                let count = (days + delta).max(1);
                r.max.x = r.min.x + self.step * count as f32;
                (r, format!("{count}d"))
            }
        };
        p.rect(r, 4., ink.gamma_multiply(0.15), stroke, StrokeKind::Inside);
        let caption = Rect::from_center_size(
            r.center_top() - vec2(0., 15.),
            vec2(tip.chars().count() as f32 * 7. + 20., 22.),
        );
        p.rect_filled(caption, 4., ui.visuals().extreme_bg_color);
        p.text(
            caption.center(),
            Align2::CENTER_CENTER,
            tip,
            FontId::proportional(13.),
            ui.visuals().text_color(),
        );
    }
}
