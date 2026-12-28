use super::*;
use egui::{RichText, vec2};

const POWER: [&str; 3] = [
    "Supported system sleep states",
    "Configured suspend mode",
    "Configured hibernation method",
];

fn coverage(doc: &Document) -> Option<u32> {
    doc.facts
        .iter()
        .find(|f| f.label == "Inventory coverage")?
        .count()
}

pub(super) fn summary(doc: &Document, tree: &Topology) -> String {
    if tree.heading == "System sleep configuration" {
        return "System sleep configuration · available modes and current selections".into();
    }
    let shown = tree.nodes.len().saturating_sub(1);
    let title = if matches!(tree.heading.as_str(), "Bus registrations" | "Class members") {
        format!("{} · {}", name(&tree.nodes[0].path), tree.heading)
    } else {
        tree.heading.clone()
    };
    match coverage(doc) {
        Some(n) if n as usize > shown => format!("{title} · {n} observed · {shown} links"),
        Some(1) => format!("{title} · 1 entry"),
        Some(_) => format!("{title} · {shown} entries"),
        None => format!("{title} · {}", tree.coverage),
    }
}

pub(super) struct Item<'a> {
    path: &'a Path,
    caption: &'a str,
    target: Option<&'a Path>,
}

pub(super) fn children(doc: &Document) -> Vec<Item<'_>> {
    doc.relations
        .iter()
        .filter(|r| r.label == "Child device")
        .map(|r| Item {
            path: &r.target,
            caption: "",
            target: None,
        })
        .collect()
}

fn items<'a>(doc: &'a Document, tree: &'a Topology) -> Vec<Item<'a>> {
    let mapping = tree.heading.ends_with("device-number mappings");
    tree.nodes[1..]
        .iter()
        .map(|node| {
            let leaf = name(&node.path);
            let target = if mapping {
                let label = format!("Verified access node {leaf}");
                doc.relations
                    .iter()
                    .find(|r| r.label == label)
                    .map(|r| r.target.as_path())
            } else {
                None
            };
            let caption = if mapping && target.is_none() {
                "No verified access path"
            } else if node.label != leaf {
                &node.label
            } else {
                ""
            };
            Item {
                path: &node.path,
                caption,
                target,
            }
        })
        .collect()
}

fn list(ui: &mut Ui, doc: &Document, focus: &mut Focus, items: &[Item<'_>]) {
    let id = ui.make_persistent_id("shown-names");
    let mut filter: String = ui.data(|data| data.get_temp(id)).unwrap_or_default();
    if items.len() > 6 {
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut filter)
                    .desired_width(ui.available_width().min(215.0))
                    .hint_text("Find among shown entries"),
            );
            if !filter.is_empty() && ui.small_button("Clear").clicked() {
                filter.clear();
            }
        });
        ui.data_mut(|data| data.insert_temp(id, filter.clone()));
    } else {
        filter.clear();
    }
    let needle = filter.to_lowercase();
    let matches = |s: &str| s.to_lowercase().contains(&needle);
    let visible: Vec<_> = items
        .iter()
        .filter(|item| {
            needle.is_empty()
                || matches(&name(item.path))
                || matches(item.caption)
                || item
                    .target
                    .is_some_and(|target| matches(&display_path_cow(target)))
        })
        .collect();
    if visible.is_empty() {
        ui.weak(if items.is_empty() {
            "No directory links observed."
        } else {
            "No matching names among the shown entries."
        });
    }
    let columns = ((ui.available_width() / 215.0) as usize).clamp(1, 4);
    for row in visible.chunks(columns) {
        ui.columns(columns, |cols| {
            for (ui, item) in cols.iter_mut().zip(row) {
                ui.separator();
                focus.link(ui, doc, item.path, &name(item.path));
                if let Some(target) = item.target {
                    focus.link(ui, doc, target, &display_path_cow(target));
                } else if !item.caption.is_empty() {
                    ui.weak(item.caption);
                }
            }
        });
    }
}

pub(super) fn show_children(
    ui: &mut Ui,
    doc: &Document,
    fact: &Fact,
    c: WorkbenchColors,
    focus: &mut Focus,
) {
    ui.heading(&fact.label);
    ui.label(fact.display_value());
    if fact.outcome != Outcome::Observed {
        ui.colored_label(
            c.warning,
            format!("Partial child inventory · {}", fact.outcome),
        );
    }
    list(ui, doc, focus, &children(doc));
}

pub(super) fn show(
    ui: &mut Ui,
    doc: &Document,
    tree: &Topology,
    c: WorkbenchColors,
    focus: &mut Focus,
) {
    if let Some(purpose) = doc.reading("Directory purpose") {
        ui.weak(purpose);
    }
    let rows = registrations::entries(doc);
    if tree.coverage == Outcome::Truncated {
        ui.colored_label(
            c.warning,
            format!(
                "Partial inventory · {} links shown · {} entries observed · up to 128 checked",
                tree.nodes.len() - 1,
                coverage(doc).unwrap_or_default()
            ),
        );
    } else if tree.coverage != Outcome::Observed {
        ui.colored_label(
            c.warning,
            format!("Inventory incomplete · {}", tree.coverage),
        );
    }
    if !rows.is_empty() {
        registrations::explore(ui, doc, c, focus, rows);
        return;
    }
    if tree.heading == "System sleep configuration" {
        sleep(ui, doc, c, focus);
    } else if tree.coverage == Outcome::Observed {
        ui.heading(summary(doc, tree));
    }
    list(ui, doc, focus, &items(doc, tree));
}

fn sleep(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    for label in POWER {
        let Some(fact) = doc.facts.iter().find(|f| f.label == label) else {
            continue;
        };
        ui.separator();
        if ui.link(label).clicked() {
            focus.query = label.to_owned();
        }
        if fact.retained || fact.outcome != Outcome::Observed {
            ui.colored_label(c.warning, fact.outcome.to_string());
            continue;
        }
        match &fact.semantic {
            Some(Value::Selection {
                available,
                selected,
            }) => {
                ui.horizontal_wrapped(|ui| {
                    for mode in available {
                        if selected.as_ref() == Some(mode) {
                            ui.colored_label(
                                c.accent,
                                RichText::new(format!("{mode} · selected")).strong(),
                            );
                        } else {
                            ui.label(mode);
                        }
                    }
                });
                if selected.is_none() {
                    ui.weak("No selection reported.");
                }
            }
            _ => {
                ui.horizontal_wrapped(|ui| {
                    for state in fact.display_value().split_whitespace() {
                        ui.strong(state);
                        ui.weak(match state {
                            "freeze" => "Suspend to idle",
                            "standby" => "Standby",
                            "mem" => "Suspend",
                            "disk" => "Hibernate",
                            _ => continue,
                        });
                    }
                });
            }
        }
    }
    ui.weak("Read-only settings. No power transition was requested.");
}

pub(super) fn preview_items(ui: &mut Ui, rect: Rect, c: WorkbenchColors, items: &[Item<'_>]) {
    if items.is_empty() {
        line(
            ui,
            rect,
            "No directory links observed",
            13.0,
            c.text_secondary,
        );
    }
    cells(ui, rect, c, items.len(), |ui, cell, i| {
        let item = &items[i];
        let leaf = name(item.path);
        if let Some(target) = item.target {
            pair(ui, cell, c, &leaf, &display_path_cow(target));
        } else if item.caption.is_empty() {
            line(
                ui,
                cell.shrink2(vec2(6.0, 1.0)),
                &leaf,
                14.0,
                c.text_primary,
            );
        } else {
            pair(ui, cell, c, item.caption, &leaf);
        }
    });
}

pub(super) fn preview(
    ui: &mut Ui,
    rect: Rect,
    doc: &Document,
    tree: &Topology,
    c: WorkbenchColors,
) {
    if tree.heading == "System sleep configuration"
        && super::super::readouts::strip(ui, rect, doc, c)
    {
        return;
    }
    let rows = registrations::entries(doc);
    if rows.is_empty() {
        preview_items(ui, rect, c, &items(doc, tree));
        return;
    }
    let peak = rows
        .iter()
        .filter_map(|row| row.quantities()[0])
        .max()
        .unwrap_or(0);
    cells(ui, rect, c, rows.len(), |ui, mut cell, i| {
        let row = &rows[i];
        if let Some(n) = row.quantities()[0]
            && peak > 0
            && cell.height() >= 38.0
        {
            let rail = cell
                .split_top_bottom_at_y(cell.bottom() - 5.0)
                .1
                .shrink2(vec2(6.0, 1.0));
            super::super::proportion(
                &ui.painter().with_clip_rect(rect.intersect(ui.clip_rect())),
                rail,
                f64::from(n) / f64::from(peak),
                c,
            );
            cell.max.y -= 5.0;
        }
        let (names, drivers) = row.labels();
        let title = drivers.map_or_else(
            || row.name.to_owned(),
            |drivers| format!("{} · {drivers}", row.name),
        );
        pair(ui, cell, c, &title, &names);
    });
}
