//! Completed sessions are editable. Undo never rewinds or restarts a running clock.
use super::{
    timers::{Watch, precise},
    *,
};
use crate::tools::view::number_size;
use egui::{ScrollArea, util::undoer::Undoer};
use std::time::Duration;

type Entry = (String, Duration);

#[derive(Default)]
pub(super) struct TaskLog {
    task: String,
    current: Option<(String, Watch)>,
    entries: Vec<Entry>,
    edit: Option<Edit>,
    undo: Undoer<Vec<Entry>>,
    filter: Option<String>,
}

struct Edit {
    index: Option<usize>,
    name: String,
    duration: Duration,
}

impl TaskLog {
    fn stop(&mut self) {
        if let Some((name, t)) = self.current.take() {
            self.entries.push((name, t.elapsed()));
        }
    }
    fn start_task(&mut self, name: String) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        self.stop();
        self.current = Some((name.into(), Watch::running()));
    }
    fn totals(&self) -> Vec<Entry> {
        let mut totals = std::collections::BTreeMap::<String, Duration>::new();
        for (name, d) in &self.entries {
            *totals.entry(name.clone()).or_default() += *d;
        }
        if let Some((name, t)) = &self.current {
            *totals.entry(name.clone()).or_default() += t.elapsed();
        }
        let mut totals = totals.into_iter().collect::<Vec<_>>();
        totals.sort_by_key(|(_, d)| std::cmp::Reverse(*d));
        totals
    }

    pub(super) fn show(&mut self, ui: &mut Ui) {
        view::panel(ui, |ui| {
            self.controls(ui);
            if let Some((name, watch)) = &mut self.current {
                ui.separator();
                let mut stop = false;
                ui.horizontal(|ui| {
                    display(ui, &precise(watch.elapsed()), 26.);
                    view::aligned(
                        ui,
                        (ui.available_width() - 230.).max(100.),
                        33.,
                        Label::new(RichText::new(name.as_str()).strong()).truncate(),
                    )
                    .on_hover_text(name.as_str());
                    watch.play_pause(ui);
                    stop = ui.button("Stop and log").clicked();
                });
                if stop {
                    self.stop();
                }
            }
        });
        ui.add_space(7.);
        self.edit(ui);
        if self.current.is_none() && self.entries.is_empty() {
            if self.edit.is_none() {
                view::notice(
                    ui,
                    crate::Icon::Calendar,
                    "Track an activity",
                    "Start a timer or use Add time to log a completed session.",
                );
            }
            return;
        }
        if self.filter.as_ref().is_some_and(|task| {
            self.current.as_ref().is_none_or(|(name, _)| name != task)
                && !self.entries.iter().any(|e| &e.0 == task)
        }) {
            self.filter = None;
        }
        let columns = if ui.available_width() < 880. { 1 } else { 2 };
        ui.columns(columns, |cols| {
            self.breakdown(&mut cols[columns - 1]);
            self.sessions(&mut cols[0]);
        });
    }

    fn controls(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            let response = ui.add(
                TextEdit::singleline(&mut self.task)
                    .desired_width((ui.available_width() - 560.).clamp(215., 480.))
                    .hint_text(if self.current.is_some() {
                        "Next activity"
                    } else {
                        "Name the activity"
                    })
                    .char_limit(80),
            );
            let go = view::primary(
                ui,
                if self.current.is_some() {
                    "Switch task"
                } else {
                    "Start"
                },
                !self.task.trim().is_empty(),
            );
            if go || response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                let name = std::mem::take(&mut self.task);
                self.start_task(name);
            }
            if ui
                .add_enabled(self.edit.is_none(), egui::Button::new("Add time"))
                .clicked()
            {
                self.edit = Some(Edit {
                    index: None,
                    name: self.task.clone(),
                    duration: Duration::from_secs(900),
                });
            }
            ui.separator();
            if super::super::history(ui, &mut self.undo, &mut self.entries) {
                self.edit = None;
            }
            view::copy_action(ui, "Copy TSV", !self.entries.is_empty(), || {
                let mut text = "Task\tSeconds\n".to_string();
                for (name, t) in &self.entries {
                    text.push_str(&format!(
                        "{}\t{:.3}\n",
                        name.replace(['\t', '\n', '\r'], " "),
                        t.as_secs_f64()
                    ));
                }
                text
            });
        });
    }

    fn sessions(&mut self, ui: &mut Ui) {
        let indices: Vec<_> = self
            .entries
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, e)| self.filter.as_ref().is_none_or(|f| &e.0 == f))
            .map(|(i, _)| i)
            .collect();
        ui.horizontal(|ui| {
            ui.strong(format!("Completed sessions · {}", indices.len()));
            if self.filter.is_some() && ui.button("Show all").clicked() {
                self.filter = None;
            }
        });
        ui.separator();
        let mut remove = None;
        let mut restart = None;
        ScrollArea::vertical()
            .id_salt("sessions")
            .min_scrolled_height(0.)
            .max_height((ui.clip_rect().height() - 185.).max(85.))
            .show_rows(ui, 36., indices.len(), |ui, rows| {
                for row in rows {
                    let index = indices[row];
                    let (name, t) = &self.entries[index];
                    ui.horizontal(|ui| {
                        view::aligned(
                            ui,
                            (ui.available_width() - 327.).max(75.),
                            33.,
                            Label::new(name).truncate(),
                        )
                        .on_hover_text(name);
                        ui.monospace(precise(*t));
                        if ui.button("Restart").clicked() {
                            restart = Some(name.clone());
                        }
                        if ui.button("Edit").clicked() {
                            self.edit = Some(Edit {
                                index: Some(index),
                                name: name.clone(),
                                duration: *t,
                            });
                        }
                        let icon = crate::Icon::Trash.image_tinted(16., ui.visuals().text_color());
                        if ui
                            .add(egui::Button::image(icon))
                            .on_hover_text("Remove session")
                            .clicked()
                        {
                            remove = Some(index);
                        }
                    });
                }
            });
        if let Some(name) = restart {
            self.start_task(name);
        }
        if let Some(i) = remove {
            self.entries.remove(i);
            self.edit = None;
        }
        ui.weak("Copy TSV saves all completed sessions to the clipboard. The log clears on close.");
    }

    fn edit(&mut self, ui: &mut Ui) {
        let Some(edit) = &mut self.edit else {
            return;
        };
        let mut save = false;
        let mut cancel = false;
        view::panel(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong(if edit.index.is_some() {
                    "Edit session"
                } else {
                    "Add session"
                });
                let name = ui.add(
                    TextEdit::singleline(&mut edit.name)
                        .hint_text("Activity")
                        .desired_width(216.)
                        .char_limit(80),
                );
                let mut secs = edit.duration.as_secs() as i64;
                let mut ms = edit.duration.subsec_millis();
                duration_fields(ui, &mut secs);
                ui.add(
                    DragValue::new(&mut ms)
                        .min_size(number_size(ui, "888 ms"))
                        .range(0..=999)
                        .suffix(" ms"),
                );
                if secs as u64 != edit.duration.as_secs() || ms != edit.duration.subsec_millis() {
                    edit.duration =
                        Duration::from_secs(secs as u64) + Duration::from_millis(ms.into());
                }
                let valid = !edit.name.trim().is_empty() && !edit.duration.is_zero();
                save = view::primary(ui, "Save", valid)
                    || valid && name.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                cancel = ui.button("Cancel").clicked();
            });
        });
        if save && let Some(edit) = self.edit.take() {
            self.save(edit);
        }
        if cancel {
            self.edit = None;
        }
        ui.add_space(7.);
    }

    fn save(&mut self, edit: Edit) {
        let item = (edit.name.trim().into(), edit.duration);
        if let Some(index) = edit.index {
            self.entries[index] = item;
        } else {
            self.entries.push(item);
        }
        self.filter = None;
    }

    fn breakdown(&mut self, ui: &mut Ui) {
        let totals = self.totals();
        let total = totals.iter().map(|v| v.1).sum::<Duration>();
        view::panel(ui, |ui| {
            ui.weak(if self.current.is_some() {
                "Total including active task"
            } else {
                "Session total"
            });
            display(ui, &precise(total), 33.);
            ScrollArea::vertical()
                .id_salt("totals")
                .min_scrolled_height(0.)
                .show(ui, |ui| {
                    for (name, d) in totals {
                        let selected = self.filter.as_ref() == Some(&name);
                        ui.add_space(6.);
                        ui.horizontal(|ui| {
                            let width = (ui.available_width() - 165.).max(80.);
                            let filter = ui
                                .add_sized(
                                    [width, 31.],
                                    egui::Button::selectable(selected, &name)
                                        .right_text("")
                                        .truncate(),
                                )
                                .on_hover_text(format!("Show sessions for {name}"));
                            if filter.clicked() {
                                self.filter = (!selected).then(|| name.clone());
                            }
                            ui.monospace(precise(d));
                        });
                        let share = d.as_secs_f32() / total.as_secs_f32().max(1e-8);
                        ui.add(egui::ProgressBar::new(share).text(format!("{:.1}%", share * 100.)));
                    }
                });
        });
    }
}

#[test]
fn switch_and_stop_log_each_clock_once() {
    let mut log = TaskLog::default();
    log.start_task("Mix".into());
    log.start_task("Edit".into());
    log.stop();
    log.stop();
    assert_eq!(log.entries.len(), 2);
    assert_eq!(log.entries[0].0, "Mix");
    assert_eq!(log.entries[1].0, "Edit");
}

#[test]
fn manual_entry_survives_switch_and_totals_merge_names() {
    let mut log = TaskLog::default();
    log.start_task("A".into());
    let edit = Edit {
        index: None,
        name: "B".into(),
        duration: Duration::from_secs(40),
    };
    log.stop();
    log.save(edit);
    log.save(Edit {
        index: Some(0),
        name: "B".into(),
        duration: Duration::from_secs(10),
    });
    assert_eq!(log.entries.len(), 2);
    assert_eq!(log.totals(), vec![("B".into(), Duration::from_secs(50))]);
}
