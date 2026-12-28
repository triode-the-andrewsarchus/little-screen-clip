//! Keep control settings beside their readings, including partial observations.
use super::{Document, Focus, Kind, Telemetry, Ui, WorkbenchColors, visual};
use crate::system::{
    model::Outcome,
    strip::{draw_fields, map_panel},
};
use egui::{Rect, vec2};

fn context<'a>(data: &Telemetry, doc: &'a Document) -> Vec<(&'static str, &'a str, &'a str)> {
    let labels: &[(&str, &str)] = match data.kind {
        Kind::Power if doc.selected_fact().is_none() => &[
            ("Supply type", "type"),
            ("Manufacturer", "manufacturer"),
            ("Model", "model_name"),
        ],
        Kind::Regulator => &[
            ("Regulator name", "name"),
            ("Type", "type"),
            ("Kernel enable-user count", "num_users"),
            ("Enable control", "state"),
            ("Output status", "status"),
            ("Mode", "opmode"),
        ],
        Kind::Powercap => &[
            ("Energy domain", "name"),
            ("Power capping", "enabled"),
            ("Energy counter range", "max_energy_range_uj"),
        ],
        Kind::Devfreq => &[("Frequency governor", "governor"), ("Device", "name")],
        _ => &[],
    };
    labels
        .iter()
        .filter_map(|&(label, key)| {
            let fact = doc
                .observed_attribute(&data.root, key)
                .filter(|fact| fact.source != doc.path)?;
            Some((label, fact.display_value(), fact.label.as_str()))
        })
        .collect()
}

/// Show instantaneous readings together. A failed, retained or annotated
/// measurement needs the regular panel to describe its status and references.
pub(super) fn electrical_reading(row: &super::Series) -> bool {
    matches!(row.current.unit.as_str(), "V" | "A" | "W" | "°C")
        && row.current.fresh_value().is_some()
        && row.markers.is_empty()
        && row.notes.is_empty()
        && !row.alarm
}

/// Group the supply's reported state with its identity. Leave incomplete
/// readings to the standard panel, which preserves per-value warnings.
pub(super) fn supply_fields<'a>(
    doc: &'a Document,
    data: &Telemetry,
    row: &'a super::Series,
) -> Option<Vec<(&'a str, &'a str, &'a str)>> {
    if row.label != "Supply state" || doc.selected_fact().is_some() {
        return None;
    }
    let states: Option<Vec<_>> = std::iter::once(&row.current)
        .chain(&row.markers)
        .map(|point| {
            if point.retained || point.outcome != Outcome::Observed {
                return None;
            }
            Some((
                point.label.as_str(),
                point.display.as_str(),
                point.source.file_name()?.to_str()?,
            ))
        })
        .collect();
    let mut fields = states?;
    fields.extend(context(data, doc));
    Some(fields)
}

pub(super) fn strip(
    ui: &mut Ui,
    rect: Rect,
    doc: &Document,
    data: &Telemetry,
    c: WorkbenchColors,
) -> bool {
    let [row] = data.series.as_slice() else {
        return false;
    };
    let mut cells = Vec::new();
    if let Some(fields) = supply_fields(doc, data, row) {
        cells.extend(
            fields
                .into_iter()
                .map(|(label, value, _)| (label, value.to_owned(), c.text_primary)),
        );
    } else if matches!(data.kind, Kind::Regulator | Kind::Powercap) {
        if !row.current.retained && row.current.source != doc.path {
            let color = if row.current.outcome != Outcome::Observed || row.alarm {
                c.warning
            } else {
                c.text_primary
            };
            cells.push((row.label.as_str(), row.current.display.clone(), color));
        }
        for (label, value, _) in context(data, doc) {
            cells.push((label, value.to_owned(), c.text_primary));
        }
    }
    if cells.is_empty() || row.current.retained {
        return false;
    }
    map_panel(ui, rect, c, None);
    draw_fields(ui, rect.shrink2(vec2(7.0, 1.0)), &cells, c);
    true
}

pub(super) fn inspector(
    ui: &mut Ui,
    doc: &Document,
    data: &Telemetry,
    c: WorkbenchColors,
    focus: &mut Focus,
) -> bool {
    if data
        .series
        .first()
        .is_some_and(|s| s.label == "Supply state")
    {
        return false;
    }
    let fields = context(data, doc);
    if fields.is_empty() {
        return false;
    }
    visual::panel(ui, c, |ui| {
        visual::metrics(ui, c, focus, &fields);
        for rel in doc
            .relations
            .iter()
            .filter(|rel| rel.label == "Child powercap domain")
        {
            if let Some(name) = rel.target.file_name() {
                ui.horizontal_wrapped(|ui| {
                    ui.weak("Child domain");
                    focus.link(ui, doc, &rel.target, &name.to_string_lossy());
                });
            }
        }
    });
    true
}
