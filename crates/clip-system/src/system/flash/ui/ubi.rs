use super::*;
use crate::system::buses::{Node, registration_name};

const PHYSICAL: &[(&str, &str)] = &[
    ("total_eraseblocks", "Good blocks"),
    ("bad_peb_count", "Bad blocks"),
    ("reserved_for_bad", "Bad-block reserve"),
    ("max_ec", "Max erase count"),
];
const CONTROLLER: &[(&str, &str)] = &[
    ("avail_eraseblocks", "Available blocks"),
    ("eraseblock_size", "Logical block size"),
    ("min_io_size", "Minimum I/O"),
    ("ro_mode", "Read-only mode"),
];
const VOLUME: &[(&str, &str)] = &[
    ("reserved_ebs", "Reserved blocks"),
    ("eraseblock_size", "Logical block size"),
    ("alignment", "Alignment (bytes)"),
    ("corrupted", "Corruption flag"),
    ("upd_marker", "Update marker"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Controller,
    Volume,
}

impl<'a> Fields<'a> {
    fn scope(self) -> Option<Scope> {
        if self
            .doc
            .topology
            .as_ref()
            .is_some_and(|t| t.retained || t.heading != "UBI logical volumes")
        {
            return None;
        }
        let raw = self.id.strip_prefix("ubi")?;
        if number(raw).is_some() {
            Some(Scope::Controller)
        } else {
            volume(raw).map(|_| Scope::Volume)
        }
    }

    fn controller(self) -> Option<(Self, &'a [Node], usize)> {
        let tree = self.doc.topology.as_ref()?;
        let id = self.id.split('_').next()?;
        let index = tree.nodes.iter().position(|node| {
            node.label == "UBI controller"
                && node.path.file_name().and_then(|n| n.to_str()) == Some(id)
        })?;
        let root = &tree.nodes[index].path;
        let selected = self.root == root
            || tree
                .nodes
                .iter()
                .any(|node| node.parent == Some(index) && node.path == self.root);
        if !selected {
            return None;
        }
        Some((
            Self {
                doc: self.doc,
                root,
                id,
            },
            &tree.nodes,
            index,
        ))
    }

    fn allocation(self, scope: Scope) -> Option<Geometry> {
        let count = match scope {
            Scope::Controller => "avail_eraseblocks",
            Scope::Volume => "reserved_ebs",
        };
        Geometry::new(self.count(count)?, self.count("eraseblock_size")?)
    }

    fn data_label(self) -> &'static str {
        match self.value("type") {
            Some("dynamic") => "Dynamic capacity",
            Some("static") => "Static payload",
            _ => "Data bytes",
        }
    }

    pub(super) fn ubi_headline(self) -> Option<String> {
        let scope = self.scope()?;
        let mut title = self.title();
        if let Some(unit) = self.allocation(scope) {
            let kind = if scope == Scope::Volume {
                "reserved"
            } else {
                "available"
            };
            title.push_str(&format!(" · {} {kind}", format_size(unit.bytes)));
        }
        if let Some((controller, _, _)) = self.controller()
            && let Some(number) = controller.count("mtd_num")
        {
            title.push_str(&format!(" · backed by mtd{number}"));
        }
        Some(title)
    }

    pub(super) fn ubi_strip(self, ui: &mut Ui, rect: Rect, c: WorkbenchColors) -> bool {
        let Some(scope) = self.scope() else {
            return false;
        };
        let allocation = self.allocation(scope);
        let mut labels = match scope {
            Scope::Controller => {
                let mut labels = PHYSICAL.to_vec();
                labels[0].1 = "Good physical blocks";
                labels.extend_from_slice(CONTROLLER);
                labels
            }
            Scope::Volume => {
                let mut labels = vec![("data_bytes", self.data_label())];
                labels.extend_from_slice(VOLUME);
                labels
            }
        };
        if allocation.is_some() {
            labels.retain(|(attr, _)| {
                !matches!(
                    *attr,
                    "eraseblock_size" | "reserved_ebs" | "avail_eraseblocks"
                )
            });
        }
        let mut values = self.cells(&labels, c);
        if scope == Scope::Volume
            && let Some((controller, _, _)) = self.controller()
        {
            values.extend(controller.cells(
                &[
                    ("ro_mode", "Controller read-only"),
                    ("avail_eraseblocks", "UBI available blocks"),
                    ("max_ec", "UBI max erase count"),
                ],
                c,
            ));
        }
        let mut rect = rect;
        if let Some(unit) = allocation {
            let fraction = if rect.width() < 320. || values.is_empty() {
                1.0
            } else {
                (330. / rect.width()).clamp(0.35, 0.5)
            };
            let (diagram, rest) = rect.split_left_right_at_fraction(fraction);
            let (label, tiles) = diagram.split_top_bottom_at_fraction(0.58);
            let count = format!(
                "{} × {}  ·  logical blocks",
                unit.count,
                format_size(unit.size)
            );
            line(ui, label, &count, 14., c.text_primary);
            unit.tiles(ui, tiles, c);
            if !rest.is_positive() {
                return true;
            }
            rect = rest;
            rect.min.x += 16.;
        }
        draw_fields(ui, rect, &values, c);
        !values.is_empty() || allocation.is_some()
    }

    fn volume_panel(self, ui: &mut Ui, c: WorkbenchColors, focus: &mut Focus) {
        visual::panel(ui, c, |ui| {
            ui.heading(self.title());
            let mut values = self.rows(VOLUME);
            values.extend(self.rows(&[("data_bytes", self.data_label())]));
            visual::metrics(ui, c, focus, &values);
            if ["upd_marker", "corrupted"].iter().any(|attr| {
                self.fact(attr)
                    .is_some_and(|f| f.semantic == Some(Value::Boolean(true)))
            }) {
                let caution = if self.value("type") == Some("static") {
                    "Static payload shows the reported size. Contents are unverified."
                } else {
                    "A kernel volume flag is set. Contents are unverified."
                };
                ui.colored_label(c.warning, caution);
            }
            let Some(unit) = self.allocation(Scope::Volume) else {
                ui.weak("Logical reservation unavailable for this volume.");
                return;
            };
            unit.diagram(ui, c, "Logical reservation");
            if self.value("type") == Some("static")
                && let Some(payload) = self.count("data_bytes")
            {
                if let Some(rest) = unit.bytes.checked_sub(payload) {
                    visual::distribution(
                        ui,
                        &[
                            (
                                "Static payload",
                                payload as f64,
                                &format_size(payload),
                                c.accent,
                            ),
                            ("Beyond payload", rest as f64, &format_size(rest), c.border),
                        ],
                    );
                } else {
                    ui.colored_label(c.warning, "Payload exceeds the observed reservation.");
                }
            } else if self.value("type") == Some("dynamic") {
                ui.weak("Dynamic data bytes report capacity. Filesystem usage is unknown.");
            }
        });
        ui.add_space(4.);
    }

    fn physical_panel(self, ui: &mut Ui, c: WorkbenchColors, focus: &mut Focus) {
        let physical = self.rows(PHYSICAL);
        if physical.is_empty() {
            return;
        }
        visual::panel(ui, c, |ui| {
            ui.heading("Physical eraseblocks");
            visual::metrics(ui, c, focus, &physical);
            if let (Some(good), Some(bad)) =
                (self.count("total_eraseblocks"), self.count("bad_peb_count"))
            {
                visual::distribution(
                    ui,
                    &[
                        ("Good", good as f64, &good.to_string(), c.accent),
                        ("Bad", bad as f64, &bad.to_string(), c.warning),
                    ],
                );
            }
            if self.count("max_ec").is_some() {
                ui.weak(
                    "The highest erase count on a block gives no estimate of remaining lifetime.",
                );
            }
        });
        ui.add_space(4.);
    }

    fn controller_panel(
        self,
        ui: &mut Ui,
        c: WorkbenchColors,
        focus: &mut Focus,
        nodes: &[Node],
        index: usize,
        scope: Scope,
    ) {
        visual::panel(ui, c, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.heading("UBI controller");
                if scope == Scope::Controller {
                    ui.strong(self.id);
                } else {
                    focus.link(ui, self.doc, self.root, self.id);
                }
                if let Some(backing) = nodes[index].parent.and_then(|p| nodes.get(p)) {
                    focus.link(ui, self.doc, &backing.path, &backing.label);
                }
            });
            visual::metrics(ui, c, focus, &self.rows(CONTROLLER));
            if scope == Scope::Controller
                && let Some(unit) = self.allocation(scope)
            {
                unit.diagram(ui, c, "Available logical capacity");
                ui.weak("Usable volume capacity depends on alignment.");
            }
        });
        ui.add_space(4.);
        self.physical_panel(ui, c, focus);
        if scope == Scope::Controller {
            let registrations = self.rows(&[
                ("volumes_count", "Kernel volumes"),
                ("max_vol_count", "Volume limit"),
            ]);
            visual::panel(ui, c, |ui| {
                let volumes = nodes.iter().filter(|n| n.parent == Some(index));
                ui.horizontal_wrapped(|ui| {
                    ui.heading("Logical volumes");
                    let count = volumes.clone().count();
                    if let Some(tree) = &self.doc.topology {
                        ui.weak(format!("Registrations  {count} · {}", tree.coverage));
                    }
                });
                visual::metrics(ui, c, focus, &registrations);
                for node in volumes {
                    let caption = format!("{} · {}", registration_name(&node.path), node.label);
                    focus.link(ui, self.doc, &node.path, &caption);
                }
            });
        }
    }
}

pub(in crate::system) fn ubi_inspector(
    ui: &mut Ui,
    doc: &Document,
    c: WorkbenchColors,
    focus: &mut Focus,
) -> bool {
    let Some(fields) = Fields::selected(doc) else {
        return false;
    };
    let Some(scope) = fields.scope() else {
        return false;
    };
    if scope == Scope::Volume {
        fields.volume_panel(ui, c, focus);
    }
    if let Some((controller, nodes, index)) = fields.controller() {
        controller.controller_panel(ui, c, focus, nodes, index, scope);
        return true;
    }
    scope == Scope::Volume
}
