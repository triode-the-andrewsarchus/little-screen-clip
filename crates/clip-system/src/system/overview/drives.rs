//! Storage registrations and Btrfs allocations from the accepted observation.
use super::{Document, Focus, Outcome, readouts::percentage, visual};
use crate::system::{
    buses::Node,
    storage::loops::view as loop_view,
    storage_bus::{ATA_DEVICE, ATA_LINK, ATA_PORT, SCSI_HOST, reported},
    strip::{line, map_panel},
};
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{Rect, Sense, Ui, pos2, vec2};

const MODEL: &str = "Model (device database)";
const SPEED: &str = "Reported SATA link speed";
const SPEEDS: &[(&str, &str)] = &[
    ("Reported link", SPEED),
    ("libata limit", "Libata SATA speed limit"),
    ("Hardware limit", "Exposed hardware SATA speed limit"),
];
const CLASSES: &[(&str, &str)] = &[
    ("data", "Data"),
    ("metadata", "Metadata"),
    ("system", "System"),
];

/// The path in the topology is the registered object, even when the user
/// arrived through an alias. Attribute readings must belong to that object.
struct Controller<'a> {
    doc: &'a Document,
    node: &'a Node,
    ancestors: &'a [Node],
    children: &'a [Node],
}

impl<'a> Controller<'a> {
    fn new(doc: &'a Document) -> Option<Self> {
        if !matches!(
            doc.title.as_str(),
            SCSI_HOST | ATA_PORT | ATA_LINK | ATA_DEVICE
        ) {
            return None;
        }
        let topology = doc.topology.as_ref().filter(|t| !t.retained)?;
        let index = topology.nodes.iter().position(|n| n.label == doc.title)?;
        let (ancestors, rest) = topology.nodes.split_at(index);
        let (node, children) = rest.split_first()?;
        Some(Self {
            doc,
            node,
            ancestors,
            children,
        })
    }

    fn value(&self, key: &str) -> Option<&'a str> {
        let fact = self.doc.observed_fact(key)?;
        fact.value
            .as_deref()
            .filter(|value| fact.source.parent() == Some(&self.node.path) && reported(value))
    }

    fn model(&self) -> Option<&'a str> {
        let model = self.doc.observed_fact(MODEL)?;
        self.ancestors.iter().find(|n| n.path == model.source)?;
        model.value.as_deref().filter(|v| reported(v))
    }

    fn headline(&self) -> String {
        let name = self
            .node
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        let (kind, key, fallback) = match self.doc.title.as_str() {
            ATA_PORT => (
                "ATA port",
                "Host-local ATA port number",
                "Number unavailable",
            ),
            ATA_DEVICE => ("ATA device", "ATA device class", "Class unavailable"),
            ATA_LINK => ("SATA link", SPEED, "Speed not reported"),
            _ => ("SCSI host", "SCSI host kernel state", "State unavailable"),
        };
        if self.doc.title == ATA_PORT
            && let Some(number) = self.value(key)
        {
            return format!("ATA port {number} · {name}");
        }
        format!("{kind} · {name} · {}", self.value(key).unwrap_or(fallback))
    }

    fn readings(&self) -> Vec<(&'static str, &'a str, &'static str)> {
        let keys: &[(&str, &str)] = match self.doc.title.as_str() {
            SCSI_HOST => &[
                ("Host driver", "SCSI host driver label"),
                ("Queue capacity", "Host queue capacity"),
                ("Per LUN limit", "Commands per LUN limit"),
                ("Scatter/gather entries", "Scatter/gather entry capacity"),
                ("Power policy", "Configured link power policy"),
            ],
            ATA_PORT => &[
                ("Multiplier links", "Registered port-multiplier link count"),
                ("Idle interrupts", "Idle interrupt count"),
            ],
            ATA_LINK => SPEEDS,
            _ => &[
                ("Transfer mode", "Configured transfer mode"),
                ("DMA mode", "Configured DMA mode"),
                ("PIO mode", "Configured PIO mode"),
                ("TRIM", "Reported TRIM mode"),
                ("Speed reductions", "Recorded speed-down count"),
            ],
        };
        let mut readings: Vec<_> = keys
            .iter()
            .filter_map(|&(label, key)| Some((label, self.value(key)?, key)))
            .collect();
        if self.doc.title == ATA_LINK
            && let Some(&(_, _, key)) = readings.first()
        {
            let generation = |field| {
                self.doc
                    .observed_fact(field)
                    .and_then(|f| f.observed_generation)
            };
            readings.retain(|row| generation(row.2) == generation(key));
        }
        readings
    }

    fn strip(&self, ui: &mut Ui, rect: Rect, c: WorkbenchColors) {
        let mut cells = self.readings();
        if self.doc.title == ATA_LINK {
            cells.retain(|r| r.2 != SPEED);
        }
        if let Some(model) = self.model() {
            cells.insert(0, ("Controller", model, ""));
        }
        if let Some(node) = self.children.first() {
            cells.push(("Registered object", &node.label, ""));
        }
        if cells.len() < 2
            && let Some(node) = self.ancestors.last()
        {
            cells.push(("Upstream", &node.label, ""));
        }
        if cells.is_empty() {
            line(
                ui,
                rect,
                "No further controller readings",
                13.0,
                c.text_secondary,
            );
            return;
        }
        let count = ((rect.width() / 155.0) as usize)
            .clamp(1, 4)
            .min(cells.len());
        let mut left = rect.left();
        for (index, (label, text, _)) in cells.iter().take(count).enumerate() {
            let even = (rect.right() - left) / (count - index) as f32;
            let width = if *label == "Controller" {
                even.max((rect.width() * 0.42).min(300.0))
            } else {
                even
            };
            let cell =
                Rect::from_min_size(pos2(left, rect.top()), vec2(width - 4.0, rect.height()));
            map_panel(ui, cell, c, None);
            let (top, bottom) = cell
                .shrink2(vec2(7.0, 1.0))
                .split_top_bottom_at_fraction(0.43);
            line(ui, top, label, 11.5, c.text_secondary);
            line(ui, bottom, text, 14.0, c.text_primary);
            left += width;
        }
    }

    fn inspector(&self, ui: &mut Ui, c: WorkbenchColors, focus: &mut Focus) {
        visual::panel(ui, c, |ui| {
            ui.heading(self.headline());
            let rows = self.readings();
            if self.doc.title == ATA_LINK {
                speed_comparison(ui, c, focus, &rows);
            } else if !rows.is_empty() {
                visual::metrics(ui, c, focus, &rows);
            }
            ui.weak(match self.doc.title.as_str() {
                SCSI_HOST => "The host state describes the driver. Queue limits describe command capacity.",
                ATA_PORT => "The multiplier count excludes direct connections. Idle interrupts are a cumulative count.",
                ATA_LINK => "Link settings alone cannot establish disk presence, health or throughput.",
                _ => "These are the modes reported by the ATA driver. The device was left unopened.",
            });
        });
        ui.add_space(4.0);
        visual::panel(ui, c, |ui| {
            ui.strong("Controller path");
            if let Some(model) = self.model() {
                ui.heading(model);
                if let Some(vendor) = self.doc.observed_fact("Vendor (device database)")
                    && self
                        .doc
                        .observed_fact(MODEL)
                        .is_some_and(|m| m.source == vendor.source)
                {
                    ui.label(vendor.display_value());
                }
            }
            ui.horizontal_wrapped(|ui| {
                for node in self.ancestors {
                    focus.link(ui, self.doc, &node.path, &node.label);
                    ui.weak("→");
                }
                ui.strong(registration(self.node));
            });
            if !self.children.is_empty() {
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ui.label("Registered downstream");
                    for node in self.children {
                        focus.link(ui, self.doc, &node.path, &registration(node));
                    }
                });
            }
            if let Some(t) = &self.doc.topology
                && t.coverage != Outcome::Observed
            {
                ui.colored_label(c.warning, format!("Registration coverage · {}", t.coverage));
            }
        });
    }
}

// The SCSI host object and its class interface both have names like host0.
// Keep them distinct and leave both observed links usable.
fn registration(node: &Node) -> String {
    let name = node.path.file_name().unwrap_or_default().to_string_lossy();
    match node
        .path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
    {
        Some("scsi_host") => format!("{name} settings"),
        Some("ata_link") => format!("SATA {name}"),
        Some("ata_device") => format!("ATA {name}"),
        _ => name.into_owned(),
    }
}

fn speed_comparison(
    ui: &mut Ui,
    c: WorkbenchColors,
    focus: &mut Focus,
    rows: &[(&str, &str, &str)],
) {
    let speeds: Option<Vec<_>> = rows
        .iter()
        .map(|&(label, speed, _)| {
            let n = speed.strip_suffix(" Gbps")?.parse::<f64>().ok()?;
            (n.is_finite() && n > 0.0).then_some((label, n, speed))
        })
        .collect();
    if let Some(speeds) = speeds.filter(|s| s.len() >= 2) {
        let maximum = speeds.iter().map(|s| s.1).fold(0.0, f64::max);
        visual::measures(ui, c, &speeds, maximum);
    } else if !rows.is_empty() {
        visual::metrics(ui, c, focus, rows);
    }
    if ui.small_button("SATA speed fields").clicked() {
        focus.query = "SATA".into();
    }
}

pub(super) fn headline(doc: &Document) -> Option<String> {
    if doc.title == "Btrfs filesystem"
        && doc.interface_directory
        && let Some(label) = doc
            .observed_raw("Filesystem label")
            .filter(|s| !s.is_empty())
    {
        return Some(format!("Btrfs · {label} · allocation by class"));
    }
    loop_view::headline(doc)
        .or_else(|| Controller::new(doc).map(|controller| controller.headline()))
}

pub(super) fn strip(ui: &mut Ui, rect: Rect, doc: &Document, c: WorkbenchColors) -> bool {
    let Some(controller) = Controller::new(doc) else {
        return loop_view::strip(ui, rect, doc, c);
    };
    controller.strip(ui, rect, c);
    true
}

pub(super) fn inspector(
    ui: &mut Ui,
    doc: &Document,
    c: WorkbenchColors,
    focus: &mut Focus,
) -> bool {
    if loop_view::file(ui, doc, c, focus) {
        return true;
    }
    if let Some(controller) = Controller::new(doc) {
        controller.inspector(ui, c, focus);
        return true;
    }
    if doc.title == "Btrfs filesystem" && doc.interface_directory {
        return filesystem(ui, doc, c, focus);
    }
    false
}

struct Allocation<'a> {
    used: &'a str,
    allocated: &'a str,
    directory: &'a std::path::Path,
    generation: Option<u64>,
    total: u64,
    fraction: Option<f64>,
}

impl<'a> Allocation<'a> {
    fn read(doc: &'a Document, class: &str, kind: &str) -> Option<Self> {
        let (used, allocated) = doc.comparison_pair(
            &format!("{class} {kind} used"),
            &format!("{class} {kind} allocated"),
        )?;
        let amount = used.unsigned_value()?;
        let total = allocated.unsigned_value()?;
        if amount > total {
            return None;
        }
        Some(Self {
            used: used.display_value(),
            allocated: allocated.display_value(),
            directory: allocated.source.parent()?,
            generation: allocated.observed_generation,
            total,
            fraction: (total != 0).then(|| amount as f64 / total as f64),
        })
    }

    fn show(&self, ui: &mut Ui, label: &str, maximum: u64, c: WorkbenchColors) {
        let percent = self
            .fraction
            .map(percentage)
            .unwrap_or_else(|| "Unallocated".into());
        ui.horizontal_wrapped(|ui| {
            ui.label(label);
            ui.strong(&percent);
            ui.label(format!("{} / {}", self.used, self.allocated));
        });
        if let Some(fraction) = self.fraction {
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 10.0), Sense::hover());
            let (track, _) =
                rect.split_left_right_at_fraction((self.total as f64 / maximum as f64) as f32);
            super::proportion(ui.painter(), track, fraction, c);
        }
    }
}

fn allocation_class<'a>(
    doc: &'a Document,
    key: &str,
) -> Option<([Option<Allocation<'a>>; 2], u64)> {
    let mut spaces = ["Logical", "Device"].map(|kind| Allocation::read(doc, key, kind));
    if let [Some(left), Some(right)] = &spaces
        && (left.directory != right.directory || left.generation != right.generation)
    {
        // Leave the second observation available in Fields without comparing it.
        spaces[1] = None;
    }
    let maximum = spaces.iter().flatten().map(|s| s.total).max()?;
    Some((spaces, maximum))
}

fn filesystem(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) -> bool {
    let groups: Vec<_> = CLASSES
        .iter()
        .filter_map(|&(key, label)| Some((label, allocation_class(doc, key)?)))
        .collect();
    if groups.is_empty() {
        return false;
    }
    visual::panel(ui, c, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.heading("Allocation");
            ui.label("Used / allocated");
        });
        for (label, (spaces, maximum)) in groups {
            ui.separator();
            if let Some(group) = spaces.iter().flatten().next()
                && doc.path != group.directory
                && !doc.topology.as_ref().is_some_and(|t| t.retained)
            {
                focus.link(ui, doc, group.directory, label);
            } else {
                ui.strong(label);
            }
            let render = |ui: &mut Ui, i: usize| {
                let name = ["Logical", "Device"][i];
                if let Some(amount) = &spaces[i] {
                    amount.show(ui, name, maximum, c);
                } else {
                    ui.weak(format!("{name} comparison unavailable"));
                }
            };
            if ui.available_width() >= 500.0 {
                ui.columns(2, |cols| {
                    render(&mut cols[0], 0);
                    render(&mut cols[1], 1);
                });
            } else {
                render(ui, 0);
                render(ui, 1);
            }
        }
        ui.weak("Each pair shares a scale. Bar length shows allocation and the fill shows usage. Device totals include storage overhead. These figures exclude unallocated disk space.");
    });
    ui.add_space(4.0);
    visual::panel(ui, c, |ui| {
        for field in ["Filesystem label", "Filesystem UUID"] {
            if let Some(value) = doc.reading(field) {
                ui.horizontal_wrapped(|ui| {
                    ui.weak(field);
                    ui.strong(value);
                });
            }
        }
        let devices = doc
            .relations
            .iter()
            .filter_map(|r| Some((&r.target, r.label.strip_prefix("Filesystem block device ")?)));
        if devices.clone().next().is_some() {
            ui.horizontal_wrapped(|ui| {
                ui.weak("Block devices");
                for (target, name) in devices {
                    focus.link(ui, doc, target, name);
                }
            });
        }
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::{collector::registered_fixture, model::Fact, storage_bus};
    use little_clip_core::{config::WorkbenchAppearance, palette::AppPalette};

    #[test]
    fn link_placeholders_leave_the_controller_visible_and_raw_fields_intact() {
        let (_temp, root, mut reads, mut doc) = registered_fixture(
            "ata_link",
            "link1",
            &[
                ("sata_spd", "<unknown>"),
                ("sata_spd_limit", "Unknown"),
                ("hw_sata_spd_limit", "<unknown>"),
            ],
        );
        storage_bus::collect(&mut doc, &root, &mut reads, &mut |_| {});
        let parent = root.parent().unwrap().to_path_buf();
        doc.facts
            .push(Fact::text(MODEL, "Fixture controller", parent.clone()));
        let t = doc.topology.as_mut().unwrap();
        t.nodes.insert(
            0,
            Node {
                path: parent,
                label: "controller".into(),
                parent: None,
            },
        );
        assert_eq!(t.summary, "link1");
        assert_eq!(doc.observed_raw(SPEED), Some("<unknown>"));
        assert_eq!(
            headline(&doc).unwrap(),
            "SATA link · link1 · Speed not reported"
        );
        assert!(Controller::new(&doc).unwrap().readings().is_empty());
        for theme in [WorkbenchAppearance::Dark, WorkbenchAppearance::Light] {
            let palette = AppPalette::for_appearance(theme);
            let colors = WorkbenchColors::from_palette(&palette);
            for width in [39.0, 180.0, 615.0] {
                let rect = Rect::from_min_size(pos2(20.0, 20.0), vec2(width, 42.0));
                let frame = clip_ui::test_support::run_frame(
                    &egui::Context::default(),
                    Default::default(),
                    |ctx| {
                        ctx.root_ui(|ui| assert!(strip(ui, rect, &doc, colors)));
                    },
                );
                let mut model = false;
                for shape in frame.shapes {
                    if let egui::Shape::Text(text) = shape.shape {
                        model |= text.galley.job.text.contains("Fixture controller");
                        assert!(!text.galley.job.text.to_lowercase().contains("unknown"));
                        assert!(rect.contains_rect(shape.clip_rect));
                    }
                }
                assert!(model);
            }
        }
        doc.topology.as_mut().unwrap().retained = true;
        assert!(Controller::new(&doc).is_none());
    }

    #[test]
    fn sata_comparisons_drop_stale_unrelated_and_mixed_generation_limits() {
        let (_temp, root, mut reads, mut doc) = registered_fixture(
            "ata_link",
            "link4",
            &[
                ("sata_spd", "3.0 Gbps"),
                ("sata_spd_limit", "6.0 Gbps"),
                ("hw_sata_spd_limit", "6.0 Gbps"),
            ],
        );
        storage_bus::collect(&mut doc, &root, &mut reads, &mut |_| {});
        assert_eq!(Controller::new(&doc).unwrap().readings().len(), 3);
        for fact in &mut doc.facts {
            match fact.label.as_str() {
                "Exposed hardware SATA speed limit" => {
                    fact.source = "/unrelated/hw_sata_spd_limit".into()
                }
                "Libata SATA speed limit" => fact.observed_generation = Some(71),
                _ => {}
            }
        }
        assert_eq!(Controller::new(&doc).unwrap().readings().len(), 1);
        doc.facts
            .iter_mut()
            .find(|fact| fact.label == SPEED)
            .unwrap()
            .retained = true;
        assert!(!headline(&doc).unwrap().contains("3.0"));
    }

    #[test]
    fn allocations_pair_logical_and_device_fields_independently() {
        let mut doc = crate::system::retained_provenance_fixture();
        doc.facts = [
            ("Logical used", 1),
            ("Logical allocated", 128),
            ("Device used", 12),
            ("Device allocated", 64),
        ]
        .map(|(field, amount)| {
            Fact::counter(
                &format!("data {field}"),
                amount,
                &std::path::Path::new("/fixture/allocation/data").join(field),
                "test",
            )
        })
        .into();
        assert_eq!(
            Allocation::read(&doc, "data", "Logical").unwrap().fraction,
            Some(1.0 / 128.0)
        );
        assert_eq!(
            Allocation::read(&doc, "data", "Device").unwrap().fraction,
            Some(12.0 / 64.0)
        );
        let (spaces, maximum) = allocation_class(&doc, "data").unwrap();
        assert_eq!(maximum, 128);
        assert_eq!(spaces[1].as_ref().unwrap().total, 64);
        doc.facts[2].observed_generation = Some(7);
        doc.facts[3].observed_generation = Some(7);
        let (spaces, _) = allocation_class(&doc, "data").unwrap();
        assert!(spaces[0].is_some() && spaces[1].is_none());
        doc.facts[0].retained = true;
        doc.facts[3].observed_generation = Some(8);
        assert!(Allocation::read(&doc, "data", "Logical").is_none());
        assert!(Allocation::read(&doc, "data", "Device").is_none());
    }
}
