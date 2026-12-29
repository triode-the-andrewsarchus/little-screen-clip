use super::*;
use clip_ui::buttons::ButtonRole::{Destructive, Secondary};
use egui::{ComboBox, Response};
mod dates;
mod links;

impl Surface for Schedule {
    fn owns_escape(&self) -> bool {
        !self.new_name.is_empty()
            || !self.section.is_empty()
            || !self.query.is_empty()
            || self
                .selected
                .is_some_and(|i| self.draft != self.jobs[i].draft(&self.calendar))
    }
    fn cancel(&mut self) {
        if self.drag.take().is_none() {
            self.select(self.selected);
            self.new_name.clear();
            self.section.clear();
            self.query.clear();
            self.make_section = false;
        }
        self.note = None;
    }
    fn selected(&self) -> Option<Pick> {
        self.selected.map(Pick::from)
    }
    fn show(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, view: &mut View) -> Option<String> {
        if ui.is_enabled()
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::F))
        {
            self.select(None);
            self.focus_search = true;
        }
        if let Some(id) = view.focus.take()
            && let Some(i) = self.jobs.iter().position(|job| job.task.id == id)
        {
            self.reveal(i);
            if let Some(port) = view.field_focus.take().filter(|port| port.node == i) {
                self.tab = if port.row.is_some() {
                    Tab::Links
                } else {
                    Tab::Details
                };
            }
        }
        ui.add_space(6.);
        let mut edit = self.header(ui, s, p, view);
        ui.add_space(4.);
        edit = self.table(ui, s, p, view).or(edit);
        if let Some(note) = &self.note {
            ui.colored_label(ui.visuals().warn_fg_color, note);
        } else if !self.calendar.writable() {
            ui.small(format!(
                "{} dates in Source · Drag a circle to link tasks",
                short(&self.calendar.format, 25)
            ));
        } else {
            let hint = if ui.available_width() < 500. {
                "Drag bars or ends · Link by circle · Right-click for actions"
            } else {
                "Drag bars or edges  ·  Drag a circle to link  ·  Drag names to reorder  ·  Right-click for actions"
            };
            ui.small(hint).on_hover_text(
                "↑ ↓ select    ← → move    Shift + ← → resize\n\
                 Z zoom task    F2 rename    L links    D toggle done\n\
                 Insert add successor    Delete remove",
            );
        }
        edit
    }
    fn properties(&mut self, ui: &mut Ui, panel: &mut drawing::Inspector<'_>) -> Option<String> {
        let Some(i) = self.selected else {
            self.overview(ui);
            return None;
        };
        let job = &self.jobs[i];
        let p = panel.palette;
        let mut all = false;
        ui.horizontal_wrapped(|ui| {
            all = ui.add(Secondary.button("All tasks", p).compact()).clicked();
            ui.monospace(short(&job.task.id, 16));
            panel.line(ui, job.line.clone());
        });
        if all {
            self.select(None);
            return None;
        }
        let count = self.jobs[i].depends.len() + self.jobs[i].successors.len();
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.tab, Tab::Timing, "Timing");
            ui.selectable_value(&mut self.tab, Tab::Links, format!("Links ({count})"));
            ui.selectable_value(&mut self.tab, Tab::Details, "Details");
        });
        let edit = match self.tab {
            Tab::Timing => self.timing(ui, panel, i),
            Tab::Links => self.links(ui, panel, i),
            Tab::Details => self.details(ui, panel, i),
        };
        if edit.is_some() && panel.view.focus.is_none() {
            panel.view.focus = Some(self.jobs[i].task.id.clone());
            if self.tab != Tab::Timing {
                panel.view.field_focus = Some(canvas::Port {
                    node: i,
                    row: (self.tab == Tab::Links).then_some(0),
                });
            }
        }
        edit
    }
}

impl Schedule {
    fn header(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, view: &mut View) -> Option<String> {
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            edit = self.title.show(ui, s, p, 28);
            ui.small(self.calendar.range(self.first, self.last));
            if let Some(delta) = View::scale_controls(ui, p) {
                view.steps = if delta == 0 {
                    0
                } else {
                    (view.steps + delta).clamp(-1, 14)
                };
                self.scroll_to = self.selected;
            }
            if let Some(settings) = self.work_options(ui, p, s, view) {
                edit = Some(settings);
            }
            if let Some(i) = self.selected
                && ui.available_rect_before_wrap().width() > 105.
                && ui
                    .add(Secondary.button("Zoom task", p).compact())
                    .on_hover_text("Fit the selected task to the time grid (Z)")
                    .clicked()
            {
                self.zoom_task(view, i);
            }
        });
        if self.calendar.writable() {
            return ui
                .horizontal_wrapped(|ui| self.add_controls(ui, s, p, view))
                .inner
                .or(edit);
        }
        edit
    }
    fn add_controls(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
    ) -> Option<String> {
        let compact = ui.available_width() < 515.;
        let add = text_field(
            ui,
            &mut self.new_name,
            "New task",
            &mut false,
            if compact { 109. } else { 138. },
            120,
        );
        ui.add(egui::DragValue::new(&mut self.duration).range(1..=36500));
        duration_unit(ui, &mut self.unit);
        self.section_choice(ui, compact);
        let date = self
            .destination
            .and_then(|id| {
                self.jobs
                    .iter()
                    .filter(|j| j.task.section_index == Some(id))
                    .map(|j| j.times.finish)
                    .max()
            })
            .unwrap_or(self.last);
        let start = self.calendar.write(date);
        let can_add = self.valid_new()
            && !self.new_name.trim().is_empty()
            && self.can_insert(self.destination(s))
            && start.is_some()
            && duration_parts(&self.new_duration()).is_some();
        let response = ui
            .add_enabled(can_add, ButtonRole::Primary.button("Add task", p).compact())
            .on_hover_text(format!("Start {}", self.calendar.describe(date)))
            .on_disabled_hover_text("Name the task and choose a valid duration and section.");
        if (response.clicked() || add) && can_add {
            return self.create(s, view, &start?, &self.new_duration());
        }
        None
    }
    fn section_choice(&mut self, ui: &mut Ui, compact: bool) {
        let current = if self.make_section {
            "New section"
        } else if let Some(k) = self.destination {
            &self.sections[k].name
        } else {
            self.sections.last().map_or("No section", |v| &v.name)
        };
        ComboBox::from_id_salt("add_to_section")
            .width(if compact { 110. } else { 134. })
            .selected_text(short(current, if compact { 12 } else { 19 }))
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(self.make_section, "+ New section")
                    .clicked()
                {
                    self.destination = None;
                    self.make_section = true;
                }
                for (i, section) in self.sections.iter().enumerate() {
                    if ui
                        .selectable_label(self.destination == Some(i), short(&section.name, 32))
                        .clicked()
                    {
                        self.make_section = false;
                        self.section.clear();
                        self.destination = Some(i);
                    }
                }
            });
        if self.make_section {
            field(ui, &mut self.section, "Section name", 116.);
        }
    }
    fn overview(&mut self, ui: &mut Ui) {
        let is_match = |job: &Job, query: &str| {
            query.is_empty()
                || [job.label(), &job.task.id, &job.task.section, &job.badge]
                    .iter()
                    .any(|t| t.to_lowercase().contains(query))
        };
        let mut enter = false;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Schedule");
            let n = self.jobs.iter().filter(|j| j.task.done).count();
            ui.small(format!("{n} / {} done", self.jobs.len()));
            enter = text_field(
                ui,
                &mut self.query,
                "Find task or ID",
                &mut self.focus_search,
                135.,
                120,
            );
        });
        if !self.calendar.excludes.is_empty() {
            let mut labels = self
                .calendar
                .excludes
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>();
            labels.sort_unstable();
            ui.small(format!("Excludes {}", short(&labels.join(", "), 42)));
        }
        if self.calendar.inclusive {
            ui.small("Inclusive end dates");
        }
        if self.jobs.is_empty() {
            ui.label("Name the first task or drag across the time grid.");
        }
        let mut jump = None;
        let query = self.query.trim().to_lowercase();
        for (i, job) in self
            .jobs
            .iter()
            .enumerate()
            .filter(|(_, j)| is_match(j, &query))
        {
            if enter && (jump.is_none() || job.task.id.eq_ignore_ascii_case(&query)) {
                jump = Some(i);
            }
            let times = self.summary(job);
            let button = egui::Button::selectable(false, job.label())
                .right_text(egui::RichText::new(times).small())
                .truncate();
            if ui
                .add_sized([ui.available_width(), 28.], button)
                .on_hover_text(format!(
                    "{} · {}\n{}",
                    job.label(),
                    job.task.id,
                    self.calendar.range(job.times.start, job.times.visible_end)
                ))
                .clicked()
            {
                jump = Some(i);
            }
        }
        if let Some(i) = jump {
            self.query.clear();
            self.reveal(i);
        }
    }
    pub(super) fn summary(&self, job: &Job) -> String {
        let (a, b) = (job.times.start, job.times.visible_end);
        if job.task.milestone || job.task.vert {
            return self.brief_date(job.times.stamp(&job.task));
        }
        if !self.calendar.clock && a.year() == b.year() {
            return format!("{} – {}", a.format("%b %-d"), b.format("%b %-d"));
        }
        format!("{} – {}", self.brief_date(a), self.brief_date(b))
    }
}
impl Schedule {
    pub(super) fn context(
        &mut self,
        response: &Response,
        s: &str,
        p: &AppPalette,
        view: &mut View,
    ) -> Option<String> {
        let i = self.selected?;
        let mut edit = None;
        response.context_menu(|ui| {
            ui.strong(short(self.jobs[i].label(), 30));
            if ui.button("Rename    F2").clicked() {
                self.tab = Tab::Timing;
                self.draft.focus = true;
                ui.close();
            }
            if ui.button("Dependencies    L").clicked() {
                self.tab = Tab::Links;
                ui.close();
            }
            if ui.button("Zoom task    Z").clicked() {
                self.zoom_task(view, i);
                ui.close();
            }
            if ui.button("Toggle done    D").clicked() {
                edit = Some(self.jobs[i].status(s, "done"));
                view.focus = Some(self.jobs[i].task.id.clone());
                ui.close();
            }
            ui.separator();
            if let Some(next) = self.task_actions(ui, s, p, view, i) {
                edit = Some(next);
                ui.close();
            }
        });
        edit
    }
    fn task_actions(
        &self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
        i: usize,
    ) -> Option<String> {
        let job = &self.jobs[i];
        let add = self.can_insert(job.line.end);
        if ui
            .add_enabled(
                add && link_id(&job.task.id),
                Secondary.button("Add successor", p).compact(),
            )
            .on_hover_text("Use the new task name and duration. Start after this task.")
            .clicked()
        {
            return self.successor(s, view, i);
        }
        if ui
            .add_enabled(add, Secondary.button("Duplicate", p).compact())
            .on_disabled_hover_text("Keep the following implicit start connected.")
            .clicked()
        {
            return self.duplicate(s, i, view);
        }
        if ui
            .add_enabled(
                self.can_remove(i),
                Destructive.button("Remove task", p).compact(),
            )
            .on_disabled_hover_text(
                "Detach dependents first. Implicit IDs and click targets must keep their references.",
            )
            .clicked()
        {
            return Some(replace(s, job.line.clone(), ""));
        }
        None
    }
    fn identity(
        &mut self,
        ui: &mut Ui,
        panel: &mut drawing::Inspector<'_>,
        i: usize,
    ) -> Option<String> {
        let (s, p) = (panel.source, panel.palette);
        let mut update = false;
        let job = &self.jobs[i];
        ui.strong(short(job.label(), 46));
        ui.horizontal_wrapped(|ui| {
            ui.label("ID");
            if job.explicit() && !job.external {
                let enter = text_field(ui, &mut self.draft.id, "Unique ID", &mut false, 130., 80);
                let id = self.draft.id.trim();
                update =
                    (action(ui, p, "Change ID", id != job.task.id) || enter) && id != job.task.id;
            } else {
                ui.small("Assigned by Mermaid or used by a click action");
            }
        });

        if !update {
            return None;
        }
        let id = self.draft.id.trim();
        let next = self.rename_id(s, i, id);
        if next.is_some() {
            panel.view.focus = Some(id.into());
        } else {
            self.note = Some("Choose a unique ID using letters, numbers, - or _.".into());
        }
        next
    }
    fn details(
        &mut self,
        ui: &mut Ui,
        panel: &mut drawing::Inspector<'_>,
        i: usize,
    ) -> Option<String> {
        let (s, p) = (panel.source, panel.palette);
        let mut edit = self.identity(ui, panel, i);
        let job = &self.jobs[i];
        if let Some(k) = job.task.section_index
            && let Some(token) = &self.sections[k].token
        {
            ui.horizontal_wrapped(|ui| {
                ui.label("Section");
                let enter = text_field(
                    ui,
                    &mut self.draft.section,
                    "Section title",
                    &mut false,
                    128.,
                    120,
                );
                let changed = plain(&self.draft.section)
                    && self.draft.section.trim() != job.task.section.trim();
                if (action(ui, p, "Rename", changed) || enter) && changed {
                    edit = Some(replace(s, token.clone(), self.draft.section.trim()));
                }
            });
        }
        let mut draw_at = None;
        ui.horizontal_wrapped(|ui| {
            ui.label("Move to");
            ComboBox::from_id_salt("move_task")
                .selected_text(short(&job.task.section, 25))
                .show_ui(ui, |ui| {
                    for (k, group) in self.sections.iter().enumerate() {
                        if ui
                            .selectable_label(
                                job.task.section_index == Some(k),
                                short(&group.name, 30),
                            )
                            .clicked()
                        {
                            draw_at = Some(group.insert_at);
                        }
                    }
                });
        });
        if let Some(at) = draw_at {
            match self.move_task(s, i, at) {
                Ok(next) => edit = Some(next),
                Err(e) => self.note = Some(e),
            }
        }
        ui.horizontal_wrapped(|ui| self.task_actions(ui, s, p, panel.view, i))
            .inner
            .or(edit)
    }
}
const UNITS: &[(&str, &str)] = &[
    ("d", "days"),
    ("h", "hours"),
    ("m", "minutes"),
    ("s", "seconds"),
    ("w", "weeks"),
    ("M", "months"),
    ("y", "years"),
    ("ms", "ms"),
];
fn duration_unit(ui: &mut Ui, unit: &mut &'static str) {
    let title = UNITS
        .iter()
        .find(|(key, _)| key == unit)
        .map_or("Unit", |(_, label)| *label);
    let compact = ui.available_rect_before_wrap().width() < 167.;
    ComboBox::from_id_salt("duration_unit")
        .width(if compact { 42. } else { 78. })
        .selected_text(if compact { *unit } else { title })
        .show_ui(ui, |ui| {
            for &(key, label) in UNITS {
                ui.selectable_value(unit, key, label);
            }
        })
        .response
        .on_hover_text(title);
}
