use super::*;

pub(super) const FIRMWARE: &[(&str, &str)] = &[
    ("DMI/SMBIOS", "DMI/SMBIOS"),
    ("EFI", "EFI"),
    ("ACPI firmware", "ACPI"),
    ("Device-tree interface", "Device tree"),
    ("Firmware memory-map interface", "Memory map"),
];
pub(super) const EFI: &[(&str, &str)] = &[
    ("Runtime-service table metadata", "Runtime table"),
    ("Runtime memory-map interface", "Runtime map"),
    ("EFI variable interface", "Variables"),
    ("EFI system-resource interface", "System resources"),
];

pub(super) fn machine_readings(doc: &Document) -> Vec<(&'static str, String)> {
    let mut items = Vec::new();
    if dmi_value(doc, "System product/model").is_none() {
        items.push(("System model", "Unavailable".into()));
    } else if let Some(board) = dmi_value(doc, "Board model") {
        items.push(("Board", board.into()));
    }
    for (title, label) in [
        ("BIOS/UEFI vendor", "BIOS/UEFI vendor"),
        ("Version", "BIOS/UEFI version"),
        ("Release date", "BIOS/UEFI release date"),
        (
            "Controller firmware",
            "Embedded-controller firmware release",
        ),
    ] {
        if let Some(value) = dmi_value(doc, label) {
            items.push((title, value.into()));
        }
    }
    items
}

pub(super) fn machine(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    let mut groups = [
        (
            "System",
            &[
                "System product/model",
                "System manufacturer",
                "System product family",
                "System product version",
            ][..],
        ),
        (
            "Board",
            &["Board model", "Board manufacturer", "Board version"][..],
        ),
        (
            "Firmware",
            &[
                "BIOS/UEFI vendor",
                "BIOS/UEFI version",
                "BIOS/UEFI release date",
                "BIOS/UEFI release",
                "Embedded-controller firmware release",
            ][..],
        ),
    ];
    let primary = ["System product/model", "Board model"]
        .into_iter()
        .find(|key| dmi_value(doc, key).is_some());
    if primary == Some("Board model") {
        groups.rotate_left(1);
    }
    for (group, labels) in groups {
        visual::panel(ui, c, |ui| {
            ui.strong(if primary == Some(labels[0]) {
                labels[0]
            } else {
                group
            });
            let mut missing = true;
            for &key in labels {
                if let Some(value) = dmi_value(doc, key) {
                    if Some(key) == primary {
                        ui.label(egui::RichText::new(value).size(24.).strong());
                    } else {
                        field(ui, c, focus, key, value, key);
                    }
                    missing = false;
                }
            }
            if missing {
                let placeholder = labels.iter().any(|key| doc.observed_raw(key).is_some());
                ui.colored_label(
                    c.text_secondary,
                    if placeholder {
                        "Firmware supplied only placeholder values."
                    } else {
                        "No identity fields available."
                    },
                );
                if ui.link(format!("Show {group} fields")).clicked() {
                    focus.query = if group == "Firmware" {
                        "BIOS/UEFI"
                    } else {
                        group
                    }
                    .into();
                }
            }
        });
        ui.add_space(3.);
    }
    ui.colored_label(
        c.text_secondary,
        "Cached DMI identity. Serial numbers, UUIDs, asset tags and raw tables stay unread.",
    );
}

pub(super) fn interfaces_headline(doc: &Document, ports: &[(&str, &str)]) -> String {
    let count = ports
        .iter()
        .filter(|(key, _)| doc.observed_fact(key).is_some())
        .count();
    let name = match doc.reading("EFI presence") {
        Some(_) => format!(
            "EFI · {} firmware ABI",
            doc.reading("EFI firmware ABI width").unwrap_or("Unknown")
        ),
        None => "Kernel firmware".into(),
    };
    format!("{name} · {count} of {} interfaces exposed", ports.len())
}

fn status(fact: &Fact) -> String {
    if fact.outcome == Outcome::Observed {
        "Exposed".into()
    } else {
        fact.outcome.to_string()
    }
}

pub(super) fn interface_readings(
    doc: &Document,
    ports: &'static [(&str, &str)],
) -> Vec<(&'static str, String)> {
    ports
        .iter()
        .filter_map(|&(key, label)| {
            let fact = doc.facts.iter().find(|f| !f.retained && f.label == key)?;
            Some((label, status(fact)))
        })
        .collect()
}

pub(super) fn interfaces(
    ui: &mut Ui,
    doc: &Document,
    c: WorkbenchColors,
    focus: &mut Focus,
    ports: &[(&str, &str)],
) {
    visual::panel(ui, c, |ui| {
        ui.strong(interfaces_headline(doc, ports));
        for &(key, _) in ports {
            let Some(fact) = doc.facts.iter().find(|f| !f.retained && f.label == key) else {
                continue;
            };
            let observed = fact.outcome == Outcome::Observed;
            ui.horizontal_wrapped(|ui| {
                let color = if observed { c.accent } else { c.text_secondary };
                ui.colored_label(color, if observed { "●" } else { "○" });
                focus.link(ui, doc, &fact.source, key);
                ui.colored_label(c.text_secondary, status(fact));
            });
        }
    });
    if doc.observed_fact("EFI presence").is_some() {
        ui.label("EFI runtime-service availability is unverified. A visible table alone cannot establish which services are enabled.");
        ui.label("Variable names and contents stay unread. No firmware services are called.");
    } else {
        ui.label("Interface presence is checked in this namespace. Firmware tables stay unread.");
    }
}
