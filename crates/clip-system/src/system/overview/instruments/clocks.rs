use super::{
    Document, Fields, Focus, Rect, Sense, Ui, WorkbenchColors, fields, proportion, readings, vec2,
    visual,
};
use crate::system::{model::Value, overview::peripherals};
use chrono::{NaiveTime, Timelike};
use egui::{RichText, Vec2};
use little_clip_core::kernel_interface::Kind;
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
    items.extend(fields(doc, &[("Set system time at boot", BOOT)]));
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
            (BOOT, BOOT),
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
const PRETIMEOUT: &str = "Watchdog pretimeout (s)";
const STATE: &str = "Watchdog kernel active state";
const NOWAYOUT: &str = "Watchdog nowayout";
const POLICY: &str = "Watchdog observation policy";
pub(super) const UNMAPPED: &str = "Legacy watchdog interface (registration unavailable)";

fn watchdog_fields(
    doc: &Document,
    snapshot: Option<f64>,
) -> Vec<(&'static str, String, &'static str)> {
    if doc.title == UNMAPPED {
        let mut cells = vec![
            ("Kernel state", "Unknown".into(), ""),
            ("Registration", "Unavailable".into(), POLICY),
        ];
        if let Kind::Character { major, minor } = doc.kind {
            cells.push(("Device number", format!("{major}:{minor}"), ""));
        }
        return cells;
    }
    let mut cells = Vec::new();
    if let Some(state) = doc.reading(STATE) {
        cells.push(("Kernel state", state.into(), STATE));
    } else if doc.selected_fact().is_none() {
        cells.push(("Kernel state", "Unknown".into(), ""));
    }
    for (caption, key) in [
        ("At observation", LEFT),
        ("Timeout", TIMEOUT),
        ("Pretimeout", PRETIMEOUT),
    ] {
        if key == LEFT && snapshot.is_none() && doc.selected_fact().is_none() {
            continue;
        }
        if let Some(seconds) = doc.observed_fact(key).and_then(|f| f.unsigned_value()) {
            let value = match (key, seconds) {
                (LEFT, _) => format!("{seconds} s left"),
                (PRETIMEOUT, 0) => "Disabled".into(),
                (PRETIMEOUT, _) => format!("{seconds} s early"),
                _ => format!("{seconds} s"),
            };
            cells.push((caption, value, key));
        }
    }
    for (name, key) in [
        ("Nowayout", NOWAYOUT),
        ("Firmware", "Watchdog firmware version"),
    ] {
        if let Some(value) = doc.reading(key) {
            cells.push((name, value.into(), key));
        }
    }
    cells
}

fn remaining(doc: &Document) -> Option<f64> {
    let (time, total) = doc.comparison_pair(LEFT, TIMEOUT)?;
    let state = doc.observed_fact(STATE)?;
    if doc.title == UNMAPPED
        || doc.last_error.is_some()
        || state.display_value() != "active"
        || state.source.parent() != time.source.parent()
        || state.observed_generation != time.observed_generation
        || state
            .observed_generation
            .is_some_and(|generation| generation != doc.generation)
    {
        return None;
    }
    let (time, total) = (time.unsigned_value()?, total.unsigned_value()?);
    (total != 0 && time <= total).then(|| time as f64 / total as f64)
}

/// The scale is in seconds remaining, so the pretimeout is measured from zero.
fn snapshot_bar(ui: &Ui, rect: Rect, doc: &Document, fraction: f64, c: WorkbenchColors) -> bool {
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    proportion(&painter, rect, fraction, c);
    if let Some((before, total)) = doc.comparison_pair(PRETIMEOUT, TIMEOUT)
        && let (Some(before), Some(total)) = (before.unsigned_value(), total.unsigned_value())
        && before > 0
        && before < total
    {
        let x = rect.left() + rect.width() * (before as f32 / total as f32);
        painter.vline(x, rect.y_range(), (3.0, c.panel));
        painter.vline(x, rect.y_range(), (1.5, c.text_primary));
        return true;
    }
    false
}

pub(super) fn watchdog_strip(ui: &mut Ui, rect: Rect, doc: &Document, c: WorkbenchColors) -> bool {
    let snapshot = remaining(doc);
    let mut fields = watchdog_fields(doc, snapshot);
    if doc.title == UNMAPPED {
        fields.extend(
            visual::access_readings(doc)
                .into_iter()
                .map(|(name, value, key)| (name, value.into(), key)),
        );
    }
    peripherals::cells(ui, rect, c, fields.len(), |ui, mut cell, index| {
        let (name, value, key) = &fields[index];
        if *key == LEFT
            && let Some(fraction) = snapshot
        {
            let (text, bar) = cell.split_top_bottom_at_y(cell.bottom() - 5.0);
            snapshot_bar(ui, bar.shrink2(vec2(6.0, 1.0)), doc, fraction, c);
            cell = text;
        }
        peripherals::pair(ui, cell, c, name, value);
    });
    !fields.is_empty()
}

fn timer_context(ui: &mut Ui, doc: &Document, c: WorkbenchColors, snapshot: Option<f64>) {
    if let Some(fraction) = snapshot {
        let (bounds, _) = ui.allocate_exact_size(vec2(ui.available_width(), 14.0), Sense::hover());
        let marked = snapshot_bar(ui, bounds, doc, fraction, c);
        ui.weak(if marked {
            "Snapshot from zero to timeout. The mark shows how much time remains at pretimeout."
        } else {
            "Time left at the last observation, from zero to the configured timeout."
        });
    } else if doc.reading(STATE) == Some("inactive") {
        ui.label("The kernel reports an inactive watchdog. The hardware may still be running.");
    }
    if matches!(
        doc.observed_fact(NOWAYOUT)
            .and_then(|f| f.semantic.as_ref()),
        Some(Value::Boolean(true))
    ) {
        ui.label("Nowayout prevents software from stopping this timer once it starts.");
    }
}

pub(super) fn watchdog(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    if let Kind::Character { major, minor } = doc.kind
        && let Some(registration) = doc
            .relations
            .iter()
            .find(|r| r.label == "Legacy watchdog core registration")
        && let Some(name) = registration.target.file_name()
    {
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("Legacy interface · {major}:{minor}"));
            ui.weak("Registered as");
            focus.link(ui, doc, &registration.target, &name.to_string_lossy());
        });
    }
    let snapshot = remaining(doc);
    let fields = watchdog_fields(doc, snapshot);
    let readings: Vec<_> = fields
        .iter()
        .map(|(name, value, key)| (*name, value.as_str(), *key))
        .collect();
    visual::metrics(ui, c, focus, &readings);
    if doc.title == UNMAPPED {
        ui.colored_label(c.warning, "No matching watchdog registration was visible in sysfs. This node alone cannot establish whether a timer is running.");
    } else {
        timer_context(ui, doc, c, snapshot);
    }
    ui.separator();
    ui.strong("Why the device stays unopened");
    ui.label("A watchdog can reset the system if keepalives stop. Opening its device can start the timer. Files reads metadata only.");
    if doc.observed_fact(POLICY).is_some() && ui.link("Inspection policy").clicked() {
        focus.query = POLICY.into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::{
        model::Fact,
        overview::testing::{full_strips, panel},
        retained_provenance_fixture,
    };
    use egui_kittest::kittest::Queryable;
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

    fn watchdog_fixture() -> Document {
        let mut doc = retained_provenance_fixture();
        doc.title = "Watchdog metadata (device unopened)".into();
        doc.kind = Kind::Character {
            major: 10,
            minor: 130,
        };
        doc.path = "/fixture/watchdog".into();
        let root = Path::new("/fixture/watchdog0");
        let mut nowayout = Fact::text(NOWAYOUT, "Set", root.join("nowayout"));
        nowayout.semantic = Some(Value::Boolean(true));
        doc.facts = vec![
            Fact::text(STATE, "active", root.join("state")),
            Fact::counter(LEFT, 8, &root.join("timeleft"), "timer"),
            Fact::counter(TIMEOUT, 30, &root.join("timeout"), "timer"),
            Fact::counter(PRETIMEOUT, 4, &root.join("pretimeout"), "timer"),
            nowayout,
            Fact::text(POLICY, "Metadata only", root.into()),
        ];
        for (key, value) in [("Permissions", "0600"), ("Owner", "0:0")] {
            let mut fact = Fact::text(key, value, doc.path.clone());
            fact.interface = true;
            doc.facts.push(fact);
        }
        doc.stamp_fact_generations();
        doc
    }

    #[test]
    fn watchdog_snapshot_and_policy_open_their_own_fields() {
        let doc = watchdog_fixture();
        for width in [254., 760.] {
            let mut ui = panel(&doc, width);
            ui.run();
            ui.get_by_label_contains("Nowayout prevents software");
            ui.get_by_label_contains("Inspect At observation · 8 s left")
                .click();
            ui.run();
            assert_eq!(ui.state().query, LEFT);
            ui.get_by_label("Inspection policy").click();
            ui.run();
            assert_eq!(ui.state().query, POLICY);
        }
    }

    #[test]
    fn only_active_watchdog_strips_draw_a_timer_and_missing_registration_keeps_permissions() {
        let active = watchdog_fixture();
        let mut inactive = active.clone();
        inactive.facts[0].value = Some("inactive".into());
        let mut missing = active.clone();
        missing.title = UNMAPPED.into();
        missing.facts.retain(|f| f.interface || f.label == POLICY);
        for (doc, state) in [
            (&active, "active"),
            (&inactive, "inactive"),
            (&missing, "Unknown"),
        ] {
            for frame in full_strips(doc, [42., 175., 760.]) {
                let timer = frame.shapes.iter().any(
                    |s| matches!(&s.shape, egui::Shape::Rect(r) if r.fill == frame.colors.accent),
                );
                assert_eq!(timer, frame.rect.width() == 760. && state == "active");
                if frame.rect.width() == 760. {
                    assert!(frame.labels.iter().any(|text| text == state));
                    assert_eq!(
                        frame.labels.iter().any(|text| text == "8 s left"),
                        state == "active"
                    );
                }
            }
        }
        let mut ui = panel(&missing, 280.);
        ui.run();
        ui.get_by_label_contains("No matching watchdog registration");
        assert!(ui.query_by_label_contains("inactive").is_none());
        ui.get_by_label_contains("Inspect Permissions · 0600")
            .click();
        ui.run();
        assert_eq!(ui.state().query, "Permissions");
    }
}
