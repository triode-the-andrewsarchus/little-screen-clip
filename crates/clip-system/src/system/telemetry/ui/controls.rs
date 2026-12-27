//! Keep control settings beside their readings, including partial observations.
use super::{Document, Focus, Kind, Telemetry, Ui, WorkbenchColors, visual};
use crate::system::{
    model::Outcome,
    strip::{draw_fields, map_panel},
};
use egui::{Rect, vec2};

fn context<'a>(data: &Telemetry, doc: &'a Document) -> Vec<(&'static str, &'a str, &'a str)> {
    let labels: &[(&str, &str)] = match data.kind {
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

pub(super) fn strip(
    ui: &mut Ui,
    rect: Rect,
    doc: &Document,
    data: &Telemetry,
    c: WorkbenchColors,
) -> bool {
    if !matches!(data.kind, Kind::Regulator | Kind::Powercap) || data.series.len() != 1 {
        return false;
    }
    let mut cells = Vec::new();
    let row = &data.series[0];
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
