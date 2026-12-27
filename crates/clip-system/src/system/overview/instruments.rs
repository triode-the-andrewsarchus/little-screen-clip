//! Clock and power observations. Every view is drawn from the accepted document.
mod clocks;
mod radio;

use super::{Document, Fact, Focus, Value, proportion, visual};
use crate::system::{
    proc_reports,
    strip::{draw_fields, line, map_panel},
};
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{Rect, Sense, Ui, vec2};

#[derive(Clone, Copy)]
enum Instrument {
    Rtc,
    Watchdog,
    Ptp,
    Pps,
    Radio,
    Runtime,
    Profile,
}

const STATE: &str = "Runtime power state";
const ACTIVE: &str = "Runtime active time";
const SUSPENDED: &str = "Runtime suspended time";
const POLICY: &str = "Runtime PM policy";
const PROFILE: &str = "Current platform profile";
const CHOICES: &str = "Available platform profiles";

impl Instrument {
    fn from_doc(doc: &Document) -> Option<Self> {
        if doc.topology.as_ref().is_some_and(|t| t.retained) {
            return None;
        }
        // Coalesced access aliases can retain an interface-specific title.
        // Use the registered topology and its scoped observations first.
        if let Some(tree) = &doc.topology {
            match tree.heading.as_str() {
                "Clock/watchdog relationships"
                    if doc.observed_fact("RTC observation policy").is_some() =>
                {
                    return Some(Self::Rtc);
                }
                "Clock/watchdog relationships"
                    if doc.observed_fact("Watchdog observation policy").is_some() =>
                {
                    return Some(Self::Watchdog);
                }
                "Precision clock/source relationships" => {
                    return match tree.nodes.last()?.label.as_str() {
                        "PTP clock capabilities" => Some(Self::Ptp),
                        "Stored PPS observations" => Some(Self::Pps),
                        _ => None,
                    };
                }
                _ => {}
            }
        }
        match doc.title.as_str() {
            "RTC clock metadata" | "RTC attribute" => Some(Self::Rtc),
            "Watchdog metadata (device unopened)"
            | "Watchdog attribute"
            | "Legacy watchdog interface (registration unavailable)" => Some(Self::Watchdog),
            "PTP clock capabilities" => Some(Self::Ptp),
            "Stored PPS observations" => Some(Self::Pps),
            "Radio block state" | "RFkill access stream (unopened)" => Some(Self::Radio),
            "Device power management object" | "Device power management attribute" => {
                Some(Self::Runtime)
            }
            "Platform profile observations" => Some(Self::Profile),
            _ => None,
        }
    }

    fn title(self, doc: &Document) -> String {
        let (label, key) = match self {
            Self::Rtc => ("RTC", "Clock identity"),
            Self::Watchdog => ("Watchdog", "Watchdog identity"),
            Self::Ptp => ("PTP hardware clock", "PTP clock friendly name"),
            Self::Pps => ("Stored PPS snapshots", "PPS source name"),
            Self::Profile => ("Platform profile", "Profile provider"),
            Self::Radio => return radio::title(doc),
            Self::Runtime => {
                let root = if doc.interface_directory {
                    Some(doc.path.as_path())
                } else {
                    doc.path.parent()
                };
                let device = root
                    .and_then(|r| r.parent()?.file_name())
                    .unwrap_or_default()
                    .to_string_lossy();
                return format!("Runtime power · {device}");
            }
        };
        let name = doc
            .reading(key)
            .or_else(|| doc.topology.as_ref()?.summary.split(" · ").next());
        name.map_or_else(|| label.into(), |name| format!("{label} · {name}"))
    }
}

pub(super) fn headline(doc: &Document) -> Option<String> {
    if let Some(data) = &doc.telemetry {
        use crate::system::telemetry::Kind;
        let name = data.root.file_name()?.to_string_lossy();
        return match data.kind {
            Kind::Led => Some(format!("LED · {name}")),
            Kind::Backlight => Some(format!("Backlight · {name}")),
            Kind::Regulator => Some(format!("Regulator · {name}")),
            Kind::Powercap => Some(format!("Powercap · {name}")),
            Kind::Thermal if doc.observed_attribute(&data.root, "cur_state").is_some() => {
                let kind = doc
                    .observed_attribute(&data.root, "type")
                    .map(Fact::display_value)
                    .unwrap_or("Cooling");
                Some(format!("{kind} · {name}"))
            }
            _ => None,
        };
    }
    Instrument::from_doc(doc).map(|kind| kind.title(doc))
}

pub(super) fn strip(ui: &mut Ui, rect: Rect, doc: &Document, c: WorkbenchColors) -> bool {
    let Some(kind) = Instrument::from_doc(doc) else {
        return false;
    };
    let mut rect = rect;
    let fields = match kind {
        Instrument::Rtc => clocks::rtc_strip(ui, &mut rect, doc, c),
        Instrument::Ptp => clocks::ptp_strip(doc),
        Instrument::Pps => clocks::pps_strip(doc),
        Instrument::Watchdog => clocks::watchdog_strip(doc),
        Instrument::Radio => return radio::strip(ui, rect, doc, c),
        Instrument::Runtime => runtime_strip(doc),
        Instrument::Profile => fields(
            doc,
            &[("Current profile", PROFILE), ("Alternatives", CHOICES)],
        ),
    };
    let cells: Vec<_> = fields
        .into_iter()
        .map(|(name, value)| (name, value, c.text_primary))
        .collect();
    if cells.is_empty() {
        return false;
    }
    map_panel(ui, rect, c, None);
    draw_fields(ui, rect.shrink2(vec2(7.0, 1.0)), &cells, c);
    true
}

pub(super) fn inspector(
    ui: &mut Ui,
    doc: &Document,
    c: WorkbenchColors,
    focus: &mut Focus,
) -> bool {
    let Some(kind) = Instrument::from_doc(doc) else {
        return false;
    };
    visual::panel(ui, c, |ui| {
        ui.heading(kind.title(doc));
        match kind {
            Instrument::Rtc => clocks::rtc(ui, doc, c, focus),
            Instrument::Ptp => clocks::ptp(ui, doc, c, focus),
            Instrument::Pps => clocks::pps(ui, doc, c, focus),
            Instrument::Watchdog => clocks::watchdog(ui, doc, c, focus),
            Instrument::Radio => radio::inspector(ui, doc, c, focus),
            Instrument::Runtime => runtime(ui, doc, c, focus),
            Instrument::Profile => profile(ui, doc, c, focus),
        }
    });
    true
}

type Fields = Vec<(&'static str, String)>;

fn fields(doc: &Document, keys: &[(&'static str, &str)]) -> Fields {
    keys.iter()
        .filter_map(|&(name, key)| Some((name, doc.reading(key)?.into())))
        .collect()
}

fn readings(
    ui: &mut Ui,
    doc: &Document,
    c: WorkbenchColors,
    focus: &mut Focus,
    keys: &[(&str, &str)],
) {
    let items: Vec<_> = keys
        .iter()
        .filter_map(|&(name, key)| Some((name, doc.reading(key)?, key)))
        .collect();
    visual::metrics(ui, c, focus, &items);
}

fn duration(fact: &Fact) -> Option<(f64, String)> {
    let Value::Measurement { value, unit } = fact.semantic.as_ref()? else {
        return None;
    };
    if unit != "ms" || !value.is_finite() || *value < 0.0 {
        return None;
    }
    let display = if *value >= 1000.0 {
        let milliseconds = *value as u64;
        format!(
            "{}.{:03}",
            proc_reports::elapsed(milliseconds / 1000),
            milliseconds % 1000
        )
    } else {
        fact.display_value().into()
    };
    Some((*value, display))
}

fn runtime_strip(doc: &Document) -> Fields {
    if let Some(fact) = doc
        .selected_fact()
        .filter(|f| !f.retained && f.outcome == super::Outcome::Observed)
        && matches!(
            fact.label.as_str(),
            ACTIVE | SUSPENDED | "Total wakeup processing time"
        )
        && let Some((amount, display)) = duration(fact)
    {
        let detail = if amount == 0.0 {
            "No time recorded".into()
        } else {
            display
        };
        return vec![
            ("Accumulated time", detail),
            ("Scope", "Includes earlier intervals".into()),
        ];
    }
    fields(
        doc,
        &[
            ("Kernel state", STATE),
            ("Policy", POLICY),
            ("Active time", ACTIVE),
            ("Suspended time", SUSPENDED),
            ("Autosuspend", "Autosuspend delay"),
            ("Wakeup", "Wakeup policy"),
        ],
    )
}

fn runtime(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    readings(
        ui,
        doc,
        c,
        focus,
        &[
            ("Kernel state", STATE),
            ("Policy", POLICY),
            ("Autosuspend delay", "Autosuspend delay"),
            ("Wakeup policy", "Wakeup policy"),
        ],
    );
    if doc.reading(STATE) == Some("unsupported") {
        ui.colored_label(c.warning, "Runtime power management is unsupported for this device. The policy can still be listed.");
    }
    if let Some((active, suspended)) = doc
        .comparison_pair(ACTIVE, SUSPENDED)
        .and_then(|(a, s)| duration(a).zip(duration(s)))
    {
        ui.separator();
        ui.strong("Accumulated time");
        visual::distribution(
            ui,
            &[
                ("Active", active.0, &active.1, c.accent),
                ("Suspended", suspended.0, &suspended.1, c.text_secondary),
            ],
        );
        if active.0 + suspended.0 == 0.0 {
            ui.weak("No time recorded in either state.");
        } else {
            ui.weak(
                "The counters include earlier intervals. Their shares describe recorded time only.",
            );
        }
    } else if let Some(fact) = doc
        .selected_fact()
        .filter(|f| !f.retained && f.outcome == super::Outcome::Observed)
        && let Some((amount, display)) = duration(fact)
    {
        if amount >= 1000.0 {
            ui.heading(display);
            ui.weak("Hours, minutes, seconds and milliseconds");
        } else if amount == 0.0 {
            ui.weak(
                "No time recorded. A zero counter alone cannot establish the current power state.",
            );
        }
        if let Some(parent) = fact.source.parent() {
            focus.link(ui, doc, parent, "Inspect runtime power policy and counters");
        }
    } else {
        readings(
            ui,
            doc,
            c,
            focus,
            &[("Active time", ACTIVE), ("Suspended time", SUSPENDED)],
        );
    }
    readings(
        ui,
        doc,
        c,
        focus,
        &[
            ("PM enabled", "Runtime PM enabled state"),
            ("Usage count", "Runtime PM usage count"),
            ("Children", "Runtime PM children usage count"),
            ("Wakeup events", "Signaled wakeup events"),
            ("Wakeup processing", "Total wakeup processing time"),
        ],
    );
    if doc.interface_directory && ui.small_button("Runtime fields").clicked() {
        focus.query = "Runtime".into();
    }
}

fn profile(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    readings(ui, doc, c, focus, &[("Current profile", PROFILE)]);
    if let Some(Value::Selection { available, .. }) = doc
        .observed_fact(CHOICES)
        .and_then(|fact| fact.semantic.as_ref())
    {
        ui.strong("Advertised choices");
        ui.horizontal_wrapped(|ui| {
            for name in available {
                if Some(name.as_str()) == doc.reading(PROFILE) {
                    ui.colored_label(c.accent, format!("{name} · current"));
                } else {
                    ui.label(name);
                }
            }
        });
    }
    ui.weak("The provider reports the selected profile. Hardware behavior depends on firmware and policy.");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::retained_provenance_fixture;
    use egui::pos2;
    use little_clip_core::{config::WorkbenchAppearance, palette::AppPalette};

    #[test]
    fn runtime_conversions_accept_only_nonnegative_milliseconds() {
        let mut fact = Fact::text(
            ACTIVE,
            "1234 ms",
            "/device/power/runtime_active_time".into(),
        );
        for (value, unit, display) in [
            (1234.0, "ms", Some("00:00:01.234")),
            (86400001.0, "ms", Some("1d 00:00:00.001")),
            (1234.0, "s", None),
            (-1.0, "ms", None),
            (f64::NAN, "ms", None),
        ] {
            fact.semantic = Some(Value::Measurement {
                value,
                unit: unit.into(),
            });
            assert_eq!(duration(&fact).map(|(_, s)| s).as_deref(), display);
        }
    }

    #[test]
    fn rtc_strip_clips_the_dial_and_text_in_both_themes() {
        let mut doc = retained_provenance_fixture();
        doc.title = "RTC clock metadata".into();
        doc.facts = vec![
            Fact::text("Clock identity", "fixture", "/fixture/name".into()),
            Fact::text(
                "RTC time (timezone unspecified)",
                "23:04:12",
                "/fixture/time".into(),
            ),
            Fact::text("RTC date", "2026-12-27", "/fixture/date".into()),
        ];
        assert_eq!(headline(&doc).as_deref(), Some("RTC · fixture"));
        // A passive alias can retain the interface title after cache composition.
        doc.title = "Character device 249:0".into();
        doc.topology = Some(crate::system::buses::Topology::new(
            "Clock/watchdog relationships",
            "rtc0".into(),
        ));
        assert_eq!(headline(&doc), None);
        doc.facts.push(Fact::text(
            "RTC observation policy",
            "fixture",
            "/fixture".into(),
        ));
        assert_eq!(headline(&doc).as_deref(), Some("RTC · fixture"));
        for appearance in [WorkbenchAppearance::Dark, WorkbenchAppearance::Light] {
            let palette = AppPalette::for_appearance(appearance);
            let c = WorkbenchColors::from_palette(&palette);
            for width in [42.0, 170.0, 640.0] {
                let rect = Rect::from_min_size(pos2(10.0, 15.0), vec2(width, 42.0));
                let frame = clip_ui::test_support::run_frame(
                    &egui::Context::default(),
                    Default::default(),
                    |ctx| {
                        ctx.root_ui(|ui| assert!(strip(ui, rect, &doc, c)));
                    },
                );
                let mut dial = false;
                for shape in frame.shapes {
                    match shape.shape {
                        egui::Shape::Text(_) => assert!(rect.contains_rect(shape.clip_rect)),
                        egui::Shape::Circle(_) => {
                            dial = true;
                            assert!(rect.contains_rect(shape.clip_rect));
                        }
                        _ => {}
                    }
                }
                assert_eq!(dial, width == 640.0);
            }
        }
    }
}
