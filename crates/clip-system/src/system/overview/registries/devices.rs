//! Address cells narrow an existing registration list. They never initiate a bus query.
use super::*;
use crate::system::buses::Node;

pub(super) fn show(
    ui: &mut Ui,
    doc: &Document,
    tree: &Topology,
    c: WorkbenchColors,
    focus: &mut Focus,
) {
    let Some(controller) = doc.observed_fact("Registered controller") else {
        return;
    };
    let selected = doc.shared_object().unwrap_or(&doc.path);
    let adapter = controller.source == selected;
    let title = if adapter {
        "Registered device name"
    } else {
        "Controller"
    };
    ui.heading(format!("{title} · {}", controller.display_value()));
    let bus = doc.reading("Registered bus number").unwrap_or("—");
    ui.horizontal_wrapped(|ui| {
        ui.label(format!("Registered bus number · {bus}"));
        if adapter {
            ui.monospace(name(&controller.source).as_ref());
        } else {
            focus.link(ui, doc, &controller.source, &name(&controller.source));
        }
        if let Some(driver) = doc.reading("Adapter parent driver") {
            ui.weak(format!("Parent driver · {driver}"));
        }
    });
    let details: Vec<_> = [
        "Registered device name",
        "Registered I²C address",
        "Registered chip select",
        "Registered device driver",
    ]
    .into_iter()
    .filter_map(|key| {
        let value = if key == "Registered device name" {
            if adapter {
                return None;
            }
            doc.observed_attribute(selected, "name")?.display_value()
        } else {
            doc.reading(key)?
        };
        Some((key, value, key))
    })
    .collect();
    visual::metrics(ui, c, focus, &details);
    if tree.coverage != Outcome::Observed {
        ui.colored_label(
            c.warning,
            format!("Partial registrations · {}", tree.coverage),
        );
    }
    let count = children(tree, &controller.source).count();
    ui.strong(format!("Registered bus devices · {count} observed"));
    let addresses = tree.addresses.as_deref().unwrap_or_default();
    let filter = if addresses.is_empty() {
        None
    } else {
        let filter = tree.address_filter(ui, c);
        ui.weak("Select a highlighted cell to filter the list. Empty cells mean no registration was observed. Devices were not probed.");
        filter
    };
    let mut rows: Vec<_> = addresses
        .iter()
        .filter(|r| filter.is_none_or(|slot| slot == r.bin()))
        .collect();
    rows.sort_by_key(|r| (r.bits, r.address, r.target));
    for r in rows {
        entry(ui, doc, c, focus, &r.path, &r.label, r.selected);
    }
    // SPI chip selects and I²C entries with unfamiliar address flags
    // remain inspectable even when no cell represents them.
    if filter.is_none() {
        for node in children(tree, &controller.source)
            .filter(|node| !addresses.iter().any(|r| r.path == node.path))
        {
            entry(
                ui,
                doc,
                c,
                focus,
                &node.path,
                &node.label,
                node.path == selected,
            );
        }
    }
    links(ui, doc, tree, &controller.source, focus);
}

fn children<'a>(tree: &'a Topology, controller: &'a Path) -> impl Iterator<Item = &'a Node> {
    tree.nodes
        .iter()
        .filter(move |node| node.path.parent() == Some(controller))
}

fn entry(
    ui: &mut Ui,
    doc: &Document,
    c: WorkbenchColors,
    focus: &mut Focus,
    path: &Path,
    label: &str,
    selected: bool,
) {
    ui.horizontal_wrapped(|ui| {
        if selected {
            ui.colored_label(c.accent, format!("Selected · {}", name(path)));
        } else {
            focus.link(ui, doc, path, &name(path));
        }
        ui.label(label);
    });
}

fn links(ui: &mut Ui, doc: &Document, tree: &Topology, controller: &Path, focus: &mut Focus) {
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        for node in &tree.nodes {
            if node.path != controller
                && node.path.parent() != Some(controller)
                && node.path != doc.path
            {
                focus.link(ui, doc, &node.path, &node.label);
            }
        }
        for r in &doc.relations {
            if r.label.starts_with("Mux channel ") {
                focus.link(ui, doc, &r.target, &r.label);
            } else if matches!(
                r.label.as_str(),
                "Bus access interface"
                    | "Bus access node"
                    | "Registered device access"
                    | "Related subsystem object"
                    | "Related device access"
            ) {
                focus.link(ui, doc, &r.target, &name(&r.target));
            }
        }
    });
}
