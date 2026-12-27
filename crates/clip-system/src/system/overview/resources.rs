//! Resource controls are local settings. A visible ancestor can impose a tighter
//! constraint shared with other work, so these readings never imply headroom.
use super::{Document, Fact, Filesystem, Focus, Kind, Value, readouts, visual};
use crate::system::{
    cgroups::{Bandwidth, bandwidth, cpu_counters},
    strip::draw_fields,
};
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{Rect, Ui};
use std::path::Path;

const POSITION: &str = "Hierarchy position";
const CPU_LIMIT: &str = "Local CPU bandwidth limit";
const ACCOUNTING: &str = "Accumulated CPU accounting";

fn group(doc: &Document) -> Option<&Path> {
    if !matches!(
        doc.kind,
        Kind::Kernel {
            filesystem: Filesystem::Cgroup
        }
    ) {
        return None;
    }
    Some(&doc.observed_fact(POSITION)?.source)
}

fn quota(fact: &Fact) -> Option<Bandwidth> {
    if !fact.source.ends_with("cpu.max") {
        return None;
    }
    let Value::Text(raw) = fact.semantic.as_ref()? else {
        return None;
    };
    bandwidth(raw).ok()
}

impl Bandwidth {
    fn equivalent(&self) -> String {
        match self.quota {
            None => "No cap".into(),
            Some(limit) => {
                let ratio = limit as f64 / self.period as f64;
                if ratio < 0.01 {
                    "<0.01 CPU".into()
                } else {
                    format!("{ratio:.2} CPU")
                }
            }
        }
    }
}

pub(super) fn headline(doc: &Document) -> Option<String> {
    let root = group(doc)?;
    let mut parts = vec![format!("Cgroup · {}", root.file_name()?.to_string_lossy())];
    if let Some(setting) = doc.observed_fact(CPU_LIMIT).and_then(quota) {
        parts.push(format!("Local CPU · {}", setting.equivalent()));
    }
    if let Some(list) = doc.observed_raw("Effective CPU membership") {
        parts.push(format!("Effective CPUs {list}"));
    }
    Some(parts.join("  ·  "))
}

pub(super) fn strip(ui: &mut Ui, rect: Rect, doc: &Document, c: WorkbenchColors) -> bool {
    let Some(root) = group(doc) else { return false };
    if doc.interface_directory && readouts::strip(ui, rect, doc, c) {
        return true;
    }
    let mut cells = Vec::new();
    if let Some(cpu) = doc.observed_fact(CPU_LIMIT).and_then(quota) {
        cells.push(("Local CPU bandwidth", cpu.equivalent(), c.accent));
        cells.push(("Period", interval(cpu.period), c.text_primary));
    }
    if let Some(value) = doc.reading("Approximate memory accounting") {
        cells.push(("Memory · approximate", value.to_owned(), c.text_primary));
    }
    if let Some(name) = root.file_name() {
        cells.push((
            "Resource group",
            name.to_string_lossy().into_owned(),
            c.text_primary,
        ));
    }
    if let Some(fact) = doc.selected_fact() {
        cells.push((
            "Control",
            fact.source
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            if fact.label == "Content policy" {
                c.warning
            } else {
                c.text_primary
            },
        ));
    }
    draw_fields(ui, rect, &cells, c);
    !cells.is_empty()
}

pub(super) fn inspector(
    ui: &mut Ui,
    doc: &Document,
    c: WorkbenchColors,
    focus: &mut Focus,
) -> bool {
    let Some(root) = group(doc) else { return false };
    if !doc.interface_directory {
        selected(ui, doc, c, focus, root);
        return true;
    }
    ui.strong(POSITION);
    ui.label(doc.reading(POSITION).unwrap_or_default());
    readouts::inspector(ui, doc, c, &mut focus.query);
    if let Some(value) = doc.reading("Approximate memory accounting") {
        ui.label(format!("Memory · approximately {value}"));
    }
    if let Some(bandwidth) = doc.observed_fact(CPU_LIMIT).and_then(quota) {
        visual::panel(ui, c, |ui| {
            ui.strong(CPU_LIMIT);
            bandwidth_ui(ui, c, focus, bandwidth);
        });
    }
    let memberships: Vec<_> = [
        ("Effective CPUs", "Effective CPU membership"),
        ("Effective nodes", "Effective NUMA membership"),
        ("CPU weight", "Local CPU scheduling weight"),
    ]
    .into_iter()
    .filter_map(|(label, key)| Some((label, doc.observed_raw(key)?, key)))
    .collect();
    visual::metrics(ui, c, focus, &memberships);
    accounting(ui, doc, c, focus);
    ancestry(ui, doc, c, focus, root);
    for label in [
        "Available controllers",
        "Controllers enabled for children",
        "Legacy hierarchy controllers",
    ] {
        if let Some(value) = doc.reading(label) {
            ui.horizontal_wrapped(|ui| {
                if ui.link(label).clicked() {
                    focus.query = label.into();
                }
                ui.label(value);
            });
        }
    }
    true
}

fn selected(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus, root: &Path) {
    visual::panel(ui, c, |ui| {
        ui.strong("Resource group");
        focus.link(ui, doc, root, &root.to_string_lossy());
        if let Some(cpu) = doc.observed_fact(CPU_LIMIT).and_then(quota) {
            bandwidth_ui(ui, c, focus, cpu);
            ui.label("Fair-class work across CPUs shares this budget each period.");
        } else if doc.observed_fact(ACCOUNTING).is_none() {
            ui.small("Open this group for usage, local controls and visible ancestor settings.");
        }
    });
    accounting(ui, doc, c, focus);
}

/// Preserve exact precision for small and fractional millisecond settings.
fn interval(micros: u64) -> String {
    if micros.is_multiple_of(1000) {
        format!("{} ms", micros / 1000)
    } else {
        format!("{micros} µs")
    }
}

fn bandwidth_ui(ui: &mut Ui, c: WorkbenchColors, focus: &mut Focus, cpu: Bandwidth) {
    let budget = cpu.quota.map_or_else(|| "No cap".into(), interval);
    let period = interval(cpu.period);
    let equivalent = cpu.equivalent();
    let mut values = vec![
        ("Quota", budget.as_str(), CPU_LIMIT),
        ("Period", &period, CPU_LIMIT),
    ];
    if cpu.quota.is_some() {
        values.push(("Quota / period", &equivalent, CPU_LIMIT));
    }
    visual::metrics(ui, c, focus, &values);
}

fn cpu_time(micros: u64) -> String {
    match micros {
        0..1000 => format!("{micros} µs"),
        1000..1_000_000 => format!("{:.1} ms", micros as f64 / 1000.0),
        1_000_000..3_600_000_000 => format!("{:.1} s", micros as f64 / 1e6),
        _ => format!("{:.2} h", micros as f64 / 3.6e9),
    }
}

fn accounting(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    let Some(counters) = doc
        .observed_raw(ACCOUNTING)
        .and_then(|raw| cpu_counters(raw).ok())
    else {
        return;
    };
    let get = |key| {
        counters
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, value)| *value)
    };
    visual::panel(ui, c, |ui| {
        if ui.link(ACCOUNTING).clicked() {
            focus.query = ACCOUNTING.into();
        }
        if let (Some(user), Some(system)) = (get("user_usec"), get("system_usec")) {
            visual::distribution(
                ui,
                &[
                    ("User", user as f64, &cpu_time(user), c.accent),
                    ("System", system as f64, &cpu_time(system), c.text_secondary),
                ],
            );
        }
        if let Some(total) = get("usage_usec") {
            ui.label(format!("Total including descendants · {}", cpu_time(total)));
        }
        if let Some(throttled) = get("throttled_usec") {
            let periods =
                get("nr_throttled").map_or_else(String::new, |n| format!(" · {n} periods"));
            ui.label(format!(
                "Local throttling · {}{periods}",
                cpu_time(throttled)
            ));
        }
    });
}

fn setting(fact: &Fact) -> String {
    if let Some(cpu) = quota(fact) {
        return cpu.equivalent();
    }
    match &fact.semantic {
        Some(Value::Text(max)) if max == "max" => "No cap".into(),
        Some(Value::Integer(-1)) if fact.source.ends_with("cpu.cfs_quota_us") => "No cap".into(),
        Some(Value::Integer(n)) if fact.source.ends_with("cpu.cfs_quota_us") => format!("{n} µs"),
        _ => fact.display_value().into(),
    }
}

fn ancestry(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus, root: &Path) {
    let legacy = doc
        .facts
        .iter()
        .any(|fact| fact.label == "Legacy hierarchy controllers");
    let settings = if legacy {
        [
            ("CPU quota", "cpu.cfs_quota_us"),
            ("Period", "cpu.cfs_period_us"),
            ("Memory", "memory.limit_in_bytes"),
            ("Combined", "memory.memsw.limit_in_bytes"),
            ("Tasks", "pids.max"),
        ]
    } else {
        [
            ("CPU", "cpu.max"),
            ("Memory", "memory.max"),
            ("High", "memory.high"),
            ("Swap", "memory.swap.max"),
            ("Tasks", "pids.max"),
        ]
    };
    ui.strong("Local and shared limits");
    ui.small("Parent limits are shared with other groups. Hidden parents may apply. A dash indicates no reading.");
    if legacy {
        ui.small("Combined includes memory and swap. Very large memory limits may be kernel no-limit sentinels.");
    }
    for (depth, path) in root.ancestors().take(7).enumerate() {
        let query = format!("Ancestor {depth} ·");
        if depth != 0
            && !doc
                .facts
                .iter()
                .any(|fact| fact.label.starts_with(&query) && fact.source.parent() == Some(path))
        {
            break;
        }
        visual::panel(ui, c, |ui| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if depth == 0 {
                ui.strong(format!("This group · {name}"));
            } else if ui
                .link(format!("Ancestor {depth} · {name}"))
                .on_hover_text(path.to_string_lossy())
                .clicked()
            {
                focus.query = query;
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                for (label, key) in settings {
                    let Some(fact) = doc.observed_attribute(path, key) else {
                        ui.weak(format!("{label}  —"));
                        continue;
                    };
                    let value = setting(fact);
                    if ui
                        .link(format!("{label}  {value}"))
                        .on_hover_text(fact.display_value())
                        .clicked()
                    {
                        focus.query = fact.label.clone();
                    }
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::retained_provenance_fixture;

    #[test]
    fn local_bandwidth_is_never_inferred_from_a_parent_or_last_observation() {
        let mut doc = retained_provenance_fixture();
        doc.kind = Kind::Kernel {
            filesystem: Filesystem::Cgroup,
        };
        doc.interface_directory = true;
        let root = Path::new("/fixture/cgroup/child");
        doc.facts = vec![
            Fact::text(POSITION, "fixture", root.into()),
            Fact::text(
                "Ancestor 1 · Local CPU bandwidth limit",
                "25000 100000",
                "/fixture/cgroup/cpu.max".into(),
            ),
        ];
        assert_eq!(headline(&doc).as_deref(), Some("Cgroup · child"));
        assert_eq!(setting(&doc.facts[1]), "0.25 CPU");
        doc.facts
            .push(Fact::text(CPU_LIMIT, "350000 100000", root.join("cpu.max")));
        assert!(headline(&doc).unwrap().contains("3.50 CPU"));
        doc.facts[2].retained = true;
        assert_eq!(headline(&doc).as_deref(), Some("Cgroup · child"));
        doc.facts[2].retained = false;
        doc.facts[2].semantic = Some(Value::Text("max 100000".into()));
        assert!(headline(&doc).unwrap().contains("No cap"));
        doc.kind = Kind::Content;
        assert!(headline(&doc).is_none());
    }

    #[test]
    fn bandwidth_intervals_keep_exact_units_and_reject_invalid_periods() {
        assert_eq!(interval(100000), "100 ms");
        assert_eq!(interval(12513), "12513 µs");
        assert_eq!(bandwidth("1 100000").unwrap().equivalent(), "<0.01 CPU");
        assert!(bandwidth("50000 0").is_err());
        assert!(bandwidth("max 5 10").is_err());
    }
}
