//! The arrow direction is relative to the card. Counts are registered nodes.
use super::{
    Document, Focus, Node, Topology, WorkbenchColors, branch, cells, leaf, node_link, visual,
};
use crate::system::{
    sound::{self, Interface},
    strip::line,
};
use egui::{Rect, Ui, vec2};

struct Endpoint<'a> {
    node: &'a Node,
    kind: Interface,
}

const GROUPS: [&str; 3] = ["Playback", "Capture", "Control & other"];

fn endpoints<'a>(doc: &Document, t: &'a Topology) -> [Vec<Endpoint<'a>>; 3] {
    let mut groups: [Vec<Endpoint>; 3] = Default::default();
    let card = doc
        .observed_raw("ALSA card number")
        .and_then(crate::system::buses::parse_number);
    for node in &t.nodes {
        let Some(kind) = sound::interface(leaf(&node.path)) else {
            continue;
        };
        if kind.card != card || card.is_none() || kind.role == "Sound card" {
            continue;
        }
        let i = match kind.pcm {
            Some('p') => 0,
            Some('c') => 1,
            _ => 2,
        };
        groups[i].push(Endpoint { node, kind });
    }
    for group in &mut groups {
        group.sort_by_key(|e| (e.kind.device, e.kind.role));
    }
    groups
}

fn stream_name<'a>(doc: &'a Document, name: &str) -> Option<&'a str> {
    doc.reading(&format!("PCM name · {name}"))
}

pub(super) fn headline(doc: &Document) -> Option<String> {
    let role = doc.observed_fact("ALSA interface")?;
    let name = leaf(&role.source);
    let card = doc
        .reading("Sound card name")
        .or_else(|| doc.reading("ALSA card ID"))
        .unwrap_or("ALSA");
    let detail = stream_name(doc, name).unwrap_or(role.display_value());
    Some(format!("{card} · {name} · {detail}"))
}

pub(super) fn strip(ui: &mut Ui, rect: Rect, doc: &Document, t: &Topology, c: WorkbenchColors) {
    let groups = endpoints(doc, t);
    let selected = doc.shared_object().unwrap_or(&doc.path);
    cells(ui, rect, c, groups.len(), |ui, cell, i| {
        let group = &groups[i];
        let (top, bottom) = cell
            .shrink2(vec2(8.0, 1.0))
            .split_top_bottom_at_fraction(0.5);
        line(
            ui,
            top,
            &format!("{} · {}", GROUPS[i], group.len()),
            13.0,
            c.text_primary,
        );
        if group.is_empty() {
            line(ui, bottom, "None observed", 12.0, c.text_secondary);
            return;
        }
        let p = ui.painter().with_clip_rect(cell.intersect(ui.clip_rect()));
        let step = (bottom.width() / group.len() as f32).min(22.0);
        for (j, endpoint) in group.iter().enumerate() {
            let center = bottom.left_center() + vec2(step * (j as f32 + 0.5), 0.0);
            let radius = (step * 0.34).min(6.0);
            let active = endpoint.node.path == selected;
            p.circle(
                center,
                radius,
                if active { c.accent } else { c.panel },
                (1.5, c.accent),
            );
            if !active && radius >= 4.0 {
                p.circle_filled(center, 1.6, c.accent);
            }
        }
    });
}

fn endpoint(
    ui: &mut Ui,
    doc: &Document,
    port: &Endpoint<'_>,
    c: WorkbenchColors,
    focus: &mut Focus,
) {
    ui.push_id(&port.node.path, |ui| {
        ui.horizontal_wrapped(|ui| {
            let selected = doc.shared_object().unwrap_or(&doc.path) == port.node.path;
            node_link(ui, doc, port.node, c, focus);
            if let Some(name) = stream_name(doc, leaf(&port.node.path)) {
                ui.label(name);
            } else if port.kind.pcm.is_none() {
                ui.label(port.kind.role);
            }
            if selected {
                ui.colored_label(c.accent, "Selected");
            }
        });
    });
}

pub(super) fn inspector(
    ui: &mut Ui,
    doc: &Document,
    t: &Topology,
    c: WorkbenchColors,
    focus: &mut Focus,
) {
    let read = |name| doc.reading(name).unwrap_or("—");
    visual::panel(ui, c, |ui| {
        ui.heading(doc.reading("Sound card name").unwrap_or("ALSA sound card"));
        let mut info = vec![
            ("ALSA card ID", read("ALSA card ID"), "ALSA card ID"),
            ("Card number", read("ALSA card number"), "ALSA card number"),
            ("ALSA interface", read("ALSA interface"), "ALSA interface"),
        ];
        if let Some(device) = doc.reading("ALSA device number") {
            info.push(("Device number", device, "ALSA device number"));
        }
        visual::metrics(ui, c, focus, &info);
        if let Some(role) = doc.observed_fact("ALSA interface")
            && let Some(name) = stream_name(doc, leaf(&role.source))
        {
            ui.horizontal_wrapped(|ui| {
                ui.strong(name);
                if ui.link("PCM stream information").clicked() {
                    focus.query = "PCM stream information".into();
                }
            });
        }
    });
    ui.add_space(4.0);
    let groups = endpoints(doc, t);
    visual::panel(ui, c, |ui| {
        let root = ui
            .horizontal_wrapped(|ui| {
                ui.strong("Registered endpoints");
                ui.weak("Arrows show direction at the card");
            })
            .response;
        let mut y = root.rect.bottom() + 2.0;
        for (i, group) in groups.iter().enumerate() {
            branch(ui, c, &mut y, [Some(false), Some(true), None][i], |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(format!("{} · {}", GROUPS[i], group.len()));
                    if group.is_empty() {
                        ui.weak("None observed");
                    }
                });
                let columns = if ui.available_width() >= 530.0 { 2 } else { 1 };
                for row in group.chunks(columns) {
                    ui.columns(columns, |cols| {
                        for (port, ui) in row.iter().zip(cols) {
                            endpoint(ui, doc, port, c, focus);
                        }
                    });
                }
            });
        }
        ui.separator();
        ui.weak("The card advertises these endpoints. No audio stream was opened.");
    });
}
