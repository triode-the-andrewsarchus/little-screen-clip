use super::*;

pub(super) fn headline(doc: &Document) -> String {
    if let Some(node) = doc.reading("Random interface") {
        return format!("{node} · Kernel random bytes");
    }
    if doc.reading("Kernel log inspection").is_some() {
        return "Kernel message interface · Log locations only".into();
    }
    doc.reading("Interface semantics")
        .unwrap_or_default()
        .into()
}

pub(super) fn readings(doc: &Document) -> Vec<(&'static str, String)> {
    if let (Some(reads), Some(writes)) = (doc.reading("Reads"), doc.reading("Writes")) {
        return vec![("Reads", reads.into()), ("Writes", writes.into())];
    }
    if let Kind::Character {
        major: 1,
        minor: minor @ (8 | 9),
    } = doc.kind
    {
        let boot = if minor == 8 {
            "May wait"
        } else {
            "May return early"
        };
        return vec![
            ("Early boot", boot.into()),
            ("Random data", "Not sampled".into()),
        ];
    }
    if let Some(consoles) = doc.reading("Configured system consoles") {
        return vec![("Configured consoles", consoles.into())];
    }
    let mut values = vec![("Inspection", "Metadata only".into())];
    if doc.reading("Kernel log inspection").is_some() {
        let logs = doc
            .relations
            .iter()
            .filter(|r| {
                !r.system
                    && (r.label == "Kernel log location"
                        || r.label.starts_with("System journal directory"))
            })
            .count();
        values.push(("Log locations", logs.to_string()));
    }
    values
}

fn streams(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    ui.add_space(4.);
    let mut y = ui.strong("Program").rect.bottom();
    for (key, outgoing) in [("Reads", false), ("Writes", true)] {
        if let Some(value) = doc.reading(key) {
            branch(ui, c, &mut y, Some(outgoing), |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .link(key)
                        .on_hover_text("Show the interface contract in Fields")
                        .clicked()
                    {
                        focus.query = key.into();
                    }
                    if value.contains("ENOSPC") {
                        ui.colored_label(c.warning, value);
                    } else {
                        ui.strong(value);
                    }
                });
            });
        }
    }
    ui.add_space(3.);
    if let Some(usage) = doc.reading("Typical use") {
        ui.label(usage);
    }
}

pub(super) fn inspector(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    visual::panel(ui, c, |ui| {
        ui.strong("Interface semantics");
        ui.heading(headline(doc));
        if doc.reading("Reads").is_some() {
            streams(ui, doc, c, focus);
        } else if let Some(boot) = doc.reading("Early boot") {
            ui.strong("Early boot");
            ui.label(boot);
            ui.colored_label(
                c.text_secondary,
                "The preview neither samples random data nor checks initialization.",
            );
        } else if let Some(logs) = doc.reading("Kernel log inspection") {
            ui.strong("Kernel log inspection");
            ui.label(logs);
        } else if let Some(configured) = doc.reading("Configured system consoles") {
            ui.strong("Configured system consoles");
            ui.label(configured);
        }
    });
    ownership(ui, doc, c, focus);
}

pub(super) fn console(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    visual::panel(ui, c, |ui| {
        ui.strong("Console screen interface");
        if let Some(target) = doc.reading("Console target") {
            ui.heading(target);
        }
        if let Some(cell) = doc.reading("Console cell layout") {
            ui.label(cell);
        }
        if let Some(header) = doc.reading("Console header") {
            ui.colored_label(c.text_secondary, header);
        }
        ui.separator();
        ui.strong("Console screen access");
        ui.label("Unverified by the preview. An explicit capture requests the current screen once. Screen text may be private.");
    });
    ownership(ui, doc, c, focus);
}
