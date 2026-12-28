//! Local calendar operations and the Moment-style formats used by Bases.
use chrono::{
    Datelike, Days, Local, Months, NaiveDate, NaiveDateTime, TimeDelta, TimeZone, Timelike,
};
use std::fmt::{self, Write};

pub(super) type Date = chrono::DateTime<Local>;

pub(super) fn parse(text: &str) -> Option<Date> {
    if text.len() > 64 {
        return None;
    }
    let text = text.trim();
    let day = text.get(..10)?;
    if day.as_bytes()[4] != b'-' || day.as_bytes()[7] != b'-' {
        return None;
    }
    let date = if day == text {
        let day = NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?;
        day.and_hms_opt(0, 0, 0)?
            .and_local_timezone(Local)
            .earliest()?
    } else if let Ok(timestamp) = chrono::DateTime::parse_from_rfc3339(text) {
        timestamp.with_timezone(&Local)
    } else {
        if !matches!(text.as_bytes()[10], b'T' | b' ') {
            return None;
        }
        let text = text.replace('T', " ");
        let naive = NaiveDateTime::parse_from_str(&text, "%Y-%m-%d %H:%M:%S%.f")
            .or_else(|_| NaiveDateTime::parse_from_str(&text, "%Y-%m-%d %H:%M"))
            .ok()?;
        naive.and_local_timezone(Local).earliest()?
    };
    // Bases values use JavaScript Date precision.
    if date.nanosecond() >= 1_000_000_000 {
        return None;
    }
    Local.timestamp_millis_opt(date.timestamp_millis()).single()
}

pub(super) fn midnight(date: Date) -> Option<Date> {
    date.naive_utc()
        .checked_add_offset(*date.offset())?
        .date()
        .and_hms_opt(0, 0, 0)?
        .and_local_timezone(Local)
        .earliest()
}

pub(super) fn field(date: Date, key: &str) -> Option<f64> {
    Some(match key {
        "year" => f64::from(date.year()),
        "month" => f64::from(date.month()),
        "day" => f64::from(date.day()),
        "hour" => f64::from(date.hour()),
        "minute" => f64::from(date.minute()),
        "second" => f64::from(date.second()),
        "millisecond" => f64::from(date.timestamp_subsec_millis()),
        _ => return None,
    })
}

const SECOND: i64 = 1_000;
const MINUTE: i64 = 60 * SECOND;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
// Mean over the Gregorian 400-year cycle, only for conversions without a
// calendar anchor. A whole month applied to a date stays a calendar month.
const MONTH: i64 = DAY * 146_097 / 4_800;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Duration {
    months: i32,
    ms: i64,
}

fn unit(key: &str) -> Option<Duration> {
    Some(match key {
        "y" | "year" | "years" => Duration { months: 12, ms: 0 },
        "M" | "month" | "months" => Duration { months: 1, ms: 0 },
        "w" | "week" | "weeks" => Duration::from_millis(7 * DAY),
        "d" | "day" | "days" => Duration::from_millis(DAY),
        "h" | "hour" | "hours" => Duration::from_millis(HOUR),
        "m" | "minute" | "minutes" => Duration::from_millis(MINUTE),
        "s" | "second" | "seconds" => Duration::from_millis(SECOND),
        "ms" | "millisecond" | "milliseconds" => Duration::from_millis(1),
        _ => return None,
    })
}

pub(super) fn duration(text: &str) -> Option<Duration> {
    if text.len() > 64 {
        return None;
    }
    let (number, suffix) = text.split_at(text.find(char::is_alphabetic)?);
    unit(suffix.trim())?.scale(number.trim().parse().ok()?)
}

impl Duration {
    pub(super) fn from_millis(ms: i64) -> Self {
        Self { months: 0, ms }
    }

    pub(super) fn millis(self) -> f64 {
        f64::from(self.months) * MONTH as f64 + self.ms as f64
    }

    pub(super) fn field(self, key: &str) -> Option<f64> {
        Some(self.millis() / unit(key)?.millis())
    }

    pub(super) fn add(self, other: Self) -> Option<Self> {
        Some(Self {
            months: self.months.checked_add(other.months)?,
            ms: self.ms.checked_add(other.ms)?,
        })
    }

    pub(super) fn scale(self, factor: f64) -> Option<Self> {
        let months = f64::from(self.months) * factor;
        let ms = (self.ms as f64 * factor + months.fract() * MONTH as f64).round();
        if !(i32::MIN as f64..=i32::MAX as f64).contains(&months)
            || !(i64::MIN as f64..i64::MAX as f64).contains(&ms)
        {
            return None;
        }
        Some(Self {
            months: months as i32,
            ms: ms as i64,
        })
    }
}

pub(super) fn shift(date: Date, delta: Duration) -> Option<Date> {
    let months = Months::new(delta.months.unsigned_abs());
    let date = match delta.months.cmp(&0) {
        std::cmp::Ordering::Less => date.checked_sub_months(months)?,
        std::cmp::Ordering::Greater => date.checked_add_months(months)?,
        std::cmp::Ordering::Equal => date,
    };
    let date = date.checked_add_signed(TimeDelta::try_milliseconds(delta.ms)?)?;
    date.naive_utc().checked_add_offset(*date.offset())?;
    Some(date)
}

// English Moment thresholds shared by duration labels and relative dates.
fn human_units(ms: f64) -> (i64, &'static str) {
    let count = |size: i64| (ms / size as f64).round() as i64;
    for (size, name, limit) in [
        (SECOND, "second", 45),
        (MINUTE, "minute", 45),
        (HOUR, "hour", 22),
        (DAY, "day", 26),
        (MONTH, "month", 11),
    ] {
        let n = count(size);
        if n.abs() < limit {
            return (n, name);
        }
    }
    (count(12 * MONTH), "year")
}

impl fmt::Display for Duration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (n, name) = human_units(self.millis());
        let plural = if n.abs() == 1 { "" } else { "s" };
        write!(f, "{n} {name}{plural}")
    }
}

pub(super) fn relative(date: Date, now: Date) -> String {
    let delta = date.timestamp_millis() - now.timestamp_millis();
    let (n, unit) = human_units(delta.unsigned_abs() as f64);
    let label = match (n, unit) {
        (_, "second") => "a few seconds".to_owned(),
        (1, "hour") => "an hour".to_owned(),
        (1, _) => format!("a {unit}"),
        _ => format!("{n} {unit}s"),
    };
    if delta > 0 {
        format!("in {label}")
    } else {
        format!("{label} ago")
    }
}

// Longer prefixes must come first. Only these trusted patterns reach chrono.
const FORMATS: &[(&str, &str)] = &[
    ("YYYY", "%Y"),
    ("YY", "%y"),
    ("MMMM", "%B"),
    ("MMM", "%b"),
    ("MM", "%m"),
    ("M", "%-m"),
    ("DDDD", "%j"),
    ("DDD", "%-j"),
    ("DD", "%d"),
    ("D", "%-d"),
    ("dddd", "%A"),
    ("ddd", "%a"),
    ("dd", "%a"),
    ("d", "%w"),
    ("e", "%w"),
    ("GGGG", "%G"),
    ("GG", "%g"),
    ("WW", "%V"),
    ("W", "%-V"),
    ("E", "%u"),
    ("Q", "%q"),
    ("HH", "%H"),
    ("H", "%-H"),
    ("hh", "%I"),
    ("h", "%-I"),
    ("mm", "%M"),
    ("m", "%-M"),
    ("ss", "%S"),
    ("s", "%-S"),
    ("A", "%p"),
    ("a", "%P"),
    ("ZZ", "%z"),
    ("Z", "%:z"),
    ("X", "%s"),
    ("LTS", "%-I:%M:%S %p"),
    ("LT", "%-I:%M %p"),
    ("LLLL", "%A, %B %-d, %Y %-I:%M %p"),
    ("LLL", "%B %-d, %Y %-I:%M %p"),
    ("LL", "%B %-d, %Y"),
    ("L", "%m/%d/%Y"),
    ("llll", "%a, %b %-d, %Y %-I:%M %p"),
    ("lll", "%b %-d, %Y %-I:%M %p"),
    ("ll", "%b %-d, %Y"),
    ("l", "%-m/%-d/%Y"),
];

fn ordinal(n: u32) -> &'static str {
    match (n / 10 % 10, n % 10) {
        (1, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    }
}

// Moment's English week starts on Sunday and belongs to the year of its
// Saturday. ISO weeks (W, WW, GGGG) are handled separately by chrono.
fn english_week(date: Date, text: &str, out: &mut String) -> Result<usize, fmt::Error> {
    let days = 6 - date.weekday().num_days_from_sunday();
    let saturday = NaiveDate::from_yo_opt(date.year(), date.ordinal())
        .and_then(|day| day.checked_add_days(Days::new(days.into())))
        .ok_or(fmt::Error)?;
    let week = saturday.ordinal0() / 7 + 1;
    if text.starts_with("gggg") {
        write!(out, "{:04}", saturday.year())?;
        return Ok(4);
    }
    if text.starts_with("gg") {
        write!(out, "{:02}", saturday.year().rem_euclid(100))?;
    } else if text.starts_with("ww") {
        write!(out, "{week:02}")?;
    } else if text.starts_with("wo") {
        write!(out, "{week}{}", ordinal(week))?;
    } else {
        write!(out, "{week}")?;
        return Ok(1);
    }
    Ok(2)
}

fn token(date: Date, text: &str, out: &mut String) -> Result<usize, fmt::Error> {
    if text.starts_with('w') || text.starts_with("gg") {
        return english_week(date, text, out);
    }
    let number = match text.as_bytes() {
        [b'D', b'o', ..] => Some((date.day(), 2)),
        [b'D', b'D', b'D', b'o', ..] => Some((date.ordinal(), 4)),
        [b'M', b'o', ..] => Some((date.month(), 2)),
        [b'Q', b'o', ..] => Some((date.quarter(), 2)),
        [b'W', b'o', ..] => Some((date.iso_week().week(), 2)),
        [b'd', b'o', ..] => Some((date.weekday().num_days_from_sunday(), 2)),
        _ => None,
    };
    if let Some((n, len)) = number {
        write!(out, "{n}{}", ordinal(n))?;
        return Ok(len);
    }
    if text.starts_with('x') {
        write!(out, "{}", date.timestamp_millis())?;
        return Ok(1);
    }
    if text.starts_with('S') {
        let count = text.bytes().take(9).take_while(|c| *c == b'S').count();
        let fraction = format!("{:03}000000", date.timestamp_subsec_millis());
        out.push_str(&fraction[..count]);
        return Ok(count);
    }
    if let Some(&(name, pattern)) = FORMATS.iter().find(|(name, _)| text.starts_with(name)) {
        write!(out, "{}", date.format(pattern))?;
        if name == "dd" {
            out.pop();
        }
        return Ok(name.len());
    }
    let ch = text.chars().next().ok_or(fmt::Error)?;
    out.push(ch);
    Ok(ch.len_utf8())
}

pub(super) fn format(date: Date, mut fmt: &str) -> Result<String, String> {
    if fmt.len() > 512 {
        return Err("Date format too long".into());
    }
    let mut out = String::with_capacity(fmt.len());
    while !fmt.is_empty() {
        if let Some(rest) = fmt.strip_prefix('[') {
            let (literal, tail) = rest.split_once(']').ok_or("Unclosed date format literal")?;
            out.push_str(literal);
            fmt = tail;
        } else if let Some(rest) = fmt.strip_prefix('\\') {
            let ch = rest.chars().next().ok_or("Incomplete date format escape")?;
            out.push(ch);
            fmt = &rest[ch.len_utf8()..];
        } else {
            let n = token(date, fmt, &mut out).map_err(|_| "Invalid date format")?;
            fmt = &fmt[n..];
        }
        if out.len() > 4096 {
            return Err("Formatted date too long".into());
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bases_calendar_and_clock_arithmetic() {
        let mut date = parse("2024-12-01").unwrap();
        for amount in ["1M", "4h", "3m"] {
            date = shift(date, duration(amount).unwrap()).unwrap();
        }
        assert_eq!(date, parse("2025-01-01 04:03:00").unwrap());
        assert_eq!(midnight(date), parse("2025-01-01"));
        let end = parse("2024-01-31 12:00").unwrap();
        let leap_day = shift(end, duration("1 month").unwrap()).unwrap();
        assert_eq!(leap_day, parse("2024-02-29 12:00").unwrap());
        let previous = duration("1y").unwrap().scale(-1.).unwrap();
        assert_eq!(shift(leap_day, previous), parse("2023-02-28 12:00"));
    }

    #[test]
    fn duration_units_scaling_and_relative_dates() {
        let week = duration("1 week").unwrap();
        let day = duration("1 day").unwrap();
        assert_eq!(week, duration("7d").unwrap());
        assert_eq!(week.field("hours"), Some(168.));
        assert_eq!(week.field("days"), Some(7.));
        assert_eq!(duration("1y").unwrap().field("months"), Some(12.));
        assert_eq!(duration("1.5 minutes"), duration("90s"));
        assert_eq!(day.add(day), day.scale(2.));
        assert_eq!(week.to_string(), "7 days");
        let today = parse("2024-03-09 12:00").unwrap();
        let later = shift(today, day.scale(3.).unwrap()).unwrap();
        assert_eq!((later - today).num_hours(), 72);
        assert_eq!(relative(later, today), "in 3 days");
        assert_eq!(relative(today, later), "3 days ago");
    }

    #[test]
    fn local_fields_and_explicit_offsets() {
        let date = parse("2024-12-31T15:04:56.987654").unwrap();
        for (field_name, expected) in [
            ("year", 2024.),
            ("month", 12.),
            ("day", 31.),
            ("hour", 15.),
            ("minute", 4.),
            ("second", 56.),
            ("millisecond", 987.),
        ] {
            assert_eq!(field(date, field_name), Some(expected));
        }
        assert_eq!(field(date, "days"), None);
        assert_eq!(
            parse("1970-01-01T03:00:00+03:00")
                .unwrap()
                .timestamp_millis(),
            0
        );
        assert_eq!(parse("1970-01-01T00:00:00Z").unwrap().timestamp_millis(), 0);
    }

    #[test]
    fn moment_tokens_escape_literals_without_interpreting_strftime() {
        let date = parse("2024-12-31 15:04:56.987").unwrap();
        assert_eq!(
            format(date, "YYYY-MM-DD HH:mm:ss.SSS").unwrap(),
            "2024-12-31 15:04:56.987"
        );
        assert_eq!(
            format(date, "dddd, MMMM Do [at] h:mm A").unwrap(),
            "Tuesday, December 31st at 3:04 PM"
        );
        assert_eq!(
            format(date, r"GGGG-[W]WW-E dd [100%] \Y ✓").unwrap(),
            "2025-W01-2 Tu 100% Y ✓"
        );
        assert_eq!(format(date, "Q DDD S SS").unwrap(), "4 366 9 98");
        let sunday = parse("2023-12-31").unwrap();
        assert_eq!(
            format(sunday, "gggg-[w]ww GGGG-[W]WW").unwrap(),
            "2024-w01 2023-W52"
        );
        assert_eq!(
            format(sunday, "Qo Mo Do DDDo").unwrap(),
            "4th 12th 31st 365th"
        );
        for &(pattern, _) in FORMATS {
            assert!(format(date, pattern).is_ok(), "{pattern}");
        }
    }

    #[test]
    fn invalid_and_out_of_range_inputs_fail_cleanly() {
        for input in ["2023-02-29", "2025-20-12", "2025-01-01 00:00:60", "garbage"] {
            assert!(parse(input).is_none(), "{input}");
        }
        for input in ["1 fortnight", "", "NaN years", "9e10d", "∞", "1d2h"] {
            assert!(duration(input).is_none(), "{input}");
        }
        let date = parse("2000-01-01").unwrap();
        assert!(shift(date, duration("2147483647M").unwrap()).is_none());
        assert!(shift(date, Duration::from_millis(i64::MIN)).is_none());
        assert!(duration("2h").unwrap().scale(f64::INFINITY).is_none());
        assert!(
            Duration::from_millis(i64::MAX)
                .add(Duration::from_millis(1))
                .is_none()
        );
        assert!(format(date, "[").is_err());
        assert!(format(date, &"L".repeat(513)).is_err());
    }
}
