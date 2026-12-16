//! Time and ID inspectors. Numeric epochs retain their source precision.
use super::*;
use crate::tools::view::number_size;
use chrono::{DateTime, Datelike, Local, Utc};
use egui::{RichText, vec2};
use std::time::Duration;
use uuid::Uuid;

#[derive(Clone, Copy, Default, PartialEq)]
enum Pace {
    Second,
    #[default]
    Tenth,
    Display,
}

#[derive(Default)]
pub(super) struct Timestamp {
    text: String,
    unit: usize,
    pace: Pace,
    sample: Option<DateTime<Utc>>,
}
const UNITS: &[&str] = &[
    "Auto",
    "Seconds",
    "Milliseconds",
    "Microseconds",
    "Nanoseconds",
];
fn epoch(text: &str, unit: usize) -> Option<(DateTime<Utc>, usize)> {
    let n = text.parse::<i128>().ok()?;
    let digits = text
        .trim_start_matches(['-', '+'])
        .trim_start_matches('0')
        .len();
    let unit = if unit == 0 {
        match digits {
            0..=10 => 1,
            11..=13 => 2,
            14..=16 => 3,
            _ => 4,
        }
    } else {
        unit
    };
    let scale = [0, 1, 1000, 1_000_000, 1_000_000_000][unit];
    let sec = n.div_euclid(scale).try_into().ok()?;
    let nanos = (n.rem_euclid(scale) * (1_000_000_000 / scale)) as u32;
    Some((DateTime::from_timestamp(sec, nanos)?, unit))
}
fn parse_time(text: &str, unit: usize) -> Option<(DateTime<Utc>, usize)> {
    if text
        .trim_start_matches(['-', '+'])
        .chars()
        .all(|c| c.is_ascii_digit())
    {
        return epoch(text, unit);
    }
    if let Ok(d) = DateTime::parse_from_rfc3339(text) {
        return Some((d.to_utc(), 0));
    }
    let v = crate::detect_timestamp(text)?;
    DateTime::parse_from_rfc3339(&v.utc_iso)
        .ok()
        .map(|d| (d.to_utc(), 0))
}

// Use elapsed days and hours here. Calendar months would depend on the
// reference zone, and a signed clock alone doesn't say which way to count.
fn elapsed_label(seconds: i64) -> String {
    let n = seconds.unsigned_abs();
    let span = match n {
        0 => return "Just now".into(),
        1 => "1 second".into(),
        2..60 => format!("{n} seconds"),
        60..3600 => format!("{} min {} s", n / 60, n % 60),
        3600..86400 => format!("{} h {} min", n / 3600, n / 60 % 60),
        _ => {
            let days = n / 86400;
            let unit = if days == 1 { "day" } else { "days" };
            format!("{days} {unit} {} h", n / 3600 % 24)
        }
    };
    if seconds < 0 {
        format!("{span} ago")
    } else {
        format!("In {span}")
    }
}

impl Timestamp {
    // Incidental repaints (e.g. a moving pointer) must not advance the digits.
    // Align deadlines to wall time, but keep the actual sample at full precision.
    fn live_sample(&mut self, now: DateTime<Utc>) -> (DateTime<Utc>, Duration) {
        let period = match self.pace {
            Pace::Second => 1_000_000_000,
            Pace::Tenth => 100_000_000,
            Pace::Display => {
                self.sample = Some(now);
                return (now, Duration::ZERO);
            }
        };
        let elapsed = now.timestamp_subsec_nanos() % period;
        let start = now - Duration::from_nanos(elapsed.into());
        let sample = self.sample.get_or_insert(now);
        if *sample < start || *sample > now {
            *sample = now;
        }
        (*sample, Duration::from_nanos((period - elapsed).into()))
    }

    pub(super) fn show(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.text)
                    .desired_width((ui.available_width() - 200.).max(135.))
                    .hint_text("Unix timestamp, ISO 8601 or local date")
                    .char_limit(100),
            );
            if primary(ui, "Now", true) {
                self.text = self
                    .sample
                    .unwrap_or_else(Utc::now)
                    .to_rfc3339_opts(chrono::SecondsFormat::Nanos, true);
                self.unit = 0;
            }
            if ui.button("Clear").clicked() {
                self.text.clear();
                self.unit = 0;
            }
        });
        let live = self.text.trim().is_empty();
        ui.horizontal_wrapped(|ui| {
            ui.weak("Epoch units");
            controls(ui, &mut self.unit, UNITS);
            if live {
                ui.separator();
                ui.weak("Live");
                ui.selectable_value(&mut self.pace, Pace::Second, "1 Hz");
                ui.selectable_value(&mut self.pace, Pace::Tenth, "10 Hz");
                ui.selectable_value(&mut self.pace, Pace::Display, "VSync")
                    .on_hover_text("Update on each frame presented by the display.");
            }
        });
        ui.separator();
        let parsed = if live {
            let (now, delay) = self.live_sample(Utc::now());
            ui.ctx().request_repaint_after(delay);
            Some((now, 0))
        } else {
            self.sample = None;
            parse_time(self.text.trim(), self.unit)
        };
        let Some((time, unit)) = parsed else {
            ui.colored_label(
                ui.visuals().error_fg_color,
                "Couldn’t read this timestamp. Check its units or use a date with a time zone.",
            );
            ui.horizontal_wrapped(|ui| {
                for s in ["2025-05-04T18:32:00Z", "1735689600000", "0"] {
                    if ui.button(s).clicked() {
                        self.text = s.into();
                        self.unit = 0;
                    }
                }
            });
            return;
        };
        let local = time.with_timezone(&Local);
        ui.columns(2, |cols| {
            panel(&mut cols[0], |ui| {
                ui.weak(if live {
                    "Current local time"
                } else {
                    "Local time"
                });
                ui.label(
                    RichText::new(local.format("%H:%M:%S   %:z").to_string())
                        .size(29.)
                        .color(ui.visuals().hyperlink_color),
                );
                ui.heading(local.format("%A, %B %e, %Y").to_string());
                ui.weak(format!(
                    "Day {} of {}   ·   ISO week {}",
                    local.ordinal(),
                    local.year(),
                    local.iso_week().week()
                ));
            });
            panel(&mut cols[1], |ui| {
                ui.weak("Coordinated Universal Time");
                ui.label(RichText::new(time.format("%H:%M:%S   UTC").to_string()).size(29.));
                ui.heading(time.format("%A, %B %e, %Y").to_string());
                if live {
                    ui.weak("Use Now to freeze this instant");
                } else {
                    let offset = (time - Utc::now()).num_seconds();
                    let hovered = ui
                        .weak(elapsed_label(offset))
                        .on_hover_text(format!("UTC difference {offset:+} s"))
                        .hovered();
                    let quantum = match offset.unsigned_abs() {
                        _ if hovered => 1,
                        0..3600 => 1,
                        3600..86400 => 60,
                        _ => 3600,
                    };
                    let remainder = offset.unsigned_abs() % quantum;
                    let delay = if offset > 0 {
                        remainder + 1
                    } else {
                        quantum - remainder
                    };
                    ui.ctx().request_repaint_after(Duration::from_secs(delay));
                }
            });
        });
        ui.add_space(8.);
        ScrollArea::vertical().show(ui, |ui| {
            ui.columns(2, |cols| {
                let [l, r] = cols else {
                    return;
                };
                l.strong("Date formats");
                r.strong(if unit == 0 {
                    "Unix time".into()
                } else {
                    format!("Unix time · input in {}", UNITS[unit].to_lowercase())
                });
                let precision = if live {
                    chrono::SecondsFormat::Nanos
                } else {
                    chrono::SecondsFormat::AutoSi
                };
                field(l, "ISO UTC", time.to_rfc3339_opts(precision, true));
                field(l, "ISO local", local.to_rfc3339_opts(precision, false));
                field(l, "HTTP date", time.format("%a, %d %b %Y %H:%M:%S GMT"));
                field(l, "Calendar day", local.format("%F"));
                let ns = i128::from(time.timestamp()) * 1_000_000_000
                    + i128::from(time.timestamp_subsec_nanos());
                for (&label, scale) in UNITS[1..].iter().zip([1_000_000_000, 1_000_000, 1000, 1]) {
                    field(r, label, ns.div_euclid(scale));
                }
            });
        });
    }
}

pub(super) struct Ids {
    inspect: String,
    kind: usize,
    count: usize,
    ids: Vec<Uuid>,
    recent: Vec<Uuid>,
}
impl Default for Ids {
    fn default() -> Self {
        Self {
            inspect: String::new(),
            kind: 0,
            count: 1,
            ids: vec![],
            recent: vec![],
        }
    }
}
impl Ids {
    fn generate(&mut self) {
        let make = if self.kind == 0 {
            Uuid::new_v4
        } else {
            Uuid::now_v7
        };
        self.ids = (0..self.count).map(|_| make()).collect();
        self.inspect.clear();
        self.recent.insert(0, self.ids[0]);
        self.recent.truncate(16);
    }
    pub(super) fn show(&mut self, ui: &mut Ui) {
        if self.ids.is_empty() {
            self.generate();
        }
        ui.horizontal_wrapped(|ui| {
            controls(ui, &mut self.kind, &["Random v4", "Time-ordered v7"]);
            ui.label("Count");
            ui.add(
                egui::DragValue::new(&mut self.count)
                    .min_size(number_size(ui, "8888"))
                    .range(1..=1000),
            );
            if primary(ui, "Generate", true) {
                self.generate();
            }
            if self.ids.len() > 1 {
                view::copy_action(ui, &format!("Copy {} IDs", self.ids.len()), true, || {
                    self.ids
                        .iter()
                        .map(Uuid::to_string)
                        .collect::<Vec<_>>()
                        .join("\n")
                });
            }
        });
        ui.separator();
        ui.horizontal(|ui| {
            ui.strong("Inspect");
            ui.add(
                TextEdit::singleline(&mut self.inspect)
                    .font(egui::TextStyle::Monospace)
                    .desired_width((ui.available_width() - 133.).max(80.))
                    .hint_text("Paste a UUID or choose one below")
                    .char_limit(80),
            );
            if ui
                .add_enabled(!self.inspect.is_empty(), egui::Button::new("Clear"))
                .clicked()
            {
                self.inspect.clear();
            }
        });
        let current = if self.inspect.trim().is_empty() {
            Some(self.ids[0])
        } else {
            Uuid::parse_str(self.inspect.trim()).ok()
        };
        ui.columns(2, |cols| {
            let [l, r] = cols else {
                return;
            };
            panel(l, |ui| {
                let Some(id) = current else {
                    ui.colored_label(
                        ui.visuals().error_fg_color,
                        "Enter 32 hexadecimal digits, with or without hyphens.",
                    );
                    return;
                };
                ui.horizontal_wrapped(|ui| {
                    ui.heading(if id.is_nil() {
                        "Nil UUID".into()
                    } else {
                        format!("Version {}", id.get_version_num())
                    });
                    ui.weak(format!("{} variant", id.get_variant()));
                });
                let canonical = id.to_string();
                ui.add_space(5.);
                ui.label(
                    RichText::new(&canonical)
                        .monospace()
                        .size(19.)
                        .color(ui.visuals().hyperlink_color),
                );
                copy(ui, "Copy UUID", &canonical);
                ui.separator();
                field(ui, "Compact", id.simple());
                field(ui, "URN", id.urn());
                field(ui, "Uppercase", canonical.to_uppercase());
                if let Some(t) = id.get_timestamp() {
                    let (s, n) = t.to_unix();
                    if let Some(dt) = DateTime::from_timestamp(s as i64, n) {
                        field(ui, "Created UTC", dt.to_rfc3339());
                    }
                }
            });
            r.strong(if self.ids.len() > 1 {
                "Generated batch"
            } else {
                "Recent IDs"
            });
            let ids = if self.ids.len() > 1 {
                &self.ids
            } else {
                &self.recent
            };
            ScrollArea::vertical().show_rows(r, 34., ids.len(), |ui, range| {
                for i in range {
                    let id = ids[i];
                    let s = id.to_string();
                    ui.horizontal(|ui| {
                        if ui
                            .add_sized(
                                vec2((ui.available_width() - 90.).max(0.), 32.),
                                egui::Button::selectable(
                                    current == Some(id),
                                    RichText::new(&s).monospace(),
                                )
                                .truncate(),
                            )
                            .clicked()
                        {
                            self.inspect = s.clone();
                        }
                        copy(ui, "Copy", &s);
                    });
                }
            });
        });
    }
}
#[test]
fn signed_epoch_and_precise_input() {
    let (v, u) = epoch("-1", 2).unwrap();
    assert_eq!(u, 2);
    assert_eq!(v.timestamp_millis(), -1);
    let (v, u) = epoch("1700000000000123456", 0).unwrap();
    assert_eq!(u, 4);
    assert_eq!(v.timestamp_subsec_nanos(), 123456);
    assert_eq!(parse_time("0", 0).unwrap().0.timestamp(), 0);
    assert!(parse_time("99999999999999999999999999999999", 1).is_none());
}

#[test]
fn elapsed_time_explains_direction_and_units() {
    assert_eq!(elapsed_label(0), "Just now");
    assert_eq!(elapsed_label(-1), "1 second ago");
    assert_eq!(elapsed_label(61), "In 1 min 1 s");
    assert_eq!(elapsed_label(-87_300), "1 day 0 h ago");
    assert_eq!(elapsed_label(185_400), "In 2 days 3 h");
}

#[test]
fn incidental_repaints_share_an_exact_timestamp_until_the_next_tick() {
    let at = |nanos| DateTime::from_timestamp(1_800_000_000, nanos).unwrap();
    let mut clock = Timestamp::default();
    let first = at(123_456_789);
    assert_eq!(clock.live_sample(first).0, first);
    assert_eq!(
        clock.live_sample(at(199_999_999)),
        (first, Duration::from_nanos(1)),
    );
    assert_eq!(
        clock.live_sample(at(200_000_000)),
        (at(200_000_000), Duration::from_millis(100))
    );
    // Skipped frames and a clock adjustment should both resynchronize immediately.
    assert_eq!(clock.live_sample(at(816_000_000)).0, at(816_000_000));
    assert_eq!(clock.live_sample(at(811_000_000)).0, at(811_000_000));
    clock.pace = Pace::Second;
    assert_eq!(clock.live_sample(at(955_000_000)).0, at(811_000_000));
    let next = at(0) + Duration::from_secs(1);
    assert_eq!(clock.live_sample(next), (next, Duration::from_secs(1)));
    clock.pace = Pace::Display;
    let frame = next + Duration::from_micros(8101);
    assert_eq!(clock.live_sample(frame), (frame, Duration::ZERO));
}
