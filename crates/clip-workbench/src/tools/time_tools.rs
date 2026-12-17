mod calendar;
mod frames;
mod world;
use super::view;
use calendar::Dates;
use egui::{Label, RichText, vec2};
use world::Clocks;
mod log;
mod timers;
use chrono::{Datelike, Local, NaiveDate, NaiveDateTime, TimeDelta, TimeZone, Utc};
use chrono_tz::Tz;
use egui::{DragValue, TextEdit, Ui};
pub(crate) use timers::run_countdown_worker;
pub(super) const TIMERS: usize = 2;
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
    tasks: log::TaskLog,
    frames: frames::Frames,
}
impl State {
    pub(super) fn saving(&mut self, ctx: &egui::Context) -> bool {
        self.timers.saving(ctx)
    }
    pub(super) fn tick(&mut self, root: &mut Ui) {
        self.timers.tick(root);
    }
    pub(super) fn show(&mut self, ui: &mut Ui, i: usize) {
        egui::ScrollArea::vertical()
            .id_salt(("time_tools", i))
            .auto_shrink([false, false])
            .show(ui, |ui| match i {
                0 => self.dates.show(ui),
                1 => self.clocks.show(ui),
                TIMERS => self.timers.show(ui),
                3 => self.tasks.show(ui),
                _ => self.frames.show(ui),
            });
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
fn display(ui: &mut Ui, text: &str, size: f32) {
    ui.label(
        RichText::new(text)
            .monospace()
            .size(size)
            .color(ui.visuals().hyperlink_color),
    );
}
fn duration_fields(ui: &mut Ui, n: &mut i64) {
    let mut fields = [*n / 3600, *n / 60 % 60, *n % 60];
    for (i, (field, label)) in fields.iter_mut().zip([" h", " min", " s"]).enumerate() {
        ui.add(
            DragValue::new(field)
                .min_size(view::number_size(ui, ["8888888 h", "88 min", "88 s"][i]))
                .range(0..=if i == 0 { 1_000_000 } else { 59 })
                .suffix(label),
        );
    }
    *n = fields[0] * 3600 + fields[1] * 60 + fields[2];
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
