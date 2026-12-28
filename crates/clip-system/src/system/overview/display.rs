//! DRM connector and graphics card views use only the accepted observation.
//! In particular, a connected monitor can have a disabled encoder.
mod monitor;
#[cfg(test)]
mod tests;
use super::{
    Document, Fact, Focus, Outcome,
    peripherals::{cells, device_scope, leaf, pair, pairs},
    visual,
};
use crate::system::{
    buses::{Topology, numbered},
    drm::Access,
};
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{Rect, Ui, vec2};
pub(super) use monitor::screen;
use std::path::Path;

const TIMING: &str = "Advertised base EDID detailed timing";

struct Port<'a> {
    path: &'a Path,
    name: &'a str,
    status: &'a str,
    encoder: &'a str,
    dpms: Option<&'a str>,
    modes: Option<&'a str>,
    edid: Vec<&'a Fact>,
}

impl<'a> Port<'a> {
    fn read(doc: &'a Document, path: &'a Path, anchor: &Fact) -> Option<Self> {
        let (card, name) = leaf(path).split_once('-')?;
        if !numbered(card, "card") || name.is_empty() {
            return None;
        }
        let attr = |key| {
            doc.observed_attribute(path, key)
                .filter(|f| f.observed_generation == anchor.observed_generation)
                .and_then(|f| f.value.as_deref())
        };
        let status = attr("status").unwrap_or("Unavailable");
        // A disconnected connector can retain its last display's EDID.
        // Keep the original evidence in Fields without drawing a monitor from it.
        let edid = doc
            .facts
            .iter()
            .filter(|f| {
                status == "connected"
                    && !f.retained
                    && f.observed_generation == anchor.observed_generation
                    && f.source.parent() == Some(path)
                    && f.source.ends_with("edid")
            })
            .collect();
        Some(Self {
            path,
            name,
            status,
            encoder: attr("enabled").unwrap_or("Unavailable"),
            dpms: attr("dpms"),
            modes: (status == "connected").then(|| attr("modes")).flatten(),
            edid,
        })
    }

    fn identity(&self, label: &str) -> Option<&'a str> {
        self.edid
            .iter()
            .find(|f| f.label == label && f.outcome == Outcome::Observed)?
            .value
            .as_deref()
    }

    fn icon(&self, ui: &Ui, cell: Rect, c: WorkbenchColors) -> Rect {
        if cell.width() < 127.0 || cell.height() < 28.0 {
            return cell;
        }
        let (area, rest) = cell.split_left_right_at_x(cell.left() + 40.0);
        screen(
            ui,
            area.shrink2(vec2(4.0, 7.0)),
            c,
            self.status,
            self.size(),
        );
        rest
    }
}

struct View<'a> {
    doc: &'a Document,
    tree: &'a Topology,
    access: Access,
    path: &'a Path,
    ports: Vec<Port<'a>>,
}

impl<'a> View<'a> {
    fn new(doc: &'a Document) -> Option<Self> {
        let tree = doc
            .topology
            .as_ref()
            .filter(|t| t.heading == "Display connectors")?;
        // A failed refresh can preserve the registration for this identity.
        // Never combine an old port list with fresh status or EDID fields.
        let anchor = if tree.retained {
            doc.facts
                .iter()
                .find(|f| f.retained && f.label == "Display interpretation")?
        } else {
            doc.observed_fact("Display interpretation")?
        };
        let mut ports: Vec<_> = if tree.retained {
            Vec::new()
        } else if let Some(port) = Port::read(doc, &anchor.source, anchor) {
            // An explicit connector remains meaningful if its card disappeared.
            vec![port]
        } else {
            tree.nodes
                .iter()
                .filter_map(|n| Port::read(doc, &n.path, anchor))
                .collect()
        };
        ports.sort_by_key(|p| (p.status != "connected", p.path));
        Some(Self {
            doc,
            tree,
            access: Access::of(leaf(&anchor.source)),
            path: &anchor.source,
            ports,
        })
    }

    fn selected(&self) -> Option<&Port<'a>> {
        self.ports.iter().find(|p| p.path == self.path)
    }

    fn counts(&self) -> String {
        if self.ports.is_empty() {
            return "No connectors observed".into();
        }
        let connected = self
            .ports
            .iter()
            .filter(|p| p.status == "connected")
            .count();
        let noun = if self.ports.len() == 1 {
            "port"
        } else {
            "ports"
        };
        format!(
            "{connected} connected · {} {noun} observed",
            self.ports.len()
        )
    }

    fn gpu(&self) -> Option<(&'a Path, &'a str)> {
        let root = self.tree.nodes.first()?;
        if numbered(leaf(&root.path), "card") || root.path == self.path {
            return None;
        }
        let model = self.doc.facts.iter().find(|f| {
            f.label == "Model (device database)"
                && f.source == root.path
                && f.outcome == Outcome::Observed
                && !f.retained
        });
        Some((
            &root.path,
            model.map_or_else(|| leaf(&root.path), Fact::display_value),
        ))
    }

    // The primary node can already have a more specific relation in the tree.
    // Sibling registration then contributes only control and render links.
    fn siblings(&self) -> impl Iterator<Item = (&'static str, &'a Path)> {
        let primary = self
            .tree
            .nodes
            .iter()
            .filter(|node| numbered(leaf(&node.path), "card"))
            .map(|node| ("Primary card", node.path.as_path()));
        let others = self
            .doc
            .relations
            .iter()
            .filter(|r| r.label == "Related DRM interface")
            .filter_map(|r| {
                let caption = match Access::of(leaf(&r.target)) {
                    Access::Render => "Render",
                    Access::Legacy => "Control",
                    _ => return None,
                };
                Some((caption, r.target.as_path()))
            });
        primary.chain(others).filter(|(_, path)| *path != self.path)
    }

    fn access_fields(&self) -> Vec<(&'static str, &'a str)> {
        let mut fields = match self.access {
            Access::Render => vec![
                ("Interface", "GPU rendering"),
                ("Display control", "Not supported"),
            ],
            Access::Legacy => vec![("Interface", "Legacy DRM control")],
            Access::Primary => vec![
                ("Interface", "Graphics and display"),
                ("Current outputs", "Unavailable"),
            ],
            Access::Connector => vec![
                ("Interface", "Display connector"),
                ("Connection", "Unavailable"),
            ],
        };
        if !self.tree.retained {
            if let Some(driver) = self.doc.reading("Graphics driver") {
                fields.push(("Driver", driver));
            }
            if let Some(number) = self.doc.observed_attribute(self.path, "dev") {
                fields.push(("Device number", number.display_value()));
            }
        }
        fields.extend(
            self.siblings()
                .filter(|(_, path)| numbered(leaf(path), "card"))
                .map(|(kind, path)| {
                    let label = if self.tree.retained {
                        "Primary card · last seen"
                    } else {
                        kind
                    };
                    (label, leaf(path))
                }),
        );
        fields
    }

    fn controller(&self, ui: &mut Ui, focus: &mut Focus) {
        ui.horizontal_wrapped(|ui| {
            ui.heading(leaf(self.path));
            if let Some((gpu, model)) = self.gpu() {
                focus.link(ui, self.doc, gpu, model);
            }
            if let Some(driver) = self.doc.reading("Graphics driver") {
                ui.weak(driver);
            }
            if let Some(number) = self.doc.observed_attribute(self.path, "dev") {
                ui.weak(format!("Device · {}", number.display_value()));
            }
        });
        ui.label(match self.access {
            Access::Render => "Render node · GPU work without display control. Ports belong to the same controller.",
            Access::Legacy => "Legacy control node · Ports belong to the same controller.",
            _ => "Primary node · Graphics and display configuration",
        });
        ui.horizontal_wrapped(|ui| {
            for (role, path) in self.siblings() {
                focus.link(ui, self.doc, path, &format!("{role} · {}", leaf(path)));
            }
        });
    }

    fn card(&self, ui: &mut Ui, c: WorkbenchColors, focus: &mut Focus) {
        visual::panel(ui, c, |ui| self.controller(ui, focus));
        ui.add_space(6.0);
        visual::panel(ui, c, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong("Display connections");
                ui.label(self.counts());
            });
            let columns = ((ui.available_width() / 183.0) as usize)
                .clamp(1, 4)
                .min(self.ports.len().max(1));
            for row in self.ports.chunks(columns) {
                ui.columns(columns, |columns| {
                    for (ui, port) in columns.iter_mut().zip(row) {
                        ui.push_id(port.path, |ui| {
                            ui.vertical_centered(|ui| {
                                let color = port.diagram(ui, c, vec2(96.0, 61.0));
                                let name = if port.path.parent() == Some(self.path) {
                                    port.name
                                } else {
                                    leaf(port.path)
                                };
                                focus.link(ui, self.doc, port.path, name);
                                ui.colored_label(color, port.status);
                                if let Some(name) = port.identity("Monitor name") {
                                    ui.strong(name);
                                }
                                ui.weak(format!("Encoder · {}", port.encoder));
                            });
                        });
                    }
                });
            }
            ui.weak("Connection indicates detection. Active modes and desktop arrangement were not queried.");
        });
    }
}

pub(super) fn headline(doc: &Document) -> Option<String> {
    let view = View::new(doc)?;
    if view.tree.retained {
        return Some(format!("{} · {}", leaf(view.path), view.access.title()));
    }
    if let Some(port) = view.selected() {
        let mut items = vec![leaf(port.path), port.status];
        if let Some(name) = port.identity("Monitor name") {
            items.insert(0, name);
        }
        return Some(items.join(" · "));
    }
    let model = view
        .gpu()
        .map(|(_, name)| name)
        .or_else(|| doc.reading("Graphics driver"));
    let mut items = vec![leaf(view.path)];
    if let Some(model) = model {
        items.push(model);
    }
    if view.access == Access::Primary {
        return Some(format!("{} · {}", items.join(" · "), view.counts()));
    }
    Some(items.join(" · "))
}

pub(super) fn inspector(
    ui: &mut Ui,
    doc: &Document,
    c: WorkbenchColors,
    focus: &mut Focus,
) -> bool {
    let Some(view) = View::new(doc) else {
        return false;
    };
    device_scope(ui, doc, view.tree, c, |ui| {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
        if view.tree.retained {
            let values: Vec<_> = view
                .access_fields()
                .into_iter()
                .map(|(label, value)| (label, value, ""))
                .collect();
            visual::panel(ui, c, |ui| {
                ui.heading(leaf(view.path));
                visual::metrics(ui, c, focus, &values);
                ui.weak("Refresh to check connected displays. Earlier readings are available in Fields.");
            });
        } else if let Some(port) = view.selected() {
            port.details(ui, &view, c, focus);
        } else {
            view.card(ui, c, focus);
        }
    });
    true
}

pub(super) fn strip(ui: &mut Ui, rect: Rect, doc: &Document, c: WorkbenchColors) -> bool {
    let Some(view) = View::new(doc) else {
        return false;
    };
    if let Some(port) = view.selected() {
        port.strip(ui, rect, c);
    } else if view.tree.retained || matches!(view.access, Access::Render | Access::Legacy) {
        return pairs(ui, rect, c, view.access_fields());
    } else if view.ports.is_empty() {
        pair(
            ui,
            rect,
            c,
            "Connector inventory",
            &view.tree.coverage.to_string(),
        );
    } else {
        cells(ui, rect, c, view.ports.len(), |ui, cell, i| {
            let port = &view.ports[i];
            let area = port.icon(ui, cell, c);
            let value = port.identity("Monitor name").unwrap_or(port.status);
            pair(ui, area, c, port.name, value);
        });
    }
    true
}
