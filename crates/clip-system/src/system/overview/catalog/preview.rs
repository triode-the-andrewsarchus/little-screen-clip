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
    if t.nodes.is_empty() {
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
        Role::Aliases(_) if count == 1 => "1 alias".into(),
        Role::Aliases(_) => format!("{count} aliases"),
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
        _ if count == 1 => "1 interface".into(),
        _ => format!("{count} interfaces"),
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
