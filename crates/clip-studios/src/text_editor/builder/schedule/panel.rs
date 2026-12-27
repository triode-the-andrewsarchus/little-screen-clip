use super::*;
use clip_ui::buttons::ButtonRole::{Destructive, Secondary};

impl Surface for Schedule {
    fn cancel(&mut self) {
        self.drag = None;
    }
    fn selected(&self) -> Option<Pick> {
        self.selected.map(|i| Pick::Port(i.into()))
    }
    fn show(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, view: &mut View) -> Option<String> {
        if let Some(id) = view.focus.take() {
            let task = self.jobs.iter().position(|job| job.task.id == id);
            self.select(task);
            self.scroll_to = task;
        }
        ui.add_space(6.);
        let mut edit = self.header(ui, s, p, view);
        ui.add_space(4.);
        edit = self.table(ui, s, p, view).or(edit);
        if let Some(e) = &self.note {
            ui.colored_label(ui.visuals().warn_fg_color, e);
        } else if !self.iso {
            ui.small(
                "Custom date format · Use Source for dates, or drag a connector to link tasks",
            );
        } else {
            ui.small("Drag a bar to move · Drag its right edge to resize · Drag a circle to a dependent task");
        }
        edit
    }
    fn properties(&mut self, ui: &mut Ui, panel: &mut drawing::Inspector<'_>) -> Option<String> {
        let (s, p) = (panel.source, panel.palette);
        let Some(i) = self.selected else {
            self.overview(ui);
            return None;
        };
        let job = &self.jobs[i];
        ui.horizontal_wrapped(|ui| {
            ui.strong("Task");
            ui.monospace(short(&job.task.id, 22));
            panel.line(ui, job.line.clone());
        });
        let mut edit = None;
        if panel.rename(ui, &mut self.draft.name, job.label()) {
            edit = Some(replace(s, job.name.clone(), self.draft.name.trim()));
        }
        ui.horizontal_wrapped(|ui| {
            for (label, flag, enabled) in [
                ("Active", "active", job.task.active),
                ("Done", "done", job.task.done),
                ("Critical", "crit", job.task.crit),
                ("Milestone", "milestone", job.task.milestone),
            ] {
                if ui.selectable_label(enabled, label).clicked() {
                    edit = Some(job.status(s, flag));
                }
            }
        });
        edit = self.dates(ui, s, p, i).or(edit);
        edit = self.predecessors(ui, s, p, i).or(edit);
        if ui
            .add_enabled(
                self.can_remove(i),
                Destructive.button("Remove task", p).compact(),
            )
            .on_disabled_hover_text("Keep tasks that are linked or determine a later implicit ID.")
            .clicked()
        {
            return Some(replace(s, self.jobs[i].line.clone(), ""));
        }
        if edit.is_some() {
            panel.view.focus = Some(self.jobs[i].task.id.clone());
        }
        edit
    }
}

impl Schedule {
    pub(super) fn valid_new(&self) -> bool {
        [&self.new_name, &self.section]
            .iter()
            .all(|v| v.trim().is_empty() || plain(v))
    }
    fn header(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, view: &mut View) -> Option<String> {
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            if !self.title.is_empty() {
                ui.strong(short(&self.title, 32));
            }
            ui.small(format!(
                "{} – {}",
                self.first.format("%b %-d, %Y"),
                self.last.format("%b %-d, %Y")
            ));
            if let Some(delta) = View::scale_controls(ui, p) {
                view.steps = if delta == 0 {
                    0
                } else {
                    (view.steps + delta).clamp(-2, 12)
                };
                self.scroll_to = self.selected;
            }
        });
        if self.iso {
            ui.horizontal_wrapped(|ui| {
                field(ui, &mut self.new_name, "New task", 148.);
                ui.add(
                    egui::DragValue::new(&mut self.duration)
                        .range(1..=36500)
                        .suffix(" days"),
                );
                field(ui, &mut self.section, "New section", 158.);
                if action(
                    ui,
                    p,
                    "Add task",
                    self.valid_new() && !self.new_name.trim().is_empty(),
                ) {
                    edit = Some(self.create(s, view, self.last, self.duration));
                }
                if let Some(last) = self
                    .sections
                    .last()
                    .filter(|_| self.section.trim().is_empty())
                {
                    ui.small(format!("in {}", short(last, 16)));
                }
            });
        }
        edit
    }
    fn overview(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Schedule");
            ui.small(units(self.jobs.len(), "task"));
        });
        if self.inclusive {
            ui.small("Inclusive end dates");
        }
        if self.calendar {
            ui.small("Working calendar · dates include exclusions");
        }
        if self.jobs.is_empty() {
            ui.label("Drag the last row or name a task to begin.");
        }
        let mut clicked = None;
        for (i, job) in self.jobs.iter().enumerate() {
            ui.horizontal(|ui| {
                if ui.selectable_label(false, short(job.label(), 22)).clicked() {
                    clicked = Some(i);
                }
                ui.weak(format!(
                    "{} – {}",
                    job.start.format("%b %-d"),
                    job.visible_end.format("%b %-d")
                ));
            });
        }
        if clicked.is_some() {
            self.select(clicked);
            self.scroll_to = clicked;
        }
    }
}

impl Schedule {
    fn dates(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, i: usize) -> Option<String> {
        let job = &self.jobs[i];
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            ui.label("Start");
            if self.iso && job.incoming().is_empty() {
                field(ui, &mut self.draft.start, "YYYY-MM-DD", 110.);
                let date = iso_date(&self.draft.start);
                if action(ui, p, "Set", date.is_some_and(|d| d != job.start)) {
                    edit = Some(job.start_at(s, date.unwrap()));
                }
            } else {
                ui.strong(job.start.to_string());
            }
            ui.small(format!("End  {}", job.visible_end));
        });
        if let Some(duration) = job.duration() {
            ui.horizontal_wrapped(|ui| {
                ui.label("Days");
                field(ui, &mut self.draft.end, "Days", 54.);
                let count = self.draft.end.parse::<u32>().ok();
                if action(
                    ui,
                    p,
                    "Set",
                    count.is_some_and(|n| {
                        n <= 36500 && (n > 0 || job.task.milestone) && n != duration
                    }),
                ) {
                    edit = Some(job.days(s, count.unwrap()));
                }
                if self.inclusive {
                    ui.small("Inclusive end dates");
                }
                if self.calendar {
                    ui.small("Working days");
                }
            });
        }
        edit
    }
    fn predecessors(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, i: usize) -> Option<String> {
        let job = &self.jobs[i];
        let mut preceding = None;
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            ui.strong("After");
            egui::ComboBox::from_id_salt(("dependency", i))
                .selected_text("Add predecessor")
                .show_ui(ui, |ui| {
                    for (k, j) in self.jobs.iter().enumerate() {
                        if k != i
                            && !job.depends.contains(&k)
                            && ui.selectable_label(false, short(j.label(), 24)).clicked()
                        {
                            preceding = Some(k);
                        }
                    }
                });
        });
        for id in job.incoming() {
            let Some(other) = self.jobs.iter().find(|t| t.task.id == *id) else {
                continue;
            };
            ui.horizontal_wrapped(|ui| {
                ui.label(short(other.label(), 24));
                if ui
                    .add_enabled(
                        self.iso || job.incoming().len() > 1,
                        Secondary.button("Detach", p).compact(),
                    )
                    .on_hover_text("Keep the current start when detaching the last predecessor")
                    .clicked()
                {
                    edit = self.detach(s, i, id);
                }
            });
        }
        if let Some(from) = preceding {
            match self.attach(s, from, i) {
                Ok(out) => edit = Some(out),
                Err(e) => self.note = Some(e),
            }
        }
        edit
    }
}
