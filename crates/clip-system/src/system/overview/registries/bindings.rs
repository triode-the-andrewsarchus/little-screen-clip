//! Keep verified driver backlinks separate from module holder direction.
use super::super::peripherals::branch;
use super::*;
use crate::system::buses::Node;
use std::collections::BTreeMap;

const MODULE: &str = "Module/driver relationships";
const STATE: [&str; 4] = [
    "Initialization state",
    "Reference count",
    "Module version",
    "Module taint",
];

fn devices(tree: &Topology) -> impl Iterator<Item = &Node> {
    tree.nodes
        .iter()
        .filter(|node| node.label.starts_with("Bound device "))
}

fn permissions(doc: &Document) -> BTreeMap<&str, Vec<&Fact>> {
    let mut permissions = BTreeMap::new();
    for f in &doc.facts {
        if !f.retained
            && f.origin == "Module parameter permissions"
            && f.outcome == Outcome::NotRequested
            && let Some(Value::Text(mode)) = &f.semantic
        {
            permissions
                .entry(mode.as_str())
                .or_insert_with(Vec::new)
                .push(f);
        }
    }
    permissions
}

pub(super) fn summary(doc: &Document, tree: &Topology) -> String {
    let bound = devices(tree).count();
    let lead = if tree.heading == MODULE {
        let parameters: usize = permissions(doc).values().map(Vec::len).sum();
        format!("{} · {parameters} parameter names", tree.nodes[0].label)
    } else {
        let module = doc.reading("Associated module").unwrap_or("not exposed");
        format!("{} · module {module}", tree.nodes[0].label)
    };
    let unit = if bound == 1 { "binding" } else { "bindings" };
    format!("{lead} · {bound} observed {unit}")
}

pub(super) fn preview(
    ui: &mut Ui,
    rect: Rect,
    doc: &Document,
    tree: &Topology,
    c: WorkbenchColors,
) {
    if tree.heading == MODULE {
        let fields: Vec<_> = STATE
            .iter()
            .filter_map(|key| Some((*key, doc.reading(key)?)))
            .collect();
        if !fields.is_empty() {
            cells(ui, rect, c, fields.len(), |ui, cell, i| {
                let (label, value) = fields[i];
                pair(ui, cell, c, label, value);
            });
            return;
        }
    }
    let nodes: Vec<_> = devices(tree).collect();
    if nodes.is_empty() {
        line(
            ui,
            rect,
            "No verified device backlinks observed",
            13.0,
            c.text_secondary,
        );
    } else {
        cells(ui, rect, c, nodes.len(), |ui, cell, i| {
            pair(ui, cell, c, "Bound device", &name(&nodes[i].path));
        });
    }
}

pub(super) fn show(
    ui: &mut Ui,
    doc: &Document,
    tree: &Topology,
    c: WorkbenchColors,
    focus: &mut Focus,
) {
    let root = &tree.nodes[0];
    let module = tree.heading == MODULE;
    if module {
        ui.horizontal_wrapped(|ui| {
            ui.heading(format!("Module name · {}", name(&root.path)));
            if ui.link("Module presence").clicked() {
                focus.query = "Module presence".into();
            }
        });
        let fields: Vec<_> = STATE
            .iter()
            .filter_map(|key| Some((*key, doc.reading(key)?, *key)))
            .collect();
        visual::metrics(ui, c, focus, &fields);
    } else {
        ui.heading(format!("Driver name · {}", name(&root.path)));
        ui.horizontal_wrapped(|ui| {
            ui.label(format!(
                "Driver bus · {}",
                doc.reading("Driver bus").unwrap_or("—")
            ));
            ui.label("Associated module");
            if let Some(module) = tree
                .nodes
                .iter()
                .find(|node| node.label.starts_with("Module "))
            {
                focus.link(ui, doc, &module.path, &name(&module.path));
            } else {
                ui.weak("Not exposed");
            }
        });
    }
    if tree.coverage != Outcome::Observed {
        let scope = doc
            .facts
            .iter()
            .find(|f| !f.retained && f.outcome == tree.coverage && f.label.ends_with(" inventory"));
        if let Some(fact) = scope {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(c.warning, "Partial relationships");
                if ui
                    .link(format!("{} · {}", fact.label, fact.outcome))
                    .clicked()
                {
                    focus.query.clone_from(&fact.label);
                }
            });
        } else {
            ui.colored_label(
                c.warning,
                format!("Partial relationships · {}", tree.coverage),
            );
        }
    }
    if module {
        holders(ui, doc, tree, c, focus);
    }
    bound(ui, doc, tree, c, focus);
    if module {
        parameters(ui, doc, focus);
    }
}

fn bound(ui: &mut Ui, doc: &Document, tree: &Topology, c: WorkbenchColors, focus: &mut Focus) {
    let module = tree.heading == MODULE;
    ui.separator();
    ui.strong(format!(
        "Bound device inventory · {} observed",
        devices(tree).count()
    ));
    ui.weak("Each device links back to its driver. A binding alone does not establish active use.");
    for (index, node) in tree.nodes.iter().enumerate() {
        if (index == 0 && !module) || (node.parent == Some(0) && node.label.contains(" driver ")) {
            let mut y = if module {
                ui.horizontal_wrapped(|ui| {
                    focus.link(ui, doc, &node.path, &node.label);
                })
                .response
                .rect
                .bottom()
            } else {
                ui.strong(&node.label).rect.bottom()
            };
            for device in devices(tree).filter(|node| node.parent == Some(index)) {
                branch(ui, c, &mut y, Some(true), |ui| {
                    focus.link(ui, doc, &device.path, &name(&device.path));
                });
            }
        }
    }
}

fn holders(ui: &mut Ui, doc: &Document, tree: &Topology, c: WorkbenchColors, focus: &mut Focus) {
    let mut y = ui.strong("Module relationships").rect.bottom();
    for (prefix, label, outgoing) in [
        ("Dependency ", "Depends on", true),
        ("Dependent module ", "Used by", false),
    ] {
        let peers: Vec<_> = tree
            .nodes
            .iter()
            .filter(|n| n.label.starts_with(prefix))
            .collect();
        if !peers.is_empty() {
            branch(ui, c, &mut y, Some(outgoing), |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(label);
                    for node in peers {
                        focus.link(ui, doc, &node.path, &name(&node.path));
                    }
                });
            });
        }
    }
    ui.weak("Based on holder links. Build-time dependencies may be missing.");
}

fn parameters(ui: &mut Ui, doc: &Document, focus: &mut Focus) {
    let groups = permissions(doc);
    let count: usize = groups.values().map(Vec::len).sum();
    ui.separator();
    ui.strong(format!("Parameter permissions · {count} observed"));
    ui.weak("Values were not read. Select a name to inspect its permissions.");
    if let Some(fact) = doc
        .facts
        .iter()
        .find(|f| f.label == "Module parameter inventory" && f.outcome != Outcome::Observed)
    {
        ui.label(format!("Parameter inventory · {}", fact.outcome));
    }
    for (mode, fields) in groups {
        ui.horizontal_wrapped(|ui| {
            ui.monospace(mode);
            for field in fields {
                if ui.link(&*name(&field.source)).clicked() {
                    focus.query.clone_from(&field.label);
                }
            }
        });
    }
}
