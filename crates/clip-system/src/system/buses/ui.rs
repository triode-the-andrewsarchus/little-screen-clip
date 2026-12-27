use super::{Node, Registration, Topology};
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{Rect, Ui, pos2, vec2};

fn registration_domains(registrations: &[Registration]) -> Vec<u8> {
    if registrations.is_empty() {
        return vec![7];
    }
    [7, 10]
        .into_iter()
        .filter(|bits| registrations.iter().any(|entry| entry.bits == *bits))
        .collect()
}

fn address_grid(
    ui: &mut Ui,
    rect: Rect,
    domains: &[u8],
    total: usize,
    colors: WorkbenchColors,
) -> Rect {
    if rect.width() < 280.0 {
        return rect;
    }
    let (key, grid) = rect.split_left_right_at_fraction(0.24);
    let (caption, count) = key.split_top_bottom_at_fraction(0.42);
    let bits = domains
        .iter()
        .map(u8::to_string)
        .collect::<Vec<_>>()
        .join(" + ");
    super::super::strip::line(
        ui,
        caption,
        &format!("{bits}-bit addresses"),
        11.5,
        colors.text_secondary,
    );
    super::super::strip::line(
        ui,
        count,
        &format!("{total} registered"),
        14.0,
        colors.text_primary,
    );
    grid
}

fn paint_addresses(
    ui: &mut Ui,
    rect: Rect,
    registrations: &[Registration],
    topology: &Topology,
    colors: WorkbenchColors,
) {
    let domains = registration_domains(registrations);
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    for (lane, bits) in domains.iter().enumerate() {
        let stride = if *bits == 7 { 1 } else { 8 };
        let height = rect.height() / domains.len() as f32 / 4.0;
        let width = rect.width() / 32.0;
        for bin in 0..128u16 {
            let start = bin * stride;
            let end = start + stride - 1;
            let matches = |entry: &&Registration| {
                entry.bits == *bits && (start..=end).contains(&entry.address)
            };
            let observed = registrations.iter().filter(matches).collect::<Vec<_>>();
            let cell = egui::Rect::from_min_size(
                egui::pos2(
                    rect.left() + f32::from(bin % 32) * width,
                    rect.top() + (lane * 4) as f32 * height + f32::from(bin / 32) * height,
                ),
                egui::vec2((width - 1.0).max(0.0), (height - 1.0).max(0.0)),
            );
            painter.rect_filled(
                cell,
                0.0,
                if observed.is_empty() || topology.retained {
                    colors.recessed
                } else {
                    colors.accent
                },
            );
            if observed.iter().any(|entry| entry.selected) {
                painter.rect_stroke(
                    cell,
                    0.0,
                    egui::Stroke::new(1.5_f32, colors.text_primary),
                    egui::StrokeKind::Middle,
                );
            }
            if !clip_ui::ui_ext::popup_open(ui.ctx()) {
                ui.interact(
                    cell,
                    ui.scope_id().with(("registered-address", bits, bin)),
                    egui::Sense::hover(),
                )
                .on_hover_ui(|ui| {
                    ui.label(format!(
                        "{bits}-bit registrations · 0x{start:02x}–0x{end:02x}"
                    ));
                    for entry in &observed {
                        let role = if entry.target {
                            " · target interface"
                        } else {
                            ""
                        };
                        ui.label(format!("{}{role}\n{}", entry.label, entry.path.display()));
                    }
                    if observed.is_empty() {
                        ui.label(
                            "No registration seen here. A physical device may still be present.",
                        );
                    }
                    ui.label(format!(
                        "Coverage · {}{}",
                        topology.coverage,
                        if topology.retained {
                            " · last observation"
                        } else {
                            ""
                        }
                    ));
                });
            }
        }
    }
}

pub fn paint(ui: &mut Ui, rect: Rect, topology: &Topology, colors: WorkbenchColors) {
    if let Some(registrations) = &topology.addresses {
        let domains = registration_domains(registrations);
        let grid = address_grid(ui, rect, &domains, registrations.len(), colors);
        paint_addresses(ui, grid, registrations, topology, colors);
        return;
    }
    let nodes = preview_nodes(topology);
    let visible = nodes
        .len()
        .min(((rect.width() / 148.0) as usize).clamp(1, 6));
    if visible == 0 {
        return;
    }
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let extra = nodes.len() - visible;
    let more = if extra > 0 && rect.width() >= 140.0 {
        49.0
    } else {
        0.0
    };
    let width = (rect.width() - more) / visible as f32;
    if more > 0.0 {
        painter.text(
            rect.right_center(),
            egui::Align2::RIGHT_CENTER,
            format!("+{extra}"),
            egui::FontId::proportional(13.0),
            colors.text_secondary,
        );
    }
    for (index, &source) in nodes.iter().take(visible).enumerate() {
        let node = &topology.nodes[source];
        let cell = Rect::from_min_size(
            pos2(rect.left() + index as f32 * width, rect.top()),
            vec2(width - 4.0, rect.height()),
        );
        painter.rect_filled(cell, 3.0, colors.recessed);
        let parent = node.parent.and_then(|i| topology.nodes.get(i));
        let body = cell.shrink2(vec2(7.0, 1.0));
        let label = if let Some(caption) = node_caption(topology, source) {
            let (top, bottom) = body.split_top_bottom_at_fraction(0.43);
            super::super::strip::line(ui, top, &caption, 11.0, colors.text_secondary);
            bottom
        } else {
            body
        };
        super::super::strip::line(
            ui,
            label,
            &node.label,
            13.0,
            if topology.retained {
                colors.text_secondary
            } else {
                colors.text_primary
            },
        );
        if !clip_ui::ui_ext::popup_open(ui.ctx()) {
            ui.interact(
                cell,
                ui.scope_id().with(("bus-topology-node", index, &node.path)),
                egui::Sense::hover(),
            )
            .on_hover_ui(|ui| {
                ui.label(&node.label);
                ui.monospace(node.path.display().to_string());
                if let Some(parent) = parent {
                    ui.label(format!("Parent · {}", parent.label));
                }
                ui.label(format!(
                    "{} · {visible}/{} shown{}",
                    topology.coverage,
                    nodes.len(),
                    if topology.retained {
                        " · last observation"
                    } else {
                        ""
                    }
                ));
            });
        }
    }
}

/// Prefer the named children when the first node just repeats the heading.
/// For aliases, show distinct target devices before spending space on their names.
fn preview_nodes(topology: &Topology) -> Vec<usize> {
    let nodes = &topology.nodes;
    if nodes.len() > 1 && nodes[0].label == topology.heading {
        return (1..nodes.len()).collect();
    }
    let (mut roots, nested): (Vec<_>, Vec<_>) =
        (0..nodes.len()).partition(|&i| nodes[i].parent.is_none());
    roots.extend(nested);
    roots
}

fn node_caption(topology: &Topology, source: usize) -> Option<String> {
    let node = &topology.nodes[source];
    if node.parent.is_none()
        && node.path.starts_with("/dev")
        && node.label == node.path.to_string_lossy()
    {
        let links = topology
            .nodes
            .iter()
            .filter(|n| n.parent == Some(source))
            .count();
        return match links {
            0 => None,
            1 => Some("1 alias".into()),
            _ => Some(format!("{links} aliases")),
        };
    }
    let name = node.path.file_name()?.to_string_lossy();
    (node.label != name && !node.label.ends_with(&format!(" {name}"))).then(|| name.into_owned())
}

/// Lay out only observed edges. Invalid or forward references are separate roots,
/// so even an incomplete checkpoint cannot form a rendering cycle.
fn forest(nodes: &[Node]) -> Vec<Vec<usize>> {
    let mut branches = vec![Vec::new(); nodes.len() + 1];
    for (i, node) in nodes.iter().enumerate() {
        let parent = node.parent.filter(|p| *p < i).unwrap_or(nodes.len());
        branches[parent].push(i);
    }
    branches
}

pub fn inspector(
    ui: &mut Ui,
    topology: &Topology,
    colors: WorkbenchColors,
    mut show: impl FnMut(&mut Ui, &Node),
) {
    ui.heading(&topology.heading);
    ui.horizontal_wrapped(|ui| {
        let count = topology.nodes.len();
        let units = if count == 1 { "object" } else { "objects" };
        ui.label(format!("{count} {units} · {}", topology.coverage));
        if topology.retained {
            ui.colored_label(colors.warning, "Last observation");
        }
    });
    if let Some(entries) = &topology.addresses {
        for bits in registration_domains(entries) {
            let scale = if bits == 7 {
                "1 address"
            } else {
                "8 addresses"
            };
            ui.label(format!("{bits}-bit registrations · {scale} per cell"));
        }
        let (rect, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), 104.0), egui::Sense::hover());
        paint_addresses(ui, rect, entries, topology, colors);
        ui.weak("Empty cells indicate no observed registration. Devices were not probed.");
    }
    let branches = forest(&topology.nodes);
    let mut stack: Vec<_> = branches[topology.nodes.len()]
        .iter()
        .rev()
        .map(|i| (*i, 0))
        .collect();
    let mut joints = Vec::new();
    while let Some((index, depth)) = stack.pop() {
        let node = &topology.nodes[index];
        let x =
            ui.next_widget_position().x + (depth as f32 * 18.0).min(ui.available_width() * 0.32);
        let y = ui.next_widget_position().y + 12.0;
        let joint = pos2(x + 5.0, y);
        if depth > 0 {
            let parent: egui::Pos2 = joints[depth - 1];
            let stroke = egui::Stroke::new(1.0, colors.border);
            ui.painter().vline(parent.x, parent.y + 4.0..=y, stroke);
            ui.painter().hline(parent.x..=joint.x, y, stroke);
        }
        joints.truncate(depth);
        joints.push(joint);
        ui.painter()
            .circle_filled(joint, 3.0, colors.text_secondary);
        ui.horizontal_top(|ui| {
            ui.add_space(joint.x - ui.next_widget_position().x + 9.0);
            ui.push_id(("topology", index, &node.path), |ui| show(ui, node));
        });
        stack.extend(branches[index].iter().rev().map(|i| (*i, depth + 1)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_shows_distinct_devices_before_aliases_and_omits_repeated_headings() {
        let mut topology = Topology::new("Device aliases", String::new());
        for (label, parent) in [
            ("/dev/sda", None),
            ("by-id", Some(0)),
            ("by-path", Some(0)),
            ("/dev/sdb", None),
            ("by-label", Some(3)),
        ] {
            topology.nodes.push(Node {
                label: label.into(),
                path: label.into(),
                parent,
            });
        }
        assert_eq!(preview_nodes(&topology), [0, 3, 1, 2, 4]);
        assert_eq!(node_caption(&topology, 0).as_deref(), Some("2 aliases"));
        assert_eq!(node_caption(&topology, 3).as_deref(), Some("1 alias"));
        assert_eq!(node_caption(&topology, 1), None);
        topology.nodes[0].label.clone_from(&topology.heading);
        assert_eq!(preview_nodes(&topology), [1, 2, 3, 4]);
    }

    #[test]
    fn partial_topology_keeps_siblings_and_breaks_invalid_cycles() {
        let nodes = [None, Some(0), Some(1), Some(0), Some(5), Some(4)].map(|parent| Node {
            label: String::new(),
            path: Default::default(),
            parent,
        });
        let children = forest(&nodes);
        assert_eq!(children[nodes.len()], [0, 4]);
        assert_eq!(children[0], [1, 3]);
        assert_eq!(children[1], [2]);
        assert_eq!(children[4], [5]);
    }
}
