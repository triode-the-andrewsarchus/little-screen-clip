//! Local registrations, configured signals and access metadata. No UI-side I/O.
mod pci;
mod pins;
#[cfg(test)]
mod tests;

use super::{
    Document, Fact, Focus, Outcome,
    peripherals::{cells, leaf, pair},
    visual,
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
        None if doc.reading("VFIO registration").is_some()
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
    match page(doc) {
        Some(Page::Pci(endpoint)) => endpoint.strip(ui, rect, c),
        Some(Page::Pins(tree)) => pins::strip(ui, rect, doc, tree, c),
        Some(Page::Vfio) => {
            let fields = access_readings(doc);
            if fields.is_empty() {
                line(
                    ui,
                    rect,
                    "Access metadata unavailable",
                    13.0,
                    c.text_secondary,
                );
            }
            cells(ui, rect, c, fields.len(), |ui, cell, i| {
                pair(ui, cell, c, fields[i].0, fields[i].1)
            });
        }
        None => return false,
    }
    true
}

pub(super) fn inspector(
    ui: &mut Ui,
    doc: &Document,
    c: WorkbenchColors,
    focus: &mut Focus,
) -> bool {
    let Some(page) = page(doc) else { return false };
    ui.push_id(("expansion", &doc.path, &doc.identity), |ui| {
        visual::panel(ui, c, |ui| match page {
            Page::Pci(endpoint) => endpoint.show(ui, c, focus),
            Page::Pins(tree) => pins::show(ui, doc, tree, c, focus),
            Page::Vfio => vfio(ui, doc, c, focus),
        });
    });
    true
}

fn access_readings(doc: &Document) -> Vec<(&'static str, &str, &'static str)> {
    [("Permissions", "Permissions"), ("Owner · UID:GID", "Owner")]
        .into_iter()
        .filter_map(|(label, key)| {
            let fact = doc.observed_fact(key)?;
            (fact.interface && fact.source == doc.path).then_some((
                label,
                fact.display_value(),
                key,
            ))
        })
        .collect()
}

fn access(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    let device = matches!(doc.kind, Kind::Character { .. });
    ui.separator();
    ui.strong(if device {
        "Access node"
    } else {
        "Kernel registration directory"
    });
    let mut readings = access_readings(doc);
    let mode = doc.observed_fact("Permissions").and_then(Fact::mode_bits);
    if let Some(mode) = &mode {
        readings.push(("Owner · group · other", mode, "Permissions"));
    }
    visual::metrics(ui, c, focus, &readings);
    if let Some(text) = doc.reading("Access") {
        ui.weak(text);
    }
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

fn vfio(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    if let Some(group) = doc.observed_fact("IOMMU group number") {
        ui.heading(format!(
            "IOMMU group {} · {}",
            group.display_value(),
            membership(doc)
        ));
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
    } else if let Some(note) = doc.reading("VFIO registration") {
        ui.colored_label(c.warning, note);
    } else if let Some(note) = doc
        .reading("Control interface")
        .or_else(|| doc.reading("VFIO device"))
    {
        ui.label(note);
    }
    access(ui, doc, c, focus);
}
