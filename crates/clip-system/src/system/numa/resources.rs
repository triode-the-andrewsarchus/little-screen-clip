//! Values from the node's own cpulist and meminfo. Distance columns use
//! online-node order, which need not match the source rows or their IDs.
use super::{Document, Numa, Outcome, Row, Value};
use crate::system::{
    overview::{Focus, readouts::percentage, visual},
    strip::{line, map_panel},
};
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{Rect, Ui, vec2};
use little_clip_core::file_inventory::format_size as bytes;

struct Memory {
    total: u64,
    free: u64,
}

impl Memory {
    fn read(doc: &Document, id: u32) -> Option<Self> {
        let (total, free) = doc.comparison_pair(
            &format!("node{id} Total memory"),
            &format!("node{id} Free memory"),
        )?;
        if total.source != free.source || !total.source.ends_with(format!("node{id}/meminfo")) {
            return None;
        }
        let total = total.unsigned_value()?;
        let free = free.unsigned_value()?;
        (free <= total).then_some(Self { total, free })
    }

    fn used(&self) -> u64 {
        self.total - self.free
    }

    fn share(&self) -> Option<f64> {
        (self.total > 0).then(|| self.used() as f64 / self.total as f64)
    }
}

fn cpus(doc: &Document, id: u32) -> Option<&[(u32, u32)]> {
    let source = format!("node{id}/cpulist");
    let members = doc.facts.iter().find(|fact| {
        fact.label == "NUMA online CPU membership"
            && fact.source.ends_with(&source)
            && !fact.retained
            && fact.outcome == Outcome::Observed
    })?;
    match &members.semantic {
        Some(Value::CpuList(ranges)) => Some(ranges),
        _ => None,
    }
}

fn cpu_count(ranges: &[(u32, u32)]) -> u64 {
    ranges
        .iter()
        .map(|&(first, last)| (u64::from(last) + 1).saturating_sub(u64::from(first)))
        .sum()
}

fn distance(data: &Numa, row: &Row) -> Option<u16> {
    if !data.verified_mapping || data.columns.as_slice() != [row.id] {
        return None;
    }
    let [value] = row.values.as_deref()? else {
        return None;
    };
    Some(*value)
}

pub(super) fn strip(
    ui: &mut Ui,
    rect: Rect,
    doc: &Document,
    data: &Numa,
    row: &Row,
    c: WorkbenchColors,
) {
    let Some(painter) = map_panel(ui, rect, c, None) else {
        return;
    };
    let body = rect.shrink2(vec2(8.0, 2.0));
    let (memory, locality) = if rect.width() > 325.0 {
        body.split_left_right_at_fraction(0.59)
    } else {
        (body, Rect::NOTHING)
    };
    if let Some(ram) = Memory::read(doc, row.id)
        && let Some(fraction) = ram.share()
    {
        let (key, bar) = memory.split_top_bottom_at_fraction(0.6);
        let label = if key.width() > 250.0 {
            format!(
                "{} / {} in use  ·  {}",
                bytes(ram.used()),
                bytes(ram.total),
                percentage(fraction)
            )
        } else {
            format!("{} in use", percentage(fraction))
        };
        line(ui, key, &label, 13.0, c.text_primary);
        let (used, free) = bar
            .shrink2(vec2(0.0, 3.0))
            .split_left_right_at_fraction(fraction as f32);
        if used.is_positive() {
            painter.rect_filled(used, 1.0, c.accent);
        }
        if free.is_positive() {
            painter.rect_filled(free, 1.0, c.text_secondary);
        }
    } else {
        line(
            ui,
            memory,
            "Memory share unavailable",
            13.0,
            c.text_secondary,
        );
    }
    if !locality.is_positive() {
        return;
    }
    let count = cpus(doc, row.id)
        .map(cpu_count)
        .map_or("—".to_owned(), |v| v.to_string());
    let local = distance(data, row).map_or_else(|| "—".to_owned(), |v| v.to_string());
    let (left, right) = locality.split_left_right_at_fraction(0.44);
    for (cell, name, value) in [
        (left, "Online CPUs", &count),
        (
            right,
            if row.retained {
                "Last distance"
            } else {
                "Local distance"
            },
            &local,
        ),
    ] {
        let (key, number) = cell
            .shrink2(vec2(9.0, 0.0))
            .split_top_bottom_at_fraction(0.43);
        line(ui, key, name, 11.5, c.text_secondary);
        line(ui, number, value, 14.0, c.text_primary);
    }
}

fn processor_ids(ui: &mut Ui, doc: &Document, id: u32, c: WorkbenchColors, focus: &mut Focus) {
    let Some(ranges) = cpus(doc, id) else {
        ui.weak("CPU membership unavailable");
        return;
    };
    let count = cpu_count(ranges);
    ui.horizontal_wrapped(|ui| {
        ui.strong(format!("Online CPUs  ·  {count}"));
        if ui.small_button("CPU membership").clicked() {
            focus.query = "cpulist".into();
        }
    });
    const LIMIT: usize = 64;
    let prefix = format!("node{id} cpu");
    let links: Vec<_> = doc
        .relations
        .iter()
        .filter_map(|r| {
            let cpu = r.label.strip_prefix(&prefix)?.parse::<u32>().ok()?;
            Some((cpu, &r.target))
        })
        .collect();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        for (i, cpu) in ranges
            .iter()
            .flat_map(|&(a, b)| a..=b)
            .take(LIMIT)
            .enumerate()
        {
            if i > 0 && i % 16 == 0 {
                ui.end_row();
            }
            let size = vec2(34.0_f32.max(cpu.to_string().len() as f32 * 9.0 + 5.0), 25.0);
            ui.allocate_ui_with_layout(
                size,
                egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
                |ui| {
                    ui.painter().rect_filled(ui.max_rect(), 3.0, c.recessed);
                    if let Some((_, target)) = links.iter().find(|(i, _)| *i == cpu) {
                        focus.link(ui, doc, target, &cpu.to_string());
                    } else {
                        ui.label(cpu.to_string());
                    }
                },
            );
        }
        if count > LIMIT as u64 {
            ui.weak(format!("+{} more", count - LIMIT as u64));
        }
    });
    if !links.is_empty() {
        ui.weak("Linked IDs open the CPU entries included in this observation.");
    }
}

pub(super) fn inspector(
    ui: &mut Ui,
    doc: &Document,
    data: &Numa,
    c: WorkbenchColors,
    focus: &mut Focus,
) {
    let Some(first) = data.rows.first() else {
        return;
    };
    let mut row = first;
    visual::panel(ui, c, |ui| {
        if data.rows.len() > 1 {
            let key = ui.make_persistent_id("node-resources");
            let selected = ui.data(|store| store.get_temp::<u32>(key));
            row = data
                .rows
                .iter()
                .find(|r| Some(r.id) == selected)
                .unwrap_or(first);
            ui.horizontal_wrapped(|ui| {
                ui.strong("Source node");
                for node in &data.rows {
                    if ui
                        .selectable_label(row.id == node.id, format!("N{}", node.id))
                        .clicked()
                    {
                        row = node;
                        ui.data_mut(|store| store.insert_temp(key, row.id));
                    }
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.heading(format!("Node {} · Local memory", row.id));
            if let Some(relation) = doc
                .relations
                .iter()
                .find(|r| r.label == format!("NUMA node {}", row.id) && doc.path != r.target)
            {
                focus.link(ui, doc, &relation.target, "Open node");
            }
        });
        if let Some(ram) = Memory::read(doc, row.id) {
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!("Total  {}", bytes(ram.total)));
                if let Some(fraction) = ram.share() {
                    ui.label(format!("{} in use", percentage(fraction)));
                }
            });
            if ram.total != 0 {
                visual::distribution(
                    ui,
                    &[
                        ("In use", ram.used() as f64, &bytes(ram.used()), c.accent),
                        ("Free", ram.free as f64, &bytes(ram.free), c.text_secondary),
                    ],
                );
                ui.weak("In use includes caches. Free counts unused pages on this node.");
            }
        } else {
            ui.weak("No matching total and free memory readings for this node.");
        }
        ui.separator();
        processor_ids(ui, doc, row.id, c, focus);
    });
    if data.local_row().is_some() {
        ui.add_space(4.0);
        visual::panel(ui, c, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.heading("Node locality");
                if ui.small_button("Distance fields").clicked() {
                    focus.query = "distance".into();
                }
            });
            if let Some(local) = distance(data, row) {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(format!("Local distance  {local}"));
                    ui.label(format!("Node {0} → node {0}", row.id));
                    if row.retained {
                        ui.colored_label(c.warning, format!("Last observation · {}", row.outcome));
                    }
                });
                ui.weak("Relative distances compare nodes on the kernel’s scale. Only one online node was observed.");
            } else {
                ui.colored_label(
                    c.warning,
                    format!("Local distance unavailable · {}", row.outcome),
                );
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::model::Fact;
    use egui::pos2;
    use little_clip_core::{config::WorkbenchAppearance, palette::AppPalette};
    use std::path::Path;

    fn node() -> (Document, Numa) {
        let mut doc = crate::system::retained_provenance_fixture();
        let base = Path::new("/fixture/node7");
        let mut membership =
            Fact::text("NUMA online CPU membership", "0,8-11", base.join("cpulist"));
        membership.semantic = Some(Value::CpuList(vec![(0, 0), (8, 11)]));
        doc.facts = vec![
            Fact::counter("node7 Total memory", 4096, &base.join("meminfo"), "test"),
            Fact::counter("node7 Free memory", 1024, &base.join("meminfo"), "test"),
            membership,
        ];
        let data = Numa {
            summary: String::new(),
            columns: vec![7],
            rows: vec![Row {
                id: 7,
                values: Some(vec![10]),
                observed_ms: 18,
                retained: false,
                outcome: Outcome::Observed,
            }],
            coverage: Outcome::Observed,
            verified_mapping: true,
        };
        (doc, data)
    }

    #[test]
    fn node_resources_reject_stale_or_unrelated_values_and_unverified_distances() {
        let (mut doc, mut data) = node();
        assert_eq!(cpu_count(cpus(&doc, 7).unwrap()), 5);
        assert!(cpus(&doc, 0).is_none());
        assert_eq!(Memory::read(&doc, 7).unwrap().used(), 3072);
        doc.facts[2].retained = true;
        assert!(cpus(&doc, 7).is_none());
        doc.facts[1].observed_generation = Some(9);
        assert!(Memory::read(&doc, 7).is_none());
        doc.facts[1].observed_generation = None;
        doc.facts[1].semantic = Some(Value::Integer(4097));
        assert!(Memory::read(&doc, 7).is_none());
        assert_eq!(distance(&data, &data.rows[0]), Some(10));
        data.verified_mapping = false;
        assert_eq!(distance(&data, &data.rows[0]), None);
        data.verified_mapping = true;
        data.columns[0] = 2;
        assert!(data.local_row().is_none());
        assert_eq!(distance(&data, &data.rows[0]), None);
    }

    #[test]
    fn one_online_node_uses_proportional_memory_and_sparse_cpu_membership() {
        let (doc, data) = node();
        for theme in [WorkbenchAppearance::Light, WorkbenchAppearance::Dark] {
            let palette = AppPalette::for_appearance(theme);
            let c = WorkbenchColors::from_palette(&palette);
            for width in [43.0, 175.0, 603.0] {
                let rect = Rect::from_min_size(pos2(12.0, 12.0), vec2(width, 42.0));
                let output = clip_ui::test_support::run_frame(
                    &egui::Context::default(),
                    Default::default(),
                    |ctx| {
                        ctx.root_ui(|ui| super::super::paint(ui, rect, &data, c, &palette, &doc));
                    },
                );
                let mut used = 0.0;
                let mut free = 0.0;
                let mut labels = Vec::new();
                for shape in output.shapes {
                    assert!(rect.contains_rect(shape.clip_rect));
                    match shape.shape {
                        egui::Shape::Text(text) => labels.push(text.galley.job.text.clone()),
                        egui::Shape::Rect(s) if s.fill == c.accent => used = s.rect.width(),
                        egui::Shape::Rect(s) if s.fill == c.text_secondary => free = s.rect.width(),
                        _ => {}
                    }
                }
                assert!(free > 0.0 && (used / free - 3.0).abs() < 0.0001);
                assert!(labels.iter().any(|s| s.contains("75%")));
                if width > 500.0 {
                    assert!(labels.iter().any(|s| s == "5"));
                    assert!(labels.iter().any(|s| s == "10"));
                }
            }
        }
    }
}
