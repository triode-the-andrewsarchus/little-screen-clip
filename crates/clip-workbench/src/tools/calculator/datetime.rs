//! Offline text-based calendar date & time arithmetic using `chrono` (zero network calls).

use chrono::{
    DateTime, Datelike, Duration, FixedOffset, Local, NaiveDate, NaiveDateTime, NaiveTime,
    TimeZone, Timelike,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DateFormat {
    #[default]
    Iso,
    Us,
    Eu,
}

impl DateFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::Iso => "ISO (YYYY-MM-DD)",
            Self::Us => "US (MM/DD/YYYY)",
            Self::Eu => "EU (DD/MM/YYYY)",
        }
    }

    pub fn format_date(self, d: NaiveDate) -> String {
        match self {
            Self::Iso => format!("{:04}-{:02}-{:02}", d.year(), d.month(), d.day()),
            Self::Us => format!("{:02}/{:02}/{:04}", d.month(), d.day(), d.year()),
            Self::Eu => format!("{:02}/{:02}/{:04}", d.day(), d.month(), d.year()),
        }
    }

    pub fn format_datetime(self, dt: DateTime<FixedOffset>, show_offset: bool) -> String {
        let d = self.format_date(dt.date_naive());
        let t = dt.time();
        let time_s = if t.second() == 0 {
            format!("{:02}:{:02}", t.hour(), t.minute())
        } else {
            format!("{:02}:{:02}:{:02}", t.hour(), t.minute(), t.second())
        };
        if !show_offset {
            return format!("{d} {time_s}");
        }
        let secs = dt.offset().local_minus_utc();
        if secs == 0 {
            format!("{d} {time_s} UTC")
        } else {
            let sign = if secs < 0 { '-' } else { '+' };
            let abs = secs.unsigned_abs();
            let h = abs / 3600;
            let m = (abs % 3600) / 60;
            format!("{d} {time_s} {sign}{h:02}:{m:02}")
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DateEval {
    pub expanded: String,
    pub result: String,
    pub notes: Vec<String>,
}

#[derive(Clone, Copy, Debug)]
struct ParsedDateTime {
    dt: DateTime<FixedOffset>,
    has_time: bool,
    has_offset: bool,
    local: bool,
}

#[derive(Clone, Copy, Debug)]
enum DurationUnit {
    Years,
    Months,
    Weeks,
    Days,
    Hours,
    Minutes,
    Seconds,
}

#[derive(Clone, Copy, Debug)]
struct ParsedDuration {
    amount: i64,
    unit: DurationUnit,
}

fn parse_offset(s: &str) -> Option<(FixedOffset, usize)> {
    let t = s.trim_start();
    let leading = s.len() - t.len();
    if let Some(rest) = t.strip_prefix("UTC").or_else(|| t.strip_prefix("utc")) {
        let ok_end = rest
            .chars()
            .next()
            .is_none_or(|c| !c.is_ascii_alphanumeric());
        if ok_end {
            return Some((FixedOffset::east_opt(0)?, leading + 3));
        }
    }
    if t.starts_with('Z') || t.starts_with('z') {
        let rest = &t[1..];
        let ok_end = rest
            .chars()
            .next()
            .is_none_or(|c| !c.is_ascii_alphanumeric());
        if ok_end {
            return Some((FixedOffset::east_opt(0)?, leading + 1));
        }
    }
    let bytes = t.as_bytes();
    if bytes.len() >= 5
        && matches!(bytes[0], b'+' | b'-')
        && bytes[1].is_ascii_digit()
        && bytes[2].is_ascii_digit()
    {
        let sign = if bytes[0] == b'-' { -1i32 } else { 1i32 };
        let hh: i32 = t[1..3].parse().ok()?;
        let (mm_start, consumed) = if bytes.get(3) == Some(&b':') {
            (4, 6)
        } else {
            (3, 5)
        };
        if bytes.len() < consumed
            || !bytes[mm_start].is_ascii_digit()
            || !bytes[mm_start + 1].is_ascii_digit()
        {
            return None;
        }
        let mm: i32 = t[mm_start..mm_start + 2].parse().ok()?;
        if hh > 23 || mm > 59 {
            return None;
        }
        let total = sign * (hh * 3600 + mm * 60);
        return Some((FixedOffset::east_opt(total)?, leading + consumed));
    }
    None
}

fn parse_optional_time(s: &str) -> Option<(NaiveTime, usize)> {
    let bytes = s.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let sep_len = if bytes[0] == b'T' || bytes[0] == b't' || bytes[0] == b' ' {
        1
    } else {
        return None;
    };
    let rest = &s[sep_len..];
    let rb = rest.as_bytes();
    if rb.len() < 5
        || !rb[0].is_ascii_digit()
        || !rb[1].is_ascii_digit()
        || rb[2] != b':'
        || !rb[3].is_ascii_digit()
        || !rb[4].is_ascii_digit()
    {
        return None;
    }
    let hh: u32 = rest[0..2].parse().ok()?;
    let mm: u32 = rest[3..5].parse().ok()?;
    let mut consumed = sep_len + 5;
    let ss = if rb.len() >= 8 && rb[5] == b':' && rb[6].is_ascii_digit() && rb[7].is_ascii_digit() {
        consumed += 3;
        rest[6..8].parse().ok()?
    } else {
        0
    };
    let time = NaiveTime::from_hms_opt(hh, mm, ss)?;
    Some((time, consumed))
}

fn wall_time(zone: &impl TimeZone, time: NaiveDateTime) -> Result<DateTime<FixedOffset>, String> {
    match zone.from_local_datetime(&time) {
        chrono::LocalResult::Single(dt) => Ok(dt.fixed_offset()),
        chrono::LocalResult::Ambiguous(..) => {
            Err("Ambiguous local time. Specify a UTC offset.".into())
        }
        chrono::LocalResult::None => {
            Err("This local time does not exist or is out of range.".into())
        }
    }
}

fn parse_date_literal_prefix(
    s: &str,
    fmt: DateFormat,
    zone: &impl TimeZone,
) -> Option<Result<(ParsedDateTime, usize), String>> {
    let bytes = s.as_bytes();
    for kw in ["today", "now"] {
        if bytes
            .get(..kw.len())
            .is_some_and(|b| b.eq_ignore_ascii_case(kw.as_bytes()))
            && s[kw.len()..]
                .chars()
                .next()
                .is_none_or(|c| !c.is_alphanumeric() && c != '_')
        {
            let now = chrono::Utc::now().with_timezone(zone);
            let has_time = kw == "now";
            let dt = if has_time {
                Ok(now.fixed_offset())
            } else {
                wall_time(zone, now.date_naive().and_time(NaiveTime::MIN))
            };
            return Some(dt.map(|dt| {
                (
                    ParsedDateTime {
                        dt,
                        has_time,
                        has_offset: has_time,
                        local: true,
                    },
                    kw.len(),
                )
            }));
        }
    }

    let (y, m, d, date_len): (i32, u32, u32, usize) = match fmt {
        DateFormat::Iso => {
            // Strict YYYY-MM-DD with NO spaces around '-' so `2026 - 12 - 29` stays arithmetic!
            if bytes.len() < 10
                || !bytes[0..4].iter().all(|b| b.is_ascii_digit())
                || bytes[4] != b'-'
                || !bytes[5..7].iter().all(|b| b.is_ascii_digit())
                || bytes[7] != b'-'
                || !bytes[8..10].iter().all(|b| b.is_ascii_digit())
            {
                return None;
            }
            if bytes.get(10).is_some_and(|b| b.is_ascii_digit()) {
                return None;
            }
            (
                s[0..4].parse().ok()?,
                s[5..7].parse().ok()?,
                s[8..10].parse().ok()?,
                10,
            )
        }
        DateFormat::Us | DateFormat::Eu => {
            // Strict d{1,2}[/.]d{1,2}[/.]d{4} with NO spaces around separator.
            let mut i = 0usize;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if !(1..=2).contains(&i) {
                return None;
            }
            let sep = *bytes.get(i)?;
            let sep_ok = if fmt == DateFormat::Us {
                sep == b'/'
            } else {
                sep == b'/' || sep == b'.'
            };
            if !sep_ok {
                return None;
            }
            let p1: u32 = s[0..i].parse().ok()?;
            let s2 = i + 1;
            let mut j = s2;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if !(1..=2).contains(&(j - s2)) || bytes.get(j) != Some(&sep) {
                return None;
            }
            let p2: u32 = s[s2..j].parse().ok()?;
            let s3 = j + 1;
            if bytes.len() < s3 + 4 || !bytes[s3..s3 + 4].iter().all(|b| b.is_ascii_digit()) {
                return None;
            }
            if bytes.get(s3 + 4).is_some_and(|b| b.is_ascii_digit()) {
                return None;
            }
            let year: i32 = s[s3..s3 + 4].parse().ok()?;
            if fmt == DateFormat::Us {
                (year, p1, p2, s3 + 4)
            } else {
                (year, p2, p1, s3 + 4)
            }
        }
    };

    let Some(date) = NaiveDate::from_ymd_opt(y, m, d) else {
        return Some(Err(format!("Invalid calendar date '{}'", &s[..date_len])));
    };

    let mut consumed = date_len;
    let (time, has_time) = if let Some((t, t_len)) = parse_optional_time(&s[consumed..]) {
        consumed += t_len;
        (t, true)
    } else {
        (NaiveTime::from_hms_opt(0, 0, 0).unwrap(), false)
    };

    let naive = NaiveDateTime::new(date, time);
    let (dt, explicit) = if has_time && let Some((off, len)) = parse_offset(&s[consumed..]) {
        consumed += len;
        (wall_time(&off, naive), true)
    } else {
        (wall_time(zone, naive), false)
    };
    Some(dt.map(|dt| {
        (
            ParsedDateTime {
                dt,
                has_time,
                has_offset: explicit,
                local: !explicit,
            },
            consumed,
        )
    }))
}

fn parse_duration_prefix(s: &str) -> Option<(ParsedDuration, usize)> {
    let t = s.trim_start();
    let leading = s.len() - t.len();
    let bytes = t.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == 0 {
        return None;
    }
    let amount: i64 = t[..i].parse().ok()?;
    let after_num = &t[i..];
    let after_ws = after_num.trim_start();
    let ws_len = after_num.len() - after_ws.len();
    let mut u_end = 0usize;
    while u_end < after_ws.len() && after_ws.as_bytes()[u_end].is_ascii_alphabetic() {
        u_end += 1;
    }
    if u_end == 0 {
        return None;
    }
    let unit_str = after_ws[..u_end].to_ascii_lowercase();
    let unit = match unit_str.as_str() {
        "y" | "yr" | "yrs" | "year" | "years" => DurationUnit::Years,
        "mo" | "mos" | "month" | "months" => DurationUnit::Months,
        "w" | "wk" | "wks" | "week" | "weeks" => DurationUnit::Weeks,
        "d" | "day" | "days" => DurationUnit::Days,
        "h" | "hr" | "hrs" | "hour" | "hours" => DurationUnit::Hours,
        "min" | "mins" | "minute" | "minutes" => DurationUnit::Minutes,
        "s" | "sec" | "secs" | "second" | "seconds" => DurationUnit::Seconds,
        _ => return None,
    };
    Some((
        ParsedDuration { amount, unit },
        leading + i + ws_len + u_end,
    ))
}

fn apply_duration(
    mut base: ParsedDateTime,
    sign: i64,
    dur: ParsedDuration,
    zone: &impl TimeZone,
) -> Result<ParsedDateTime, String> {
    use DurationUnit::*;
    let n = dur.amount.checked_mul(sign).ok_or("Duration overflow")?;
    let current = base.dt.naive_local();
    // Calendar steps keep the wall clock, whereas hours, minutes and seconds
    // measure elapsed time even when the local UTC offset changes.
    let next = match dur.unit {
        Years | Months => {
            let factor = if matches!(dur.unit, Years) { 12 } else { 1 };
            let count = u32::try_from(n.unsigned_abs())
                .ok()
                .and_then(|n| n.checked_mul(factor))
                .ok_or("Month offset out of range")?;
            let months = chrono::Months::new(count);
            if n < 0 {
                current.checked_sub_months(months)
            } else {
                current.checked_add_months(months)
            }
        }
        Weeks => Duration::try_weeks(n).and_then(|d| current.checked_add_signed(d)),
        Days => Duration::try_days(n).and_then(|d| current.checked_add_signed(d)),
        Hours | Minutes | Seconds => {
            let seconds = match dur.unit {
                Hours => 3600,
                Minutes => 60,
                _ => 1,
            };
            let dt = n
                .checked_mul(seconds)
                .and_then(Duration::try_seconds)
                .and_then(|d| base.dt.checked_add_signed(d))
                .ok_or("Date out of range")?;
            base.dt = if base.local {
                dt.with_timezone(zone).fixed_offset()
            } else {
                dt
            };
            base.dt
                .naive_utc()
                .checked_add_offset(*base.dt.offset())
                .ok_or("Date out of range")?;
            base.has_time = true;
            return Ok(base);
        }
    }
    .ok_or("Date out of range")?;
    base.dt = if base.local {
        wall_time(zone, next)?
    } else {
        wall_time(base.dt.offset(), next)?
    };
    Ok(base)
}

fn format_duration_diff(diff: Duration, target_unit: Option<&str>) -> String {
    let total_secs = diff.num_seconds();
    if let Some(u) = target_unit {
        let lower = u.trim().to_ascii_lowercase();
        let (divisor, label) = match lower.as_str() {
            "w" | "wk" | "week" | "weeks" => (604800.0, "weeks"),
            "d" | "day" | "days" => (86400.0, "days"),
            "h" | "hr" | "hour" | "hours" => (3600.0, "hours"),
            "min" | "minute" | "minutes" => (60.0, "minutes"),
            "s" | "sec" | "second" | "seconds" => (1.0, "seconds"),
            _ => (86400.0, "days"),
        };
        let v = total_secs as f64 / divisor;
        if (v - v.round()).abs() < 1e-9 {
            return format!("{} {label}", v.round() as i64);
        }
        let s = format!("{v:.6}");
        return format!("{} {label}", s.trim_end_matches('0').trim_end_matches('.'));
    }
    let sign = if total_secs < 0 { "-" } else { "" };
    let abs = total_secs.unsigned_abs();
    let days = abs / 86400;
    let rem = abs % 86400;
    let hours = rem / 3600;
    let mins = (rem % 3600) / 60;
    let secs = rem % 60;
    if rem == 0 {
        let unit = if days == 1 { "day" } else { "days" };
        format!("{sign}{days} {unit}")
    } else if days == 0 {
        format!("{sign}{hours:02}:{mins:02}:{secs:02}")
    } else {
        let unit = if days == 1 { "day" } else { "days" };
        format!("{sign}{days} {unit} {hours:02}:{mins:02}:{secs:02}")
    }
}

fn split_to_clause(input: &str) -> (&str, Option<&str>) {
    let mut found = None;
    for (i, ch) in input.char_indices() {
        if input[i..].starts_with("->") {
            found = Some((i, i + 2));
        } else if ch == '→' {
            found = Some((i, i + ch.len_utf8()));
        } else if ch.is_whitespace() {
            let rest = &input[i + ch.len_utf8()..];
            if let Some(kw) = rest.get(..2)
                && (kw.eq_ignore_ascii_case("to") || kw.eq_ignore_ascii_case("in"))
                && rest[2..].starts_with(char::is_whitespace)
            {
                found = Some((i, i + ch.len_utf8() + 2));
            }
        }
    }
    match found {
        Some((end, start)) => (input[..end].trim_end(), Some(input[start..].trim())),
        None => (input.trim(), None),
    }
}

/// Attempt to evaluate `input` as an offline date/time expression.
/// Returns `None` if `input` is not a date/time expression (so normal math continues unaffected).
pub fn try_eval(input: &str, fmt: DateFormat) -> Option<Result<DateEval, String>> {
    try_eval_in(input, fmt, &Local)
}

fn try_eval_in(
    input: &str,
    fmt: DateFormat,
    zone: &impl TimeZone,
) -> Option<Result<DateEval, String>> {
    let trimmed = input.trim();
    let first_res = parse_date_literal_prefix(trimmed, fmt, zone)?;
    let (body, target_opt) = split_to_clause(trimmed);
    let (mut cur, mut pos) = match first_res {
        Ok(pair) => pair,
        Err(e) => return Some(Err(e)),
    };

    loop {
        let rest = &body[pos..];
        let after_ws = rest.trim_start();
        if after_ws.is_empty() {
            break;
        }
        let op = match after_ws.as_bytes()[0] {
            b'+' => 1i64,
            b'-' => -1i64,
            _ => {
                return Some(Err(format!(
                    "Unexpected token near '{after_ws}' in date expression"
                )));
            }
        };
        let rhs_raw = after_ws[1..].trim_start();
        if op == -1
            && let Some(date2_res) = parse_date_literal_prefix(rhs_raw, fmt, zone)
        {
            let (d2, consumed2) = match date2_res {
                Ok(p) => p,
                Err(e) => return Some(Err(e)),
            };
            if !rhs_raw[consumed2..].trim().is_empty() {
                return Some(Err(
                    "Unexpected trailing tokens after date subtraction".into()
                ));
            }
            let diff = if cur.has_time || d2.has_time {
                cur.dt.signed_duration_since(d2.dt)
            } else {
                cur.dt
                    .date_naive()
                    .signed_duration_since(d2.dt.date_naive())
            };
            let result = format_duration_diff(diff, target_opt);
            return Some(Ok(DateEval {
                expanded: format!(
                    "{} − {}",
                    if cur.has_time {
                        fmt.format_datetime(cur.dt, cur.has_offset)
                    } else {
                        fmt.format_date(cur.dt.date_naive())
                    },
                    if d2.has_time {
                        fmt.format_datetime(d2.dt, d2.has_offset)
                    } else {
                        fmt.format_date(d2.dt.date_naive())
                    }
                ),
                result,
                notes: vec![format!("Date ({})", fmt.label())],
            }));
        }
        let Some((dur, dur_len)) = parse_duration_prefix(rhs_raw) else {
            return Some(Err(format!(
                "Expected duration or date after '{}'",
                if op > 0 { "+" } else { "-" }
            )));
        };
        cur = match apply_duration(cur, op, dur, zone) {
            Ok(updated) => updated,
            Err(e) => return Some(Err(e)),
        };
        let ws_len = rest.len() - after_ws.len();
        let rhs_ws = after_ws[1..].len() - rhs_raw.len();
        pos += ws_len + 1 + rhs_ws + dur_len;
    }

    // Apply optional timezone/offset conversion target.
    if let Some(target) = target_opt {
        let t_lower = target.to_ascii_lowercase();
        if t_lower == "utc" || t_lower == "z" {
            let utc = FixedOffset::east_opt(0).unwrap();
            cur.dt = cur.dt.with_timezone(&utc);
            cur.has_time = true;
            cur.has_offset = true;
        } else if t_lower == "local" {
            cur.dt = cur.dt.with_timezone(zone).fixed_offset();
            cur.has_time = true;
            cur.has_offset = true;
        } else if let Some((off, len)) = parse_offset(target)
            && target[len..].trim().is_empty()
        {
            cur.dt = cur.dt.with_timezone(&off);
            cur.has_time = true;
            cur.has_offset = true;
        } else {
            return Some(Err(format!(
                "Unknown date conversion target '{target}'. Use UTC, local, or ±HH:MM."
            )));
        }
    }

    if cur
        .dt
        .naive_utc()
        .checked_add_offset(*cur.dt.offset())
        .is_none()
    {
        return Some(Err("Date out of range".into()));
    }
    let result = if cur.has_time {
        fmt.format_datetime(cur.dt, cur.has_offset)
    } else {
        fmt.format_date(cur.dt.date_naive())
    };
    Some(Ok(DateEval {
        expanded: body.to_owned(),
        result,
        notes: vec![format!("Date ({})", fmt.label())],
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicode_math_and_partial_prompts_are_not_dates() {
        for input in [
            "2×3",
            "5 µm to mm",
            "45°",
            "sin(30°)",
            "abc×π",
            "→",
            "2−3",
            "nowα",
            "todayé",
        ] {
            assert!(try_eval(input, DateFormat::Iso).is_none(), "{input}");
        }
    }

    #[test]
    fn large_durations_report_errors() {
        for offset in [
            "100000000 days",
            "2147483647 months",
            "99999999999999 hours",
            "99999999999 weeks",
            "9223372036854775807 seconds",
        ] {
            let input = format!("2026-12-29 + {offset}");
            assert!(
                try_eval(&input, DateFormat::Iso).unwrap().is_err(),
                "{input}"
            );
        }
    }

    #[test]
    fn calendar_steps_and_elapsed_time_follow_the_zone_at_the_input_date() {
        let eval = |s| try_eval_in(s, DateFormat::Iso, &chrono_tz::America::Chicago).unwrap();
        for (input, output) in [
            ("2026-07-01 12:00 to UTC", "2026-07-01 17:00 UTC"),
            ("2026-01-01 12:00 → UTC", "2026-01-01 18:00 UTC"),
            ("2026-03-07 12:00 + 1 day", "2026-03-08 12:00"),
            ("2026-03-07 12:00 + 24 hours", "2026-03-08 13:00"),
            (
                "2026-03-07 12:00-06:00 + 1 day to UTC",
                "2026-03-08 18:00 UTC",
            ),
            ("2026-03-09 - 2026-03-07", "2 days"),
            ("2026-11-01 01:30-05:00 to UTC", "2026-11-01 06:30 UTC"),
        ] {
            assert_eq!(eval(input).unwrap().result, output, "{input}");
        }
        assert!(eval("2026-03-08 02:30").is_err());
        assert!(eval("2026-11-01 01:30").is_err());
    }

    #[test]
    fn disambiguates_iso_dates_from_integer_subtraction() {
        assert!(try_eval("2026 - 12 - 29", DateFormat::Iso).is_none());
        let ok = try_eval("2026-12-29", DateFormat::Iso).unwrap().unwrap();
        assert_eq!(ok.result, "2026-12-29");
    }

    #[test]
    fn leap_years_and_invalid_dates() {
        assert!(try_eval("2024-02-29", DateFormat::Iso).unwrap().is_ok());
        assert!(try_eval("2000-02-29", DateFormat::Iso).unwrap().is_ok());
        assert!(try_eval("2025-02-29", DateFormat::Iso).unwrap().is_err());
        assert_eq!(
            try_eval("2024-01-31 + 1 month", DateFormat::Iso)
                .unwrap()
                .unwrap()
                .result,
            "2024-02-29"
        );
        assert_eq!(
            try_eval("2025-01-31 + 1 month", DateFormat::Iso)
                .unwrap()
                .unwrap()
                .result,
            "2025-02-28"
        );
    }

    #[test]
    fn durations_differences_us_eu_and_utc_offsets() {
        assert_eq!(
            try_eval("2026-12-29 + 45 days", DateFormat::Iso)
                .unwrap()
                .unwrap()
                .result,
            "2027-02-12"
        );
        assert_eq!(
            try_eval("2026-12-29 + 3 weeks", DateFormat::Iso)
                .unwrap()
                .unwrap()
                .result,
            "2027-01-19"
        );
        assert_eq!(
            try_eval("2027-01-01 - 2026-12-29", DateFormat::Iso)
                .unwrap()
                .unwrap()
                .result,
            "3 days"
        );
        assert_eq!(
            try_eval("2027-01-01 - 2026-12-29 to hours", DateFormat::Iso)
                .unwrap()
                .unwrap()
                .result,
            "72 hours"
        );
        assert_eq!(
            try_eval("12/29/2026 + 3 days", DateFormat::Us)
                .unwrap()
                .unwrap()
                .result,
            "01/01/2027"
        );
        assert_eq!(
            try_eval("29/12/2026 + 3 days", DateFormat::Eu)
                .unwrap()
                .unwrap()
                .result,
            "01/01/2027"
        );
        assert_eq!(
            try_eval("2026-12-29 14:30-05:00 to UTC", DateFormat::Iso)
                .unwrap()
                .unwrap()
                .result,
            "2026-12-29 19:30 UTC"
        );
        assert!(try_eval("today", DateFormat::Iso).unwrap().is_ok());
        assert!(try_eval("now to UTC", DateFormat::Iso).unwrap().is_ok());
    }
}
