//! Shared visual vocabulary for the inspectors. All measurements come from the
//! supplied snapshot. A clicked relation is handed back to the Files host.
use super::{Document, Fact};
use crate::system::{Relation, strip::line};
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{Color32, Rect, Sense, Ui, pos2, vec2};
use std::path::Path;

/// Collects navigation requested by the current frame.
#[derive(Default)]
pub struct Focus {
    pub query: String,
    pub inspect: Option<Relation>,
}

impl Focus {
    /// Offers inspection only for a related object from this observation.
    pub fn link(&mut self, ui: &mut Ui, doc: &Document, path: &Path, caption: &str) {
        let Some(relation) = doc.relations.iter().find(|r| r.target == path && r.system) else {
            ui.label(caption);
            return;
        };
        let enabled = relation.identity.is_some() && relation.context.is_some();
        let response = ui
            .add_enabled(enabled, egui::Link::new(caption))
            .on_hover_text(path.to_string_lossy())
            .on_disabled_hover_text("Refresh to check whether this object is available.");
        if response.clicked() {
            self.inspect = Some(relation.clone());
        }
    }
}

/// Keeps the headline and its diagram together without adding nested frames.
pub fn panel(ui: &mut Ui, colors: WorkbenchColors, content: impl FnOnce(&mut Ui)) {
    egui::Frame::NONE
        .fill(colors.panel)
        .corner_radius(5.0)
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 6.0;
            content(ui);
        });
}

/// Lays out short, labeled readings. An empty query denotes a display-only cell.
pub fn metrics(
    ui: &mut Ui,
    colors: WorkbenchColors,
    focus: &mut Focus,
    values: &[(&str, &str, &str)],
) {
    let columns = ((ui.available_width() / 142.0) as usize).clamp(1, 5);
    for row in values.chunks(columns) {
        let (bounds, _) = ui.allocate_exact_size(vec2(ui.available_width(), 54.0), Sense::hover());
        let width = bounds.width() / row.len() as f32;
        for (i, &(name, reading, key)) in row.iter().enumerate() {
            let x = bounds.left() + width * i as f32;
            let rect = Rect::from_min_size(pos2(x, bounds.top()), vec2(width, bounds.height()));
            if i > 0 {
                ui.painter()
                    .vline(x, bounds.y_range().shrink(6.0), (1.0, colors.border));
            }
            let (label, value) = rect
                .shrink2(vec2(7.0, 2.0))
                .split_top_bottom_at_fraction(0.4);
            line(ui, label, name, 13.0, colors.text_secondary);
            line(ui, value, reading, 20.0, colors.text_primary);
            let id = ui.next_auto_id();
            ui.skip_ahead_auto_ids(1);
            if key.is_empty() {
                // Painted labels need an accessible name too. Keep them out of
                // the tab order and show the whole value if either line clips.
                let caption = format!("{name} · {reading}");
                let response = ui.interact(rect, id, Sense::hover());
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Label, ui.is_enabled(), &caption)
                });
                response.on_hover_text(caption);
                continue;
            }
            let action = ui
                .interact(rect, id, Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(format!("{name} · {reading}\nShow fields matching “{key}”"));
            action.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::Role::Button,
                    ui.is_enabled(),
                    format!("Inspect {name} · {reading}"),
                )
            });
            if action.has_focus() || action.hovered() {
                ui.painter()
                    .rect_stroke(rect, 3.0, (1.5, colors.accent), egui::StrokeKind::Inside);
            }
            if action.clicked() {
                focus.query = key.into();
            }
        }
    }
}

/// Mode and owner belong to the selected access path, even on an alias.
pub(super) fn access_readings(doc: &Document) -> Vec<(&'static str, &str, &'static str)> {
    [("Permissions", "Permissions"), ("Owner · UID:GID", "Owner")]
        .into_iter()
        .filter_map(|(label, key)| Some((label, doc.interface_fact(key)?.display_value(), key)))
        .collect()
}

/// The console panel already explains explicit capture and its access limitations.
pub(super) fn access(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    let mut readings = access_readings(doc);
    let mode = doc.interface_fact("Permissions").and_then(Fact::mode_bits);
    if let Some(mode) = &mode {
        readings.push(("Owner · group · other", mode, "Permissions"));
    }
    metrics(ui, c, focus, &readings);
    if doc.observed_fact("Console screen access").is_none()
        && let Some(note) = doc.interface_fact("Access")
    {
        ui.colored_label(c.text_secondary, note.display_value());
    }
}

/// Shows one common group of comparable fields at the same scale.
pub fn measures(ui: &mut Ui, colors: WorkbenchColors, data: &[(&str, f64, &str)], maximum: f64) {
    for &(name, amount, label) in data {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 21.0), Sense::hover());
        let caption = (rect.width() * 0.36).min(172.0);
        let end = (rect.width() * 0.30).min(124.0);
        let (left, rest) = rect.split_left_right_at_x(rect.left() + caption);
        let (middle, right) = rest.split_left_right_at_x(rect.right() - end);
        line(ui, left, name, 14.0, colors.text_primary);
        if maximum > 0.0 && middle.width() > 22.0 {
            super::proportion(
                ui.painter(),
                middle.shrink2(vec2(9.0, 6.0)),
                amount / maximum,
                colors,
            );
        }
        line(ui, right, label, 14.0, colors.text_primary);
    }
}

/// Shows the components of a single measured whole with a text legend.
pub fn distribution(ui: &mut Ui, parts: &[(&str, f64, &str, Color32)]) {
    let sum: f64 = parts.iter().map(|p| p.1).sum();
    if sum > 0.0 && sum.is_finite() {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 14.0), Sense::hover());
        let mut x = rect.left();
        for &(_, amount, _, color) in parts {
            let end = x + (amount / sum) as f32 * rect.width();
            if end > x {
                let part = Rect::from_x_y_ranges(x..=end, rect.y_range());
                ui.painter().rect_filled(part, 1.0, color);
            }
            x = end;
        }
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 15.0;
        for &(name, _, value, color) in parts {
            // Allocate each legend entry as a single widget so a line break
            // can never separate a swatch from its measurement.
            let mut job = egui::text::LayoutJob::default();
            let style = egui::TextFormat::simple(
                egui::TextStyle::Body.resolve(ui.style()),
                ui.visuals().text_color(),
            );
            job.append(&format!("{name}  {value}"), 15.0, style);
            let entry = ui.add(egui::Label::new(job).extend());
            let key =
                Rect::from_center_size(entry.rect.left_center() + vec2(5.0, 0.0), vec2(9.0, 9.0));
            ui.painter().rect_filled(key, 2.0, color);
        }
    });
}

impl Document {
    pub(super) fn interface_fact(&self, key: &str) -> Option<&Fact> {
        self.observed_fact(key)
            .filter(|f| f.interface && f.source == self.path)
    }

    pub(super) fn reading(&self, key: &str) -> Option<&str> {
        self.observed_fact(key).map(Fact::display_value)
    }
}
