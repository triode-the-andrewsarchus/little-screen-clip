use super::{
    Document, Fields, Focus, Rect, Sense, Ui, WorkbenchColors, fields, proportion, readings, vec2,
    visual,
};
use chrono::{NaiveTime, Timelike};
use egui::{RichText, Vec2};
use std::f32::consts::{FRAC_PI_2, TAU};

const CALENDAR: &str = "RTC calendar snapshot (timezone unspecified)";
const RTC_TIME: &str = "RTC time (timezone unspecified)";
const EPOCH: &str = "RTC seconds since epoch";
const BOOT: &str = "Provided system time at boot";

struct Calendar<'a> {
    time: Option<&'a str>,
    date: Option<&'a str>,
    source: &'static str,
}

impl<'a> Calendar<'a> {
    fn read(doc: &'a Document) -> Self {
        // Prefer one calendar derived from a single epoch observation. The
        // date and time attributes can straddle a day boundary.
        if let Some((date, time)) = doc.reading(CALENDAR).and_then(|s| s.split_once(' ')) {
            return Self {
                date: Some(date),
                time: Some(time),
                source: EPOCH,
            };
        }
        Self {
            time: doc.reading(RTC_TIME),
            date: doc.reading("RTC date"),
            source: "Separate RTC attributes",
        }
    }

    fn dial(&self, ui: &Ui, rect: Rect, c: WorkbenchColors) -> bool {
        let Some(t) = self
            .time
            .and_then(|s| NaiveTime::parse_from_str(s, "%H:%M:%S").ok())
        else {
            return false;
        };
        let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let r = rect.width().min(rect.height()) / 2.0 - 2.0;
        let center = rect.center();
        let direction = |f: f32| Vec2::angled(f * TAU - FRAC_PI_2) * r;
        p.circle_filled(center, r, c.recessed);
        p.circle_stroke(center, r, (1.0, c.border));
        for tick in 0..60 {
            let major = tick % 5 == 0;
            if r < 30.0 && !major {
                continue;
            }
            let d = direction(tick as f32 / 60.0);
            let (length, stroke) = if major {
                (0.78, (1.5, c.text_secondary))
            } else {
                (0.9, (1.0, c.border))
            };
            p.line_segment([center + d * length, center + d * 0.96], stroke);
        }
        let second = t.second() as f32 / 60.0;
        let minute = (t.minute() as f32 + second) / 60.0;
        let hour = (t.hour12().1 as f32 + minute) / 12.0;
        let stroke = (r * 0.05).clamp(1.4, 3.0);
        for (angle, length, width, color) in [
            (hour, 0.49, stroke * 1.4, c.text_primary),
            (minute, 0.69, stroke, c.text_primary),
            (second, 0.82, 1.5, c.accent),
        ] {
            p.line_segment([center, center + direction(angle) * length], (width, color));
        }
        p.circle_filled(center, stroke, c.accent);
        true
    }
}

pub(super) fn rtc_strip(
    ui: &mut Ui,
    rect: &mut Rect,
    doc: &Document,
    c: WorkbenchColors,
) -> Fields {
    let calendar = Calendar::read(doc);
    let mut items = Vec::new();
    if rect.width() >= 196.0 {
        let (clock, body) = rect.split_left_right_at_x(rect.left() + rect.height());
        if calendar.dial(ui, clock, c) {
            rect.min.x = body.left() + 4.0;
        }
    }
    if let Some(time) = calendar.time {
        items.push(("RTC time · zone unspecified", time.to_owned()));
    }
    if let Some(date) = calendar.date {
        items.push(("RTC date", date.to_owned()));
    }
    items.extend(fields(doc, &[("System time at boot", BOOT)]));
    if let Some(alarm) = doc.observed_raw("Wake alarm") {
        let display = if alarm.is_empty() {
            "None reported".into()
        } else {
            format!("{alarm} s since epoch")
        };
        items.push(("Wake alarm", display));
    }
    items
}

pub(super) fn rtc(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    let calendar = Calendar::read(doc);
    ui.horizontal(|ui| {
        if ui.available_width() >= 325.0 {
            let dial = Rect::from_min_size(ui.next_widget_position(), Vec2::splat(128.0));
            if calendar.dial(ui, dial, c) {
                ui.allocate_rect(dial, Sense::hover())
                    .on_hover_text(calendar.source);
                ui.add_space(9.0);
            }
        }
        ui.vertical(|ui| {
            ui.label("RTC time · timezone unspecified");
            ui.label(
                RichText::new(calendar.time.unwrap_or("Unavailable"))
                    .monospace()
                    .size(31.0),
            );
            if let Some(date) = calendar.date {
                ui.heading(format!("RTC date   {date}"));
            }
            ui.weak(format!("Source · {}", calendar.source));
        });
    });
    ui.separator();
    readings(
        ui,
        doc,
        c,
        focus,
        &[
            (EPOCH, EPOCH),
            ("System time at boot", BOOT),
            ("Adjustment · ppb", "RTC clock adjustment (ppb)"),
        ],
    );
    if let Some(alarm) = doc.reading("RTC wake-alarm observation") {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Wake alarm");
            ui.label(alarm);
        });
    }
    ui.weak("The hardware clock can differ from system time. The dial shows the last observation.");
    if ui.small_button("Show clock fields").clicked() {
        focus.query = "clock".into();
    }
}

const ADJUST: &str = "Maximum frequency adjustment";
const PPS_HOST: &str = "PPS-to-host capability";
const PORTS: &[(&str, &str)] = &[
    ("Timestamp inputs", "External timestamp channel count"),
    ("Periodic outputs", "Periodic output capability count"),
    ("Programmable pins", "Programmable pin count"),
    ("Alarms", "Alarm capability count"),
];

pub(super) fn ptp_strip(doc: &Document) -> Fields {
    let mut cells = fields(doc, PORTS);
    cells.extend(fields(
        doc,
        &[("PPS to host", PPS_HOST), ("Adjustment limit", ADJUST)],
    ));
    cells
}

pub(super) fn ptp(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    readings(
        ui,
        doc,
        c,
        focus,
        &[(ADJUST, ADJUST), ("PPS to host", PPS_HOST)],
    );
    let rows: Vec<_> = PORTS
        .iter()
        .filter_map(|&(name, key)| {
            let fact = doc.observed_fact(key)?;
            Some((name, fact.unsigned_value()? as f64, fact.display_value()))
        })
        .collect();
    if !rows.is_empty() {
        ui.separator();
        ui.strong("Hardware capabilities");
        let max = rows.iter().map(|s| s.1).fold(0.0, f64::max);
        visual::measures(ui, c, &rows, max);
    }
    if let Some((configured, limit)) = doc
        .comparison_pair(
            "Configured virtual-clock count",
            "Virtual-clock count limit",
        )
        .and_then(|(v, l)| v.unsigned_value().zip(l.unsigned_value()))
    {
        ui.separator();
        ui.label(format!(
            "Virtual clocks   {configured} configured   ·   limit {limit}"
        ));
        if limit > 0 && configured <= limit {
            let (bounds, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 10.0), Sense::hover());
            proportion(ui.painter(), bounds, configured as f64 / limit as f64, c);
        }
    }
    ui.weak("Counts describe available features. Synchronization and active signals require separate evidence.");
    if ui.small_button("Show clock capabilities").clicked() {
        focus.query = "count".into();
    }
}

const ASSERT: &str = "Stored assert timestamp/sequence";
const CLEAR: &str = "Stored clear timestamp/sequence";
const MODE: &str = "Supported PPS mode bits (hex)";
const ECHO: &str = "PPS echo capability";

pub(super) fn pps_strip(doc: &Document) -> Fields {
    [("Stored assert", ASSERT), ("Stored clear", CLEAR)]
        .into_iter()
        .filter_map(|(label, key)| {
            let value = doc.reading(key)?;
            let display = value.strip_suffix(" (stored snapshot)").unwrap_or(value);
            Some((label, display.to_owned()))
        })
        .collect()
}

pub(super) fn pps(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    readings(
        ui,
        doc,
        c,
        focus,
        &[
            ("PPS source name", "PPS source name"),
            ("PPS mode bits (hex)", MODE),
            ("Echo capability", ECHO),
        ],
    );
    for (label, key) in [
        ("Stored assert timestamp", ASSERT),
        ("Stored clear timestamp", CLEAR),
    ] {
        ui.separator();
        ui.strong(label);
        if let Some(display) = doc.reading(key) {
            ui.label(RichText::new(display).monospace().size(16.0));
        } else {
            ui.weak("No current observation");
        }
    }
    ui.weak("These snapshots are read separately. A zero or empty timestamp leaves synchronization unknown.");
}

const LEFT: &str = "Watchdog time left (s)";
const TIMEOUT: &str = "Watchdog timeout (s)";
const STATE: &str = "Watchdog kernel active state";
const TIMES: &[(&str, &str)] = &[
    ("Time left · s", LEFT),
    ("Timeout · s", TIMEOUT),
    ("Pretimeout · s", "Watchdog pretimeout (s)"),
];

pub(super) fn watchdog_strip(doc: &Document) -> Fields {
    let mut cells = fields(doc, &[("Kernel state", STATE)]);
    cells.extend(fields(doc, TIMES));
    if cells.is_empty() && doc.title.starts_with("Legacy watchdog") {
        cells.push((
            "Registration unavailable",
            "Legacy interface · unopened".into(),
        ));
    }
    cells
}

fn remaining(doc: &Document) -> Option<f64> {
    let (time, total) = doc.comparison_pair(LEFT, TIMEOUT)?;
    let state = doc.observed_fact(STATE)?;
    if state.display_value() != "active"
        || state.source.parent() != time.source.parent()
        || state.observed_generation != time.observed_generation
    {
        return None;
    }
    let (time, total) = (time.unsigned_value()?, total.unsigned_value()?);
    (total != 0 && time <= total).then(|| time as f64 / total as f64)
}

pub(super) fn watchdog(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    if doc.title.starts_with("Legacy watchdog") {
        ui.colored_label(c.warning, "No matching kernel registration was available.");
    }
    readings(
        ui,
        doc,
        c,
        focus,
        &[
            ("Kernel active state", STATE),
            ("Nowayout", "Watchdog nowayout"),
            ("Firmware", "Watchdog firmware version"),
        ],
    );
    readings(ui, doc, c, focus, TIMES);
    if let Some(fraction) = remaining(doc) {
        let (bounds, _) = ui.allocate_exact_size(vec2(ui.available_width(), 14.0), Sense::hover());
        proportion(ui.painter(), bounds, fraction, c);
        ui.weak("Remaining time at the observation, relative to the configured timeout.");
    }
    ui.weak("An inactive kernel state cannot confirm that the hardware has stopped. The watchdog stays unopened.");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::{model::Fact, retained_provenance_fixture};
    use std::path::Path;

    #[test]
    fn epoch_snapshot_avoids_combining_two_reads_across_midnight() {
        let mut doc = retained_provenance_fixture();
        doc.facts = vec![
            Fact::text("RTC date", "2026-12-31", "/fixture/date".into()),
            Fact::text(RTC_TIME, "00:00:00", "/fixture/time".into()),
            Fact::text(
                CALENDAR,
                "2027-01-01 00:00:01",
                "/fixture/since_epoch".into(),
            ),
        ];
        let display = Calendar::read(&doc);
        assert_eq!(display.date, Some("2027-01-01"));
        assert_eq!(display.time, Some("00:00:01"));
        assert_eq!(display.source, EPOCH);
        doc.facts[2].retained = true;
        let split = Calendar::read(&doc);
        assert_eq!(split.time, Some("00:00:00"));
        assert_ne!(split.source, EPOCH);
    }

    #[test]
    fn watchdog_time_left_requires_an_active_report_and_comparable_metadata() {
        let mut doc = retained_provenance_fixture();
        doc.facts = vec![
            Fact::text(STATE, "active", "/first/state".into()),
            Fact::counter(LEFT, 8, Path::new("/first/timeleft"), "timer"),
            Fact::counter(TIMEOUT, 16, Path::new("/first/timeout"), "timer"),
        ];
        assert_eq!(remaining(&doc), Some(0.5));
        doc.facts[0].value = Some("inactive".into());
        assert_eq!(remaining(&doc), None);
        doc.facts[0].value = Some("active".into());
        doc.facts[2].observed_generation = Some(18);
        assert_eq!(remaining(&doc), None);
        doc.facts[2] = Fact::counter(TIMEOUT, 6, Path::new("/first/timeout"), "timer");
        assert_eq!(remaining(&doc), None);
        doc.facts[2] = Fact::counter(TIMEOUT, 16, Path::new("/second/timeout"), "timer");
        assert_eq!(remaining(&doc), None);
        doc.facts[2].source = "/first/timeout".into();
        doc.facts[0].retained = true;
        assert_eq!(remaining(&doc), None);
    }
}
