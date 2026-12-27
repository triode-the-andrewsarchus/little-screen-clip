//! Character interface contracts are selected by the pinned major and minor.
//! No terminal input, random bytes, screen cells or log records are requested.
mod sessions;
mod special;

use super::{
    Document, Focus, Outcome, Value,
    peripherals::{branch, cells, pair},
    visual,
};
use crate::system::terminal;
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{Rect, Ui};
use little_clip_core::kernel_interface::{Filesystem, Kind};

#[derive(Clone, Copy)]
enum View {
    Console,
    Virtual(u8),
    Pty,
    Special,
}

fn view(doc: &Document) -> Option<View> {
    match doc.kind {
        Kind::Character { major: 7, .. }
            if doc.observed_fact("Console screen interface").is_some() =>
        {
            Some(View::Console)
        }
        Kind::Character {
            major: 4,
            minor: minor @ 0..=63,
        } => Some(View::Virtual(minor as u8)),
        Kind::Kernel {
            filesystem: Filesystem::Sysfs,
        } if doc.interface_directory
            && doc
                .facts
                .iter()
                .any(|f| f.label == "Virtual-console activity" && !f.retained) =>
        {
            let object = doc.shared_object().unwrap_or(&doc.path);
            terminal::vt_number(object.file_name()?.to_str()?).map(View::Virtual)
        }
        Kind::Character {
            major: 136..=143, ..
        } => Some(View::Pty),
        Kind::Character { .. } if doc.observed_fact("Interface semantics").is_some() => {
            Some(View::Special)
        }
        _ => None,
    }
}

pub(super) fn headline(doc: &Document) -> Option<String> {
    Some(match view(doc)? {
        View::Console => format!("Console target · {}", doc.reading("Console target")?),
        View::Virtual(number) => doc
            .reading("Virtual-console activity")
            .map(str::to_owned)
            .unwrap_or_else(|| format!("tty{number} · Activity unknown")),
        View::Pty => "Pseudoterminal · Session and process links".into(),
        View::Special => special::headline(doc),
    })
}

pub(super) fn strip(ui: &mut Ui, rect: Rect, doc: &Document, c: WorkbenchColors) -> bool {
    let Some(view) = view(doc) else { return false };
    let mut items = match view {
        View::Console => vec![
            (
                "Cell format",
                doc.reading("Console cell layout")
                    .unwrap_or("Unknown")
                    .to_owned(),
            ),
            ("Capture", "On request".into()),
        ],
        View::Special => special::readings(doc),
        View::Virtual(number) => sessions::readings(doc, Some(number)),
        View::Pty => sessions::readings(doc, None),
    };
    for (label, key) in [("Owner · UID:GID", "Owner"), ("Mode", "Permissions")] {
        if let Some(value) = doc.reading(key) {
            items.push((label, value.to_owned()));
        }
    }
    if items.is_empty() {
        return false;
    }
    cells(ui, rect, c, items.len(), |ui, cell, i| {
        pair(ui, cell, c, items[i].0, &items[i].1);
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
            View::Console => special::console(ui, doc, c, focus),
            View::Special => special::inspector(ui, doc, c, focus),
            View::Virtual(number) => sessions::inspector(ui, doc, c, focus, Some(number)),
            View::Pty => sessions::inspector(ui, doc, c, focus, None),
        }
    });
    true
}

fn ownership(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    let Some(mode) = doc.observed_fact("Permissions") else {
        return;
    };
    let bits = mode.mode_bits();
    let mut values = vec![("Mode", mode.display_value(), "Permissions")];
    if let Some(bits) = &bits {
        values.push(("Owner / group / others", bits, "Permissions"));
    }
    if let Some(owner) = doc.reading("Owner") {
        values.push(("Owner · UID:GID", owner, "Owner"));
    }
    ui.add_space(4.);
    visual::panel(ui, c, |ui| {
        ui.strong("Node permissions");
        visual::metrics(ui, c, focus, &values);
        if doc.observed_fact("Console screen access").is_none()
            && let Some(access) = doc.reading("Access")
        {
            ui.colored_label(c.text_secondary, access);
        }
    });
}
