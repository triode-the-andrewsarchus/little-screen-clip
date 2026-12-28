//! Cache indices and CPU-local identification from the current observation.
use super::{Document, Focus, WorkbenchColors, visual};
use crate::system::model::Value;
use egui::{Rect, Sense, Ui, pos2, vec2};

fn geometry(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    let mut values = Vec::new();
    for key in ["Cache size", "Associativity", "Sets", "Line size"] {
        if let Some(fact) = doc.observed_fact(key) {
            values.push((key, fact.display_value(), key));
        }
    }
    if values.is_empty() {
        return;
    }
    visual::panel(ui, c, |ui| {
        ui.strong("Cache geometry");
        visual::metrics(ui, c, focus, &values);
        if let Some(ways) = doc
            .observed_fact("Associativity")
            .and_then(|f| f.unsigned_value())
            && (1..=64).contains(&ways)
        {
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
            let width = rect.width() / ways as f32;
            for index in 0..ways {
                let cell = Rect::from_min_size(
                    pos2(rect.left() + width * index as f32, rect.top()),
                    vec2(width, rect.height()),
                )
                .shrink2(vec2(1.0_f32.min(width * 0.2), 0.0));
                ui.painter().rect_filled(cell, 2.0, c.accent);
            }
            ui.label(format!("One set · {ways} ways, one cache line per way"));
        }
        if let Some(shared) = doc.observed_raw("Shared CPUs") {
            ui.label(format!("Shared CPUs · {shared}"));
        }
    });
}

pub(super) fn caches(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    geometry(ui, doc, c, focus);
    let entries: Vec<_> = doc
        .relations
        .iter()
        .filter(|r| r.label == "CPU cache")
        .collect();
    if entries.is_empty() {
        return;
    }
    visual::panel(ui, c, |ui| {
        ui.strong("Cache hierarchy");
        for relation in entries {
            let path = &relation.target;
            let label = |key| {
                doc.observed_attribute(path, key)
                    .map_or("—", |f| f.display_value())
            };
            ui.horizontal_wrapped(|ui| {
                let index = path.file_name().unwrap_or_default().to_string_lossy();
                focus.link(
                    ui,
                    doc,
                    path,
                    &format!("{index} · L{} {}", label("level"), label("type")),
                );
                ui.strong(label("size"));
                if let Some(shared) = doc.observed_attribute(path, "shared_cpu_list")
                    && let Some(Value::CpuList(_)) = &shared.semantic
                {
                    ui.label(format!(
                        "Shared CPUs · {}",
                        shared.raw.as_deref().unwrap_or("—")
                    ));
                }
            });
        }
    });
}

pub(super) fn identification(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    if doc.observed_fact("CPU feature interpretation").is_none() {
        if let Some(failure) = doc
            .facts
            .iter()
            .find(|fact| fact.label == "CPU identification")
        {
            ui.label(format!("CPU identification · {}", failure.outcome));
        }
        return;
    }
    visual::panel(ui, c, |ui| {
        ui.strong("CPU identification");
        for key in ["CPU vendor", "CPU model", "CPU family/model/stepping"] {
            if let Some(value) = doc.observed_raw(key) {
                ui.label(format!("{key} · {value}"));
            }
        }
        ui.small("CPUID advertises capabilities. OS support and enabled state can differ. No CPU device was opened.");
        for key in [
            "CPUID base capabilities",
            "CPUID structured capabilities",
            "CPUID extended capabilities",
        ] {
            if let Some(flags) = doc.observed_raw(key) {
                if ui.link(key).clicked() {
                    focus.query = key.into();
                }
                ui.label(flags);
            }
        }
    });
}
