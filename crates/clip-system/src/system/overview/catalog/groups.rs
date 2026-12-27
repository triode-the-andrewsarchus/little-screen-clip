//! A group selector and detail list keep names, paths and the resolved device together.
use super::*;
use egui::{Button, Layout, ScrollArea, vec2};
use std::{collections::BTreeMap, path::PathBuf};

struct Choice<'a> {
    root: &'a Node,
    group: &'a Group,
    count: usize,
}

impl Choice<'_> {
    fn caption(&self) -> Cow<'_, str> {
        let id = leaf(self.root);
        let name = &self.group.name;
        if name == id.as_ref() || name.starts_with('/') {
            Cow::Borrowed(name)
        } else {
            Cow::Owned(format!("{id} · {name}"))
        }
    }
}

fn select(ui: &mut Ui, choices: &[Choice<'_>], selected: &mut usize, height: f32) {
    let row_height = ui.spacing().interact_size.y.max(28.0);
    ScrollArea::vertical()
        .id_salt("device-groups")
        .max_height(height)
        .show_rows(ui, row_height, choices.len(), |ui, rows| {
            for i in rows {
                let choice = &choices[i];
                let caption = choice.caption();
                ui.push_id(&choice.root.path, |ui| {
                    let button = Button::selectable(i == *selected, caption.as_ref())
                        .right_text(choice.count.to_string())
                        .min_size(vec2(ui.available_width(), row_height))
                        .truncate();
                    if ui.add(button).on_hover_text(caption.as_ref()).clicked() {
                        *selected = i;
                    }
                });
            }
        });
}

// Only compare like registrations. USB labels describe individual devices,
// while alias roles describe a naming scheme and can be compared across targets.
fn role_filter(ui: &mut Ui, dir: &Directory) -> Option<String> {
    if !matches!(
        dir.role,
        Role::Aliases(_) | Role::Registered(Family::Input | Family::Sound)
    ) {
        return None;
    }
    let mut roles = BTreeMap::new();
    for m in dir.groups.values().flat_map(|g| &g.members) {
        *roles.entry(m.role.as_str()).or_insert(0_usize) += 1;
    }
    if roles.len() < 2 {
        return None;
    }
    let id = ui.make_persistent_id("member-role");
    let mut filter = ui
        .data(|data| data.get_temp::<String>(id))
        .filter(|key| roles.contains_key(key.as_str()));
    ui.horizontal_wrapped(|ui| {
        if ui.selectable_label(filter.is_none(), "All").clicked() {
            filter = None;
        }
        for (key, count) in roles {
            if ui
                .selectable_label(filter.as_deref() == Some(key), format!("{key}  {count}"))
                .clicked()
            {
                filter = Some(key.to_owned());
            }
        }
    });
    ui.data_mut(|data| match &filter {
        Some(key) => {
            data.insert_temp(id, key.clone());
        }
        None => data.remove::<String>(id),
    });
    filter
}

impl View<'_> {
    pub(super) fn groups(&self, ui: &mut Ui, dir: &Directory, focus: &mut Focus) {
        let filter = role_filter(ui, dir);
        let keep = |m: &&Member| filter.as_ref().is_none_or(|key| *key == m.role);
        let choices: Vec<_> = dir
            .groups
            .iter()
            .filter_map(|(&index, group)| {
                let root = self.tree.nodes.get(index)?;
                let count = group.members.iter().filter(keep).count();
                (count > 0).then_some(Choice { root, group, count })
            })
            .collect();
        let id = ui.make_persistent_id("selected-device");
        let current = ui.data(|d| d.get_temp::<PathBuf>(id));
        let mut selected = choices
            .iter()
            .position(|g| Some(&g.root.path) == current.as_ref())
            .unwrap_or_else(|| {
                if dir.role == Role::Registered(Family::Input) {
                    choices.iter().position(|c| c.count > 1).unwrap_or(0)
                } else {
                    0
                }
            });
        ui.separator();
        if choices.len() > 1 && ui.available_width() > 600.0 {
            let width = (ui.available_width() * 0.35).min(365.0);
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(
                    vec2(width, 312.0),
                    Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(width);
                        select(ui, &choices, &mut selected, 312.0);
                    },
                );
                ui.vertical(|ui| {
                    self.detail(ui, &choices[selected], dir.role, filter.as_deref(), focus)
                });
            });
        } else if !choices.is_empty() {
            if choices.len() > 1 {
                select(ui, &choices, &mut selected, 120.0);
                ui.separator();
            }
            self.detail(ui, &choices[selected], dir.role, filter.as_deref(), focus);
        }
        if let Some(choice) = choices.get(selected) {
            ui.data_mut(|d| d.insert_temp(id, choice.root.path.clone()));
        }
        self.global(ui, dir, focus);
    }

    pub(super) fn global(&self, ui: &mut Ui, dir: &Directory, focus: &mut Focus) {
        if dir.global.is_empty() {
            return;
        }
        if !dir.groups.is_empty() {
            ui.separator();
        }
        ui.strong("Global or ungrouped interfaces");
        for member in &dir.global {
            self.member(ui, member, dir.role, focus);
        }
        match dir.role {
            Role::Registered(Family::Vfio) => {
                ui.weak("A control path alone cannot confirm a registered group, VM assignment or exclusive ownership.");
            }
            Role::Registered(Family::Mapper) => {
                ui.weak("The control interface is separate from mapped block devices. No mapping tables were queried.");
            }
            _ => {}
        }
    }

    fn detail(
        &self,
        ui: &mut Ui,
        choice: &Choice<'_>,
        role: Role,
        filter: Option<&str>,
        focus: &mut Focus,
    ) {
        let group = choice.group;
        ui.push_id(&choice.root.path, |ui| {
            ui.horizontal_wrapped(|ui| {
                focus.link(ui, self.doc, &choice.root.path, &choice.caption());
                let noun = if matches!(role, Role::Aliases(_)) {
                    "Aliases"
                } else {
                    "Interfaces"
                };
                ui.weak(format!("{noun} · {}", choice.count));
                if matches!(role, Role::Aliases(_))
                    && let Some((major, minor)) = group.members.first().and_then(|m| m.number)
                {
                    ui.weak(format!("Device number · {major}:{minor}"));
                }
            });
            for member in &group.members {
                if filter.is_none_or(|key| key == member.role) {
                    self.member(ui, member, role, focus);
                }
            }
            let Some(related) = self
                .tree
                .nodes
                .get(group.related.clone())
                .filter(|r| !r.is_empty())
            else {
                return;
            };
            ui.separator();
            match role {
                Role::Registered(Family::Vfio) => self.iommu(ui, related, focus),
                Role::Registered(Family::Display) => self.outputs(ui, related, focus),
                Role::Registered(Family::Mapper) => {
                    ui.strong("Backing devices");
                    for node in related {
                        focus.link(ui, self.doc, &node.path, &leaf(node));
                    }
                }
                _ => {
                    ui.collapsing(format!("Registered objects · {}", related.len()), |ui| {
                        for node in related {
                            focus.link(ui, self.doc, &node.path, &node.label);
                        }
                    });
                }
            }
        });
    }

    fn outputs(&self, ui: &mut Ui, related: &[Node], focus: &mut Focus) {
        ui.strong("Display connections");
        let first = related.first().and_then(|n| n.parent);
        let mut ports = vec![];
        for node in related {
            if node.parent == first {
                focus.link(ui, self.doc, &node.path, &leaf(node));
            } else {
                ports.push(node);
            }
        }
        let columns = ((ui.available_width() / 148.0) as usize)
            .clamp(1, 6)
            .min(ports.len().max(1));
        for row in ports.chunks(columns) {
            ui.columns(columns, |cols| {
                for (ui, node) in cols.iter_mut().zip(row) {
                    self.connector(ui, node, focus);
                }
            });
        }
        ui.weak("Connection status indicates presence. Active display modes were not queried.");
    }

    fn connector(&self, ui: &mut Ui, node: &Node, focus: &mut Focus) {
        let state = self
            .doc
            .observed_attribute(&node.path, "status")
            .map_or("Unavailable", |fact| fact.display_value());
        let color = match state {
            "connected" => self.c.accent,
            "disconnected" => self.c.text_secondary,
            _ => self.c.warning,
        };
        egui::Frame::NONE
            .fill(self.c.recessed)
            .corner_radius(4.0)
            .inner_margin(8.0)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.vertical_centered(|ui| {
                    let (icon, _) = ui.allocate_exact_size(vec2(46.0, 33.0), egui::Sense::hover());
                    let screen = icon.split_top_bottom_at_fraction(0.77).0;
                    let p = ui.painter();
                    if state == "connected" {
                        p.rect_filled(screen.shrink(3.0), 2.0, color.gamma_multiply(0.28));
                    }
                    p.rect_stroke(screen, 3.0, (1.5, color), egui::StrokeKind::Inside);
                    p.vline(
                        icon.center().x,
                        screen.bottom()..=icon.bottom(),
                        (1.5, color),
                    );
                    p.hline(icon.x_range().shrink(12.0), icon.bottom(), (1.5, color));
                    focus.link(ui, self.doc, &node.path, &leaf(node));
                    ui.colored_label(color, state);
                });
            });
    }

    fn member(&self, ui: &mut Ui, member: &Member, role: Role, focus: &mut Focus) {
        let Some(node) = self.tree.nodes.get(member.node) else {
            return;
        };
        ui.push_id(&node.path, |ui| {
            ui.horizontal_wrapped(|ui| {
                if matches!(role, Role::Aliases(_)) {
                    ui.colored_label(self.c.text_secondary, &member.role);
                    focus.link(ui, self.doc, &node.path, &leaf(node));
                } else {
                    let path = node.path.strip_prefix(&self.doc.path).unwrap_or(&node.path);
                    focus.link(ui, self.doc, &node.path, &display_path_cow(path));
                    ui.label(&member.role);
                    if let Some((major, minor)) = member.number {
                        ui.weak(format!("{major}:{minor}"))
                            .on_hover_text("Device number · major:minor");
                    }
                }
            });
        });
    }
}
