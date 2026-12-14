mod frames;
mod timers;
use chrono::{Datelike, Local, NaiveDate, NaiveDateTime, TimeDelta, TimeZone, Utc};
use chrono_tz::Tz;
use egui::{DragValue, TextEdit, Ui};
pub(super) const TABS: &[&str] = &[
    "Date math",
    "World clocks",
    "Timers",
    "Task log",
    "Timecode",
];
#[derive(Default)]
pub(super) struct State {
    dates: Dates,
    clocks: Clocks,
    timers: timers::Timers,
    frames: frames::Frames,
}
impl State {
    pub(super) fn tick(&mut self, root: &mut Ui) {
        self.timers.tick(root);
    }
    pub(super) fn show(&mut self, ui: &mut Ui, i: usize) {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| match i {
                0 => self.dates.show(ui),
                1 => self.clocks.show(ui),
                2 => self.timers.show(ui),
                3 => self.timers.log(ui),
                _ => self.frames.show(ui),
            });
    }
}
struct Dates {
    start: String,
    end: String,
    offset: i32,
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
            business: false,
            intervals: [3600, 900],
            subtract: false,
        }
    }
}
fn weekday(d: NaiveDate) -> bool {
    d.weekday().number_from_monday() <= 5
}
fn weekdays(a: NaiveDate, b: NaiveDate) -> i64 {
    if b < a {
        return -weekdays(b, a);
    }
    let n = (b - a).num_days();
    n / 7 * 5
        + (0..n % 7)
            .filter(|i| weekday(a + TimeDelta::days(*i)))
            .count() as i64
}
fn shift(mut d: NaiveDate, mut n: i32, business: bool) -> Option<NaiveDate> {
    if !business {
        return d.checked_add_signed(TimeDelta::days(n.into()));
    }
    while n != 0 {
        let step = n.signum();
        d = d.checked_add_signed(TimeDelta::days(step.into()))?;
        if weekday(d) {
            n -= step;
            let weeks = n / 5;
            d = d.checked_add_signed(TimeDelta::days(i64::from(weeks) * 7))?;
            n %= 5;
        }
    }
    Some(d)
}
fn stamp(s: i64) -> String {
    let n = s.unsigned_abs();
    format!(
        "{}{:02}:{:02}:{:02}",
        if s < 0 { "−" } else { "" },
        n / 3600,
        n / 60 % 60,
        n % 60
    )
}
fn output(ui: &mut Ui, s: String) {
    ui.horizontal_wrapped(|ui| {
        ui.heading(&s);
        if ui.small_button("Copy").clicked() {
            ui.ctx().copy_text(s)
        }
    });
}
impl Dates {
    fn show(&mut self, ui: &mut Ui) {
        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            ui.heading("Days between dates");
            for (label, value) in [("From", &mut self.start), ("Until", &mut self.end)] {
                ui.horizontal(|ui| {
                    ui.label(label);
                    ui.add(
                        TextEdit::singleline(value)
                            .desired_width(135.)
                            .hint_text("YYYY-MM-DD"),
                    );
                    if ui.button("Today").clicked() {
                        *value = Local::now().date_naive().to_string();
                    }
                    if let Ok(day) = value.parse::<NaiveDate>() {
                        ui.weak(day.format("%a · week %V").to_string());
                    }
                });
            }
            if let (Ok(a), Ok(b)) = (
                self.start.parse::<NaiveDate>(),
                self.end.parse::<NaiveDate>(),
            ) {
                let n = (b - a).num_days();
                output(ui, format!("{n} days · {} weekdays", weekdays(a, b)));
                ui.weak("Includes the earlier date. Excludes weekends from weekdays.");
            } else {
                ui.label("Use dates like 2026-10-31.");
            }
            let ui = &mut cols[1];
            ui.heading("Offset from start");
            ui.horizontal(|ui| {
                ui.add(
                    DragValue::new(&mut self.offset)
                        .range(-1000000..=1000000)
                        .suffix(" days"),
                );
                ui.checkbox(&mut self.business, "Skip weekends");
            });
            if let Some(day) = self
                .start
                .parse()
                .ok()
                .and_then(|a| shift(a, self.offset, self.business))
            {
                output(ui, day.format("%A, %d %B %Y").to_string());
                if ui.button("Use as end date").clicked() {
                    self.end = day.to_string();
                }
            } else {
                ui.label("Date outside the calendar.");
            }
        });
        ui.separator();
        ui.heading("Duration arithmetic");
        for i in 0..2 {
            ui.horizontal_wrapped(|ui| {
                if i == 1 {
                    ui.selectable_value(&mut self.subtract, false, "+");
                    ui.selectable_value(&mut self.subtract, true, "−");
                } else {
                    ui.add_space(75.);
                }
                let v = &mut self.intervals[i];
                let mut fields = [*v / 3600, *v / 60 % 60, *v % 60];
                for (n, (x, label)) in fields.iter_mut().zip([" h", " min", " s"]).enumerate() {
                    ui.add(
                        DragValue::new(x)
                            .range(0..=if n == 0 { 1000000 } else { 59 })
                            .suffix(label),
                    );
                }
                *v = fields[0] * 3600 + fields[1] * 60 + fields[2];
                ui.weak(format!("{v} seconds"));
            });
        }
        let total = self.intervals[0]
            + if self.subtract {
                -self.intervals[1]
            } else {
                self.intervals[1]
            };
        output(ui, stamp(total));
        ui.label(format!(
            "{:.6} hours   ·   {:.4} minutes   ·   {total} seconds",
            total as f64 / 3600.,
            total as f64 / 60.
        ));
    }
}
struct Clocks {
    zones: Vec<Tz>,
    search: String,
    meeting: String,
    base: Tz,
    later: bool,
}
impl Default for Clocks {
    fn default() -> Self {
        use chrono_tz::{America, Asia, Europe, UTC};
        Self {
            zones: vec![UTC, America::Chicago, Europe::London, Asia::Tokyo],
            search: String::new(),
            meeting: String::new(),
            base: UTC,
            later: false,
        }
    }
}
impl Clocks {
    fn controls(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.heading("Meeting planner");
            if ui.button("Now").clicked() {
                self.meeting.clear();
            }
            if ui.button("Plan").clicked() {
                let local = Utc::now().with_timezone(&self.base);
                self.meeting = local.format("%Y-%m-%d %H:%M").to_string();
                self.later = self
                    .base
                    .from_local_datetime(&local.naive_local())
                    .earliest()
                    != Some(local);
            }
            ui.add(
                TextEdit::singleline(&mut self.meeting)
                    .desired_width(190.)
                    .hint_text("YYYY-MM-DD HH:MM"),
            );
            ui.label(self.base.to_string());
        });
        ui.horizontal_wrapped(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.search)
                    .hint_text("Add city or time zone")
                    .desired_width(210.),
            );
            if !self.search.is_empty() {
                let q = self.search.to_lowercase().replace(' ', "_");
                for tz in chrono_tz::TZ_VARIANTS
                    .into_iter()
                    .filter(|z| z.name().to_lowercase().contains(&q))
                    .take(5)
                {
                    if ui.button(tz.name()).clicked() {
                        if !self.zones.contains(&tz) {
                            self.zones.push(tz);
                        }
                        self.search.clear();
                    }
                }
            }
        });
    }
    fn instant(&mut self, ui: &mut Ui) -> Option<chrono::DateTime<Utc>> {
        Some(if self.meeting.is_empty() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs(1));
            Utc::now()
        } else {
            let Ok(t) = NaiveDateTime::parse_from_str(&self.meeting, "%Y-%m-%d %H:%M") else {
                ui.label("Enter a date and 24-hour time.");
                return None;
            };
            match self.base.from_local_datetime(&t) {
                chrono::LocalResult::None => {
                    ui.label("This local time is skipped by a clock change.");
                    return None;
                }
                chrono::LocalResult::Ambiguous(a, b) => {
                    ui.checkbox(&mut self.later, "Repeated hour · use the later occurrence");
                    if self.later { b } else { a }
                }
                chrono::LocalResult::Single(t) => t,
            }
            .with_timezone(&Utc)
        })
    }
    fn show(&mut self, ui: &mut Ui) {
        self.controls(ui);
        let Some(when) = self.instant(ui) else {
            return;
        };
        ui.separator();
        ui.label(format!(
            "System local time   {}",
            when.with_timezone(&Local).format("%a %b %d   %T   %:z")
        ));
        let mut drop_zone = None;
        for &zone in &self.zones {
            let time = when.with_timezone(&zone);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .selectable_label(zone == self.base, zone.name())
                    .on_hover_text("Enter meeting times in this zone")
                    .clicked()
                {
                    self.base = zone;
                    if !self.meeting.is_empty() {
                        self.meeting = time.format("%Y-%m-%d %H:%M").to_string();
                        self.later =
                            zone.from_local_datetime(&time.naive_local()).earliest() != Some(time);
                    }
                }
                ui.heading(time.format("%T").to_string());
                ui.label(time.format("%a %d %b   %Z   %:z").to_string());
                if ui.small_button("Copy").clicked() {
                    ui.ctx().copy_text(time.to_rfc3339());
                }
                if zone != self.base && ui.small_button("Remove").clicked() {
                    drop_zone = Some(zone);
                }
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.;
                let width = ui.available_width() / 24. - 2.;
                for i in -6..18 {
                    let t = (when + TimeDelta::hours(i)).with_timezone(&zone);
                    use chrono::Timelike;
                    let fill = if i == 0 {
                        ui.visuals().selection.bg_fill
                    } else if (9..17).contains(&t.hour()) && weekday(t.date_naive()) {
                        ui.visuals().widgets.hovered.bg_fill
                    } else {
                        ui.visuals().faint_bg_color
                    };
                    if ui
                        .add_sized(
                            [width, 24.],
                            egui::Button::new(t.format("%H").to_string()).fill(fill),
                        )
                        .on_hover_text(t.format("%a %H:%M").to_string())
                        .clicked()
                    {
                        let base = t.with_timezone(&self.base);
                        self.meeting = base.format("%Y-%m-%d %H:%M").to_string();
                        self.later = self
                            .base
                            .from_local_datetime(&base.naive_local())
                            .earliest()
                            != Some(base);
                    }
                }
            });
        }
        self.zones.retain(|z| Some(*z) != drop_zone);
        ui.weak("Click an hour to move the meeting. Shading marks weekdays from 09:00 to 17:00.");
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn weekend_and_leap() {
        let d = NaiveDate::from_ymd_opt(2024, 3, 1).unwrap();
        assert_eq!(shift(d, -1, true).unwrap().day(), 29);
        assert_eq!(shift(d, 1, true).unwrap().day(), 4);
        assert_eq!(weekdays(d, d + TimeDelta::days(10)), 6);
        assert_eq!(shift(d, 6, true).unwrap().day(), 11);
    }
}
