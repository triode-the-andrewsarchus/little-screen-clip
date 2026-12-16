use super::*;
use crate::tools::view::number_size;
use chrono::Months;
use egui::{Align2, FontId, Pos2, Rect, Sense, StrokeKind};
pub(super) struct Dates {
    start: String,
    end: String,
    offset: i32,
    pick_end: bool,
    month: NaiveDate,
    anchor: Option<NaiveDate>,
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
            anchor: None,
            business: false,
            intervals: [3600, 900],
            subtract: false,
        }
    }
}
impl Dates {
    pub(super) fn show(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            self.endpoint(ui, false);
            ui.separator();
            self.endpoint(ui, true);
            ui.separator();
            if ui.button("Previous").clicked()
                && let Some(day) = self.month.checked_sub_months(Months::new(1))
            {
                self.month = day;
            }
            if ui.button("Next").clicked()
                && let Some(day) = self.month.checked_add_months(Months::new(1))
            {
                self.month = day;
            }
        });
        ui.add_space(3.);
        self.calendar(ui);
        ui.add_space(4.);
        let columns = if ui.available_width() < 920. { 1 } else { 2 };
        ui.columns(columns, |cols| {
            let l = &mut cols[0];
            view::panel(l, |ui| {
                match (
                    self.start.parse::<NaiveDate>(),
                    self.end.parse::<NaiveDate>(),
                ) {
                    (Ok(a), Ok(b)) => {
                        let n = (b - a).num_days();
                        ui.horizontal_wrapped(|ui| {
                            display(ui, &format!("{n} days"), 32.);
                            ui.label(format!("{} weekdays", weekdays(a, b)));

                            view::copy(
                                ui,
                                "Copy",
                                &format!("{n} days · {} weekdays", weekdays(a, b)),
                            );
                            if ui.button("Swap").clicked() {
                                std::mem::swap(&mut self.start, &mut self.end);
                            }
                        });
                        ui.weak("Counts the earlier date and excludes the later date.");
                    }
                    _ => {
                        ui.colored_label(ui.visuals().warn_fg_color, "Enter dates as YYYY-MM-DD");
                    }
                }
            });
            l.add_space(7.);
            view::panel(l, |ui| self.offset(ui));
            view::panel(&mut cols[columns - 1], |ui| self.duration(ui));
        });
    }
    fn endpoint(&mut self, ui: &mut Ui, end: bool) {
        let text = if end { &mut self.end } else { &mut self.start };
        ui.horizontal_wrapped(|ui| {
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
    fn calendar(&mut self, ui: &mut Ui) {
        let height = (ui.clip_rect().height() - 312.).clamp(214., 452.);
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
        let months = months(self.month, rect);
        let hit = |p: Pos2| months.iter().find_map(|m| m.date_at(p));
        let hovered = response.hover_pos().and_then(hit);
        if response.drag_started() {
            self.anchor = ui.input(|i| i.pointer.press_origin()).and_then(hit);
        }
        if let Some(day) = response.interact_pointer_pos().and_then(hit) {
            if let Some(anchor) = self.anchor {
                self.select_range(anchor, day);
            } else if response.clicked() {
                let target = if self.pick_end {
                    &mut self.end
                } else {
                    &mut self.start
                };
                *target = day.to_string();
                self.pick_end = !self.pick_end;
            }
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.anchor = None;
        }
        if let Some(day) = hovered {
            response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(format!(
                    "{} · week {}
Drag to select a range",
                    day.format("%A, %d %B"),
                    day.iso_week().week()
                ));
        }
        let range = self
            .start
            .parse::<NaiveDate>()
            .ok()
            .zip(self.end.parse::<NaiveDate>().ok());
        for m in months {
            m.paint(ui, range, hovered, self.month);
        }
    }
    fn select_range(&mut self, anchor: NaiveDate, day: NaiveDate) {
        self.start = anchor.min(day).to_string();
        self.end = anchor.max(day).to_string();
        self.pick_end = false;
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
            ui.horizontal_wrapped(|ui| {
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
        ui.horizontal_wrapped(|ui| {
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

const HEADER: f32 = 60.;
struct Month {
    first: NaiveDate,
    rect: Rect,
}

fn months(center: NaiveDate, rect: Rect) -> Vec<Month> {
    let width = (rect.width() - 16.) / 3.;
    [
        center.checked_sub_months(Months::new(1)),
        Some(center),
        center.checked_add_months(Months::new(1)),
    ]
    .into_iter()
    .enumerate()
    .filter_map(|(i, day)| {
        Some(Month {
            first: day?,
            rect: Rect::from_min_size(
                rect.min + vec2((width + 8.) * i as f32, 0.),
                vec2(width, rect.height()),
            ),
        })
    })
    .collect()
}
impl Month {
    fn size(&self) -> egui::Vec2 {
        vec2(self.rect.width() / 7., (self.rect.height() - HEADER) / 6.)
    }
    fn cell(&self, day: NaiveDate) -> Rect {
        let n = self.first.weekday().num_days_from_monday() + day.day0();
        let size = self.size();
        Rect::from_min_size(
            self.rect.min + vec2((n % 7) as f32 * size.x, HEADER + (n / 7) as f32 * size.y),
            size,
        )
    }
    fn date_at(&self, pos: Pos2) -> Option<NaiveDate> {
        if !self.rect.contains(pos) || pos.y < self.rect.top() + HEADER {
            return None;
        }
        let delta = pos - self.rect.min - vec2(0., HEADER);
        let row = (delta.y / self.size().y).floor() as u32;
        let col = (delta.x / self.size().x).floor() as u32;
        if row >= 6 || col >= 7 {
            return None;
        }
        let day = (7 * row + col + 1).checked_sub(self.first.weekday().num_days_from_monday())?;
        self.first.with_day(day)
    }
    fn paint(
        &self,
        ui: &Ui,
        range: Option<(NaiveDate, NaiveDate)>,
        hover: Option<NaiveDate>,
        focus: NaiveDate,
    ) {
        let p = ui.painter_at(self.rect);
        let visuals = ui.visuals();
        let ink = visuals.text_color();
        let accent = visuals.hyperlink_color;
        let muted = visuals.weak_text_color();
        p.rect_filled(self.rect, 6., view::plot_bg(ui));
        p.text(
            self.rect.center_top() + vec2(0., 17.),
            Align2::CENTER_CENTER,
            self.first.format("%B %Y"),
            FontId::proportional(19.),
            if self.first == focus { accent } else { ink },
        );
        let days = if self.size().x < 36. {
            ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"]
        } else {
            ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
        };
        for (i, d) in days.into_iter().enumerate() {
            let x = self.rect.left() + self.size().x * (i as f32 + 0.5);
            p.text(
                egui::pos2(x, self.rect.top() + 45.),
                Align2::CENTER_CENTER,
                d,
                FontId::proportional(14.),
                muted,
            );
        }
        let today = Local::now().date_naive();
        for date in (1..=31).filter_map(|d| self.first.with_day(d)) {
            let cell = self.cell(date);
            let endpoint = range.is_some_and(|(a, b)| date == a || date == b);
            let inside = range.is_some_and(|(a, b)| (a.min(b)..=a.max(b)).contains(&date));
            let text = if endpoint {
                visuals.selection.stroke.color
            } else if weekday(date) {
                ink
            } else {
                muted
            };
            if inside {
                p.rect_filled(
                    cell.shrink2(vec2(0., 1.)),
                    0.,
                    visuals.selection.bg_fill.gamma_multiply(0.22),
                );
            }
            if endpoint {
                p.rect_filled(cell.shrink(1.), 5., visuals.selection.bg_fill);
            }
            if date == today || hover == Some(date) {
                p.rect_stroke(
                    cell.shrink(1.),
                    5.,
                    (1.5, if hover == Some(date) { ink } else { accent }),
                    StrokeKind::Inside,
                );
            }
            p.text(
                cell.center(),
                Align2::CENTER_CENTER,
                date.day(),
                FontId::monospace(16.),
                text,
            );
        }
    }
}
#[test]
fn calendar_wraps_year_and_rejects_days_outside_month() {
    let center = NaiveDate::from_ymd_opt(2025, 1, 1).unwrap();
    let m = months(center, Rect::from_min_size(Pos2::ZERO, vec2(1160., 246.)));
    assert_eq!(m[0].first.to_string(), "2024-12-01");
    assert_eq!(m[2].first.to_string(), "2025-02-01");
    for month in &m {
        for d in (1..=31).filter_map(|n| month.first.with_day(n)) {
            assert_eq!(month.date_at(month.cell(d).center()), Some(d));
        }
        assert_eq!(month.date_at(month.rect.min + vec2(4., HEADER + 2.)), None);
    }
    let mut dates = Dates::default();
    dates.select_range(m[2].first, m[0].first);
    assert_eq!(
        (dates.start.as_str(), dates.end.as_str()),
        ("2024-12-01", "2025-02-01")
    );
}

#[test]
fn pointer_drag_crosses_the_new_year_and_commits_both_endpoints() {
    use egui_kittest::Harness;
    let dates = Dates {
        month: NaiveDate::from_ymd_opt(2025, 1, 1).unwrap(),
        ..Dates::default()
    };
    let mut h = Harness::builder()
        .with_size([1160., 550.])
        .build_ui_state(|ui, dates| dates.calendar(ui), dates);
    // Dec 2024, third row, and Feb 2025, third row. Stay well inside
    // each day regardless of the test harness's surrounding panel margin.
    let a = egui::pos2(85., 160.);
    let b = egui::pos2(966., 160.);
    h.hover_at(a);
    h.step();
    h.drag_at(a);
    h.step();
    h.hover_at(b);
    h.step();
    h.drop_at(b);
    h.step();
    assert!(
        h.state().start.starts_with("2024-12-"),
        "{}",
        h.state().start
    );
    assert!(h.state().end.starts_with("2025-02-"), "{}", h.state().end);
    assert!(!h.state().pick_end);
}
