//! Keep selected and associated registrations distinct. A platform ancestor's
//! other devices are not children of the selected WMI interface.
use super::*;
use crate::system::buses::{self, Node, Topology};
use std::path::Path;

const ACPI: &str = "ACPI registered firmware device";
const WMI: &str = "WMI registered firmware device";
const PLATFORM: &str = "Platform registered firmware device";
const DT: &str = "Device-tree node name";

#[derive(Clone, Copy)]
pub(super) struct Links<'a> {
    pub tree: &'a Topology,
    selected: &'a Path,
    role: &'static str,
}

impl<'a> Links<'a> {
    pub(super) fn new(doc: &'a Document, tree: &'a Topology) -> Self {
        // The WMI/platform collector may additionally observe an ACPI companion.
        // Only that collector's selected object can supply a WMI/platform fact.
        let (role, selected) = [WMI, PLATFORM, ACPI, DT]
            .into_iter()
            .find_map(|key| {
                doc.observed_fact(key)
                    .map(|fact| (key, fact.source.as_path()))
            })
            .unwrap_or(("Registration", doc.shared_object().unwrap_or(&doc.path)));
        Self {
            tree,
            selected,
            role,
        }
    }

    pub(super) fn readings(self, doc: &Document) -> Vec<(&'static str, String)> {
        let keys: &[(&str, &str)] = match self.role {
            WMI => &[
                ("Object ID", "WMI object ID"),
                ("Notification", "WMI notification ID"),
                ("Instances", "WMI instance count"),
                ("Writable block", "WMI data-block writable flag"),
            ],
            DT => &[
                ("Status", "DT status"),
                ("Binding", "DT compatible"),
                ("Bus registers", "DT reg"),
                ("Interrupt controller", "DT interrupt-controller"),
            ],
            _ => &[
                ("ACPI namespace", "ACPI namespace path"),
                ("Unique ID", "ACPI unique ID"),
                ("Hardware ID", "ACPI hardware ID"),
            ],
        };
        let mut items = keys
            .iter()
            .filter_map(|&(short, key)| Some((short, doc.reading(key)?.to_owned())))
            .collect::<Vec<_>>();
        let physical = self
            .tree
            .nodes
            .iter()
            .filter(|node| node.label.starts_with("physical_node"))
            .count();
        if physical > 0 {
            items.push(("Physical links", physical.to_string()));
        }
        if items.is_empty() {
            items.push((
                "Related objects",
                self.tree.nodes.len().saturating_sub(1).to_string(),
            ));
        }
        items
    }

    fn node(self, ui: &mut Ui, node: &Node, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
        let selected = node.path == self.selected;
        if selected {
            let title = if self.role == WMI {
                "WMI interface"
            } else {
                &node.label
            };
            ui.strong(format!("Selected · {title}"));
            return;
        }
        let role = if node.label.starts_with("firmware_node") {
            "Firmware node"
        } else if node.label.starts_with("physical_node") {
            "Physical device"
        } else if self.selected.starts_with(&node.path) {
            "Ancestor"
        } else if node.label.starts_with("Associated platform device") {
            "Platform device"
        } else if node.label.starts_with("Observed interrupt-parent") {
            "Interrupt parent"
        } else {
            ""
        };
        ui.horizontal_wrapped(|ui| {
            if !role.is_empty() {
                ui.colored_label(c.text_secondary, role);
            }
            let caption = if role.is_empty() || role == "Ancestor" {
                &node.label
            } else {
                leaf(&node.path)
            };
            focus.link(ui, doc, &node.path, caption);
        });
    }

    pub(super) fn inspector(
        self,
        ui: &mut Ui,
        doc: &Document,
        c: WorkbenchColors,
        focus: &mut Focus,
    ) {
        if self.role == DT {
            visual::panel(ui, c, |ui| {
                ui.strong("Device-tree properties");
                properties(
                    ui,
                    doc,
                    c,
                    focus,
                    &[
                        "DT model",
                        "DT compatible",
                        "DT status",
                        "DT reg",
                        "DT interrupts",
                        "DT interrupts-extended",
                        "DT interrupt-parent",
                    ],
                );
                ui.colored_label(c.text_secondary,"Register addresses are relative to the parent bus. Interrupt cells depend on the device binding.");
            });
        }
        visual::panel(ui, c, |ui| {
            buses::inspector(ui, self.tree, c, |ui, node| {
                self.node(ui, node, doc, c, focus)
            });
        });
        if self.role == DT {
            return;
        }
        ui.add_space(4.);
        visual::panel(ui, c, |ui| {
            if let Some(driver) = doc.observed_attribute(self.selected, "driver") {
                field(
                    ui,
                    c,
                    focus,
                    "Registered driver binding",
                    driver.display_value(),
                    "Registered driver binding",
                );
            }
            if self.role == WMI {
                properties(
                    ui,
                    doc,
                    c,
                    focus,
                    &[
                        "WMI object ID",
                        "WMI notification ID",
                        "WMI instance count",
                        "WMI interface GUID",
                    ],
                );
                ui.colored_label(c.text_secondary,"The GUID identifies an interface shared by compatible devices. No firmware methods were called.");
            }
            if let Some(node) = doc.observed_fact(ACPI) {
                ui.separator();
                ui.strong("ACPI cached enumeration");
                for key in [
                    "ACPI namespace path",
                    "ACPI unique ID",
                    "ACPI hardware ID",
                    "ACPI cached bus address",
                    "ACPI compatible IDs (cached alias)",
                ] {
                    if let Some(f) = doc.facts.iter().find(|f| {
                        !f.retained
                            && f.outcome == Outcome::Observed
                            && f.label == key
                            && f.source.parent() == Some(&node.source)
                    }) {
                        field(ui, c, focus, key, f.display_value(), key);
                    }
                }
            }
        });
    }
}

fn properties(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus, keys: &[&str]) {
    for &key in keys {
        if let Some(value) = doc.reading(key) {
            field(
                ui,
                c,
                focus,
                key.strip_prefix("DT ").unwrap_or(key),
                value,
                key,
            );
        }
    }
}
