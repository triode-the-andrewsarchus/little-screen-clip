//! Passive device views use only the selected snapshot and its registered links.
mod audio;
mod input;
mod media;
#[cfg(test)]
pub(super) mod tests;
mod usb;
use super::{Document, Focus, Outcome, visual};
use crate::system::{
    buses::{Node, Topology},
    strip::line,
};
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{Rect, Ui, pos2, vec2};
use std::path::Path;

fn topology(doc: &Document) -> Option<&Topology> {
    doc.topology.as_ref().filter(|t| !t.retained)
}

pub(super) fn headline(doc: &Document) -> Option<String> {
    let t = topology(doc)?;
    match t.heading.as_str() {
        "USB topology" => usb::headline(doc),
        "ALSA sound card" => audio::headline(doc),
        "Media access interfaces" => media::headline(doc),
        "Input access interfaces" => input::headline(doc),
        _ => None,
    }
}

pub(super) fn inspector(
    ui: &mut Ui,
    doc: &Document,
    c: WorkbenchColors,
    focus: &mut Focus,
) -> bool {
    let Some(t) = topology(doc) else { return false };
    let draw = match t.heading.as_str() {
        "USB topology" => usb::inspector,
        "ALSA sound card" => audio::inspector,
        "Input access interfaces" => input::inspector,
        "Media access interfaces" if doc.observed_fact("Media interface").is_some() => {
            media::inspector
        }
        _ => return false,
    };
    device_scope(ui, doc, t, c, |ui| draw(ui, doc, t, c, focus));
    true
}

/// A new observation must never inherit a focused link from a reused device name.
pub(super) fn device_scope(
    ui: &mut Ui,
    doc: &Document,
    t: &Topology,
    c: WorkbenchColors,
    draw: impl FnOnce(&mut Ui),
) {
    let ns = &doc.namespace;
    ui.push_id(
        (
            &doc.path,
            &doc.identity,
            &doc.kernel_identity,
            ns.mount,
            ns.pid,
            ns.network,
            ns.cgroup,
            doc.generation,
        ),
        |ui| {
            if t.coverage != Outcome::Observed {
                ui.colored_label(c.warning, format!("Partial inventory · {}", t.coverage));
            }
            draw(ui);
        },
    );
}

pub(super) fn strip(ui: &mut Ui, rect: Rect, doc: &Document, c: WorkbenchColors) -> bool {
    let Some(t) = topology(doc) else { return false };
    match t.heading.as_str() {
        "USB topology" => usb::strip(ui, rect, doc, t, c),
        "ALSA sound card" => audio::strip(ui, rect, doc, t, c),
        "Input access interfaces" => input::strip(ui, rect, doc, t, c),
        "Media access interfaces" if doc.observed_fact("Media interface").is_some() => {
            media::strip(ui, rect, doc, t, c)
        }
        _ => return false,
    }
    true
}

pub(super) fn leaf(path: &Path) -> &str {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("—")
}

fn node_link(ui: &mut Ui, doc: &Document, node: &Node, c: WorkbenchColors, focus: &mut Focus) {
    let name = leaf(&node.path);
    let selected = doc.shared_object().unwrap_or(&doc.path);
    if selected == node.path {
        ui.colored_label(c.accent, egui::RichText::new(name).strong());
    } else {
        focus.link(ui, doc, &node.path, name);
    }
}

pub(super) fn pair(ui: &mut Ui, rect: Rect, c: WorkbenchColors, label: &str, value: &str) {
    let (key, data) = rect
        .shrink2(vec2(6.0, 1.0))
        .split_top_bottom_at_fraction(0.45);
    line(ui, key, label, 12.0, c.text_secondary);
    line(ui, data, value, 14.0, c.text_primary);
}

/// Paint plain readings in source order, leaving unused strips to the fallback.
/// Only the visible prefix is formatted, including for lazily named devices.
pub(super) fn pairs<'a, V: AsRef<str>>(
    ui: &mut Ui,
    rect: Rect,
    c: WorkbenchColors,
    readings: impl IntoIterator<Item = (&'a str, V), IntoIter: ExactSizeIterator>,
) -> bool {
    let mut readings = readings.into_iter();
    let count = readings.len();
    cells(ui, rect, c, count, |ui, cell, _| {
        if let Some((label, value)) = readings.next() {
            pair(ui, cell, c, label, value.as_ref());
        }
    });
    count > 0
}

/// Keep long field values within the inspector, including on narrow windows.
pub(super) fn wrapped<T>(ui: &mut Ui, selection: Option<T>, draw: impl FnOnce(&mut Ui, T)) -> bool {
    let Some(view) = selection else { return false };
    ui.scope(|ui| {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
        draw(ui, view);
    });
    true
}

/// Keep registration controls scoped to the selected object and inspector family.
pub(super) fn registration_panel<T>(
    ui: &mut Ui,
    doc: &Document,
    c: WorkbenchColors,
    family: &'static str,
    selection: Option<T>,
    draw: impl FnOnce(&mut Ui, T),
) -> bool {
    let Some(page) = selection else { return false };
    ui.push_id((family, &doc.path, &doc.identity), |ui| {
        visual::panel(ui, c, |ui| draw(ui, page));
    });
    true
}

/// Draw a connection from the observed parent to a wrapped group of interfaces.
pub(super) fn branch(
    ui: &mut Ui,
    c: WorkbenchColors,
    y: &mut f32,
    outgoing: Option<bool>,
    draw: impl FnOnce(&mut Ui),
) {
    ui.horizontal_top(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(34.0, 20.0), egui::Sense::hover());
        let start = rect.left_center() + vec2(4.0, 0.0);
        let end = rect.right_center();
        let p = ui.painter();
        let stroke = (1.6, c.accent);
        p.vline(start.x, *y..=start.y, stroke);
        p.circle_filled(start, 3.0, c.accent);
        match outgoing {
            Some(true) => p.arrow(start, end - start, stroke),
            Some(false) => p.arrow(end, start - end, stroke),
            None => {
                p.line_segment([start, end], stroke);
            }
        }
        *y = start.y;
        ui.vertical(draw);
    });
}

/// Keep room for the most useful items and disclose omitted ones on narrow rows.
pub(super) fn cells(
    ui: &mut Ui,
    mut rect: Rect,
    c: WorkbenchColors,
    total: usize,
    mut draw: impl FnMut(&mut Ui, Rect, usize),
) {
    if total == 0 {
        return;
    }
    let visible = ((rect.width() / 125.0) as usize).clamp(1, total);
    if visible < total && rect.width() > 154.0 {
        let extra = rect.split_left_right_at_x(rect.right() - 34.0).1;
        rect.max.x = extra.min.x;
        line(
            ui,
            extra,
            &format!("+{}", total - visible),
            13.0,
            c.text_secondary,
        );
    }
    let width = rect.width() / visible as f32;
    let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    p.rect_filled(rect, 4.0, c.panel);
    for i in 0..visible {
        let x = rect.left() + i as f32 * width;
        if i > 0 {
            p.vline(x, rect.y_range().shrink(6.0), (1.0, c.border_subtle));
        }
        draw(
            ui,
            Rect::from_min_size(pos2(x, rect.top()), vec2(width, rect.height())),
            i,
        );
    }
}
