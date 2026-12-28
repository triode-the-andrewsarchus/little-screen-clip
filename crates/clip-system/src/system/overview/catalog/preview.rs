//! Strip totals refer to the units actually shown.
use super::super::{
    peripherals::{cells, pair},
    readouts,
};
use super::*;
use crate::system::strip::line;
use egui::{pos2, vec2};

pub(super) fn paint(ui: &mut Ui, rect: Rect, doc: &Document, t: &Topology, c: WorkbenchColors) {
    let Some(dir) = &t.directory else {
        let members = &t.nodes[1..];
        cells(ui, rect, c, members.len(), |ui, cell, i| {
            let node = &members[i];
            let binding = doc
                .observed_attribute(&node.path, "driver")
                .map_or("Binding unavailable", |f| f.display_value());
            let name = member_model(doc, node).unwrap_or(&node.label);
            pair(
                ui,
                cell,
                c,
                &format!("{} · Driver {binding}", leaf(node)),
                name,
            );
        });
        return;
    };
    if dir.role == Role::Registered(Family::Vfio) && rect.width() < 230.0 {
        // A partial-inventory badge can consume the whole headline.
        let scope = if rect.width() < 78.0 {
            "VFIO"
        } else {
            "/dev/vfio"
        };
        let groups = quantity(dir.groups.len(), "groups");
        cells(ui, rect, c, 1, |ui, cell, _| {
            pair(ui, cell, c, scope, &groups)
        });
    } else if t.nodes.is_empty() {
        line(
            ui,
            rect,
            "No matching interfaces observed",
            13.0,
            c.text_secondary,
        );
    } else if dir.role == Role::Terminals {
        let owners: Vec<_> = dir.owners(t).into_iter().collect();
        cells(ui, rect, c, owners.len(), |ui, cell, index| {
            let (owner, nodes) = &owners[index];
            let names = nodes
                .iter()
                .map(|node| leaf(node))
                .collect::<Vec<_>>()
                .join("  ");
            let title = format!(
                "Owner UID:GID · Mode   {owner}    ·    {}",
                quantity(nodes.len(), "PTYs")
            );
            pair(ui, cell, c, &title, &names);
        });
    } else if dir.role == Role::Registered(Family::Display) && readouts::strip(ui, rect, doc, c) {
        // The connector readout keeps each port's observed status visible.
    } else if dir.role == Role::Registered(Family::Cpu)
        && !dir.groups.is_empty()
        && rect.width() > 150.0
    {
        cpu_map(ui, rect, dir, c);
    } else if dir.groups.is_empty() {
        cells(ui, rect, c, dir.global.len(), |ui, cell, i| {
            let entry = &dir.global[i];
            if let Some(node) = t.nodes.get(entry.node) {
                pair(ui, cell, c, &display_path_cow(&node.path), &entry.role);
            }
        });
    } else {
        let groups: Vec<_> = dir.groups.values().collect();
        let peak = groups
            .iter()
            .map(|g| g.members.len())
            .max()
            .unwrap_or(0)
            .max(1);
        cells(ui, rect, c, groups.len(), |ui, mut cell, i| {
            let group = groups[i];
            let caption = caption(t, group, dir.role);
            if cell.height() >= 38.0 {
                let bar = Rect::from_min_max(
                    pos2(cell.left() + 7.0, cell.bottom() - 5.0),
                    cell.max - vec2(7.0, 2.0),
                );
                super::super::proportion(
                    &ui.painter().with_clip_rect(cell.intersect(ui.clip_rect())),
                    bar,
                    group.members.len() as f64 / peak as f64,
                    c,
                );
                cell.max.y -= 5.0;
            }
            let name = if dir.role == Role::Registered(Family::Sound) {
                group
                    .name
                    .split_once(" - ")
                    .map_or(&*group.name, |(_, name)| name)
            } else {
                &group.name
            };
            pair(ui, cell, c, &caption, name);
        });
    }
}

fn caption(t: &Topology, group: &Group, role: Role) -> String {
    let count = group.members.len();
    match role {
        Role::Aliases(_) => quantity(count, "aliases"),
        Role::Registered(Family::Usb) => quantity(count, "access nodes"),
        Role::Registered(Family::Input) => {
            let first = group
                .members
                .first()
                .and_then(|m| t.nodes.get(m.node))
                .map(leaf)
                .unwrap_or_default();
            if count > 1 {
                format!("{first} +{}", count - 1)
            } else {
                first.into_owned()
            }
        }
        Role::Registered(Family::Sound) => {
            let role = |name| group.members.iter().filter(|m| m.role == name).count();
            let (play, record, midi) =
                (role("PCM playback"), role("PCM capture"), role("Raw MIDI"));
            match (play, record, midi) {
                (0, 0, 0) => quantity(count, "interfaces"),
                (0, 0, n) => format!("{n} MIDI"),
                (_, 0, _) => format!("{play} playback"),
                (0, _, _) => format!("{record} capture"),
                _ => format!("{play} play · {record} capture"),
            }
        }
        _ => quantity(count, "interfaces"),
    }
}

#[test]
fn usb_counts_device_access_nodes_in_both_views() {
    use crate::system::overview::testing::{panel, strips, sysfs_fixture};
    use egui_kittest::kittest::Queryable;

    let mut doc = sysfs_fixture(Path::new("/dev/bus/usb"), "USB", "Raw USB bus interfaces");
    let tree = doc.topology.as_mut().unwrap();
    let mut groups = std::collections::BTreeMap::new();
    for bus in 1..=2 {
        let index = tree.nodes.len();
        let name = format!("usb{bus}");
        tree.nodes.push(Node {
            path: Path::new("/sys/bus/usb/devices").join(&name),
            label: name.clone(),
            parent: None,
        });
        let mut members = vec![];
        for id in 1..=bus {
            members.push(Member {
                node: tree.nodes.len(),
                number: Some((189, (bus - 1) * 128 + id - 1)),
                role: "USB device".into(),
            });
            tree.nodes.push(Node {
                path: doc.path.join(format!("{bus:03}/{id:03}")),
                label: "USB device".into(),
                parent: Some(index),
            });
        }
        groups.insert(
            index,
            Group {
                name,
                members,
                related: 0..0,
            },
        );
    }
    tree.directory = Some(Directory {
        role: Role::Registered(Family::Usb),
        scan: Outcome::Observed,
        groups,
        global: vec![],
    });
    for frame in strips([120., 430., 760.], |ui, rect, c, _| {
        assert!(super::strip(ui, rect, &doc, c));
    }) {
        assert!(frame.labels.iter().any(|s| s == "1 access node"));
        if frame.rect.width() >= 430. {
            assert!(frame.labels.iter().any(|s| s == "2 access nodes"));
        }
    }
    let mut inspector = panel(&doc, 820.);
    inspector.run();
    inspector.get_by_label("Access nodes · 1");
}

#[test]
fn vfio_group_count_keeps_its_local_scope_even_when_the_header_is_hidden() {
    use crate::system::overview::testing::{strips, sysfs_fixture};
    let mut doc = sysfs_fixture(Path::new("/dev/vfio"), "VFIO", "VFIO access interfaces");
    let tree = doc.topology.as_mut().unwrap();
    tree.coverage = Outcome::Missing;
    tree.nodes[0].path = doc.path.join("vfio");
    tree.directory = Some(Directory {
        role: Role::Registered(Family::Vfio),
        scan: Outcome::Observed,
        groups: Default::default(),
        global: vec![Member {
            node: 0,
            role: "Registration unavailable".into(),
            number: Some((10, 196)),
        }],
    });
    assert_eq!(
        super::headline(&doc).as_deref(),
        Some("/dev/vfio · 0 IOMMU groups observed · 1 access node")
    );
    for frame in strips([58., 105., 184.], |ui, rect, c, _| {
        assert!(super::strip(ui, rect, &doc, c));
    }) {
        let scope = if frame.rect.width() < 60. {
            "VFIO"
        } else {
            "/dev/vfio"
        };
        assert!(frame.shapes.iter().any(|s| {
            matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == scope && !t.galley.elided)
        }));
        assert!(frame.labels.iter().any(|s| s == "0 groups"));
    }
}

fn cpu_map(ui: &mut Ui, rect: Rect, dir: &Directory, c: WorkbenchColors) {
    let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
    let (key, cells) = rect.split_left_right_at_x(rect.left() + 56.0);
    let width = cells.width() / dir.groups.len() as f32;
    let (upper, lower) = key.split_top_bottom_at_fraction(0.5);
    for (major, label, lane, color) in [
        (203, "CPUID", upper, c.accent),
        (202, "MSR", lower, c.text_secondary),
    ] {
        line(ui, lane, label, 12.0, c.text_secondary);
        for (index, group) in dir.groups.values().enumerate() {
            let x = cells.left() + index as f32 * width;
            let bounds = Rect::from_min_size(pos2(x, lane.top()), vec2(width, lane.height()));
            let present = group
                .members
                .iter()
                .any(|m| m.number.is_some_and(|(n, _)| n == major));
            let fill = if present { color } else { c.recessed };
            p.rect_filled(bounds.shrink2(vec2((width * 0.1).min(1.5), 2.0)), 1.5, fill);
            if !clip_ui::ui_ext::popup_open(ui.ctx()) {
                let id = ui.next_auto_id();
                ui.skip_ahead_auto_ids(1);
                let state = if present { "Observed" } else { "Not observed" };
                ui.interact(bounds, id, egui::Sense::hover())
                    .on_hover_text(format!("{} · {label} · {state}", group.name));
            }
        }
    }
}
