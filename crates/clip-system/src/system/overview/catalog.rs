//! Device directories use the worker's registered groups. Sysfs details,
//! aliases and process matches must never be counted as extra devices.
mod groups;
mod preview;

use super::{Document, Focus, Outcome, visual};
use crate::system::{
    buses::{Node, Topology},
    device_directories::{Directory, ENTRY_LIMIT, Family, Group, Member, Role},
};
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{Rect, Ui};
use little_clip_core::path_address::display_path_cow;
use std::{borrow::Cow, path::Path};

fn catalog(doc: &Document) -> Option<&Topology> {
    let t = doc
        .topology
        .as_ref()
        .filter(|t| doc.interface_directory && !t.retained)?;
    let standalone_iommu = t.heading == "IOMMU group membership"
        && t.nodes.first().is_some_and(|n| n.path == doc.path);
    (t.directory.is_some() || standalone_iommu).then_some(t)
}

pub(super) fn applies(doc: &Document) -> bool {
    catalog(doc).is_some()
}

fn leaf(node: &Node) -> Cow<'_, str> {
    display_path_cow(node.path.file_name().map(Path::new).unwrap_or(&node.path))
}

fn quantity(count: usize, plural: &str) -> String {
    let label = match (count, plural) {
        (1, "aliases") => "alias",
        (1, "USB buses") => "USB bus",
        (1, plural) => plural.trim_end_matches('s'),
        _ => plural,
    };
    format!("{count} {label}")
}

fn member_model<'a>(doc: &'a Document, node: &Node) -> Option<&'a str> {
    doc.facts
        .iter()
        .find(|f| {
            !f.retained
                && f.outcome == Outcome::Observed
                && f.source == node.path
                && f.origin == "udev property ID_MODEL_FROM_DATABASE"
        })
        .map(|f| f.display_value())
}

impl Directory {
    fn owners<'a>(
        &'a self,
        tree: &'a Topology,
    ) -> std::collections::BTreeMap<&'a str, Vec<&'a Node>> {
        let mut owners = std::collections::BTreeMap::new();
        for entry in &self.global {
            if let Some(node) = tree.nodes.get(entry.node) {
                owners
                    .entry(entry.role.as_str())
                    .or_insert_with(Vec::new)
                    .push(node);
            }
        }
        owners
    }

    fn members(&self) -> impl Iterator<Item = &Member> {
        self.groups
            .values()
            .flat_map(|g| &g.members)
            .chain(&self.global)
    }

    fn summary(&self, tree: &Topology) -> String {
        let groups = self.groups.len();
        let count = self.members().filter(|m| m.number.is_some()).count();
        match self.role {
            Role::Root => tree.summary.clone(),
            Role::Terminals => {
                format!("{} · allocator excluded", quantity(count, "allocated PTYs"))
            }
            Role::Aliases(depth) => {
                let scope = if depth > 0 {
                    "including subdirectories"
                } else {
                    "here"
                };
                format!(
                    "{} {scope} · {}",
                    quantity(count, "aliases"),
                    quantity(groups, "distinct targets")
                )
            }
            Role::Registered(Family::Display) => format!(
                "{} · {} · {}",
                quantity(groups, "display controllers"),
                quantity(
                    crate::system::drm::connected_outputs(tree),
                    "connected outputs"
                ),
                quantity(count, "access nodes")
            ),
            Role::Registered(Family::Cpu) => {
                let by_major = |n| {
                    self.members()
                        .filter(|m| m.number.is_some_and(|(major, _)| major == n))
                        .count()
                };
                format!(
                    "{} · {} · {}",
                    quantity(groups, "logical CPUs"),
                    quantity(by_major(203), "CPUID nodes"),
                    quantity(by_major(202), "MSR nodes")
                )
            }
            Role::Registered(family) => {
                let objects = quantity(groups, family.objects());
                let scope = if family == Family::Vfio {
                    format!("/dev/vfio · {objects} observed")
                } else {
                    objects
                };
                let mut summary = format!("{scope} · {}", quantity(count, "access nodes"));
                if groups > 0 && !self.global.is_empty() {
                    summary.push_str(&format!(" · {} ungrouped", self.global.len()));
                }
                summary
            }
        }
    }
}

pub(super) fn headline(doc: &Document) -> Option<String> {
    let tree = catalog(doc)?;
    Some(match &tree.directory {
        Some(directory) => directory.summary(tree),
        None => format!(
            "{} · {}",
            tree.nodes.first()?.label,
            quantity(tree.nodes.len() - 1, "observed members")
        ),
    })
}

pub(super) fn strip(ui: &mut Ui, rect: Rect, doc: &Document, c: WorkbenchColors) -> bool {
    let Some(tree) = catalog(doc) else {
        return false;
    };
    preview::paint(ui, rect, doc, tree, c);
    true
}

pub(super) fn inspector(
    ui: &mut Ui,
    doc: &Document,
    c: WorkbenchColors,
    focus: &mut Focus,
) -> bool {
    let Some(tree) = catalog(doc) else {
        return false;
    };
    let view = View { doc, tree, c };
    ui.push_id(("device-catalog", &doc.path, &doc.identity), |ui| {
        visual::panel(ui, c, |ui| {
            if let Some(dir) = &tree.directory {
                ui.heading(dir.summary(tree));
                view.coverage(ui, dir);
                match dir.role {
                    Role::Root => view.root(ui, dir, focus),
                    Role::Terminals => view.terminals(ui, dir, focus),
                    Role::Registered(Family::Cpu) => view.cpus(ui, dir, focus),
                    _ => view.groups(ui, dir, focus),
                }
            } else {
                ui.heading("IOMMU group membership");
                ui.label(format!(
                    "IOMMU group number {} · {}",
                    doc.reading("IOMMU group number").unwrap_or("—"),
                    quantity(tree.nodes.len() - 1, "observed members")
                ));
                if tree.coverage != Outcome::Observed {
                    ui.colored_label(c.warning, format!("Partial membership · {}", tree.coverage));
                }
                if let Some(access) = doc
                    .relations
                    .iter()
                    .find(|r| r.label == "VFIO group access")
                {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("VFIO group access");
                        focus.link(ui, doc, &access.target, &display_path_cow(&access.target));
                    });
                }
                view.iommu(ui, &tree.nodes[1..], focus);
            }
        });
    });
    true
}

struct View<'a> {
    doc: &'a Document,
    tree: &'a Topology,
    c: WorkbenchColors,
}

impl View<'_> {
    fn coverage(&self, ui: &mut Ui, dir: &Directory) {
        let coverage = &self.tree.coverage;
        if dir.scan == Outcome::Truncated {
            ui.colored_label(
                self.c.warning,
                format!("Partial inventory · Reached the {ENTRY_LIMIT}-entry scan limit."),
            );
        } else if dir.role == Role::Registered(Family::Usb) && *coverage == Outcome::Truncated {
            ui.colored_label(self.c.warning, "Partial USB identity data · The bounded read limit was reached. Access paths remain listed.");
        } else if *coverage != Outcome::Observed {
            ui.colored_label(self.c.warning, format!("Partial inventory · {coverage}"));
        }
        if self.tree.nodes.is_empty() {
            ui.label("No matching interfaces were observed.");
        }
    }

    fn root(&self, ui: &mut Ui, dir: &Directory, focus: &mut Focus) {
        ui.strong("Explore by function");
        let columns = ((ui.available_width() / 228.0) as usize).clamp(1, 4);
        for row in dir.global.chunks(columns) {
            ui.columns(columns, |cols| {
                for (ui, entry) in cols.iter_mut().zip(row) {
                    if let Some(node) = self.tree.nodes.get(entry.node) {
                        ui.separator();
                        focus.link(ui, self.doc, &node.path, &entry.role);
                        ui.weak(display_path_cow(&node.path).as_ref());
                    }
                }
            });
        }
        ui.weak("Counts cover immediate entries only. A link and its target can both appear in these counts.");
    }

    fn terminals(&self, ui: &mut Ui, dir: &Directory, focus: &mut Focus) {
        ui.weak(
            "Select a terminal to inspect it. Allocation does not establish an active session.",
        );
        for (owner, nodes) in dir.owners(self.tree) {
            ui.separator();
            ui.strong(format!(
                "Owner UID:GID · Mode     {owner}     ·     {}",
                quantity(nodes.len(), "terminals")
            ));
            let columns = ((ui.available_width() / 79.0) as usize).clamp(1, 12);
            for row in nodes.chunks(columns) {
                ui.columns(columns, |cols| {
                    for (ui, node) in cols.iter_mut().zip(row) {
                        focus.link(ui, self.doc, &node.path, &node.label);
                    }
                });
            }
        }
        if self
            .doc
            .facts
            .iter()
            .any(|f| f.label.contains("terminal relationships"))
            && ui.button("Possible terminal relationships").clicked()
        {
            focus.query = "terminal relationships".into();
        }
    }

    fn cpus(&self, ui: &mut Ui, dir: &Directory, focus: &mut Focus) {
        ui.weak("Access paths by logical CPU. Nodes were not opened. A missing link means no matching interface was observed.");
        let columns = ((ui.available_width() / 200.0) as usize).clamp(1, 5);
        let groups: Vec<_> = dir.groups.iter().collect();
        for row in groups.chunks(columns) {
            ui.columns(columns, |cols| {
                for (ui, &(&index, group)) in cols.iter_mut().zip(row) {
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        if let Some(node) = self.tree.nodes.get(index) {
                            focus.link(ui, self.doc, &node.path, &group.name);
                        }
                        for member in &group.members {
                            let label = match member.number {
                                Some((203, _)) => "CPUID",
                                Some((202, _)) => "MSR",
                                _ => continue,
                            };
                            if let Some(node) = self.tree.nodes.get(member.node) {
                                focus.link(ui, self.doc, &node.path, label);
                            }
                        }
                    });
                }
            });
        }
        self.global(ui, dir, focus);
    }

    fn iommu(&self, ui: &mut Ui, members: &[Node], focus: &mut Focus) {
        ui.weak("Group membership and driver binding do not prove VM assignment or exclusive ownership.");
        for node in members {
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                focus.link(ui, self.doc, &node.path, &leaf(node));
                if let Some(fact) = self.doc.observed_attribute(&node.path, "driver") {
                    ui.label(format!("Driver binding · {}", fact.display_value()));
                }
            });
            ui.strong(member_model(self.doc, node).unwrap_or(&node.label));
            ui.horizontal_wrapped(|ui| {
                for fact in &self.doc.facts {
                    if fact.source.parent() == Some(&node.path)
                        && fact.label.contains(" · PCI ")
                        && !fact.retained
                        && fact.outcome == Outcome::Observed
                    {
                        let label = fact
                            .label
                            .split_once(" · ")
                            .map_or(&*fact.label, |(_, label)| label);
                        ui.weak(format!("{label}  {}", fact.display_value()));
                    }
                }
            });
        }
    }
}
