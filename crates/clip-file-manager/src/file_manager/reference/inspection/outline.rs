//! Collections with a live preview keep navigation in a separate scrolling pane.
use super::*;
use clip_file_formats::inspection::{Row, arrays::Arrays};

impl Inspector {
    pub(super) fn collection(
        &mut self,
        ui: &mut Ui,
        ready: &Ready,
        doc: &Report,
        c: WorkbenchColors,
    ) -> bool {
        if let Some(stack) = &doc.layers {
            self.layer_view(ui, ready, doc, stack, c);
        } else if let Visual::Arrays(arrays) = &doc.visual {
            self.datasets(ui, doc, arrays, c);
        } else if let Visual::Artwork(art) = &doc.visual
            && art.saved_model
            && !doc.rows.is_empty()
        {
            self.sidebar(ui, doc, "Properties", c);
            egui::Frame::new().inner_margin(8.).show(ui, |ui| {
                self.record_title(ui, doc);
                ui.weak(&doc.summary);
                if let Some(i) =
                    self.artwork
                        .show(ui, doc, art, ui.available_height(), c, self.selected)
                {
                    self.select(i);
                }
            });
        } else {
            return false;
        }
        true
    }

    pub(super) fn datasets(
        &mut self,
        ui: &mut Ui,
        doc: &Report,
        data: &Arrays,
        c: WorkbenchColors,
    ) {
        if doc.rows.is_empty() {
            ui.label(&doc.summary);
            return;
        }
        if !self.sidebar(ui, doc, "Datasets", c) {
            return;
        }
        egui::Frame::new()
            .inner_margin(egui::Margin {
                left: 12,
                right: 4,
                top: 6,
                bottom: 4,
            })
            .show(ui, |ui| {
                self.record_title(ui, doc);
                if let Some(index) = self.arrays.show(ui, data, c, self.selected) {
                    self.select(index);
                }
            });
    }

    pub(super) fn sidebar(
        &mut self,
        ui: &mut Ui,
        doc: &Report,
        title: &'static str,
        c: WorkbenchColors,
    ) -> bool {
        let width = ui.available_width();
        let mut render = |ui: &mut Ui| {
            ui.horizontal(|ui| {
                ui.strong(title);
                ui.weak(doc.rows.len().to_string());
                if doc.limited {
                    ui.colored_label(c.warning, "Partial");
                }
            });
            let count = self.filter(ui, doc, "Filter list");
            ui.horizontal_wrapped(|ui| {
                self.navigation(ui, count);
                ui.weak(format!("/ {count}"));
            });
            ui.separator();
            if count == 0 {
                ui.weak("No matches");
            } else {
                ui.spacing_mut().item_spacing.y = 2.;
                self.record_list(ui, doc, Some(c));
            }
        };
        if width < 440. {
            ui.menu_button(title, |ui| {
                ui.set_width((width - 32.).clamp(128., 280.));
                ui.set_max_height(320.);
                render(ui);
            });
        } else {
            egui::Panel::left(ui.make_persistent_id(("records", title)))
                .default_size((width * 0.27).clamp(185., 340.))
                .size_range(156. ..=width * 0.5)
                .resizable(true)
                .show(ui, render);
        }
        self.query.is_empty() || !self.matches.is_empty()
    }

    pub(super) fn record_title(&self, ui: &mut Ui, doc: &Report) {
        let Some(row) = doc.rows.get(self.selected) else {
            return;
        };
        ui.horizontal(|ui| {
            if !row.detail.is_empty() {
                ui.menu_button("Details", |ui| {
                    ui.set_max_width(480.);
                    if ui.button("Copy details").clicked() {
                        ui.ctx().copy_text(row.detail.clone());
                    }
                    egui::ScrollArea::vertical()
                        .max_height(300.)
                        .show(ui, |ui| {
                            ui.label(&row.detail);
                        });
                });
            }
            ui.add(egui::Label::new(egui::RichText::new(&row.name).strong()).truncate());
            ui.add(egui::Label::new(egui::RichText::new(&row.value).weak()).truncate());
        });
    }
}

pub(super) fn row(
    ui: &mut Ui,
    height: f32,
    i: usize,
    record: &Row,
    active: bool,
    c: WorkbenchColors,
) -> egui::Response {
    let (r, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::accesskit::Role::ListBoxOption,
            ui.is_enabled(),
            active,
            &record.name,
        )
    });
    let painter = ui.painter_at(r);
    if active || response.hovered() || response.has_focus() {
        painter.rect_filled(
            r,
            4.,
            if active {
                c.accent.gamma_multiply(0.18)
            } else {
                c.hover
            },
        );
    }
    if active {
        painter.rect_filled(
            Rect::from_min_size(r.min, vec2(3., r.height())),
            1.,
            c.accent,
        );
    }
    let margin = (r.width() * 0.25).min(44.);
    painter.text(
        pos2(r.left() + margin - 6., r.center().y),
        Align2::RIGHT_CENTER,
        i + 1,
        FontId::monospace(12.),
        c.text_secondary,
    );
    let mut text = r;
    text.min.x += margin;
    let labels = ui.painter_at(text);
    labels.text(
        text.left_top() + vec2(1., 4.),
        Align2::LEFT_TOP,
        &record.name,
        FontId::proportional(14.),
        c.text_primary,
    );
    labels.text(
        text.left_bottom() + vec2(1., -4.),
        Align2::LEFT_BOTTOM,
        &record.value,
        FontId::monospace(11.),
        c.text_secondary,
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_ui(|ui| {
            ui.strong(&record.name);
            ui.label(&record.value);
        })
}
