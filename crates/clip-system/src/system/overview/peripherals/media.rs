//! Media nodes share an owner, but only each node's own metadata describes its role.
use super::{
    Document, Focus, Node, Outcome, Topology, WorkbenchColors, branch, cells, leaf, node_link,
    pair, visual,
};
use egui::{Rect, Ui, vec2};
use std::path::Path;

struct Interface<'a> {
    node: &'a Node,
    role: &'a str,
    cached: Option<&'a str>,
    selected: bool,
}

fn interfaces<'a>(doc: &'a Document, t: &'a Topology) -> impl Iterator<Item = Interface<'a>> {
    let selected = doc
        .observed_fact("Media interface")
        .map(|fact| &fact.source);
    t.nodes.iter().filter_map(move |node| {
        let reading = |prefix: &str| {
            doc.facts
                .iter()
                .find(|fact| {
                    fact.source == node.path
                        && !fact.retained
                        && fact.outcome == Outcome::Observed
                        && fact.label.starts_with(prefix)
                })
                .map(|fact| fact.display_value())
        };
        Some(Interface {
            node,
            role: reading("Media interface")?,
            cached: reading("Cached V4L2 capabilities"),
            selected: selected == Some(&node.path),
        })
    })
}

fn name<'a>(doc: &'a Document, path: &Path) -> Option<&'a str> {
    doc.observed_attribute(path, "name")
        .or_else(|| doc.observed_attribute(path, "model"))
        .and_then(|f| f.value.as_deref())
        .filter(|s| !s.is_empty())
}

pub(super) fn headline(doc: &Document) -> Option<String> {
    let selected = doc.observed_fact("Media interface")?;
    let product = name(doc, &selected.source).unwrap_or_else(|| leaf(&selected.source));
    let driver = doc.reading("Media driver").unwrap_or("driver unavailable");
    Some(format!(
        "{product} · {driver} · {}",
        selected.display_value()
    ))
}

fn symbol(ui: &Ui, rect: Rect, c: WorkbenchColors, interface: &Interface<'_>) {
    let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let ink = if interface.selected {
        c.accent
    } else {
        c.text_secondary
    };
    let center = rect.center();
    let edge = (1.6, ink);
    if interface.role == "Media controller" {
        for offset in [-7.0, 7.0] {
            let tip = center + vec2(7.0, offset);
            p.line_segment([center - vec2(7.0, 0.0), tip], edge);
            p.circle_filled(tip, 3.2, ink);
        }
        p.circle_filled(center - vec2(7.0, 0.0), 3.2, ink);
    } else {
        let bounds = Rect::from_center_size(center, vec2(21.0, 16.0));
        p.rect_stroke(bounds, 3.0, edge, egui::StrokeKind::Inside);
        p.circle_stroke(center, 3.5, edge);
    }
}

pub(super) fn strip(ui: &mut Ui, rect: Rect, doc: &Document, t: &Topology, c: WorkbenchColors) {
    let interfaces: Vec<_> = interfaces(doc, t).collect();
    cells(ui, rect, c, interfaces.len(), |ui, cell, i| {
        let item = &interfaces[i];
        let mut content = cell;
        if cell.width() > 116.0 {
            let (icon, text) = cell.split_left_right_at_x(cell.left() + 35.0);
            symbol(ui, icon, c, item);
            content = text;
        }
        let mut title = leaf(&item.node.path).to_string();
        if item.selected {
            title.push_str(" · selected");
        }
        if let Some(cached) = item.cached {
            pair(ui, content, c, &title, &format!("{cached} · cached"));
        } else {
            pair(ui, content, c, &title, item.role);
        }
    });
}

fn description(item: &Interface<'_>) -> &'static str {
    match item.role {
        "Media controller" => "Describes media entities and their links.",
        "V4L2 subdevice" => "Exposes controls for one component of the media pipeline.",
        "VBI interface" => "Carries data from the vertical blanking interval.",
        "Software radio interface" => "Handles digital radio samples.",
        "Radio interface" => "Exposes radio tuner or modulator controls.",
        _ if item.cached.is_some() => "Capabilities come from the udev cache.",
        _ => "The registration alone does not identify the stream format or direction.",
    }
}

pub(super) fn inspector(
    ui: &mut Ui,
    doc: &Document,
    t: &Topology,
    c: WorkbenchColors,
    focus: &mut Focus,
) {
    let Some(selected) = doc.observed_fact("Media interface") else {
        return;
    };
    let title = if selected.display_value() == "Media controller" {
        "Media controller model"
    } else {
        "Video device name"
    };
    visual::panel(ui, c, |ui| {
        ui.weak(title);
        ui.heading(name(doc, &selected.source).unwrap_or_else(|| leaf(&selected.source)));
        let mut values = vec![(
            "Media driver",
            doc.reading("Media driver").unwrap_or("—"),
            "Media driver",
        )];
        if let Some(index) = doc.observed_attribute(&selected.source, "index") {
            values.push((
                "Registration index",
                index.display_value(),
                "Video registration index",
            ));
        }
        if let Some(cached) = doc.reading("Cached V4L2 capabilities") {
            values.push(("Cached capabilities", cached, "Cached V4L2 capabilities"));
        }
        visual::metrics(ui, c, focus, &values);
    });
    ui.add_space(4.0);
    visual::panel(ui, c, |ui| {
        let root = ui
            .horizontal_wrapped(|ui| {
                if let Some(parent) = doc.observed_fact("Media parent connection") {
                    ui.strong("Registered interfaces");
                    focus.link(ui, doc, &parent.source, leaf(&parent.source));
                } else {
                    ui.strong("Selected interface");
                    ui.weak("No registered parent identified");
                }
            })
            .response;
        let mut y = root.rect.bottom() + 2.0;
        for item in interfaces(doc, t) {
            branch(ui, c, &mut y, None, |ui| {
                ui.push_id(&item.node.path, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        node_link(ui, doc, item.node, c, focus);
                        ui.strong(item.role);
                        if item.selected {
                            ui.colored_label(c.accent, "Selected");
                        }
                        if let Some(cached) = item.cached {
                            ui.label(format!("Cached · {cached}"));
                        }
                    });
                    if let Some(peer) = name(doc, &item.node.path)
                        && Some(peer) != name(doc, &selected.source)
                    {
                        ui.label(peer);
                    }
                    ui.weak(description(&item));
                });
            });
        }
        ui.separator();
        ui.weak("Only registered associations are shown. No frames, controls or signal routes were queried.");
    });
}
