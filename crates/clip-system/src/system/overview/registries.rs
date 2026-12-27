//! Navigable kernel registrations built entirely from the accepted observation.
mod bindings;
mod devices;
mod directories;
#[cfg(test)]
pub(super) mod tests;

use super::{
    Document, Fact, Focus, Outcome, Value,
    peripherals::{cells, pair},
    registrations, visual,
};
use crate::system::{
    buses::{self, Topology},
    strip::line,
};
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{Rect, Ui};
use little_clip_core::kernel_interface::{Filesystem, Kind};
use little_clip_core::path_address::display_path_cow;
use std::{borrow::Cow, path::Path};

#[derive(Clone, Copy)]
enum Page<'a> {
    Directory(&'a Topology),
    Children(&'a Fact),
    Bindings(&'a Topology),
    Devices(&'a Topology),
}

fn page(doc: &Document) -> Option<Page<'_>> {
    if doc.selected_fact().is_some() {
        return None;
    }
    if let Some(t) = &doc.topology {
        if t.retained || t.nodes.is_empty() {
            return None;
        }
        let sysfs = doc.interface_directory
            && matches!(
                doc.kind,
                Kind::Kernel {
                    filesystem: Filesystem::Sysfs
                }
            );
        return match t.heading.as_str() {
            "Registered bus devices" if doc.reading("Registered controller").is_some() => {
                Some(Page::Devices(t))
            }
            "Driver bindings" | "Module/driver relationships" if sysfs => Some(Page::Bindings(t)),
            _ if sysfs
                && t.heading == doc.title
                && doc
                    .observed_fact("Directory purpose")
                    .is_some_and(|f| f.source == t.nodes[0].path) =>
            {
                Some(Page::Directory(t))
            }
            _ => None,
        };
    }
    // A child inventory is supplemental on typed objects. Avoid replacing
    // dedicated measurements or relationship views with a generic list.
    let Document {
        interface_directory: true,
        kind: Kind::Kernel {
            filesystem: Filesystem::Sysfs,
        },
        telemetry: None,
        storage: None,
        cpu: None,
        numa: None,
        ..
    } = doc
    else {
        return None;
    };
    if doc.title != "sysfs object" {
        return None;
    }
    doc.facts
        .iter()
        .find(|f| f.label == "Child device inventory" && f.count().is_some_and(|n| n > 0))
        .map(Page::Children)
}

pub(super) fn applies(doc: &Document) -> bool {
    page(doc).is_some()
}

fn name(path: &Path) -> Cow<'_, str> {
    display_path_cow(path.file_name().map(Path::new).unwrap_or(path))
}

pub(super) fn headline(doc: &Document) -> Option<String> {
    Some(match page(doc)? {
        Page::Directory(tree) => directories::summary(doc, tree),
        Page::Children(fact) => format!(
            "{} · {} directly registered children",
            name(&fact.source),
            fact.count_text()
        ),
        Page::Bindings(tree) => bindings::summary(doc, tree),
        Page::Devices(tree) => tree.summary.clone(),
    })
}

pub(super) fn strip(ui: &mut Ui, rect: Rect, doc: &Document, c: WorkbenchColors) -> bool {
    match page(doc) {
        Some(Page::Directory(tree)) => directories::preview(ui, rect, doc, tree, c),
        Some(Page::Children(_)) => {
            directories::preview_items(ui, rect, c, &directories::children(doc))
        }
        Some(Page::Bindings(tree)) => bindings::preview(ui, rect, doc, tree, c),
        Some(Page::Devices(tree)) => buses::paint(ui, rect, tree, c),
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
    ui.push_id(("registrations", &doc.path, &doc.identity), |ui| {
        visual::panel(ui, c, |ui| match page {
            Page::Directory(tree) => directories::show(ui, doc, tree, c, focus),
            Page::Children(fact) => directories::show_children(ui, doc, fact, c, focus),
            Page::Bindings(tree) => bindings::show(ui, doc, tree, c, focus),
            Page::Devices(tree) => devices::show(ui, doc, tree, c, focus),
        });
    });
    true
}
