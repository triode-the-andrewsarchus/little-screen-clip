//! Keep a device's own configuration separate from its hubs and endpoints.
use super::{
    Document, Focus, Node, Topology, WorkbenchColors, cells, leaf, node_link, pair, visual,
};
use crate::system::buses;
use egui::{Rect, Sense, Ui, pos2, vec2};
use std::path::Path;

fn device(doc: &Document) -> Option<&Path> {
    Some(&doc.observed_fact("Physical USB port path")?.source)
}

fn field<'a>(doc: &'a Document, path: &Path, key: &str) -> &'a str {
    doc.observed_attribute(path, key)
        .and_then(|f| f.value.as_deref())
        .filter(|s| !s.is_empty())
        .unwrap_or("—")
}

pub(super) fn headline(doc: &Document) -> Option<String> {
    let root = device(doc)?;
    let product = doc
        .observed_attribute(root, "product")
        .and_then(|f| f.value.as_deref())
        .filter(|s| !s.is_empty())
        .unwrap_or("USB device");
    let selected = doc.shared_object().unwrap_or(&doc.path);
    let mut title = format!(
        "{product} · {}:{} · {}",
        field(doc, root, "idVendor"),
        field(doc, root, "idProduct"),
        field(doc, root, "speed")
    );
    if selected != root {
        title = format!("{} · {title}", leaf(selected));
    }
    Some(title)
}

fn function(doc: &Document, node: &Node) -> String {
    let class = field(doc, &node.path, "bInterfaceClass");
    if class == "—" {
        "Class unavailable".into()
    } else {
        buses::interface_class(class)
    }
}

fn functions<'a>(t: &'a Topology, root: &Path) -> impl Iterator<Item = (usize, &'a Node)> {
    t.nodes
        .iter()
        .enumerate()
        .filter(move |(_, n)| n.path.parent() == Some(root) && leaf(&n.path).contains(':'))
}

fn port(name: &str) -> Option<u32> {
    let (bus, route) = name.split_once('-')?;
    buses::parse_number(bus)?;
    route
        .split('.')
        .map(buses::parse_number)
        .try_fold(0, |_, n| n.filter(|p| *p > 0))
}

fn hop(node: &Node, selected: bool) -> String {
    let name = leaf(&node.path);
    if buses::numbered(name, "usb") {
        "Root hub".into()
    } else if let Some(n) = port(name) {
        if selected {
            format!("Port {n}")
        } else {
            format!("Hub · port {n}")
        }
    } else {
        "Controller".into()
    }
}

fn route(
    ui: &mut Ui,
    doc: &Document,
    t: &Topology,
    root: &Path,
    c: WorkbenchColors,
    focus: &mut Focus,
) {
    let hops: Vec<_> = t
        .nodes
        .iter()
        .filter(|node| root.starts_with(&node.path))
        .collect();
    if hops.is_empty() {
        return;
    }
    let columns = ((ui.available_width() / 116.0) as usize).max(1);
    for row in hops.chunks(columns) {
        ui.columns(row.len(), |cols| {
            for (&node, ui) in row.iter().zip(cols) {
                let last = node.path == root;
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.weak(hop(node, last));
                    let (r, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 15.0), Sense::hover());
                    let p = ui.painter();
                    let margin = ui.spacing().item_spacing.x / 2.0;
                    let begin = if node.parent.is_none() {
                        r.center().x
                    } else {
                        r.left() - margin
                    };
                    let end = if last {
                        r.center().x
                    } else {
                        r.right() + margin
                    };
                    p.hline(begin..=end, r.center().y, (2.0, c.accent));
                    p.circle(
                        r.center(),
                        if last { 6.0 } else { 4.0 },
                        if last { c.accent } else { c.panel },
                        (2.0, c.accent),
                    );
                    node_link(ui, doc, node, c, focus);
                });
            }
        });
    }
}

fn power_mode(raw: &str) -> Option<String> {
    let flags = u8::from_str_radix(raw.trim_start_matches("0x"), 16).ok()?;
    if flags & 0x80 == 0 {
        return None;
    }
    let mut power = if flags & 0x40 != 0 {
        "Self-powered".to_owned()
    } else {
        "Bus-powered".to_owned()
    };
    if flags & 0x20 != 0 {
        power.push_str(" · remote wake supported");
    }
    Some(power)
}

fn interfaces(
    ui: &mut Ui,
    doc: &Document,
    t: &Topology,
    root: &Path,
    c: WorkbenchColors,
    focus: &mut Focus,
) {
    ui.strong("USB functions");
    let mut list = functions(t, root).peekable();
    if list.peek().is_none() {
        ui.weak("No registered interfaces observed.");
    }
    for (index, node) in list {
        ui.push_id(&node.path, |ui| {
            ui.horizontal_wrapped(|ui| {
                node_link(ui, doc, node, c, focus);
                ui.strong(function(doc, node));
                if let Some(bound) = doc.observed_attribute(&node.path, "driver") {
                    ui.label(format!("Driver · {}", bound.display_value()));
                }
                if let Some(alt) = doc.observed_attribute(&node.path, "bAlternateSetting") {
                    ui.weak(format!("Alternate setting {}", alt.display_value()));
                }
            });
            ui.indent("endpoints", |ui| {
                for ep in t
                    .nodes
                    .iter()
                    .filter(|ep| ep.parent == Some(index) && leaf(&ep.path).starts_with("ep_"))
                {
                    ui.horizontal_wrapped(|ui| {
                        focus.link(ui, doc, &ep.path, &ep.label);
                        if let Some(interval) = doc.observed_attribute(&ep.path, "interval") {
                            ui.weak(format!("Interval {}", interval.display_value()));
                        }
                    });
                }
            });
        });
    }
}

fn downstream(
    ui: &mut Ui,
    doc: &Document,
    t: &Topology,
    root: &Path,
    c: WorkbenchColors,
    focus: &mut Focus,
) {
    let links: Vec<_> = t
        .nodes
        .iter()
        .filter_map(|node| Some((buses::usb::downstream_port(root, &node.path)?, node)))
        .collect();
    let count = doc
        .observed_attribute(root, "maxchild")
        .and_then(|fact| buses::parse_number(fact.display_value()))
        .filter(|n| (1..=31).contains(n));
    if links.is_empty() && count.is_none() {
        return;
    }
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        ui.strong("Downstream devices");
        ui.label(format!("{} observed", links.len()));
        if let Some(count) = count {
            ui.weak(format!("{count} hub ports"));
            for port in 1..=count {
                let registered = links.iter().any(|(p, _)| *p == port);
                let (r, _) = ui.allocate_exact_size(vec2(23.0, 19.0), Sense::hover());
                let p = ui.painter();
                p.rect_filled(r, 3.0, if registered { c.accent } else { c.recessed });
                p.text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    port,
                    egui::FontId::proportional(13.0),
                    if registered {
                        c.panel
                    } else {
                        c.text_secondary
                    },
                );
            }
        }
    });
    if links.len() > 8 {
        ui.weak("Names and speeds sampled for the first eight devices.");
    }
    let columns = if ui.available_width() >= 490.0 { 2 } else { 1 };
    for row in links.chunks(columns) {
        ui.columns(columns, |cols| {
            for ((number, node), ui) in row.iter().zip(cols) {
                ui.horizontal_wrapped(|ui| {
                    focus.link(ui, doc, &node.path, &format!("Port {number}"));
                    let product = doc
                        .observed_attribute(&node.path, "product")
                        .and_then(|f| f.value.as_deref())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| leaf(&node.path));
                    ui.add(egui::Label::new(product).truncate())
                        .on_hover_text(&node.label);
                });
            }
        });
    }
}

pub(super) fn inspector(
    ui: &mut Ui,
    doc: &Document,
    t: &Topology,
    c: WorkbenchColors,
    focus: &mut Focus,
) {
    let Some(root) = device(doc) else { return };
    let read = |key| field(doc, root, key);
    visual::panel(ui, c, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.heading(
                doc.observed_attribute(root, "product")
                    .and_then(|f| f.value.as_deref())
                    .filter(|v| !v.is_empty())
                    .unwrap_or_else(|| leaf(root)),
            );
            if let Some(manufacturer) = doc.observed_attribute(root, "manufacturer") {
                ui.weak(manufacturer.display_value());
            }
        });
        visual::metrics(
            ui,
            c,
            focus,
            &[
                ("USB vendor ID", read("idVendor"), "USB vendor ID"),
                ("USB product ID", read("idProduct"), "USB product ID"),
                (
                    "Negotiated USB speed",
                    read("speed"),
                    "Negotiated USB speed",
                ),
                (
                    "Max. bus current",
                    read("bMaxPower"),
                    "configuration maximum power",
                ),
            ],
        );
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if let Some(power) = power_mode(read("bmAttributes")) {
                ui.label(power);
            }
            if let Some(status) = doc.observed_attribute(root, "power/runtime_status") {
                ui.weak(format!("Power state · {}", status.display_value()));
            }
            if let Some(config) = doc.observed_attribute(root, "bConfigurationValue") {
                ui.weak(format!("Configuration {}", config.display_value()));
            }
        });
    });
    ui.add_space(4.0);
    visual::panel(ui, c, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.strong("USB port path");
            if let Some(address) = doc.observed_attribute(root, "devnum") {
                ui.weak(format!("Device address {}", address.display_value()));
            }
        });
        route(ui, doc, t, root, c, focus);
        downstream(ui, doc, t, root, c, focus);
    });
    ui.add_space(4.0);
    visual::panel(ui, c, |ui| interfaces(ui, doc, t, root, c, focus));
}

pub(super) fn strip(ui: &mut Ui, rect: Rect, doc: &Document, t: &Topology, c: WorkbenchColors) {
    let Some(root) = device(doc) else { return };
    let mut classes = Vec::new();
    for (_, node) in functions(t, root) {
        let class = function(doc, node);
        if !classes.contains(&class) {
            classes.push(class);
        }
    }
    let caption = if let Some(ports) = doc.observed_attribute(root, "maxchild") {
        format!("Hub · {} ports", ports.display_value())
    } else if classes.is_empty() {
        "No classes observed".into()
    } else {
        classes.join(" · ")
    };
    cells(ui, rect, c, 4, |ui, cell, i| match i {
        0 => {
            let hops = t
                .nodes
                .iter()
                .filter(|node| root.starts_with(&node.path))
                .count();
            let width = (hops as f32 * 13.0).min(cell.width() * 0.4);
            let mut text = cell;
            if hops > 0 && cell.width() > 110.0 {
                let p = ui.painter().with_clip_rect(cell.intersect(ui.clip_rect()));
                let start = pos2(cell.left() + 10.0, cell.center().y);
                let step = vec2(width / hops as f32, 0.0);
                p.line_segment([start, start + step * (hops - 1) as f32], (1.5, c.accent));
                for index in 0..hops {
                    p.circle(
                        start + step * index as f32,
                        3.0,
                        if index + 1 == hops { c.accent } else { c.panel },
                        (1.5, c.accent),
                    );
                }
                text.min.x += width + 4.0;
            }
            pair(ui, text, c, "USB port path", leaf(root))
        }
        1 => pair(ui, cell, c, "Functions", &caption),
        2 => pair(
            ui,
            cell,
            c,
            "Max. bus current",
            field(doc, root, "bMaxPower"),
        ),
        _ => pair(
            ui,
            cell,
            c,
            "Power state",
            field(doc, root, "power/runtime_status"),
        ),
    });
}
