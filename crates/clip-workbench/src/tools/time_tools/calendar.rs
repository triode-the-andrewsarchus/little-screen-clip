use super::*;
use crate::tools::view::number_size;
pub(super) struct Dates {
    start: String,
    end: String,
    offset: i32,
    pick_end: bool,
    month: NaiveDate,
    business: bool,
    intervals: [i64; 2],
    subtract: bool,
}
impl Default for Dates {
    fn default() -> Self {
        let today = Local::now().date_naive();
        Self {
            start: today.to_string(),
            end: (today + TimeDelta::days(30)).to_string(),
            offset: 30,
            pick_end: false,
            month: today.with_day(1).unwrap(),
            business: false,
            intervals: [3600, 900],
            subtract: false,
        }
    }
}
impl Dates {
    pub(super) fn show(&mut self, ui: &mut Ui) {
        ui.columns(2, |cols| {
            let [l, r] = cols else { return };
            view::panel(l, |ui| {
                self.endpoint(ui, false);
                self.endpoint(ui, true);
            });
            self.calendar(l);
            view::panel(r, |ui| {
                match (
                    self.start.parse::<NaiveDate>(),
                    self.end.parse::<NaiveDate>(),
                ) {
                    (Ok(a), Ok(b)) => {
                        let n = (b - a).num_days();
                        ui.horizontal(|ui| {
                            display(ui, &format!("{n} days"), 32.);
                            ui.label(format!("{} weekdays", weekdays(a, b)));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                view::copy(
                                    ui,
                                    "Copy",
                                    &format!("{n} days · {} weekdays", weekdays(a, b)),
                                );
                                if ui.button("Swap").clicked() {
                                    std::mem::swap(&mut self.start, &mut self.end);
                                }
                            });
                        });
                        ui.weak("Counts the earlier date and excludes the later date.");
                    }
                    _ => {
                        ui.colored_label(ui.visuals().warn_fg_color, "Enter dates as YYYY-MM-DD");
                    }
                }
            });
            r.add_space(7.);
            view::panel(r, |ui| self.offset(ui));
            r.add_space(7.);
            view::panel(r, |ui| self.duration(ui));
        });
    }
    fn endpoint(&mut self, ui: &mut Ui, end: bool) {
        let text = if end { &mut self.end } else { &mut self.start };
        ui.horizontal(|ui| {
            let select = ui
                .add_sized(
                    [78., 32.],
                    egui::Button::selectable(
                        self.pick_end == end,
                        if end { "Until" } else { "From" },
                    ),
                )
                .clicked();
            let edit = ui.add(
                TextEdit::singleline(text)
                    .desired_width(135.)
                    .hint_text("YYYY-MM-DD")
                    .char_limit(16),
            );
            let today = ui.button("Today").clicked();
            if today {
                *text = Local::now().date_naive().to_string();
            }
            let active = select || edit.gained_focus() || edit.changed() || today;
            if active {
                self.pick_end = end;
            }
            if let Ok(day) = text.parse::<NaiveDate>() {
                if active {
                    self.month = day.with_day(1).unwrap();
                }
                ui.weak(day.format("%a · week %V").to_string());
            }
        });
    }
    fn month_picker(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if ui.button("Previous").clicked()
                && let Some(day) = self.month.checked_sub_months(chrono::Months::new(1))
            {
                self.month = day;
            }
            ui.heading(self.month.format("%B %Y").to_string());
            if ui.button("Next").clicked()
                && let Some(day) = self.month.checked_add_months(chrono::Months::new(1))
            {
                self.month = day;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.weak(if self.pick_end {
                    "Pick end"
                } else {
                    "Pick start"
                });
            });
        });
    }
    fn calendar(&mut self, ui: &mut Ui) {
        self.month_picker(ui);
        let range = self
            .start
            .parse::<NaiveDate>()
            .ok()
            .zip(self.end.parse::<NaiveDate>().ok());
        let first = self.month.weekday().num_days_from_monday() as i64;
        let today = Local::now().date_naive();
        let h = ((ui.clip_rect().height() - 211.) / 6.).clamp(32., 70.);
        ui.spacing_mut().item_spacing = vec2(3., 3.);
        let w = (ui.available_width() - 18.) / 7.;
        ui.horizontal(|ui| {
            for label in ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"] {
                ui.add_sized([w, 20.], Label::new(RichText::new(label).weak()));
            }
        });
        for week in 0..6 {
            ui.horizontal(|ui| {
                for i in 0..7 {
                    let Some(date) = self
                        .month
                        .checked_add_signed(TimeDelta::days(week * 7 + i - first))
                    else {
                        ui.allocate_space(vec2(w, h));
                        continue;
                    };
                    let endpoint = range.is_some_and(|(a, b)| date == a || date == b);
                    let inside = range.is_some_and(|(a, b)| (a.min(b)..=a.max(b)).contains(&date));
                    let mut label = RichText::new(date.day().to_string());
                    if date.month() != self.month.month() && !endpoint {
                        label = label.weak();
                    }
                    let mut button =
                        egui::Button::selectable(endpoint, label).frame_when_inactive(endpoint);
                    if inside && !endpoint {
                        button = button.fill(ui.visuals().selection.bg_fill.gamma_multiply(0.24));
                    }
                    if date == today {
                        button = button.stroke((1.5, ui.visuals().hyperlink_color));
                    }
                    if ui
                        .add_sized([w, h], button)
                        .on_hover_text(date.format("%A, %B %e").to_string())
                        .clicked()
                    {
                        if self.pick_end {
                            self.end = date.to_string();
                        } else {
                            self.start = date.to_string();
                        }
                        self.pick_end = !self.pick_end;
                    }
                }
            });
        }
    }
    fn offset(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("From start");
            ui.add(
                DragValue::new(&mut self.offset)
                    .min_size(number_size(ui, "−8888888 days"))
                    .range(-1000000..=1000000)
                    .suffix(" days"),
            );
            ui.checkbox(&mut self.business, "Skip weekends");
            if ui.button("Reverse").clicked() {
                self.offset = -self.offset;
            }
        });
        if let Some(day) = self
            .start
            .parse()
            .ok()
            .and_then(|a| shift(a, self.offset, self.business))
        {
            ui.horizontal_wrapped(|ui| {
                ui.heading(day.format("%a, %d %b %Y").to_string());
                view::copy(ui, "Copy date", &day.to_string());
                if view::primary(ui, "Set end", true) {
                    self.end = day.to_string();
                    self.month = day.with_day(1).unwrap();
                }
            });
        } else {
            ui.weak("Check the start date or offset");
        }
    }
    fn duration(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Duration");
            ui.selectable_value(&mut self.subtract, false, "Add");
            ui.selectable_value(&mut self.subtract, true, "Subtract");
        });
        for (i, amount) in self.intervals.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.add_sized(
                    [33., 28.],
                    Label::new(if i == 0 {
                        " "
                    } else if self.subtract {
                        "−"
                    } else {
                        "+"
                    }),
                );
                duration_fields(ui, amount);
                ui.weak(format!("{amount} seconds"));
            });
        }
        let total = self.intervals[0]
            + if self.subtract {
                -self.intervals[1]
            } else {
                self.intervals[1]
            };
        ui.separator();
        ui.horizontal(|ui| {
            display(ui, &stamp(total), 28.);
            view::copy(ui, "Copy", &stamp(total));
            ui.weak(format!("{total} seconds"));
        });
        ui.weak(format!(
            "{:.6} hours   ·   {:.4} minutes",
            total as f64 / 3600.,
            total as f64 / 60.
        ));
    }
}
