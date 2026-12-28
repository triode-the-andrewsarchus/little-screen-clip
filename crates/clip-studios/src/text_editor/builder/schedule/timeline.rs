//! Hit testing, navigation and single-commit gestures for the planning grid.
use super::*;
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{CursorIcon, Key, Pos2, Response, Shape};
mod forecast;
mod grid;
mod paint;
use forecast::{Forecast, Proposal};
use grid::{Band, Sheet};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    Time(usize, Edge),
    Link(usize),
    Draw(i64),
    Reorder(usize),
}
impl Drag {
    fn cursor(self) -> CursorIcon {
        match self {
            Self::Time(_, Edge::Move) => CursorIcon::Grab,
            Self::Time(..) => CursorIcon::ResizeHorizontal,
            Self::Link(_) | Self::Draw(_) => CursorIcon::Crosshair,
            Self::Reorder(_) => CursorIcon::ResizeVertical,
        }
    }
}

pub(super) struct Gesture {
    drag: Drag,
    origin: i64,
    forecast: Forecast,
    draw: Option<(Stamp, i64)>,
    point: Pos2,
    drop_line: Option<f32>,
}

impl Gesture {
    fn proposal(&mut self, chart: &Schedule, sheet: &Sheet) -> Option<Proposal> {
        let pt = self.point;
        self.drop_line = None;
        match self.drag {
            Drag::Time(i, edge) => {
                let delta = sheet.delta(chart, i, edge, sheet.time(pt.x) - self.origin);
                (delta != 0).then_some(Proposal::Time(i, edge, delta))
            }
            Drag::Link(i) => Some(Proposal::Link(i, sheet.row(pt)?)),
            Drag::Draw(start) => {
                self.draw = sheet.creation(chart, start, pt.x);
                None
            }
            Drag::Reorder(i) => {
                let k = sheet.row(pt)?;
                if i == k {
                    return None;
                }
                let target = &sheet.rows[k];
                let before = pt.y < target.bounds.center().y;
                self.drop_line = Some(if before {
                    target.bounds.top()
                } else {
                    target.bounds.bottom()
                });
                let line = &chart.jobs[k].line;
                Some(Proposal::Move(
                    i,
                    if before { line.start } else { line.end },
                ))
            }
        }
    }

    fn commit(self, chart: &mut Schedule, s: &str, view: &mut View) -> Option<String> {
        if let Some((date, length)) = self.draw {
            let Some(start) = chart.calendar.write(date) else {
                chart.note = Some("Choose a start within the file's date format.".into());
                return None;
            };
            let edit = chart.create(s, view, &start, &interval(length));
            if edit.is_none() {
                chart.note = Some("Choose a valid name, duration and section.".into());
            }
            return edit;
        }
        self.forecast.commit(chart, view)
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
        let height = drawing::canvas_height(ui, view);
        egui::ScrollArea::both()
            .max_height(height)
            .auto_shrink([false, false])
            .id_salt("gantt")
            .show_viewport(ui, |ui, viewport| {
                let (mut sheet, response) = Sheet::layout(ui, self, viewport, view.steps);
                if let Some(i) = self.scroll_to.take() {
                    sheet.focus(ui, i);
                    response.request_focus();
                }
                let old = self.selected;
                let mut draft = self.keys(ui, &response, &sheet, s, view);
                self.press(ui, &response, &sheet);
                let hover = response.hover_pos().and_then(|pt| sheet.row(pt));
                let release = self.update_drag(ui, &response, &mut sheet, s);
                sheet.paint(ui, self, WorkbenchColors::from_palette(p), hover);
                if release && let Some(gesture) = self.drag.take() {
                    draft = gesture.commit(self, s, view);
                }
                if self.drag.is_none() {
                    draft = self.context(&response, s, p, view).or(draft);
                    self.hover(response, &sheet, hover);
                }
                if old != self.selected {
                    ui.ctx().request_repaint();
                }
                draft
            })
            .inner
    }

    fn press(&mut self, ui: &Ui, response: &Response, sheet: &Sheet) {
        if response.secondary_clicked() {
            self.select(response.interact_pointer_pos().and_then(|pt| sheet.row(pt)));
            return;
        }
        let Some(pt) = drawing::press(ui, response) else {
            return;
        };
        let row = sheet.row(pt);
        self.select(row);
        if response.clicked() {
            self.scroll_to = row.filter(|&i| !sheet.plot.intersects(sheet.rows[i].bar));
        }
        if response.drag_started()
            && let Some(i) = row
            && sheet.rows[i].bar.contains(pt)
            && sheet.hit(self, pt).is_none()
            && !self.jobs[i].incoming().is_empty()
        {
            self.note = Some(
                "This start follows another task. Change its links or drag the right edge.".into(),
            );
            self.tab = Tab::Links;
        }
        if response.drag_started()
            && let Some(drag) = sheet.hit(self, pt)
        {
            self.drag = Some(Gesture {
                drag,
                origin: sheet.time(pt.x),
                point: pt,
                forecast: Forecast::default(),
                draw: None,
                drop_line: None,
            });
        }
        if response.double_clicked() && row.is_some() {
            self.draft.focus = true;
        }
    }

    fn update_drag(&mut self, ui: &Ui, response: &Response, sheet: &mut Sheet, s: &str) -> bool {
        let Some(mut gesture) = self.drag.take() else {
            return false;
        };
        let held = ui.input(clip_ui::ui_ext::drag_held);
        if !held && !response.drag_stopped() {
            return false;
        }
        let Some(point) = drawing::drag_position(ui, response) else {
            return false;
        };
        gesture.point = point;
        let proposal = gesture.proposal(self, sheet);
        gesture.forecast.update(ui.ctx(), s, self, proposal, held);
        gesture.forecast.place(sheet, self);
        if held {
            ui.ctx().set_cursor_icon(gesture.drag.cursor());
            drawing::scroll_edges(ui, response);
            if sheet.rect.contains(point)
                && (point.x < sheet.plot.left() || point.y < sheet.plot.top())
            {
                let x = if point.x < sheet.plot.left() {
                    sheet.rect.left() - 18.
                } else {
                    point.x
                };
                let y = if point.y < sheet.plot.top() {
                    sheet.rect.top() - 16.
                } else {
                    point.y
                };
                ui.scroll_to_rect_animation(
                    Rect::from_center_size(pos2(x, y), Vec2::splat(2.)),
                    None,
                    egui::style::ScrollAnimation::none(),
                );
            }
        }
        self.drag = Some(gesture);
        response.drag_stopped()
    }

    fn hover(&self, response: Response, sheet: &Sheet, hover: Option<usize>) {
        let Some(pt) = response.hover_pos() else {
            return;
        };
        let hit = sheet.hit(self, pt);
        let response = response.on_hover_cursor(hit.map_or(CursorIcon::PointingHand, Drag::cursor));
        if let Some(i) = hover {
            let job = &self.jobs[i];
            response.on_hover_ui_at_pointer(|ui| {
                ui.strong(job.label());
                ui.label(self.calendar.range(job.times.start, job.times.visible_end));
                if job.times.finish != job.times.visible_end {
                    ui.small(format!(
                        "Next working start · {}",
                        self.calendar.describe(job.times.finish)
                    ));
                }
                let tip = match hit {
                    Some(Drag::Time(_, Edge::Start)) => "Trim start, preserving the end",
                    Some(Drag::Time(_, Edge::Finish)) => "Resize duration",
                    Some(Drag::Time(..)) => "Move task and recalculate linked dates",
                    Some(Drag::Reorder(_)) => "Drag to reorder · Double-click to rename",
                    Some(Drag::Link(_)) => "Drag to the row that follows this task",
                    _ if !job.incoming().is_empty() => {
                        "Linked start · Open Links to change dependencies"
                    }
                    _ => "Select task · Right-click for actions",
                };
                ui.small(tip);
            });
        }
    }

    fn keys(
        &mut self,
        ui: &Ui,
        response: &Response,
        sheet: &Sheet,
        s: &str,
        view: &mut View,
    ) -> Option<String> {
        let (key, edge) = command(ui, response)?;
        if self.navigation(key) {
            return None;
        }
        let i = self.selected?;
        let job = &self.jobs[i];
        let mut edit = None;
        match key {
            Key::F2 => {
                self.tab = Tab::Timing;
                self.draft.focus = true;
            }
            Key::Z => self.zoom_task(view, i),
            Key::L => self.tab = Tab::Links,
            Key::D => edit = Some(job.status(s, "done")),
            Key::Insert => {
                let next = self.successor(s, view, i);
                if next.is_none() {
                    self.note = Some("Check the duration, ID and following implied start.".into());
                }
                return next;
            }
            Key::Delete if self.can_remove(i) => return Some(replace(s, job.line.clone(), "")),
            Key::Delete => {
                self.note = Some("This task still has dependents or uses a protected ID.".into())
            }
            Key::ArrowLeft | Key::ArrowRight => {
                let step = sheet.increment(self, i, edge);
                edit = job.retime(
                    s,
                    &self.calendar,
                    edge,
                    if key == Key::ArrowLeft { -step } else { step },
                );
                if edit.is_none() {
                    self.note =
                        Some("Linked start or fixed constraint. Check Links and Timing.".into());
                }
            }
            _ => {}
        }
        if edit.is_some() {
            view.focus = Some(self.jobs[i].task.id.clone());
        }
        edit
    }
    fn navigation(&mut self, key: Key) -> bool {
        let Some(last) = self.jobs.len().checked_sub(1) else {
            return false;
        };
        let i = match key {
            Key::Home => 0,
            Key::End => last,
            Key::ArrowDown => self.selected.map_or(0, |i| (i + 1).min(last)),
            Key::ArrowUp => self.selected.map_or(last, |i| i.saturating_sub(1)),
            _ => return false,
        };
        self.reveal(i);
        true
    }
}
/// A quick key chord can include Shift-up in the same frame. Match the
/// arrow event's own modifiers before the generic navigation handler.
fn command(ui: &Ui, response: &Response) -> Option<(Key, Edge)> {
    if ui.is_enabled()
        && response.has_focus()
        && let Some(key) = ui.input_mut(|input| {
            [Key::ArrowLeft, Key::ArrowRight]
                .into_iter()
                .find(|&key| input.consume_key(egui::Modifiers::SHIFT, key))
        })
    {
        return Some((key, Edge::Finish));
    }
    let key = drawing::focus_key(
        ui,
        response,
        &[
            Key::Home,
            Key::End,
            Key::F2,
            Key::L,
            Key::Z,
            Key::D,
            Key::Delete,
            Key::Insert,
        ],
    )?;
    Some((key, Edge::Move))
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrow_event_remembers_shift_released_in_same_frame() {
        let input = egui::RawInput {
            events: vec![
                egui::Event::ModifiersChanged(egui::Modifiers::SHIFT),
                egui::Event::Key {
                    key: Key::ArrowRight,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::SHIFT,
                },
                egui::Event::ModifiersChanged(egui::Modifiers::NONE),
            ],
            ..Default::default()
        };
        egui::Context::default()
            .run_ui(input, |ui| {
                let (_, response) = ui.allocate_exact_size(Vec2::splat(50.), Sense::click());
                response.request_focus();
                assert!(!ui.input(|i| i.modifiers.shift));
                assert_eq!(
                    command(ui, &response),
                    Some((Key::ArrowRight, Edge::Finish))
                );
                assert_eq!(command(ui, &response), None);
            })
            .textures_delta
            .clear();
    }

    #[test]
    fn short_shift_fills_the_axis_and_scrolled_header_blocks_hits() {
        let s = "gantt\ndateFormat YYYY-MM-DD\nA :a, 2026-04-08, 1h\nB :b, after a, 3h\n";
        let chart = Schedule::read(s).unwrap();
        egui::Context::default()
            .run_ui(Default::default(), |ui| {
                let frame = Rect::from_min_size(pos2(105., 48.), vec2(720., 220.));
                let (sheet, _) = Sheet::layout(ui, &chart, frame, 1);
                assert!(sheet.rows[0].bar.width() > 120.);
                assert_eq!(sheet.step, 5 * MINUTE);
                assert_eq!(sheet.increment(&chart, 0, Edge::Move), DAY);
                assert_eq!(sheet.increment(&chart, 1, Edge::Finish), 5 * MINUTE);
                assert!(sheet.hit(&chart, sheet.rows[0].bar.center()).is_none());
                assert_eq!(sheet.hit(&chart, sheet.rows[1].bar.center()), None);
                assert_eq!(sheet.row(sheet.rows[1].bar.center()), Some(1));
            })
            .textures_delta
            .clear();
    }
}
