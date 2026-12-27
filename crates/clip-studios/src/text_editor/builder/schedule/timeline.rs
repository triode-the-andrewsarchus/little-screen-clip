//! Pointer editing uses the same day scale and bar rectangles as painting.
//! Mutate the document once, on release. Linked starts stay pinned.
use super::*;
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{CursorIcon, Pos2, Response, Shape};
mod paint;

const HEADER: f32 = 50.;
const ROW: f32 = 54.;
const SECTION: f32 = 27.;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Drag {
    Shift(usize),
    End(usize),
    Link(usize),
    Draw(i64),
}

struct Band {
    bounds: Rect,
    section: Option<Rect>,
    bar: Rect,
    pin: Pos2,
}
struct Sheet {
    rect: Rect,
    origin: f32,
    step: f32,
    rows: Vec<Band>,
    draw: Rect,
}

impl Sheet {
    fn layout(ui: &mut Ui, schedule: &Schedule, zoom: i8) -> (Self, Response) {
        let width = ui.available_width().max(208.);
        let names = (width * 0.26).clamp(90., 175.);
        let total = (schedule.last - schedule.first).num_days().max(5) as f32 + 2.;
        let step = ((width - names - 28.) / total * 1.6f32.powi(zoom.into())).clamp(0.01, 88.);
        let mut h = HEADER;
        let origin = names + 14.;
        let mut group = None;
        let mut rows = Vec::new();
        let size = width.max(origin + total * step + 13.);
        for job in &schedule.jobs {
            let section = if group != job.task.section_index {
                group = job.task.section_index;
                let rect = Rect::from_min_size(pos2(0., h), vec2(size, SECTION));
                h += SECTION;
                Some(rect)
            } else {
                None
            };
            let bounds = Rect::from_min_size(pos2(0., h), vec2(size, ROW));
            let x = origin + (job.start - schedule.first).num_days() as f32 * step;
            let end = origin + (job.visible_end - schedule.first).num_days() as f32 * step;
            let mut bar = Rect::from_center_size(
                pos2((x + end) * 0.5, bounds.center().y),
                vec2((end - x).max(12.), 26.),
            );
            if job.task.milestone {
                bar = Rect::from_center_size(bar.center(), Vec2::splat(23.));
            }
            let pin = bar.right_center() + vec2(13., 0.);
            rows.push(Band {
                bounds,
                section,
                bar,
                pin,
            });
            h += ROW;
        }
        let (rect, response) = ui.allocate_exact_size(vec2(size, h + ROW), Sense::click_and_drag());
        let shift = rect.min.to_vec2();
        for band in &mut rows {
            band.bar = band.bar.translate(shift);
            band.bounds = band.bounds.translate(shift);
            band.section = band.section.map(|r| r.translate(shift));
            band.pin += shift;
        }
        let draw = Rect::from_min_size(pos2(rect.left(), rect.top() + h), vec2(size, ROW));
        (
            Self {
                rect,
                origin: rect.left() + origin,
                step,
                rows,
                draw,
            },
            response,
        )
    }
    fn day(&self, x: f32) -> i64 {
        ((x - self.origin) / self.step).floor() as i64
    }
    fn row(&self, pt: Pos2) -> Option<usize> {
        self.rows.iter().position(|r| r.bounds.contains(pt))
    }
    fn hit(&self, schedule: &Schedule, pt: Pos2) -> Option<Drag> {
        if self.draw.contains(pt) && pt.x >= self.origin && schedule.iso {
            return Some(Drag::Draw(self.day(pt.x)));
        }
        let i = self.row(pt)?;
        let band = &self.rows[i];
        let job = &schedule.jobs[i];
        if pt.distance(band.pin) <= 9. {
            return Some(Drag::Link(i));
        }
        if !band.bar.expand(3.).contains(pt) {
            return None;
        }
        if pt.x >= band.bar.right() - 7. && job.resizeable(schedule.calendar) && schedule.iso {
            return Some(Drag::End(i));
        }
        (job.movable() && schedule.iso).then_some(Drag::Shift(i))
    }
    fn creation(&self, start: i64, x: f32) -> (i64, u32) {
        let day = self.day(x).max(0);
        (
            day.min(start),
            (day - start).unsigned_abs().min(36499) as u32 + 1,
        )
    }
}

impl Schedule {
    pub(super) fn table(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
    ) -> Option<String> {
        let height = drawing::height(ui, view);
        egui::ScrollArea::both()
            .max_height(height)
            .auto_shrink([false, false])
            .id_salt("gantt")
            .show(ui, |ui| {
                let (sheet, response) = Sheet::layout(ui, self, view.steps);
                if let Some(i) = self.scroll_to.take() {
                    ui.scroll_to_rect(sheet.rows[i].bar.expand(28.), None);
                }
                let point = response
                    .interact_pointer_pos()
                    .or_else(|| response.hover_pos());
                let hit = point.and_then(|pt| sheet.hit(self, pt));
                let hover = point.and_then(|pt| sheet.row(pt));
                self.interaction(ui, &sheet, &response, hit, hover);
                sheet.paint(ui, self, WorkbenchColors::from_palette(p), hover);
                if let (Some((drag, origin)), Some(pt)) = (self.drag, point) {
                    let delta = ((pt.x - origin) / sheet.step).round() as i64;
                    sheet.ghost(ui, self, drag, pt, delta);
                    if response.drag_stopped() {
                        self.drag = None;
                        return self.commit(
                            s,
                            view,
                            drag,
                            delta,
                            hover,
                            sheet.creation(
                                match drag {
                                    Drag::Draw(d) => d,
                                    _ => 0,
                                },
                                pt.x,
                            ),
                        );
                    }
                }
                None
            })
            .inner
    }
    fn interaction(
        &mut self,
        ui: &Ui,
        sheet: &Sheet,
        response: &Response,
        hit: Option<Drag>,
        hover: Option<usize>,
    ) {
        if response.clicked() || response.drag_started() {
            response.request_focus();
            self.select(hover);
        }
        if response.drag_started() {
            self.drag = ui
                .input(|i| i.pointer.press_origin())
                .and_then(|pt| sheet.hit(self, pt).map(|drag| (drag, pt.x)));
        }
        if ui.input(|i| {
            i.key_pressed(egui::Key::Escape) || !i.pointer.any_down() && !response.drag_stopped()
        }) {
            self.drag = None;
        }
        let cursor = match self.drag.map(|(drag, _)| drag).or(hit) {
            Some(Drag::Shift(_)) => CursorIcon::Grab,
            Some(Drag::End(_)) => CursorIcon::ResizeHorizontal,
            Some(Drag::Link(_) | Drag::Draw(_)) => CursorIcon::Crosshair,
            None if hover.is_some() => CursorIcon::PointingHand,
            _ => CursorIcon::Default,
        };
        response.clone().on_hover_cursor(cursor);
        if self.drag.is_none()
            && let Some(i) = hover
        {
            let job = &self.jobs[i];
            let help = match hit {
                Some(Drag::End(_)) => "Drag to change the duration",
                Some(Drag::Link(_)) => "Drag to a task that depends on this one",
                Some(Drag::Shift(_)) => "Drag to move the start date",
                _ if !job.incoming().is_empty() => "Linked start · detach in the inspector to move",
                _ => "Click for details",
            };
            response.clone().on_hover_text(format!(
                "{}\n{} – {}\n{help}",
                job.label(),
                job.start,
                job.visible_end
            ));
        }
    }
    fn commit(
        &mut self,
        s: &str,
        view: &mut View,
        drag: Drag,
        delta: i64,
        hover: Option<usize>,
        span: (i64, u32),
    ) -> Option<String> {
        let (i, edit) = match drag {
            Drag::Draw(_) => {
                if self.valid_new() {
                    return Some(self.create(s, view, shift(self.first, span.0)?, span.1));
                }
                self.note = Some("Choose a plain task and section name.".into());
                return None;
            }
            Drag::Link(i) => {
                let target = hover?;
                match self.attach(s, i, target) {
                    Ok(edit) => (target, edit),
                    Err(error) => {
                        self.note = Some(error);
                        return None;
                    }
                }
            }
            Drag::Shift(i) => (i, self.jobs[i].shift_by(s, delta)?),
            Drag::End(i) => {
                let job = &self.jobs[i];
                let delta = delta.max(1 - (job.finish - job.start).num_days());
                (i, job.resize(s, delta)?)
            }
        };
        if edit == s {
            return None;
        }
        view.focus = Some(self.jobs[i].task.id.clone());
        Some(edit)
    }
}
