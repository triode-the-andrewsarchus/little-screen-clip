//! The semantic parser resolves all dates. These conversions are just for
//! displaying the result and writing tokens in the document's own format.
use super::*;
use chrono::{TimeDelta, Timelike};
use std::collections::HashSet;

pub(super) const SECOND: i64 = 1000;
pub(super) const MINUTE: i64 = 60 * SECOND;
pub(super) const HOUR: i64 = 60 * MINUTE;
pub(super) const DAY: i64 = 24 * HOUR;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Window {
    pub start: Stamp,
    pub finish: Stamp,
    pub visible_end: Stamp,
}

impl Window {
    /// A nonzero milestone is drawn at the midpoint of the native interval.
    pub fn stamp(self, task: &GanttTask) -> Stamp {
        if task.milestone {
            self.start + (self.finish - self.start) / 2
        } else {
            self.start
        }
    }
    pub fn read(task: &GanttTask) -> Result<Self, String> {
        let stamp = |ms| {
            DateTime::from_timestamp_millis(ms)
                .map(|d| d.naive_utc())
                .ok_or_else(|| "Date outside the calendar.".to_string())
        };
        Ok(Self {
            start: stamp(task.start_ms)?,
            finish: stamp(task.end_ms)?,
            visible_end: stamp(task.render_end_ms.unwrap_or(task.end_ms))?,
        })
    }
}

pub(super) fn shift(d: Stamp, ms: i64) -> Option<Stamp> {
    let next = d.checked_add_signed(TimeDelta::try_milliseconds(ms)?)?;
    (1..=9999).contains(&next.year()).then_some(next)
}

pub(super) fn elapsed(from: Stamp, to: Stamp) -> i64 {
    (to - from).num_milliseconds()
}

pub(super) fn interval(ms: i64) -> String {
    let (size, unit) = [(DAY, "d"), (HOUR, "h"), (MINUTE, "m"), (SECOND, "s")]
        .into_iter()
        .find(|(size, _)| ms % size == 0)
        .unwrap_or((1, "ms"));
    format!("{}{unit}", ms / size)
}

pub(super) fn duration_parts(text: &str) -> Option<(&str, &str)> {
    let (n, unit) = text.split_at(text.find(|c: char| c.is_ascii_alphabetic())?);
    let value = n.parse::<f64>().ok()?;
    let bound = match unit {
        "y" => 100,
        "M" => 1200,
        "w" => 5214,
        "d" => 36500,
        "h" => 36500 * 24,
        "m" => 36500 * 1440,
        "s" => 36500 * 86400i64,
        "ms" => 36500 * DAY,
        _ => return None,
    };
    let valid = n.starts_with(|c: char| c.is_ascii_digit())
        && n.ends_with(|c: char| c.is_ascii_digit())
        && n.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    (valid && value <= bound as f64).then_some((n, unit))
}

pub(super) fn duration_ms(text: &str) -> Option<(i64, i64)> {
    let (n, unit) = duration_parts(text)?;
    let tick = match unit {
        "w" => 7 * DAY,
        "d" => DAY,
        "h" => HOUR,
        "m" => MINUTE,
        "s" => SECOND,
        "ms" => 1,
        _ => return None,
    };
    let n = n.parse::<f64>().ok()?;
    let ms = if tick >= DAY {
        (n * (tick / DAY) as f64).round() as i64 * DAY
    } else {
        (n * tick as f64) as i64
    };
    Some((ms, tick))
}

pub(super) struct Calendar {
    pub format: String,
    pattern: Option<String>,
    pub grain: i64,
    pub clock: bool,
    pub anchor: Option<Date>,
    pub inclusive: bool,
    pub top_axis: bool,
    pub weekend: u32,
    pub excludes: HashSet<String>,
    includes: HashSet<String>,
}

impl Calendar {
    pub fn new(model: &GanttDiagramModel) -> Self {
        let format = match model.date_format.trim() {
            "" => "YYYY-MM-DD",
            mask => mask,
        }
        .to_owned();
        let (pattern, grain) = Self::pattern(&format);
        let clock = grain < DAY
            || model
                .tasks
                .iter()
                .any(|job| job.start_ms % DAY != 0 || job.end_ms % DAY != 0);
        // HH:mm has no authored day. Preserve the native parser's anchor and
        // never silently wrap a fixed start across midnight.
        let anchor = matches!(format.as_str(), "HH:mm" | "HH:mm:ss").then(|| {
            model
                .tasks
                .first()
                .and_then(|t| DateTime::from_timestamp_millis(t.start_ms))
                .unwrap_or_else(|| DateTime::<chrono::Utc>::from(std::time::SystemTime::now()))
                .date_naive()
        });
        Self {
            format,
            pattern,
            grain,
            clock,
            anchor,
            inclusive: model.inclusive_end_dates,
            top_axis: model.top_axis,
            weekend: if model.weekend == "friday" { 5 } else { 6 },
            excludes: model.excludes.iter().cloned().collect(),
            includes: model.includes.iter().cloned().collect(),
        }
    }

    fn pattern(format: &str) -> (Option<String>, i64) {
        match format {
            "x" | "X" => return (Some("%s%3f".into()), 1),
            "HH:mm" => return (Some("%H:%M".into()), MINUTE),
            "HH:mm:ss" => return (Some("%H:%M:%S".into()), SECOND),
            _ => {}
        }
        let Some(prefix) = format.get(..10) else {
            return (None, DAY);
        };
        if !matches!(
            prefix,
            "YYYY-MM-DD"
                | "DD-MM-YYYY"
                | "MM-DD-YYYY"
                | "YYYY/MM/DD"
                | "DD/MM/YYYY"
                | "MM/DD/YYYY"
                | "DD.MM.YYYY"
        ) {
            return (None, DAY);
        }
        let date = prefix
            .replace("YYYY", "%Y")
            .replace("MM", "%m")
            .replace("DD", "%d");
        let (suffix, unit) = match &format[10..] {
            "" => ("", DAY),
            " HH:mm" => (" %H:%M", MINUTE),
            " HH:mm:ss" => (" %H:%M:%S", SECOND),
            "THH:mm" => ("T%H:%M", MINUTE),
            "THH:mm:ss" => ("T%H:%M:%S", SECOND),
            _ => return (None, DAY),
        };
        (Some(date + suffix), unit)
    }

    pub fn writable(&self) -> bool {
        self.pattern.is_some()
    }
    pub fn parse(&self, text: &str) -> Option<Stamp> {
        let pattern = self.pattern.as_ref()?;
        let date = match self.grain {
            DAY => Date::parse_from_str(text, pattern)
                .ok()?
                .and_hms_opt(0, 0, 0)?,
            1 => DateTime::from_timestamp_millis(text.parse().ok()?)?.naive_utc(),
            _ if self.anchor.is_some() => self
                .anchor?
                .and_time(chrono::NaiveTime::parse_from_str(text, pattern).ok()?),
            _ => Stamp::parse_from_str(text, pattern).ok()?,
        };
        (self.write(date)? == text).then_some(date)
    }
    pub fn write(&self, date: Stamp) -> Option<String> {
        let pattern = self.pattern.as_ref()?;
        let ms = date.and_utc().timestamp_millis();
        if !(1..=9999).contains(&date.year()) || ms % self.grain != 0 {
            return None;
        }
        if self.grain == 1 {
            return (ms >= 0).then(|| ms.to_string());
        }
        if self.anchor.is_some_and(|day| day != date.date()) {
            return None;
        }
        Some(date.format(pattern).to_string())
    }
    // Mermaid treats an unsigned X *start* as milliseconds via the JS Date
    // constructor. A fixed end uses the strict Day.js token (seconds).
    pub fn parse_end(&self, text: &str) -> Option<Stamp> {
        if self.format != "X" {
            return self.parse(text);
        }
        let date = DateTime::from_timestamp(text.parse().ok()?, 0)?.naive_utc();
        (self.write_end(date)? == text).then_some(date)
    }
    pub fn write_end(&self, date: Stamp) -> Option<String> {
        if self.format != "X" {
            return self.write(date);
        }
        (date.nanosecond() == 0 && (1..=9999).contains(&date.year()))
            .then(|| date.and_utc().timestamp().to_string())
    }
    pub fn time(&self, date: Stamp) -> String {
        let pattern = if date.nanosecond() != 0 {
            "%H:%M:%S%.3f"
        } else if self.grain <= SECOND || date.second() != 0 {
            "%H:%M:%S"
        } else {
            "%H:%M"
        };
        date.format(pattern).to_string()
    }
    pub fn describe(&self, date: Stamp) -> String {
        if let Some(anchor) = self.anchor {
            let days = (date.date() - anchor).num_days();
            let time = self.time(date);
            return if days == 0 {
                time
            } else {
                format!("{time} ({days:+}d)")
            };
        }
        let day = date.format("%b %-d, %Y");
        if self.clock {
            format!("{day} {}", self.time(date))
        } else {
            day.to_string()
        }
    }
    pub fn range(&self, start: Stamp, end: Stamp) -> String {
        let first = self.describe(start);
        if start == end {
            return first;
        }
        let last = if start.date() == end.date() {
            self.time(end)
        } else {
            self.describe(end)
        };
        format!("{first} – {last}")
    }
    pub fn weekend(&self, date: Date) -> bool {
        let day = date.weekday().number_from_monday();
        day == self.weekend || day == self.weekend + 1
    }
    pub fn excluded(&self, date: Date) -> bool {
        if self.excludes.is_empty() {
            return false;
        }
        let iso = date.to_string();
        let custom = date
            .and_hms_opt(0, 0, 0)
            .and_then(|d| self.write(d))
            .unwrap_or_default();
        if self.includes.contains(&iso) || self.includes.contains(&custom) {
            return false;
        }
        self.excludes.contains("weekends") && self.weekend(date)
            || self
                .excludes
                .contains(&date.format("%A").to_string().to_lowercase())
            || self.excludes.contains(&iso)
            || self.excludes.contains(&custom)
    }
}
impl Schedule {
    pub(super) fn brief_date(&self, date: Stamp) -> String {
        if self.calendar.anchor.is_some() {
            return self.calendar.describe(date);
        }
        if self.calendar.clock {
            return if date.date() == self.first.date() {
                self.calendar.time(date)
            } else {
                date.format("%b %-d %H:%M").to_string()
            };
        }
        let format = if self.first.year() != self.last.year() {
            "%b %-d '%y"
        } else {
            "%b %-d"
        };
        date.format(format).to_string()
    }
}
