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

fn parse_date_literal_prefix(
    s: &str,
    fmt: DateFormat,
) -> Option<Result<(ParsedDateTime, usize), String>> {
    let bytes = s.as_bytes();
    // Keywords `today` / `now`
    for kw in ["today", "now"] {
        if s.len() >= kw.len() && s[..kw.len()].eq_ignore_ascii_case(kw) {
            let next = s[kw.len()..].chars().next();
            if next.is_none_or(|c| !c.is_ascii_alphanumeric() && c != '_') {
                let local_now = Local::now();
                let fixed = *local_now.offset();
                return if kw == "today" {
                    let naive = local_now.date_naive().and_hms_opt(0, 0, 0).unwrap();
                    let dt = fixed.from_local_datetime(&naive).earliest()?;
                    Some(Ok((
                        ParsedDateTime {
                            dt,
                            has_time: false,
                            has_offset: false,
                        },
                        kw.len(),
                    )))
                } else {
                    Some(Ok((
                        ParsedDateTime {
                            dt: local_now.fixed_offset(),
                            has_time: true,
                            has_offset: true,
                        },
                        kw.len(),
                    )))
                };
            }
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

    let (offset, has_offset) = if has_time && let Some((off, o_len)) = parse_offset(&s[consumed..])
    {
        consumed += o_len;
        (off, true)
    } else {
        (*Local::now().offset(), false)
    };

    let naive = NaiveDateTime::new(date, time);
    let dt = offset
        .from_local_datetime(&naive)
        .earliest()
        .unwrap_or_else(|| FixedOffset::east_opt(0).unwrap().from_utc_datetime(&naive));
    Some(Ok((
        ParsedDateTime {
            dt,
            has_time,
            has_offset,
        },
        consumed,
    )))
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

fn days_in_month(year: i32, month: u32) -> u32 {
    let (ny, nm) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    NaiveDate::from_ymd_opt(ny, nm, 1)
        .and_then(|d| d.pred_opt())
        .map_or(28, |d| d.day())
}

fn add_months(date: NaiveDate, months: i32) -> Option<NaiveDate> {
    let total = date.year() * 12 + (date.month() as i32 - 1) + months;
    let year = total.div_euclid(12);
    let month = (total.rem_euclid(12) + 1) as u32;
    let day = date.day().min(days_in_month(year, month));
    NaiveDate::from_ymd_opt(year, month, day)
}

fn apply_duration(
    mut base: ParsedDateTime,
    sign: i64,
    dur: ParsedDuration,
) -> Result<ParsedDateTime, String> {
    let n = dur.amount.checked_mul(sign).ok_or("Duration overflow")?;
    match dur.unit {
        DurationUnit::Years => {
            let months = i32::try_from(n.checked_mul(12).ok_or("Year offset overflow")?)
                .map_err(|_| "Year offset out of range")?;
            let nd = add_months(base.dt.date_naive(), months).ok_or("Date out of range")?;
            let naive = NaiveDateTime::new(nd, base.dt.time());
            base.dt = base
                .dt
                .offset()
                .from_local_datetime(&naive)
                .earliest()
                .ok_or("Date out of range")?;
        }
        DurationUnit::Months => {
            let months = i32::try_from(n).map_err(|_| "Month offset out of range")?;
            let nd = add_months(base.dt.date_naive(), months).ok_or("Date out of range")?;
            let naive = NaiveDateTime::new(nd, base.dt.time());
            base.dt = base
                .dt
                .offset()
                .from_local_datetime(&naive)
                .earliest()
                .ok_or("Date out of range")?;
        }
        DurationUnit::Weeks => {
            base.dt += Duration::try_weeks(n).ok_or("Week offset out of range")?;
        }
        DurationUnit::Days => {
            base.dt += Duration::try_days(n).ok_or("Day offset out of range")?;
        }
        DurationUnit::Hours => {
            base.dt += Duration::try_hours(n).ok_or("Hour offset out of range")?;
            base.has_time = true;
        }
        DurationUnit::Minutes => {
            base.dt += Duration::try_minutes(n).ok_or("Minute offset out of range")?;
            base.has_time = true;
        }
        DurationUnit::Seconds => {
            base.dt += Duration::try_seconds(n).ok_or("Second offset out of range")?;
            base.has_time = true;
        }
    }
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
    let bytes = input.as_bytes();
    let mut i = 0usize;
    let mut found = None;
    while i < bytes.len() {
        if input[i..].starts_with("->") {
            found = Some((i, i + 2));
        } else if matches!(bytes[i], b' ' | b'\t') {
            let rest = &input[i + 1..];
            for kw in ["to ", "TO ", "To ", "in ", "IN ", "In "] {
                if rest.starts_with(kw) {
                    found = Some((i, i + 1 + kw.len()));
                }
            }
        }
        i += 1;
    }
    match found {
        Some((end, start)) => (input[..end].trim_end(), Some(input[start..].trim())),
        None => (input.trim(), None),
    }
}

/// Attempt to evaluate `input` as an offline date/time expression.
/// Returns `None` if `input` is not a date/time expression (so normal math continues unaffected).
pub fn try_eval(input: &str, fmt: DateFormat) -> Option<Result<DateEval, String>> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (body, target_opt) = split_to_clause(trimmed);
    let first_res = parse_date_literal_prefix(body, fmt)?;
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
            && let Some(date2_res) = parse_date_literal_prefix(rhs_raw, fmt)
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
            let diff = cur.dt.signed_duration_since(d2.dt);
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
        cur = match apply_duration(cur, op, dur) {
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
            cur.dt = cur.dt.with_timezone(&Local).fixed_offset();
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
