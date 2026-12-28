//! Local registrations, configured signals and access metadata. No UI-side I/O.
mod pci;
mod pins;
#[cfg(test)]
mod tests;

use super::{
    Document, Fact, Focus, Outcome,
    peripherals::{cells, leaf, pair, pairs, registration_panel},
    visual::{self, access_readings},
};
use crate::system::{buses::Topology, strip::line};
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{Rect, Ui, vec2};
use little_clip_core::{kernel_interface::Kind, path_address::display_path_cow};
use std::path::Path;

enum Page<'a> {
    Pci(pci::Endpoint<'a>),
    Pins(&'a Topology),
    Vfio,
}

fn page(doc: &Document) -> Option<Page<'_>> {
    if doc.selected_fact().is_some() || doc.topology.as_ref().is_some_and(|t| t.retained) {
        return None;
    }
    let tree = doc.topology.as_ref();
    match tree.map(|t| t.heading.as_str()) {
        Some("PCI/PCIe topology") => Some(Page::Pci(pci::Endpoint::new(doc)?)),
        Some("GPIO/PWM registration") => Some(Page::Pins(tree?)),
        Some("IOMMU group membership") if tree?.nodes.first()?.path != doc.path => Some(Page::Vfio),
        None if doc.interface_fact("VFIO registration").is_some()
            || matches!(
                doc.title.as_str(),
                "VFIO control interface"
                    | "IOMMUFD control interface"
                    | "VFIO device access interface"
            ) =>
        {
            Some(Page::Vfio)
        }
        _ => None,
    }
}

pub(super) fn headline(doc: &Document) -> Option<String> {
    Some(match page(doc)? {
        Page::Pci(endpoint) => endpoint.headline(),
        Page::Pins(tree) => pins::headline(doc, tree),
        Page::Vfio => match doc.reading("IOMMU group number") {
            Some(group) => format!(
                "{} · IOMMU group {group} · {}",
                display_path_cow(&doc.path),
                membership(doc)
            ),
            None => format!("{} · {}", display_path_cow(&doc.path), doc.title),
        },
    })
}

pub(super) fn strip(ui: &mut Ui, rect: Rect, doc: &Document, c: WorkbenchColors) -> bool {
    let Some(page) = page(doc) else { return false };
    match page {
        Page::Pci(endpoint) => endpoint.strip(ui, rect, c),
        Page::Pins(tree) => pins::strip(ui, rect, doc, tree, c),
        Page::Vfio => {
            let identity = vfio_identity(doc);
            let mut fields = identity
                .iter()
                .map(|(label, value, key)| (*label, value.as_str(), *key))
                .collect::<Vec<_>>();
            fields.extend(access_readings(doc));
            metadata(ui, rect, c, fields, "Access metadata unavailable");
        }
    }
    true
}

/// Strips display the inspector's label and reading without its filter action.
fn metadata(
    ui: &mut Ui,
    rect: Rect,
    c: WorkbenchColors,
    readings: Vec<(&str, &str, &str)>,
    empty: &str,
) {
    let fields = readings.into_iter().map(|(label, value, _)| (label, value));
    if !pairs(ui, rect, c, fields) {
        line(ui, rect, empty, 13.0, c.text_secondary);
    }
}

pub(super) fn inspector(
    ui: &mut Ui,
    doc: &Document,
    c: WorkbenchColors,
    focus: &mut Focus,
) -> bool {
    registration_panel(ui, doc, c, "expansion", page(doc), |ui, page| match page {
        Page::Pci(endpoint) => endpoint.show(ui, c, focus),
        Page::Pins(tree) => pins::show(ui, doc, tree, c, focus),
        Page::Vfio => vfio(ui, doc, c, focus),
    })
}

fn access(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    let device = matches!(doc.kind, Kind::Character { .. });
    ui.separator();
    ui.strong(if device {
        "Access node"
    } else {
        "Kernel registration directory"
    });
    visual::access(ui, doc, c, focus);
}

fn membership(doc: &Document) -> String {
    let Some(fact) = doc
        .facts
        .iter()
        .find(|f| f.label == "IOMMU membership" && !f.retained)
    else {
        return "Membership unavailable".into();
    };
    match fact.count() {
        Some(1) => "1 observed member".into(),
        Some(n) => format!("{n} observed members"),
        None => format!("Membership · {}", fact.outcome),
    }
}

/// The character device number identifies the access node. A registered group
/// number is a separate observation, even when it happens to equal the minor.
fn vfio_identity(doc: &Document) -> Vec<(&'static str, String, &'static str)> {
    let mut fields = Vec::new();
    if let Kind::Character { major, minor } = doc.kind {
        fields.push(("Character device", format!("{major}:{minor}"), ""));
    }
    if let Some(group) = doc.reading("IOMMU group number") {
        fields.push(("IOMMU group", group.to_owned(), "IOMMU group number"));
    } else if doc.interface_fact("VFIO registration").is_some() {
        fields.push((
            "Sysfs registration",
            "Not exposed".into(),
            "VFIO registration",
        ));
    } else if doc.observed_fact("Control interface").is_some() {
        fields.push((
            "Sysfs registration",
            "Control node".into(),
            "Control interface",
        ));
    } else if doc.observed_fact("VFIO device").is_some() {
        fields.push(("IOMMU group", "Not exposed".into(), "VFIO device"));
    }
    fields
}

fn vfio(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    if let Some(group) = doc.observed_fact("IOMMU group number") {
        ui.heading(format!("Group access · {}", membership(doc)));
        ui.horizontal_wrapped(|ui| {
            focus.link(ui, doc, &group.source, "Group membership");
            if let Some(device) = doc
                .relations
                .iter()
                .find(|r| r.label == "VFIO underlying device")
            {
                ui.label("Underlying device");
                focus.link(ui, doc, &device.target, leaf(&device.target));
            }
        });
        ui.weak("Group membership and driver binding do not establish VM assignment or exclusive access.");
        if let Some(tree) = &doc.topology
            && tree.coverage != Outcome::Observed
        {
            ui.colored_label(c.warning, format!("Partial membership · {}", tree.coverage));
        }
    } else {
        let (role, purpose) = match doc.title.as_str() {
            "IOMMUFD control interface" => (
                "I/O address spaces",
                "Programs use IOMMUFD to manage the memory mappings that devices use for I/O.",
            ),
            "VFIO device access interface" => (
                "Individual device access",
                "This interface represents a single device. No group membership was confirmed.",
            ),
            _ => (
                "VFIO container control",
                "A container lets a program manage an I/O address space for one or more IOMMU groups.",
            ),
        };
        ui.heading(role);
        ui.label(purpose);
        if doc.interface_fact("VFIO registration").is_some() {
            ui.colored_label(c.warning, "Only the device node was found. Its presence cannot confirm that the control interface is available.");
        }
        ui.weak("This view cannot establish VM assignment or container use.");
    }
    let identity = vfio_identity(doc);
    let fields = identity
        .iter()
        .map(|(label, value, key)| (*label, value.as_str(), *key))
        .collect::<Vec<_>>();
    visual::metrics(ui, c, focus, &fields);
    access(ui, doc, c, focus);
}
