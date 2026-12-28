//! Activity and ownership are different questions. Show both before the stat fields.
use super::{Comparison, Document, Focus, Outcome, Value, visual};
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{RichText, Ui};

impl Document {
    pub(super) fn number(&self, name: &str) -> Option<f64> {
        match &self.observed_fact(name)?.semantic {
            Some(Value::Integer(value)) => Some(*value as f64),
            Some(Value::Measurement { value, .. }) if value.is_finite() => Some(*value),
            _ => None,
        }
    }
}

pub(super) fn inspector(
    ui: &mut Ui,
    doc: &Document,
    c: WorkbenchColors,
    focus: &mut Focus,
    comparison: &Comparison,
) -> bool {
    if doc.observed_fact("Process start tick").is_some() {
        process(ui, doc, c, focus, comparison);
        return true;
    }
    if doc.reading("Uptime").is_some() {
        uptime(ui, doc, c, focus);
        super::reports::navigation(ui, doc, focus);
        return true;
    }
    false
}

fn uptime(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    visual::panel(ui, c, |ui| {
        ui.label(RichText::new("Time since boot").color(c.text_secondary));
        ui.label(
            RichText::new(doc.reading("Uptime").unwrap_or("—"))
                .size(31.0)
                .strong(),
        );
        let started = doc
            .number("Uptime")
            .and_then(|s| doc.observed_ms.checked_sub((s * 1000.0) as u64))
            .and_then(|ms| chrono::DateTime::from_timestamp_millis(i64::try_from(ms).ok()?));
        if let Some(start) = started {
            ui.label(format!(
                "Estimated boot · {}",
                start
                    .with_timezone(&chrono::Local)
                    .format("%a %e %b %Y   %H:%M:%S %Z")
            ));
        }
        ui.separator();
        visual::metrics(
            ui,
            c,
            focus,
            &[(
                "Idle time across processors",
                doc.reading("Cumulative CPU idle time").unwrap_or("—"),
                "idle time",
            )],
        );
        ui.colored_label(c.text_secondary, doc.report_guide().unwrap_or_default());
    });
}

fn process(
    ui: &mut Ui,
    doc: &Document,
    c: WorkbenchColors,
    focus: &mut Focus,
    history: &Comparison,
) {
    let reading = |label| doc.reading(label).unwrap_or("—");
    visual::panel(ui, c, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.heading(reading("Process state"));
            for key in ["Elapsed time", "Threads", "Last CPU", "Nice value"] {
                if let Some(value) = doc.reading(key) {
                    ui.separator();
                    ui.label(format!("{key}  {value}"));
                }
            }
        });
        let cpu = |ui: &mut Ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong("CPU usage");
                ui.label(
                    RichText::new(doc.reading("CPU usage").unwrap_or("Sampling…"))
                        .size(20.0)
                        .color(c.accent),
                );
                ui.weak("100% = one logical CPU");
            });
            history.trace(ui, "CPU usage", c, 100.0);
            ui.horizontal_wrapped(|ui| {
                ui.weak("CPU time since start");
                ui.label(format!(
                    "{} user  ·  {} kernel",
                    reading("User CPU time"),
                    reading("Kernel CPU time")
                ));
            });
        };
        let memory = |ui: &mut Ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong("Resident memory");
                ui.label(
                    RichText::new(reading("Resident memory"))
                        .size(20.0)
                        .color(c.accent),
                );
                ui.weak("Estimate");
            });
            history.trace(ui, "Resident memory", c, 0.0);
            ui.horizontal_wrapped(|ui| {
                ui.weak("Virtual size");
                ui.label(reading("Virtual size"));
                ui.weak("Major faults");
                ui.label(reading("Major faults"));
            });
        };
        if ui.available_width() > 695.0 {
            ui.columns(2, |cols| {
                cpu(&mut cols[0]);
                memory(&mut cols[1]);
            });
        } else {
            cpu(ui);
            memory(ui);
        }
    });
    ui.add_space(4.0);
    if ui.available_width() > 720.0 {
        ui.columns(2, |cols| {
            resources(&mut cols[0], doc, c, focus);
            family(&mut cols[1], doc, c, focus);
        });
    } else {
        resources(ui, doc, c, focus);
        ui.add_space(4.0);
        family(ui, doc, c, focus);
    }
}

fn resources(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    let Some(total) = doc.facts.iter().find(|f| f.label == "Open descriptors") else {
        return;
    };
    visual::panel(ui, c, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Open descriptors");
            if !total.retained && total.value.is_some() {
                ui.strong(total.display_value());
            } else {
                ui.colored_label(c.warning, total.outcome.to_string());
            }
        });
        let rows: Vec<_> = doc
            .facts
            .iter()
            .filter(|f| {
                f.origin == "descriptor metadata sample" && f.label != total.label && !f.retained
            })
            .filter_map(|f| match f.semantic {
                Some(Value::Integer(n))
                    if matches!(f.outcome, Outcome::Observed | Outcome::Truncated) =>
                {
                    Some((f.label.as_str(), n as f64, f.display_value()))
                }
                _ => None,
            })
            .collect();
        let peak = rows.iter().map(|r| r.1).fold(0.0, f64::max);
        visual::measures(ui, c, &rows, peak);
        if total.outcome == Outcome::Truncated {
            ui.colored_label(c.warning, "Partial sample · counts are lower bounds");
        }
        if ui.small_button("Descriptor fields").clicked() {
            focus.query = "descriptor".into();
        }
    });
}

fn family(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    visual::panel(ui, c, |ui| {
        ui.strong("Process family");
        let mut links = doc.relations.iter().filter(|r| r.process_start.is_some());
        if let Some(parent) = links.find(|r| r.label.starts_with("Parent process")) {
            focus.link(ui, doc, &parent.target, &parent.label);
        } else if let Some(id) = doc.reading("Parent PID") {
            ui.weak(format!("Parent PID {id} · no verified link"));
        }
        ui.indent("current", |ui| {
            ui.label(RichText::new(&doc.title).color(c.accent).strong());
            ui.indent("offspring", |ui| {
                for link in doc
                    .relations
                    .iter()
                    .filter(|r| r.process_start.is_some() && r.label.starts_with("Child process"))
                {
                    focus.link(ui, doc, &link.target, &link.label);
                }
            });
        });
        ui.weak("Child links are a sample from the main thread. Short-lived tasks and other threads’ children may be absent.");
    });
}
