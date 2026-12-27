//! Firmware and kernel interface views use the observed object only.
//! No pathname lookup or hardware access occurs in this module.
mod boot;
mod kernel;
mod links;
#[cfg(test)]
mod tests;
use super::{
    Document, Fact, Focus, Outcome,
    peripherals::{cells, leaf, pair},
    visual,
};
use crate::system::boot_firmware::{dmi_value, machine_identity};
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{Rect, Ui};
use little_clip_core::kernel_interface::{Filesystem, Kind};

#[derive(Clone, Copy)]
enum View<'a> {
    Machine,
    Interfaces(&'static [(&'static str, &'static str)]),
    Variables,
    Kernel(Filesystem),
    Links(links::Links<'a>),
}

fn view(doc: &Document) -> Option<View<'_>> {
    if let Kind::Kernel { filesystem } = doc.kind
        && doc.interface_directory
        && doc.observed_fact("Passive inspection policy").is_some()
    {
        return Some(View::Kernel(filesystem));
    }
    if doc.observed_fact("EFI variable interface state").is_some() {
        return Some(View::Variables);
    }
    let tree = doc.topology.as_ref().filter(|t| !t.retained)?;
    match tree.heading.as_str() {
        "Firmware/platform relationships" | "Device-tree hierarchy" => {
            Some(View::Links(links::Links::new(doc, tree)))
        }
        "Machine firmware identity" => Some(View::Machine),
        "Firmware interfaces" => Some(View::Interfaces(boot::FIRMWARE)),
        "EFI interfaces" => Some(View::Interfaces(boot::EFI)),
        _ => None,
    }
}

pub(super) fn headline(doc: &Document) -> Option<String> {
    Some(match view(doc)? {
        View::Machine => machine_identity(doc),
        View::Links(data) => data.tree.summary.clone(),
        View::Interfaces(ports) => boot::interfaces_headline(doc, ports),
        View::Variables => doc.reading("EFI variable interface state")?.to_owned(),
        View::Kernel(fs) => kernel::headline(doc, fs),
    })
}

pub(super) fn strip(ui: &mut Ui, rect: Rect, doc: &Document, c: WorkbenchColors) -> bool {
    let Some(view) = view(doc) else { return false };
    let readings = match view {
        View::Machine => boot::machine_readings(doc),
        View::Links(data) => data.readings(doc),
        View::Kernel(fs) => kernel::readings(doc, fs),
        View::Interfaces(ports) => boot::interface_readings(doc, ports),
        View::Variables => vec![
            ("Inspection", "Metadata only".into()),
            ("Variable payload", "Not requested".into()),
        ],
    };
    if readings.is_empty() {
        return false;
    }
    cells(ui, rect, c, readings.len(), |ui, cell, i| {
        let (label, value) = &readings[i];
        pair(ui, cell, c, label, value);
    });
    true
}

pub(super) fn inspector(
    ui: &mut Ui,
    doc: &Document,
    c: WorkbenchColors,
    focus: &mut Focus,
) -> bool {
    let Some(view) = view(doc) else { return false };
    ui.scope(|ui| {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
        match view {
            View::Machine => boot::machine(ui, doc, c, focus),
            View::Links(data) => data.inspector(ui, doc, c, focus),
            View::Kernel(fs) => kernel::inspector(ui, doc, c, focus, fs),
            View::Interfaces(ports) => boot::interfaces(ui, doc, c, focus, ports),
            View::Variables => visual::panel(ui, c, |ui| {
                ui.strong(
                    doc.reading("EFI variable interface state")
                        .unwrap_or_default(),
                );
                ui.label("Only file metadata is inspected. Variable payloads stay unread.");
            }),
        }
    });
    true
}

/// Keep long identifiers selectable through their original field, even when
/// there is room for only one column of text.
fn field(
    ui: &mut Ui,
    c: WorkbenchColors,
    focus: &mut Focus,
    label: &str,
    value: &str,
    query: &str,
) {
    let width = ui.available_width();
    let mut reading = |ui: &mut Ui| {
        if ui
            .link(value)
            .on_hover_text(format!("Show {query} in Fields"))
            .clicked()
        {
            focus.query = query.to_owned();
        }
    };
    if width >= 400. {
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width((width * 0.4).min(225.));
                ui.colored_label(c.text_secondary, label);
            });
            reading(ui);
        });
    } else {
        ui.colored_label(c.text_secondary, label);
        reading(ui);
    }
}
