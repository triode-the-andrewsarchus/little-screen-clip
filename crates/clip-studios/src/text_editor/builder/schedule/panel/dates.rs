use super::*;
use chrono::{Days, Months};

impl Schedule {
    pub(super) fn timing(
        &mut self,
        ui: &mut Ui,
        panel: &drawing::Inspector<'_>,
        i: usize,
    ) -> Option<String> {
        let (s, p) = (panel.source, panel.palette);
        let job = &self.jobs[i];
        let mut edit = None;
        let name_width = (ui.available_width() - 80.).clamp(110., 207.);
        ui.horizontal_wrapped(|ui| {
            let enter = text_field(
                ui,
                &mut self.draft.name,
                "Task name",
                &mut self.draft.focus,
                name_width,
                200,
            );
            let changed =
                edits::task_name(&self.draft.name) && self.draft.name.trim() != job.label();
            if (action(ui, p, "Rename", changed) || enter) && changed {
                edit = Some(replace(s, job.name.clone(), self.draft.name.trim()));
            }
        });
        edit = job.status_controls(ui, p, s).or(edit);
        let start = self.date_editor(ui, panel, i, Link::After);
        let end = self.date_editor(ui, panel, i, Link::Until);
        let job = &self.jobs[i];
        ui.horizontal_wrapped(|ui| {
            ui.small(format!(
                "Ends {}",
                self.calendar.describe(job.times.visible_end)
            ));
            if job.times.visible_end != job.times.finish {
                ui.small(format!(
                    "Next start {}",
                    self.calendar.describe(job.times.finish)
                ));
            } else if !self.calendar.excludes.is_empty() {
                ui.small("Working calendar");
            } else if self.calendar.inclusive {
                ui.small("Inclusive dates");
            }
        });
        start.or(end).or(edit)
    }
    fn date_editor(
        &mut self,
        ui: &mut Ui,
        panel: &drawing::Inspector<'_>,
        i: usize,
        link: Link,
    ) -> Option<String> {
        let (s, p) = (panel.source, panel.palette);
        let job = &self.jobs[i];
        let cal = &self.calendar;
        let start = link == Link::After;
        let current = if start {
            job.times.start
        } else {
            job.times.finish
        };
        let brief = self.brief_date(current);
        ui.horizontal_wrapped(|ui| {
            if ui.available_width() < 295. {
                ui.spacing_mut().item_spacing.x = 3.;
                ui.spacing_mut().button_padding.x = 4.;
            }
            let label = if start {
                "Start"
            } else if job.duration().is_some() {
                "Length"
            } else {
                "End"
            };
            ui.label(label)
                .on_hover_text("Use Pick for a fixed date, or enter a duration such as 2d or 90m.");
            if !link.ids(job).is_empty() {
                ui.strong(brief).on_hover_text(cal.describe(current));
                if ui
                    .add(Secondary.button(format!("{}…", link.title()), p).compact())
                    .clicked()
                {
                    self.tab = Tab::Links;
                }
                return None;
            }
            if start && !job.fixed(cal) {
                ui.strong(cal.describe(current));
                return None;
            }
            let date = if !start && cal.inclusive {
                shift(current, -DAY).unwrap_or(current)
            } else {
                current
            };
            let text = if start {
                &mut self.draft.start
            } else {
                &mut self.draft.end
            };
            let field = DateField {
                date,
                calendar: cal,
                job,
                start,
            };
            let value = field.edit(ui, p, text)?;
            Some(if start {
                job.from(s, &value)
            } else {
                replace(s, job.finish(), &value)
            })
        })
        .inner
    }
}
impl Job {
    fn status_controls(&self, ui: &mut Ui, p: &AppPalette, s: &str) -> Option<String> {
        let mut edit = None;
        let mut flags = |ui: &mut Ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            ui.spacing_mut().button_padding.x = 5.;
            for (label, flag) in FLAGS {
                let enabled = self.flags.iter().any(|(name, _)| name == flag);
                if ui.selectable_label(enabled, label).clicked() {
                    edit = Some(self.status(s, flag));
                }
            }
        };
        if ui.available_width() < 295. {
            ui.horizontal(|ui| {
                let button = ui.add(Secondary.button("Status", p).compact());
                egui::Popup::menu(&button).show(|ui| {
                    flags(ui);
                });
                ui.add(egui::Label::new(&self.badge).truncate())
                    .on_hover_text(&self.badge);
            });
        } else {
            ui.horizontal_wrapped(flags);
        }
        edit
    }
}
struct DateField<'a> {
    date: Stamp,
    calendar: &'a Calendar,
    job: &'a Job,
    start: bool,
}
impl DateField<'_> {
    fn edit(&self, ui: &mut Ui, p: &AppPalette, text: &mut String) -> Option<String> {
        let current = self.calendar;
        let enter = if !self.start && self.job.duration().is_some() && duration_field(ui, text) {
            false
        } else {
            let available = ui.available_rect_before_wrap().width();
            let reserve = if current.anchor.is_some() { 48. } else { 91. };
            text_field(
                ui,
                text,
                &current.format,
                &mut false,
                (available - reserve).clamp(74., 136.),
                32,
            )
        };
        let token = text.trim();
        let parsed = if self.start {
            current.parse(token)
        } else {
            current.parse_end(token)
        };
        let picked = date_choice(ui, p, current, parsed.unwrap_or(self.date)).and_then(|d| {
            if self.start {
                current.write(d)
            } else {
                current.write_end(d)
            }
        });
        let other = if self.start {
            parsed.is_some_and(|d| d != self.date)
        } else {
            let valid = parsed.is_some() || self.job.valid_length(token);
            valid && token != self.job.task.raw.end_time.data.trim()
        };
        let set = action(ui, p, "Set", other);
        picked.or_else(|| ((set || enter) && other).then(|| token.to_owned()))
    }
}

fn duration_field(ui: &mut Ui, text: &mut String) -> bool {
    let Some((n, suffix)) = duration_parts(text) else {
        return false;
    };
    let Some(&(mut unit, _)) = UNITS.iter().find(|(key, _)| *key == suffix) else {
        return false;
    };
    let Ok(mut count) = n.parse::<f64>() else {
        return false;
    };
    let changed = ui
        .add(
            egui::DragValue::new(&mut count)
                .range(0.0..=36500. * DAY as f64)
                .speed(1.),
        )
        .changed();
    duration_unit(ui, &mut unit);
    if changed || unit != suffix {
        *text = format!("{count}{unit}");
    }
    true
}

fn date_choice(ui: &mut Ui, p: &AppPalette, cal: &Calendar, current: Stamp) -> Option<Stamp> {
    if !cal.writable() || cal.anchor.is_some() {
        return None;
    }
    let response = ui
        .add(Secondary.button("Pick", p).compact())
        .on_hover_text("Choose a fixed date. Crossed-out days are excluded.");
    let mut result = None;
    egui::Popup::menu(&response)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            let key = response.id.with("gantt_month");
            let mut month = ui
                .data(|data| data.get_temp::<Date>(key))
                .filter(|_| !response.clicked())
                .unwrap_or_else(|| current.date().with_day(1).unwrap());
            ui.horizontal(|ui| {
                if ui.add(Secondary.button("Prev", p).compact()).clicked() {
                    month = month.checked_sub_months(Months::new(1)).unwrap_or(month);
                }
                ui.add_sized(
                    [166., 24.],
                    egui::Label::new(month.format("%B %Y").to_string()),
                );
                if ui.add(Secondary.button("Next", p).compact()).clicked() {
                    month = month.checked_add_months(Months::new(1)).unwrap_or(month);
                }
            });
            ui.data_mut(|data| data.insert_temp(key, month));
            if let Some(day) = month_grid(ui, cal, month, current.date()) {
                result = Some(day.and_time(current.time()));
                ui.close();
            }
        });
    result
}

fn month_grid(ui: &mut Ui, cal: &Calendar, month: Date, current: Date) -> Option<Date> {
    let first = month.checked_sub_days(Days::new(month.weekday().num_days_from_monday().into()))?;
    let mut picked = None;
    egui::Grid::new("month")
        .spacing(vec2(2., 2.))
        .show(ui, |ui| {
            for name in ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"] {
                ui.add_sized([30., 18.], egui::Label::new(name));
            }
            ui.end_row();
            for slot in 0..42 {
                let Some(day) = first.checked_add_days(Days::new(slot)) else {
                    break;
                };
                let mut text = egui::RichText::new(day.day().to_string());
                if day.month() != month.month() {
                    text = text.weak();
                }
                if cal.excluded(day) {
                    text = text.strikethrough();
                }
                if ui
                    .add_sized([30., 23.], egui::Button::selectable(day == current, text))
                    .clicked()
                {
                    picked = Some(day);
                }
                if slot % 7 == 6 {
                    ui.end_row();
                }
            }
        });
    picked
}
