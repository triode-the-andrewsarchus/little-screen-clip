//! Short, comparable captions from one already accepted observation.
use super::{Document, Fact, Outcome, Section, Value};
use crate::system::{
    buses::numbered,
    network::traffic::{RX, TX},
    strip::line,
};
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{Rect, Ui, pos2, vec2};
use little_clip_core::file_inventory::format_size;

#[derive(Debug)]
enum Indicator {
    None,
    Connection(Option<bool>),
    Fraction(f64),
}

#[derive(Debug)]
struct Readout {
    label: String,
    value: String,
    indicator: Indicator,
    query: String,
}

impl Readout {
    fn text(label: &str, value: &str, query: &str) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            indicator: Indicator::None,
            query: query.into(),
        }
    }

    fn cell(&self, ui: &mut Ui, rect: Rect, colors: WorkbenchColors) {
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        painter.rect_filled(rect, 3.0, colors.panel);
        let large = rect.height() >= 54.0;
        let mut inside = rect.shrink2(vec2(7.0, 2.0));
        match self.indicator {
            Indicator::Connection(connected) => {
                let color = match connected {
                    Some(true) => colors.accent,
                    Some(false) => colors.text_secondary,
                    None => colors.warning,
                };
                let point = pos2(inside.left() + 4.0, inside.top() + inside.height() * 0.24);
                if connected == Some(true) {
                    painter.circle_filled(point, 4.0, color);
                } else {
                    painter.circle_stroke(point, 3.5, (1.4, color));
                }
                inside.min.x += 13.0;
            }
            Indicator::Fraction(fraction) => {
                let bar =
                    Rect::from_min_max(pos2(inside.left(), inside.bottom() - 4.0), inside.max);
                super::proportion(&painter, bar, fraction, colors);
                inside.max.y -= 5.0;
            }
            Indicator::None => {}
        }
        let (caption, reading) = inside.split_top_bottom_at_fraction(0.46);
        line(
            ui,
            caption,
            &self.label,
            if large { 13.0 } else { 11.5 },
            colors.text_secondary,
        );
        line(
            ui,
            reading,
            &self.value,
            if large { 17.0 } else { 14.0 },
            colors.text_primary,
        );
    }
}

/// Pair only typed, successful sibling fields. A local control is never
/// interpreted as the effective allowance at the root of a hierarchy.
/// The last element is a filter that reveals both sides of the comparison.
type Pair = (&'static str, &'static str, &'static str, &'static str);
const RAM: Pair = ("Available RAM", "Available RAM", "Total RAM", "RAM");
const PAIRS: &[Pair] = &[
    (
        "Memory",
        "Memory usage including descendants",
        "Local hard memory limit",
        "memory",
    ),
    (
        "Swap",
        "Swap usage including descendants",
        "Local swap limit",
        "swap",
    ),
    (
        "Tasks",
        "Current task count including descendants",
        "Local task limit",
        "task",
    ),
    (
        "Data · logical",
        "data Logical used",
        "data Logical allocated",
        "data Logical",
    ),
    (
        "Metadata · logical",
        "metadata Logical used",
        "metadata Logical allocated",
        "metadata Logical",
    ),
    (
        "System · logical",
        "system Logical used",
        "system Logical allocated",
        "system Logical",
    ),
    (
        "Configured duty · ns",
        "PWM configured duty (ns)",
        "PWM configured period (ns)",
        "PWM configured",
    ),
    (
        "Time left · s",
        "Watchdog time left (s)",
        "Watchdog timeout (s)",
        "Watchdog time",
    ),
    (
        "PCIe lanes",
        "Negotiated link width",
        "Maximum link width",
        "link width",
    ),
    RAM,
    ("Free swap", "Free swap", "Total swap", "swap"),
];

/// Avoid rounding small amounts to zero or a nearly full allocation to 100%.
pub(in crate::system) fn percentage(fraction: f64) -> String {
    let percent = 100.0 * fraction;
    if percent > 0.0 && percent < 1.0 {
        "<1%".into()
    } else if percent < 100.0 && percent > 99.0 {
        ">99%".into()
    } else if percent > 100.0 && percent < 101.0 {
        ">100%".into()
    } else {
        format!("{percent:.0}%")
    }
}

fn comparison(doc: &Document, (name, measured, reference, query): &Pair) -> Option<Readout> {
    let (current, limit) = doc.comparison_pair(measured, reference)?;
    let amount = current.unsigned_value()?;
    let local = reference.starts_with("Local ");
    let mut cell = Readout::text(name, current.value.as_deref()?, query);
    if local && matches!(&limit.semantic, Some(Value::Text(max)) if max == "max") {
        cell.label.push_str(" · no local limit");
        return Some(cell);
    }
    let maximum = limit.unsigned_value()?;
    if amount > maximum && !local {
        return None;
    }
    if *name == "Free swap" && maximum == 0 {
        cell.value = "No swap configured".into();
        return Some(cell);
    }
    cell.value = format!("{} / {}", cell.value, limit.display_value());
    if maximum > 0 {
        let fraction = amount as f64 / maximum as f64;
        cell.label.push_str(&format!(" · {}", percentage(fraction)));
        cell.indicator = Indicator::Fraction(fraction);
    }
    Some(cell)
}

impl Fact {
    pub(in crate::system) fn unsigned_value(&self) -> Option<u64> {
        match self.semantic {
            Some(Value::Integer(number)) => u64::try_from(number).ok(),
            _ => None,
        }
    }
}

impl Document {
    pub(in crate::system) fn comparison_pair(
        &self,
        measured: &str,
        reference: &str,
    ) -> Option<(&Fact, &Fact)> {
        let current = self.observed_fact(measured)?;
        let limit = self.observed_fact(reference)?;
        let parent = current.source.parent()?;
        if parent != limit.source.parent()?
            || current.observed_generation != limit.observed_generation
        {
            return None;
        }
        // A camera or sound card can expose the parent controller's PCIe link.
        // That link describes the controller, not the peripheral.
        if measured == "Negotiated link width"
            && parent != self.shared_object().unwrap_or(&self.path)
        {
            return None;
        }
        Some((current, limit))
    }

    fn monitor_name(&self, status: &Fact) -> Option<&str> {
        self.facts
            .iter()
            .find(|fact| {
                fact.label == "Monitor name"
                    && fact.source.parent() == status.source.parent()
                    && fact.observed_generation == status.observed_generation
                    && !fact.retained
                    && fact.outcome == Outcome::Observed
            })?
            .value
            .as_deref()
    }
}

fn output(doc: &Document, status: &Fact) -> Option<Readout> {
    let path = status.source.parent()?;
    let name = path.file_name()?.to_str()?;
    let (card, port) = name.split_once('-')?;
    if !numbered(card, "card") || port.is_empty() {
        return None;
    }
    let state = match status {
        f if f.retained => "Last observation",
        f if f.outcome == Outcome::Observed => f.value.as_deref().unwrap_or("Unavailable"),
        _ => "Unavailable",
    };
    let connected = match state {
        "connected" => Some(true),
        "disconnected" => Some(false),
        _ => None,
    };
    let mut cell = Readout::text(port, state, name);
    cell.indicator = Indicator::Connection(connected);
    if connected == Some(true)
        && let Some(monitor) = doc.monitor_name(status)
    {
        cell.label = format!("{port} · {state}");
        cell.value = monitor.into();
    }
    Some(cell)
}

fn outputs(doc: &Document) -> Vec<Readout> {
    let mut paths = std::collections::BTreeSet::new();
    let mut cells = doc
        .facts
        .iter()
        .filter(|f| f.source.ends_with("status") && f.label.ends_with("Connection status"))
        .filter(|f| paths.insert(&f.source))
        .filter_map(|f| output(doc, f))
        .collect::<Vec<_>>();
    cells.sort_by_key(|cell| !matches!(cell.indicator, Indicator::Connection(Some(true))));
    cells
}

// The first field identifies a family. Keep the most useful settings close
// together even when the collector discovered them in a different order.
const GROUPS: &[&[(&str, &str)]] = &[
    &[
        ("1 minute", "1 minute"),
        ("5 minutes", "5 minutes"),
        ("15 minutes", "15 minutes"),
        ("Runnable tasks", "Runnable now"),
    ],
    &[
        ("Process state", "State"),
        ("CPU usage", "CPU · one core"),
        ("Resident memory", "Resident memory"),
        ("Threads", "Threads"),
        ("Elapsed time", "Elapsed"),
    ],
    &[
        ("Uptime", "Time since boot"),
        ("Cumulative CPU idle time", "Idle · all CPUs"),
    ],
    &[("Reads", "Reads"), ("Writes", "Writes")],
    &[
        ("Interface name", "Interface"),
        ("Administrative state", "Configured"),
        ("Operational state", "Operational"),
        ("Carrier", "Carrier"),
    ],
    &[
        ("Software block", "Software block"),
        ("Hardware block", "Hardware block"),
        ("Radio identity", "Radio"),
    ],
    &[
        ("Power role", "Power role"),
        ("Data role", "Data role"),
        ("Power operation mode", "Power mode"),
        ("Orientation", "Orientation"),
    ],
    &[
        ("PCIe authorization", "PCIe authorization"),
        ("Router device name", "Router"),
        ("RX speed per lane", "RX per lane"),
        ("TX speed per lane", "TX per lane"),
    ],
    &[
        ("Supported system sleep states", "Sleep states"),
        ("Configured suspend mode", "Suspend mode"),
        ("Configured hibernation method", "Hibernation"),
    ],
    &[
        ("GPIO direction", "Direction"),
        ("GPIO logical value (active-low applies)", "Logical value"),
        ("GPIO active-low configuration", "Active low"),
        ("GPIO edge configuration", "Edge"),
    ],
    &[
        ("Array state", "Array"),
        ("RAID level", "Level"),
        ("Degraded RAID roles", "Degraded roles"),
    ],
    &[
        ("Controller state", "Controller"),
        ("Storage transport", "Transport"),
        ("Controller queues", "Queues"),
        ("Firmware revision", "Firmware"),
    ],
    &[
        ("Initialization state", "Module"),
        ("Reference count", "References"),
        ("Module version", "Version"),
        ("Module taint", "Taint"),
    ],
    &[
        ("Driver name", "Driver"),
        ("Driver bus", "Bus"),
        ("Associated module", "Module"),
    ],
    &[
        ("Ring-buffer recording", "Recording"),
        ("Configured tracer", "Tracer"),
        ("Selected trace clock", "Clock"),
    ],
    &[
        ("Connection identifier", "Connection"),
        ("Outstanding userspace requests", "Outstanding requests"),
        ("Background request limit", "Background limit"),
        ("Congestion threshold", "Congestion threshold"),
    ],
    &[
        ("Remote processor state", "Processor state"),
        ("Firmware name (kernel report)", "Reported firmware"),
        ("Recovery policy", "Recovery"),
    ],
    &[
        ("Registered channel name", "Channel"),
        ("Registered local address", "Local address"),
        ("Registered remote address", "Remote address"),
    ],
    &[
        ("SCSI host kernel state", "Host state"),
        ("SCSI host driver label", "Driver"),
        ("Host queue capacity", "Queue capacity"),
    ],
    &[
        ("Reported SATA link speed", "Reported link"),
        ("Libata SATA speed limit", "libata limit"),
        ("Exposed hardware SATA speed limit", "Hardware limit"),
    ],
    &[
        ("IIO device name", "IIO device"),
        ("IIO device label", "Label"),
        ("Configured sampling frequency (Hz)", "Configured Hz"),
        ("Configured timestamp clock", "Timestamp clock"),
    ],
    &[
        ("Configured buffer enable", "Buffer"),
        ("Configured buffer length (scans)", "Length · scans"),
        ("Configured buffer watermark (scans)", "Watermark · scans"),
    ],
    &[
        ("Runtime power state", "Runtime power"),
        ("Runtime PM policy", "Policy"),
        ("Autosuspend delay", "Autosuspend"),
        ("Wakeup policy", "Wakeup"),
    ],
    &[
        ("Input bus", "Bus"),
        ("Input driver", "Driver"),
        ("Input event categories", "Event categories"),
        ("Key capabilities", "Keys and buttons"),
    ],
    &[
        ("HID bus", "Bus"),
        ("HID name", "HID name"),
        ("HID declared reports", "Declared reports"),
    ],
    &[
        ("ALSA interface", "Interface"),
        ("ALSA card ID", "Card ID"),
        ("ALSA device number", "Device number"),
        ("Sound card name", "Card"),
    ],
    &[
        ("Video device name", "Device"),
        ("Media driver", "Driver"),
        ("Cached V4L2 capabilities", "Cached capabilities"),
    ],
    &[
        ("Media controller model", "Controller"),
        ("Media driver", "Driver"),
    ],
    &[
        ("Endpoint address", "Endpoint"),
        ("Maximum packet descriptor", "Packet descriptor"),
        ("Polling interval", "Polling interval"),
    ],
    &[
        ("Interface number", "Interface"),
        ("Interface class", "Class"),
        ("Alternate setting", "Alternate setting"),
        ("Endpoint count", "Endpoints"),
    ],
    &[
        ("USB product", "Product"),
        ("Negotiated USB speed", "Link"),
        ("Reported configuration maximum power", "Maximum power"),
        ("USB power state", "Power state"),
    ],
    &[
        ("System product/model", "Model"),
        ("BIOS/UEFI vendor", "Firmware"),
        ("BIOS/UEFI version", "Version"),
        ("BIOS/UEFI release date", "Release date"),
    ],
    &[
        ("PTP clock friendly name", "Clock"),
        ("Maximum frequency adjustment", "Adjustment limit"),
        ("External timestamp channel count", "Timestamp channels"),
        ("Periodic output capability count", "Periodic outputs"),
    ],
    &[
        ("PPS source name", "PPS source"),
        ("Stored assert timestamp/sequence", "Stored assert"),
        ("Stored clear timestamp/sequence", "Stored clear"),
    ],
    &[
        ("Watchdog kernel active state", "Kernel state"),
        ("Watchdog timeout (s)", "Timeout · s"),
        ("Watchdog nowayout", "Nowayout"),
    ],
    &[
        ("Clock identity", "Clock"),
        ("RTC time (timezone unspecified)", "Time · zone unspecified"),
        ("RTC date", "Date"),
        ("RTC clock adjustment (ppb)", "Offset · ppb"),
    ],
    &[
        ("Virtual-console activity", "Activity"),
        ("Virtual-console allocation", "Allocation"),
    ],
    &[
        ("Console screen interface", "Screen"),
        ("Console screen access", "Capture"),
    ],
];

fn group_cells(doc: &Document, group: &[(&str, &str)]) -> Option<Vec<Readout>> {
    let primary = doc.observed_fact(group.first()?.0)?;
    if doc.section_for(primary) == Section::Ancestors {
        return None;
    }
    let mut cells = Vec::new();
    for &(key, caption) in group {
        let Some(fact) = doc.observed_fact(key) else {
            continue;
        };
        if doc.section_for(fact) == Section::Ancestors
            || fact.observed_generation != primary.observed_generation
        {
            continue;
        }
        let value = fact.current_value();
        if !value.is_empty() {
            let value = if key == "Administrative state" {
                value.trim_end_matches(" (configured)")
            } else {
                value
            };
            let mut cell = Readout::text(caption, value, key);
            if key == "Carrier"
                && let Some(Value::Boolean(up)) = fact.semantic
            {
                cell.indicator = Indicator::Connection(Some(up));
            }
            cells.push(cell);
        }
    }
    if primary.label == "Interface name" {
        network_cells(doc, &mut cells);
    }
    (cells.len() >= 2).then_some(cells)
}

fn network_cells(doc: &Document, cells: &mut Vec<Readout>) {
    let Some(interface) = super::network::Interface::observed(doc) else {
        return;
    };
    if let Some(summary) = interface.addresses.as_ref().and_then(|rows| rows.summary)
        && let Some(first) = cells
            .first_mut()
            .filter(|cell| cell.query == "Interface name")
    {
        *first = Readout::text("Assigned addresses", summary, "address");
    }
    if let Some((rx, tx)) = interface.rates() {
        cells.retain(|cell| !matches!(cell.query.as_str(), "Carrier" | "Administrative state"));
        for (name, amount, key) in [("Received", rx, RX), ("Sent", tx, TX)] {
            cells.push(Readout::text(
                name,
                &format!("{}/s", format_size(amount)),
                key,
            ));
        }
    }
}

fn pressure(doc: &Document) -> Vec<Readout> {
    doc.facts
        .iter()
        .filter_map(|fact| {
            if fact.origin != "procfs pressure"
                || fact.retained
                || fact.outcome != Outcome::Observed
                || fact
                    .observed_generation
                    .is_some_and(|g| g != doc.generation)
            {
                return None;
            }
            let Value::Measurement { value, unit } = fact.semantic.as_ref()? else {
                return None;
            };
            if unit != "%" || !(0.0..=100.0).contains(value) {
                return None;
            }
            let mut cell = Readout::text(&fact.label, fact.display_value(), &fact.label);
            cell.indicator = Indicator::Fraction(value / 100.0);
            Some(cell)
        })
        .collect()
}

fn readouts(doc: &Document) -> Vec<Readout> {
    if doc.selected_fact().is_some() {
        return Vec::new();
    }
    if doc.path.starts_with("/proc/pressure") {
        return pressure(doc);
    }
    if doc.path == std::path::Path::new("/proc") {
        let mut cells = comparison(doc, &RAM).into_iter().collect::<Vec<_>>();
        for (key, label) in [
            ("1 minute", "Load · 1 minute"),
            ("Runnable tasks", "Runnable now"),
        ] {
            if let Some(fact) = doc.observed_fact(key) {
                cells.push(Readout::text(label, fact.display_value(), key));
            }
        }
        cells.extend(pressure(doc));
        return cells;
    }
    let connectors = outputs(doc);
    if !connectors.is_empty() {
        return connectors;
    }
    let mut comparisons: Vec<_> = PAIRS
        .iter()
        .filter_map(|pair| comparison(doc, pair))
        .collect();
    if let Some(speeds) = group_cells(
        doc,
        &[
            ("Negotiated link speed", "Negotiated link"),
            ("Maximum link speed", "Maximum link"),
        ],
    ) {
        comparisons.extend(speeds);
    }
    if !comparisons.is_empty() {
        return comparisons;
    }
    GROUPS
        .iter()
        .find_map(|group| group_cells(doc, group))
        .unwrap_or_default()
}

fn row(
    ui: &mut Ui,
    rect: Rect,
    cells: &[Readout],
    colors: WorkbenchColors,
    mut filter: Option<&mut String>,
) {
    let width = rect.width() / cells.len() as f32;
    for (index, cell) in cells.iter().enumerate() {
        let min = pos2(rect.left() + width * index as f32, rect.top());
        let bounds = Rect::from_min_size(min, vec2(width - 4.0, rect.height()));
        cell.cell(ui, bounds, colors);
        if let Some(query) = filter.as_deref_mut() {
            let id = ui.make_persistent_id(("reading", &cell.query, index));
            let button = ui
                .interact(bounds, id, egui::Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(format!(
                    "{} · {}\nShow fields matching “{}”",
                    cell.label, cell.value, cell.query
                ));
            button.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::Role::Button,
                    ui.is_enabled(),
                    format!("Inspect {} · {}", cell.label, cell.value),
                )
            });
            if button.hovered() || button.has_focus() {
                ui.painter().rect_stroke(
                    bounds,
                    3.0,
                    (1.5, colors.accent),
                    egui::StrokeKind::Inside,
                );
            }
            if button.clicked() {
                query.clone_from(&cell.query);
                ui.ctx().request_repaint();
            }
        }
    }
}

pub(in crate::system) fn strip(
    ui: &mut Ui,
    rect: Rect,
    doc: &Document,
    colors: WorkbenchColors,
) -> bool {
    let entries = super::registrations::entries(doc);
    let cells = if entries.is_empty() {
        readouts(doc)
    } else {
        entries
            .iter()
            .map(|entry| Readout::text(entry.name, &entry.summary(), entry.name))
            .collect()
    };
    if cells.is_empty() {
        return false;
    }
    let min_width = if entries.iter().any(|entry| entry.has_drivers()) {
        185.0
    } else if doc.path == std::path::Path::new("/proc") {
        158.0
    } else {
        126.0
    };
    let visible = ((rect.width() / min_width) as usize)
        .max(1)
        .min(cells.len());
    let hidden = cells.len() - visible;
    let mut body = rect;
    if hidden > 0 && rect.width() >= 148.0 {
        body.max.x -= 36.0;
        let extra = Rect::from_min_max(pos2(body.right(), body.top()), rect.max);
        line(
            ui,
            extra,
            &format!("+{hidden}"),
            13.0,
            colors.text_secondary,
        );
    }
    row(ui, body, &cells[..visible], colors, None);
    true
}

pub fn inspector(ui: &mut Ui, doc: &Document, colors: WorkbenchColors, filter: &mut String) {
    if doc
        .telemetry
        .as_ref()
        .is_some_and(|data| !data.series.is_empty())
        || doc.cpu.is_some()
        || doc.numa.is_some()
    {
        return;
    }
    let cells = readouts(doc);
    if cells.is_empty() {
        return;
    }
    let columns = ((ui.available_width() / 155.0) as usize).clamp(1, 4);
    let rows = cells.len().div_ceil(columns);
    let columns = cells.len().div_ceil(rows);
    for chunk in cells.chunks(columns) {
        let (rect, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), 58.0), egui::Sense::hover());
        row(ui, rect, chunk, colors, Some(filter));
    }
    if doc.observed_fact("Hierarchy position").is_some() {
        ui.small("Usage includes descendants. Ancestors may impose tighter limits.");
    } else if doc.observed_fact("data Logical used").is_some() {
        ui.small("Logical space used / allocated. Device capacity and free space differ.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn snapshot() -> Document {
        let mut doc = crate::system::worker::interface(Path::new("/proc/uptime")).unwrap();
        doc.path = "/sys/fs/cgroup/work".into();
        doc.interface_directory = true;
        doc.facts.clear();
        doc
    }

    #[test]
    fn pressure_bars_require_observed_percentages_and_keep_a_true_zero() {
        let mut doc = snapshot();
        doc.path = "/proc/pressure/io".into();
        for (value, unit) in [
            (0., "%"),
            (-1., "%"),
            (0.5, "s"),
            (f64::NAN, "%"),
            (101., "%"),
        ] {
            let mut field = Fact::text("Some · 10 s", format!("{value}{unit}"), doc.path.clone());
            field.origin = "procfs pressure".into();
            field.semantic = Some(Value::Measurement {
                value,
                unit: unit.into(),
            });
            doc.facts.push(field);
        }
        assert!(matches!(
            readouts(&doc).as_slice(),
            [Readout {
                indicator: Indicator::Fraction(0.0),
                ..
            }]
        ));
        doc.facts[0].retained = true;
        assert!(readouts(&doc).is_empty());
        doc.facts[0].retained = false;
        doc.facts[0].observed_generation = Some(doc.generation + 1);
        assert!(readouts(&doc).is_empty());
    }

    #[test]
    fn rounded_comparisons_distinguish_the_limit_from_either_side() {
        for (fraction, expected) in [
            (0.0, "0%"),
            (0.0001, "<1%"),
            (0.25, "25%"),
            (0.999, ">99%"),
            (1.0, "100%"),
            (1.001, ">100%"),
        ] {
            assert_eq!(percentage(fraction), expected);
        }
    }

    #[test]
    fn comparison_requires_sibling_sources_matching_generation_and_valid_observations() {
        let mut doc = snapshot();
        for (name, label, value) in [
            ("memory.current", PAIRS[0].1, 20),
            ("memory.max", PAIRS[0].2, 80),
        ] {
            let mut fact = Fact::text(label, format!("{value} MiB"), doc.path.join(name));
            fact.semantic = Some(Value::Integer(value * 1024 * 1024));
            fact.observed_generation = Some(8);
            doc.facts.push(fact);
        }
        let cell = comparison(&doc, &PAIRS[0]).unwrap();
        assert!(matches!(cell.indicator, Indicator::Fraction(0.25)));
        assert_eq!(cell.value, "20 MiB / 80 MiB");
        doc.facts[1].retained = true;
        assert!(comparison(&doc, &PAIRS[0]).is_none());
        doc.facts[1].retained = false;
        doc.facts[1].observed_generation = Some(7);
        assert!(comparison(&doc, &PAIRS[0]).is_none());
        doc.facts[1].observed_generation = Some(8);
        doc.facts[1].semantic = Some(Value::Integer(0));
        assert!(matches!(
            comparison(&doc, &PAIRS[0]).unwrap().indicator,
            Indicator::None
        ));
        doc.facts[1].semantic = Some(Value::Text("max".into()));
        let cell = comparison(&doc, &PAIRS[0]).unwrap();
        assert!(matches!(cell.indicator, Indicator::None));
        assert!(cell.label.contains("no local limit"));
        doc.facts[1].source = "/sys/fs/cgroup/memory.max".into();
        assert!(comparison(&doc, &PAIRS[0]).is_none());
    }

    #[test]
    fn parent_link_width_does_not_replace_the_camera_or_audio_device() {
        let mut doc = snapshot();
        doc.path = "/sys/devices/controller/video4linux/video0".into();
        doc.facts.push(Fact::text(
            "Video device name",
            "Camera",
            doc.path.join("name"),
        ));
        doc.facts.push(Fact::text(
            "Media driver",
            "example",
            "/sys/devices/controller/driver".into(),
        ));
        for (key, value) in [("Negotiated link width", 8), ("Maximum link width", 16)] {
            let mut field = Fact::text(
                key,
                value.to_string(),
                Path::new("/sys/devices/controller").join(key),
            );
            field.semantic = Some(Value::Integer(value));
            doc.facts.push(field);
        }
        assert_eq!(readouts(&doc)[0].value, "Camera");
        assert_eq!(readouts(&doc)[1].value, "example");
        doc.path = "/sys/devices/controller".into();
        assert_eq!(readouts(&doc)[0].value, "8 / 16");
    }

    #[test]
    fn connector_labels_are_scoped_and_disconnected_outputs_never_show_a_stale_monitor() {
        let mut doc = snapshot();
        for (port, state, name) in [
            ("HDMI-A-1", "disconnected", "Old"),
            ("DP-1", "connected", "Studio"),
        ] {
            let path = doc.path.join(format!("card0-{port}"));
            doc.facts.push(Fact::text(
                format!("card0-{port} · Connection status"),
                state,
                path.join("status"),
            ));
            doc.facts
                .push(Fact::text("Monitor name", name, path.join("edid")));
        }
        for path in ["card-not-a-connector/status", "card0-/status"] {
            doc.facts.push(Fact::text(
                "Connection status",
                "connected",
                doc.path.join(path),
            ));
        }
        let cards = readouts(&doc);
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].value, "Studio");
        assert_eq!(cards[1].value, "disconnected");
        doc.facts[3].retained = true;
        assert_eq!(readouts(&doc)[0].value, "connected");
        doc.facts[2].retained = true;
        assert!(
            readouts(&doc)
                .iter()
                .all(|card| !matches!(card.indicator, Indicator::Connection(Some(true))))
        );
    }
}
