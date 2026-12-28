use super::{Document, Focus, Ui, WorkbenchColors, format_size, visual};
use crate::system::{
    model::{Fact, LoadedModule},
    proc_reports::modules::rows,
    strip::draw_fields,
};
use egui::{Rect, TextWrapMode, vec2};
use std::{cmp::Reverse, path::Path};

#[derive(Default, Clone, Copy, PartialEq)]
enum Order {
    #[default]
    Size,
    References,
    Name,
}

pub(super) fn strip(ui: &mut Ui, rect: Rect, doc: &Document, c: WorkbenchColors) -> bool {
    let Some(n) = doc.reading("Module rows") else {
        return false;
    };
    let mut cells = vec![("Modules shown", n.into(), c.text_primary)];
    if let Some(size) = doc.reading("Reported module bytes") {
        cells.push(("Reported size", size.into(), c.text_primary));
    }
    if let Some((_, row)) = rows(doc).max_by_key(|(_, m)| m.bytes) {
        cells.push((
            "Largest module",
            format!("{} · {}", row.name, format_size(row.bytes)),
            c.accent,
        ));
    }
    draw_fields(ui, rect, &cells, c);
    true
}

pub(super) fn inspector(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    let mut modules: Vec<_> = rows(doc).collect();
    let Some((largest, top)) = modules.iter().copied().max_by_key(|(_, m)| m.bytes) else {
        ui.label(if doc.reading("Module rows") == Some("0") {
            "No loaded modules reported."
        } else {
            "Module details unavailable."
        });
        super::navigation(ui, doc, focus);
        return;
    };
    let id = ui.make_persistent_id(("modules", &doc.path, doc.generation));
    let (mut order, mut open) = ui
        .data(|d| d.get_temp::<(Order, String)>(id))
        .unwrap_or_default();
    visual::panel(ui, c, |ui| {
        visual::metrics(
            ui,
            c,
            focus,
            &[
                ("Modules shown", &modules.len().to_string(), "Module rows"),
                (
                    "Reported size",
                    doc.reading("Reported module bytes").unwrap_or("—"),
                    "Reported module bytes",
                ),
                (
                    "Largest module",
                    &format!("{} · {}", top.name, format_size(top.bytes)),
                    &largest.label,
                ),
            ],
        );
        ui.weak(doc.report_guide().unwrap_or_default());
        super::navigation(ui, doc, focus);
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.strong("Order");
            ui.selectable_value(&mut order, Order::Size, "Largest");
            ui.selectable_value(&mut order, Order::References, "Most references");
            ui.selectable_value(&mut order, Order::Name, "Name");
        });
        match order {
            Order::Name => modules.sort_by_key(|(_, m)| &m.name),
            Order::Size => modules.sort_by_key(|(_, m)| Reverse(m.bytes)),
            Order::References => modules.sort_by_key(|(_, m)| Reverse(m.refs)),
        }
        let wide = ui.available_width() > 640.;
        for (fact, m) in modules {
            ui.push_id(&m.name, |ui| {
                if m.row(ui, doc, focus, c, top.bytes, wide) {
                    if open == m.name {
                        open.clear()
                    } else {
                        open.clone_from(&m.name)
                    }
                }
                if open == m.name {
                    m.users(ui, doc, focus, fact);
                }
            });
        }
    });
    ui.data_mut(|d| d.insert_temp(id, (order, open)));
}

impl LoadedModule {
    fn row(
        &self,
        ui: &mut Ui,
        doc: &Document,
        focus: &mut Focus,
        c: WorkbenchColors,
        peak: u64,
        wide: bool,
    ) -> bool {
        let w = ui.available_width();
        let title = (w - 90.).clamp(90., 198.);
        let chart = if wide { w - title - 246. } else { w };
        let mut clicked = false;
        ui.horizontal_wrapped(|ui| {
            ui.allocate_ui(vec2(title, 23.), |ui| {
                ui.set_width(title);
                ui.style_mut().wrap_mode = Some(TextWrapMode::Truncate);
                focus.link(ui, doc, &self.sysfs(), &self.name);
            });
            if !wide {
                clicked = ui.small_button("Details").clicked();
            }
            super::bar(ui, c, chart, "Size", Some(self.bytes), peak, format_size);
            ui.allocate_ui(vec2(135., 22.), |ui| {
                ui.set_width(135.);
                let refs = if self.refs == Some(1) { "ref" } else { "refs" };
                let status = format!("{} · {} {refs}", self.state, self.references());
                ui.add(egui::Label::new(&status).truncate())
                    .on_hover_text(status);
            });
            if wide {
                let caption = if self.users.is_empty() {
                    "Details".into()
                } else {
                    format!("Users · {}", self.users.len())
                };
                clicked = ui.small_button(caption).clicked();
            }
        });
        if !wide {
            ui.separator();
        }
        clicked
    }

    fn users(&self, ui: &mut Ui, doc: &Document, focus: &mut Focus, fact: &Fact) {
        ui.horizontal_wrapped(|ui| {
            ui.strong(&self.name);
            if self.permanent {
                ui.label("Permanent");
            }
            if ui.link("Show fields").clicked() {
                focus.query.clone_from(&fact.label);
            }
        });
        if self.users.is_empty() {
            ui.weak("No other modules named as users.");
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.weak("Used by");
                for name in &self.users {
                    focus.link(ui, doc, &Path::new("/sys/module").join(name), name);
                }
            });
        }
        ui.separator();
    }
}
