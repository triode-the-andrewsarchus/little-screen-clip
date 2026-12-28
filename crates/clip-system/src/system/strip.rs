//! Render one headline and one compatible visualization per row.
use super::{Document, buses, cpu, model::Fact, numa, storage, telemetry};
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{Color32, FontId, Rect, Ui, pos2, vec2};
use little_clip_core::palette::AppPalette;
use std::time::Duration;

pub fn paint(
    ui: &mut Ui,
    rect: Rect,
    doc: &Document,
    colors: WorkbenchColors,
    palette: &AppPalette,
) {
    if rect.width() < 16.0 || rect.height() < 20.0 {
        return;
    }
    let header = Rect::from_min_size(rect.min, vec2(rect.width(), 21.0));
    let body = Rect::from_min_max(pos2(rect.left(), header.bottom() + 3.0), rect.max);
    let header = status(ui, header, doc, colors);
    let lead = headline(doc);
    line(ui, header, &lead, 14.0, colors.text_primary);
    if body.height() < 30.0 || body.width() < 28.0 {
        return;
    }
    if let Some(data) = &doc.numa {
        numa::paint(ui, body, data, colors, palette, doc);
    } else if let Some(data) = &doc.storage
        && data.has_layout()
    {
        storage::paint(ui, body, data, palette);
    } else if let Some(data) = &doc.cpu {
        cpu::paint(ui, body, data, colors, palette, doc);
    } else if let Some(data) = &doc.telemetry
        && !data.series.is_empty()
    {
        telemetry::paint(ui, body, data, colors, palette, doc);
    } else if !super::overview::strip(ui, body, doc, colors) {
        match &doc.topology {
            Some(data) if data.addresses.is_some() || !data.nodes.is_empty() => {
                buses::paint(ui, body, data, colors);
            }
            _ => fields(ui, body, doc, colors),
        }
    }
}

fn status(ui: &mut Ui, mut header: Rect, doc: &Document, colors: WorkbenchColors) -> Rect {
    let age = Duration::from_millis(super::model::now_ms().saturating_sub(doc.observed_ms));
    let status = doc
        .observation_status(age, Duration::from_secs(10))
        .map(|status| format!("{status} · {}s", age.as_secs()))
        .or_else(|| doc.has_retained_values().then(|| "Last values".into()))
        .or_else(|| {
            let mut coverage = doc
                .topology
                .as_ref()
                .map(|t| &t.coverage)
                .into_iter()
                .chain(doc.storage.as_ref().map(|s| &s.coverage))
                .chain(doc.cpu.as_ref().map(|c| &c.coverage))
                .chain(doc.numa.as_ref().map(|n| &n.coverage))
                .chain(doc.telemetry.as_ref().map(|t| &t.coverage));
            coverage
                .find(|outcome| **outcome != super::model::Outcome::Observed)
                .map(|outcome| format!("Partial · {outcome}"))
        });
    if let Some(status) = status {
        let width = (status.chars().count() as f32 * 7.0 + 8.0).min(header.width());
        let tag = Rect::from_min_max(pos2(header.right() - width, header.top()), header.max);
        line(ui, tag, &status, 12.0, colors.warning);
        header.max.x = tag.left() - 4.0;
    }
    header
}

fn headline(doc: &Document) -> String {
    if doc.report_guide().is_some() {
        return doc.report_summary();
    }
    if let Some(topic) = doc.proc_topic() {
        return format!("{topic} · metadata only");
    }
    if let Some(fact) = doc.selected_fact() {
        return format!("{} · {}", fact.label, reading(fact));
    }
    if let Some(value) = super::overview::headline(doc) {
        return value;
    }
    if let Some(semantics) = doc.observed_raw("Interface semantics") {
        return semantics.to_owned();
    }
    if let Some(summary) = doc.visual_summary() {
        return summary;
    }
    if doc.observed_fact("Process identity").is_some() {
        return match doc.observed_raw("Parent PID") {
            Some(pid) => format!("{} · parent {pid}", doc.title),
            None => doc.title.clone(),
        };
    }
    if let Some(policy) = doc
        .facts
        .iter()
        .find(|f| f.outcome == super::model::Outcome::NotRequested && f.label.ends_with("policy"))
    {
        return format!("{} · {}", doc.path.display(), policy.display_value());
    }
    if let Some(fact) = doc
        .facts
        .iter()
        .find(|f| f.label.contains("terminal relationships"))
    {
        return format!("{} · {}", fact.label, reading(fact));
    }
    let path = doc.path.to_string_lossy();
    match doc.relations.len() {
        0 => path.into_owned(),
        1 => format!("{path} · 1 related object"),
        count => format!("{path} · {count} related objects"),
    }
}

fn reading(fact: &Fact) -> String {
    if fact.retained {
        format!("Last value ({}) · {}", fact.outcome, fact.display_value())
    } else if fact.value.is_none() {
        fact.outcome.to_string()
    } else if fact.incomplete() {
        format!("{} · {}", fact.outcome, fact.display_value())
    } else {
        fact.attribute_value().into_owned()
    }
}

fn attribute_context(fact: &Fact, color: Color32) -> Vec<(&'static str, String, Color32)> {
    let mut cells = Vec::with_capacity(4);
    if !fact.retained {
        if let Some(mut names) = fact.security_modules() {
            if let Some(first) = names.next() {
                cells.push(("First check", first.into(), color));
            }
            if let Some(last) = names.last() {
                cells.push(("Last check", last.into(), color));
            }
        } else if let Some(super::model::Value::Selection { available, .. }) = &fact.semantic {
            cells.push(("Available", available.join(" · "), color));
        } else if let Some(raw) = &fact.raw
            && fact.value.as_ref() != Some(raw)
        {
            cells.push(("Raw", raw.clone(), color));
        }
    }
    if let Some(parent) = fact.source.parent().and_then(|p| p.file_name()) {
        cells.push(("Object", parent.to_string_lossy().into_owned(), color));
    }
    cells
}

fn fields(ui: &mut Ui, rect: Rect, doc: &Document, colors: WorkbenchColors) {
    let focus = doc.selected_fact();
    let mut cells = focus
        .map(|fact| attribute_context(fact, colors.text_primary))
        .unwrap_or_default();
    for fact in doc.highlights() {
        if focus.is_some_and(|selected| std::ptr::eq(fact, selected))
            || fact.label == "Interface semantics"
            || fact.label == "Attribute policy"
            || fact.label.contains("terminal relationships")
        {
            continue;
        }
        let color = if fact.incomplete() {
            colors.warning
        } else {
            colors.text_primary
        };
        let (key, value) = match fact.label.as_str() {
            "Access" => continue,
            "Owner" => ("Owner · UID:GID", reading(fact)),
            "Permissions" => (
                "Mode · owner, group, other",
                fact.mode_bits().map_or_else(
                    || reading(fact),
                    |bits| format!("{}   {bits}", fact.display_value()),
                ),
            ),
            _ => (fact.label.as_str(), reading(fact)),
        };
        cells.push((key, value, color));
    }
    draw_fields(ui, rect, &cells, colors);
}

pub(super) fn draw_fields(
    ui: &mut Ui,
    rect: Rect,
    cells: &[(&str, String, Color32)],
    colors: WorkbenchColors,
) {
    let count = cells
        .len()
        .min(((rect.width() / 145.0) as usize).clamp(1, 4));
    if count == 0 {
        return;
    }
    let width = rect.width() / count as f32;
    for (i, (label, value, color)) in cells.iter().take(count).enumerate() {
        let x = rect.left() + width * i as f32;
        if i > 0 {
            ui.painter().vline(
                x - 7.0,
                rect.y_range().shrink(4.0),
                (1.0, colors.border_subtle),
            );
        }
        let cell = Rect::from_min_size(pos2(x, rect.top()), vec2(width - 14.0, rect.height()));
        let (key, data) = cell.split_top_bottom_at_fraction(0.43);
        line(ui, key, label, 11.5, colors.text_secondary);
        line(ui, data, value, 14.0, *color);
    }
}

/// Maps share a clipped surface, including when a partial observation has no cells.
pub(super) fn map_panel(
    ui: &mut Ui,
    rect: Rect,
    colors: WorkbenchColors,
    unavailable: Option<&str>,
) -> Option<egui::Painter> {
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    painter.rect_filled(rect, 3.0, colors.panel);
    if let Some(reason) = unavailable {
        line(
            ui,
            rect.shrink2(vec2(6.0, 0.0)),
            reason,
            12.0,
            colors.text_secondary,
        );
        return None;
    }
    Some(painter)
}

/// Elide inside the allocated cell. Never let multiline kernel text escape its row.
pub(super) fn line(ui: &mut Ui, rect: Rect, text: &str, size: f32, color: Color32) {
    if !rect.is_positive() {
        return;
    }
    let mut job = egui::text::LayoutJob::simple(
        text.chars()
            .take(512)
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect(),
        FontId::proportional(size),
        color,
        rect.width(),
    );
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    if galley.elided && !clip_ui::ui_ext::popup_open(ui.ctx()) {
        ui.interact(rect, ui.next_auto_id(), egui::Sense::hover())
            .on_hover_text(text.chars().take(1024).collect::<String>());
        ui.skip_ahead_auto_ids(1);
    }
    ui.painter()
        .with_clip_rect(rect.intersect(ui.clip_rect()))
        .galley(
            pos2(rect.left(), rect.center().y - galley.size().y * 0.5),
            galley,
            color,
        );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::model::{Outcome, Value};
    use little_clip_core::config::WorkbenchAppearance;

    #[test]
    fn selected_attribute_prioritizes_the_choice_and_preserves_failure_state() {
        let mut doc = crate::system::retained_provenance_fixture();
        doc.path = "/sys/power/mem_sleep".into();
        let mut choice = Fact::text(
            "Suspend mode",
            "deep · available s2idle / deep",
            doc.path.clone(),
        );
        choice.semantic = Some(Value::Selection {
            selected: Some("deep".into()),
            available: vec!["s2idle".into(), "deep".into()],
        });
        doc.facts.push(choice);
        assert_eq!(headline(&doc), "Suspend mode · deep");
        let context = attribute_context(&doc.facts[1], Color32::WHITE);
        assert_eq!(context[0].1, "s2idle · deep");
        assert_eq!(context[1].1, "power");
        doc.facts[1].outcome = Outcome::TimedOut;
        doc.facts[1].retained = true;
        assert!(headline(&doc).contains("Last value (Timed out)"));
        assert_eq!(attribute_context(&doc.facts[1], Color32::WHITE).len(), 1);
    }

    #[test]
    fn strips_bound_multiline_labels_and_clip_each_cell_at_narrow_widths() {
        let mut doc = crate::system::retained_provenance_fixture();
        doc.path = "/proc/42".into();
        doc.interface_directory = true;
        doc.facts = [
            ("Process identity", "PID 42\nsecond line"),
            ("Process state", "Unknown (X)\tmore detail"),
            ("Threads", "84"),
        ]
        .map(|(key, value)| Fact::text(key, value, doc.path.join("stat")))
        .to_vec();
        for theme in [WorkbenchAppearance::Dark, WorkbenchAppearance::Light] {
            let palette = AppPalette::for_appearance(theme);
            let colors = WorkbenchColors::from_palette(&palette);
            for width in [53.0, 175.0, 545.0] {
                let rect = Rect::from_min_size(pos2(32.0, 20.0), vec2(width, 68.0));
                let output = clip_ui::test_support::run_frame(
                    &egui::Context::default(),
                    Default::default(),
                    |ctx| {
                        ctx.root_ui(|ui| paint(ui, rect, &doc, colors, &palette));
                    },
                );
                let mut words = 0;
                for shape in output.shapes {
                    if let egui::Shape::Text(text) = shape.shape {
                        words += 1;
                        assert_eq!(text.galley.rows.len(), 1);
                        assert!(rect.contains_rect(shape.clip_rect));
                    }
                }
                assert!(words >= 3);
            }
        }
    }
}
