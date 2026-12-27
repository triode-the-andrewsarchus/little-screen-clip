mod details;
mod frequency;
use super::{Cpu, Document, Relation, maps::Bin, numbered};
use crate::system::{
    overview::{Focus, visual},
    strip::{draw_fields, map_panel},
};
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{Align2, Color32, FontId, Rect, Sense, Ui, pos2, vec2};
use little_clip_core::{kernel_interface::Kind, palette::AppPalette};

pub fn paint(
    ui: &mut Ui,
    mut rect: Rect,
    cpu: &Cpu,
    c: WorkbenchColors,
    palette: &AppPalette,
    doc: &Document,
) {
    let index = cpu.focus.unwrap_or(0);
    if rect.width() >= 480.0
        && cpu.role == "CPU frequency policy"
        && !cpu.retained
        && let Some(scale) = frequency::Scale::read(doc)
    {
        let (caption, map) = rect.split_left_right_at_x(rect.left() + 210.0);
        scale.strip(ui, caption.shrink2(vec2(6.0, 1.0)), c);
        rect = map;
    } else if rect.width() >= 310.0 && !cpu.bins.is_empty() {
        let (caption, map) = rect.split_left_right_at_x(rect.left() + 146.0);
        let count = cpu.count(index).map_or_else(
            || "Unavailable".into(),
            |n| {
                format!(
                    "{n} of {} IDs",
                    cpu.bins.iter().map(|b| b.total).sum::<u32>()
                )
            },
        );
        let label = cpu
            .memberships
            .get(index)
            .map_or("Membership", String::as_str);
        let cell = match access(doc) {
            Some((name, id)) => (name, format!("CPU {id} · unopened"), c.text_primary),
            None => (label, count, c.text_primary),
        };
        draw_fields(ui, caption, &[cell], c);
        rect = map;
    }
    membership_map(ui, rect, cpu, Some(index), c, palette, None);
}

fn access(doc: &Document) -> Option<(&'static str, u32)> {
    match doc.kind {
        Kind::Character { major: 202, minor } => Some(("MSR", minor)),
        Kind::Character { major: 203, minor } => Some(("CPUID", minor)),
        _ => None,
    }
}

fn fill(bin: &Bin, membership: Option<usize>, c: WorkbenchColors) -> Color32 {
    let active = membership.and_then(|i| bin.counts.get(i).copied().flatten());
    let online = bin.counts.first().copied().flatten();
    let density = |count| count as f32 / bin.total.max(1) as f32;
    match (active, online) {
        (Some(n), _) if n > 0 => c.panel.lerp_to_gamma(c.accent, 0.36 + 0.64 * density(n)),
        (_, Some(n)) if n > 0 => c.panel.lerp_to_gamma(c.text_secondary, 0.24 * density(n)),
        (_, Some(_)) => c.recessed,
        _ => c.panel,
    }
}

fn target<'a>(doc: &'a Document, bin: &Bin) -> Option<&'a Relation> {
    if bin.total != 1 {
        return None;
    }
    doc.relations.iter().find(|relation| {
        relation.label == "Logical CPU"
            && relation.directory
            && relation.system
            && relation.identity.is_some()
            && relation.context.is_some()
            && relation
                .target
                .file_name()
                .and_then(|s| s.to_str())
                .and_then(|s| numbered(s, "cpu"))
                == Some(bin.first)
    })
}

fn tooltip(cpu: &Cpu, bin: &Bin) -> String {
    let mut text = if bin.total == 1 {
        format!("Logical CPU {}", bin.first)
    } else {
        format!(
            "CPUs {}–{} · {} logical IDs in this cell",
            bin.first, bin.last, bin.total
        )
    };
    for (label, count) in cpu.memberships.iter().zip(&bin.counts) {
        text.push_str(&format!(
            "\n{label} · {}",
            count.map_or_else(|| "unavailable".into(), |n| format!("{n}/{}", bin.total))
        ));
    }
    text.push_str(&format!(
        "\nCoverage · {}{}",
        cpu.coverage,
        if cpu.retained {
            " · last observation"
        } else {
            ""
        }
    ));
    text
}

fn membership_map(
    ui: &mut Ui,
    rect: Rect,
    cpu: &Cpu,
    membership: Option<usize>,
    c: WorkbenchColors,
    palette: &AppPalette,
    mut navigation: Option<(&Document, &mut Focus)>,
) {
    let missing = cpu.bins.is_empty().then_some("CPU membership unavailable");
    let Some(painter) = map_panel(ui, rect, c, missing) else {
        return;
    };
    let max_rows = (rect.height() / 10.0).floor().max(1.0) as usize;
    let columns = ((rect.width() / 33.0).floor() as usize).max(cpu.bins.len().div_ceil(max_rows));
    let rows = cpu.bins.len().div_ceil(columns);
    let columns = cpu.bins.len().div_ceil(rows);
    let width = rect.width() / columns as f32;
    let height = rect.height() / rows as f32;
    for (index, bin) in cpu.bins.iter().enumerate() {
        let cell = Rect::from_min_size(
            pos2(
                rect.left() + (index % columns) as f32 * width,
                rect.top() + (index / columns) as f32 * height,
            ),
            vec2(width, height),
        )
        .shrink(width.min(height).min(4.0) * 0.25);
        let color = fill(bin, membership, c);
        let bg = if cpu.retained {
            color.gamma_multiply(0.5)
        } else {
            color
        };
        painter.rect_filled(cell, 3.0, bg);
        let fg = clip_ui::ui_ext::contrast_text_c32_on(bg, c.panel, Some(c.text_primary), palette);
        if bin.selected {
            painter.rect_stroke(cell, 3.0, (2.0, fg), egui::StrokeKind::Inside);
        }
        let size = if navigation.is_some() { 14.0 } else { 12.0 };
        if bin.total == 1
            && cell.height() >= size + 1.0
            && cell.width() > size * 0.7 * bin.first.to_string().len() as f32
        {
            painter.text(
                cell.center(),
                Align2::CENTER_CENTER,
                bin.first.to_string(),
                FontId::monospace(size),
                fg,
            );
        }
        interact(ui, cell, &painter, fg, cpu, bin, &mut navigation);
    }
}

fn interact(
    ui: &mut Ui,
    cell: Rect,
    painter: &egui::Painter,
    fg: Color32,
    cpu: &Cpu,
    bin: &Bin,
    navigation: &mut Option<(&Document, &mut Focus)>,
) {
    if clip_ui::ui_ext::popup_open(ui.ctx()) {
        return;
    }
    let id = ui.scope_id().with(("cpu-membership", bin.first));
    if let Some((doc, focus)) = navigation
        && !cpu.retained
        && let Some(link) = target(doc, bin)
    {
        let response = ui
            .interact(cell, id, Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Button,
                ui.is_enabled(),
                format!("Inspect logical CPU {}", bin.first),
            )
        });
        if response.hovered() || response.has_focus() {
            painter.rect_stroke(cell, 3.0, (2.0, fg), egui::StrokeKind::Inside);
        }
        if response.clicked() {
            focus.inspect = Some(link.clone());
        }
        response.on_hover_ui(|ui| {
            ui.label(tooltip(cpu, bin));
            ui.strong("Inspect CPU");
        });
    } else {
        ui.interact(cell, id, Sense::hover()).on_hover_ui(|ui| {
            ui.label(tooltip(cpu, bin));
        });
    }
}

fn choose(ui: &mut Ui, cpu: &Cpu, palette: &AppPalette) -> Option<usize> {
    let choice = ui.make_persistent_id(("cpu-membership-set", &cpu.memberships));
    let mut selected = ui
        .data(|data| data.get_temp::<usize>(choice))
        .or(cpu.focus)
        .or(Some(0));
    ui.horizontal_wrapped(|ui| {
        for (index, label) in cpu.memberships.iter().enumerate() {
            let count = (!cpu.bins.is_empty()).then(|| cpu.count(index)).flatten();
            let number = count.map_or_else(|| "—".into(), |n| n.to_string());
            let response = ui.add_enabled(
                count.is_some(),
                clip_ui::buttons::selection_button(
                    None,
                    format!("{label}  {number}"),
                    selected == Some(index),
                    palette,
                ),
            );
            if response
                .on_disabled_hover_text("Membership unavailable")
                .clicked()
            {
                selected = Some(index);
                ui.data_mut(|data| data.insert_temp(choice, index));
            }
        }
    });
    selected
}

pub fn inspector(
    ui: &mut Ui,
    cpu: &Cpu,
    c: WorkbenchColors,
    palette: &AppPalette,
    doc: &Document,
    focus: &mut Focus,
) -> bool {
    if let Some((name, id)) = access(doc) {
        ui.strong(format!("CPU {id} · {name} interface unopened"));
        ui.small("Only the kernel topology and available CPU identification are shown.");
    }
    ui.heading("CPU membership");
    if doc.selected_fact().is_none() || cpu.retained {
        ui.label(&cpu.summary);
    }
    let selected = choose(ui, cpu, palette);
    let rows = (cpu.bins.len() as f32 / (ui.available_width() / 33.0).floor().max(1.0)).ceil();
    let (rect, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), (rows * 32.0).clamp(40.0, 220.0)),
        Sense::hover(),
    );
    membership_map(ui, rect, cpu, selected, c, palette, Some((doc, focus)));
    ui.horizontal_wrapped(|ui| {
        clip_ui::ui_ext::legend_item(ui, c.accent, "Highlighted set");
        clip_ui::ui_ext::legend_item(
            ui,
            c.panel.lerp_to_gamma(c.text_secondary, 0.24),
            "Other online CPUs",
        );
        if cpu.count(3).is_some_and(|n| n > 0) {
            clip_ui::ui_ext::legend_item(ui, c.recessed, "Offline");
        }
        if cpu.bins.iter().any(|b| b.selected) {
            ui.small("Outline · selected CPU");
        }
        if cpu.bins.iter().any(|b| b.total > 1) {
            ui.small("Grouped IDs · hover for counts");
        }
        if !cpu.retained && cpu.bins.iter().any(|bin| target(doc, bin).is_some()) {
            ui.small("Select a linked CPU to inspect");
        }
        ui.small(format!(
            "Coverage · {}{}",
            cpu.coverage,
            if cpu.retained {
                " · last observation"
            } else {
                ""
            }
        ));
    });
    if cpu.retained {
        return false;
    }
    for relation in &doc.relations {
        let caption = match relation.label.as_str() {
            "CPU topology" | "Frequency policies" => relation.label.clone(),
            "NUMA node" => format!(
                "NUMA · {}",
                relation
                    .target
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
            ),
            _ => continue,
        };
        focus.link(ui, doc, &relation.target, &caption);
    }
    if cpu.role == "CPU frequency policies" {
        frequency::inventory(ui, doc, c, focus);
    }
    frequency::inspector(ui, doc, c, focus);
    details::caches(ui, doc, c, focus);
    details::identification(ui, doc, c, focus);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::{
        cpu::{Member, maps},
        model::Outcome,
        retained_provenance_fixture,
    };
    use little_clip_core::config::WorkbenchAppearance;

    #[test]
    fn low_level_aliases_identify_the_interface_without_using_device_paths() {
        let mut doc = retained_provenance_fixture();
        assert_eq!(access(&doc), None);
        for (major, name) in [(202, "MSR"), (203, "CPUID")] {
            doc.kind = Kind::Character { major, minor: 37 };
            assert_eq!(access(&doc), Some((name, 37)));
        }
        doc.kind = Kind::Character {
            major: 1,
            minor: 37,
        };
        assert_eq!(access(&doc), None);
    }

    #[test]
    fn sparse_cpu_strips_are_clipped_in_both_themes() {
        let doc = retained_provenance_fixture();
        let members = [Member {
            label: "Online CPUs".into(),
            ranges: Some(vec![(2, 2), (17, 17)]),
        }];
        let cpu = Cpu {
            role: "CPU topology".into(),
            summary: "Sparse fixture".into(),
            bins: maps::bins(&[(2, 2), (17, 17)], &members, Some(17)),
            memberships: vec!["Online CPUs".into()],
            focus: Some(0),
            coverage: Outcome::Observed,
            retained: false,
        };
        assert!(target(&doc, &cpu.bins[0]).is_none());
        for theme in [WorkbenchAppearance::Light, WorkbenchAppearance::Dark] {
            let palette = AppPalette::for_appearance(theme);
            let c = WorkbenchColors::from_palette(&palette);
            for width in [38.0, 246.0, 690.0] {
                let rect = Rect::from_min_size(pos2(20.0, 40.0), vec2(width, 42.0));
                let frame = clip_ui::test_support::run_frame(
                    &egui::Context::default(),
                    Default::default(),
                    |ctx| {
                        ctx.root_ui(|ui| paint(ui, rect, &cpu, c, &palette, &doc));
                    },
                );
                let mut labels = 0;
                for shape in frame.shapes {
                    if let egui::Shape::Text(_) = shape.shape {
                        labels += 1;
                        assert!(rect.contains_rect(shape.clip_rect));
                    }
                }
                assert!(labels >= 2);
            }
        }
    }
}
