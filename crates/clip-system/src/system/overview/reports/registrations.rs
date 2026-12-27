//! Browse compact registrations in the kernel's two number spaces. Buttons
//! narrow the fact list to a single registration, retaining its source row.
use super::{Document, Focus, Ui, WorkbenchColors, visual};
use crate::system::{
    model::{Fact, Outcome, Registration, Value},
    strip::{draw_fields, line},
};
use egui::{Rect, Sense, vec2};

struct Entry<'a> {
    name: &'a str,
    major: Option<u32>,
    fact: &'a Fact,
}

struct Group<'a> {
    label: &'static str,
    entries: Vec<Entry<'a>>,
}

fn groups(doc: &Document) -> [Group<'_>; 2] {
    let labels = if doc.path.ends_with("devices") {
        ["Character devices", "Block devices"]
    } else {
        ["No block device", "Device-backed"]
    };
    let mut groups = labels.map(|label| Group {
        label,
        entries: Vec::new(),
    });
    for fact in doc
        .facts
        .iter()
        .filter(|f| !f.retained && f.outcome == Outcome::Observed)
    {
        if let Some(Value::Registration { kind, name }) = &fact.semantic {
            let index = usize::from(matches!(
                kind,
                Registration::Block(_) | Registration::Filesystem { nodev: false }
            ));
            groups[index].entries.push(Entry {
                name,
                major: kind.major(),
                fact,
            });
        }
    }
    groups
}

pub(super) fn strip(ui: &mut Ui, rect: Rect, doc: &Document, c: WorkbenchColors) -> bool {
    let groups = groups(doc);
    if groups.iter().all(|g| g.entries.is_empty()) {
        return false;
    }
    let cells = groups
        .each_ref()
        .map(|g| (g.label, g.entries.len().to_string(), c.text_primary));
    draw_fields(ui, rect, &cells, c);
    true
}

pub(super) fn inspector(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    let mut groups = groups(doc);
    let total: usize = groups.iter().map(|g| g.entries.len()).sum();
    if total == 0 {
        ui.label("No registration data available.");
        return;
    }
    let device = doc.path.ends_with("devices");
    let id = ui.make_persistent_id(("registration list", &doc.path, doc.generation));
    let (mut group, mut by_name) = ui
        .data(|d| d.get_temp::<(usize, bool)>(id))
        .unwrap_or_default();
    visual::panel(ui, c, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut group, 0, format!("All {total}"));
            for (i, g) in groups.iter().enumerate() {
                ui.selectable_value(
                    &mut group,
                    i + 1,
                    format!("{}  {}", g.label, g.entries.len()),
                );
            }
            if device {
                ui.checkbox(&mut by_name, "Sort by name");
            }
        });
        ui.weak(doc.report_guide().unwrap_or_default());
        super::navigation(ui, doc, focus);
    });
    ui.data_mut(|d| d.insert_temp(id, (group, by_name)));
    for (i, g) in groups
        .iter_mut()
        .enumerate()
        .filter(|(i, _)| group == 0 || group == i + 1)
    {
        if by_name || !device {
            g.entries.sort_by_key(|e| e.name);
        } else {
            g.entries.sort_by_key(|e| e.major);
        }
        ui.add_space(4.);
        ui.push_id(i, |ui| {
            visual::panel(ui, c, |ui| {
                ui.strong(g.label);
                let spacing = ui.spacing().item_spacing.x;
                let width = ui.available_width();
                let columns = (width / if device { 168. } else { 136. }).floor().max(1.) as usize;
                let cell = (width + spacing) / columns as f32 - spacing - 0.5;
                for row in g.entries.chunks(columns) {
                    ui.horizontal(|ui| {
                        for e in row {
                            e.show(ui, cell, c, focus);
                        }
                    });
                }
                if g.entries.is_empty() {
                    ui.weak("No entries shown for this group.");
                }
            })
        });
    }
}

impl Entry<'_> {
    fn show(&self, ui: &mut Ui, width: f32, c: WorkbenchColors, focus: &mut Focus) {
        let (rect, reply) = ui.allocate_exact_size(vec2(width, 25.), Sense::click());
        reply.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &self.fact.label)
        });
        if reply.hovered() || reply.has_focus() {
            ui.painter()
                .rect_stroke(rect, 3., (1.3, c.accent), egui::StrokeKind::Inside);
        }
        let mut content = rect.shrink2(vec2(5., 0.));
        if let Some(major) = self.major {
            let (badge, tail) = content.split_left_right_at_x(content.left() + 45.);
            ui.painter()
                .rect_filled(badge.shrink2(vec2(3., 2.)), 3., c.recessed);
            line(
                ui,
                badge.shrink2(vec2(8., 0.)),
                &major.to_string(),
                13.,
                c.accent,
            );
            content = tail;
        }
        line(ui, content, self.name, 14., c.text_primary);
        if reply
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(&self.fact.label)
            .clicked()
        {
            focus.query.clone_from(&self.fact.label);
        }
    }
}
