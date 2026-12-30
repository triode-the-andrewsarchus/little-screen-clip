//! Specialized calculators use their own input grammars and share workbench jobs.
mod electronics;
mod geometry;
mod herbie;
mod programmer;
mod uncertainty;

use super::cache::Cache;
use egui::{RichText, TextEdit, Ui};
pub(super) use programmer::parse as parse_integer;

pub(super) const TABS: &[&str] = &[
    "Electronics",
    "Uncertainty",
    "Programmer",
    "Herbie",
    "Geometry",
];

use super::standalone::Subtools;
pub(super) const GROUPS: &[Subtools] = &[
    Subtools {
        parent: "Electronics",
        labels: electronics::PAGES,
        page: |tools| &mut tools.extra.electronics.tab,
    },
    Subtools {
        parent: "Programmer",
        labels: programmer::PAGES,
        page: |tools| &mut tools.extra.programmer.tab,
    },
];

#[derive(Default)]
pub(super) struct State {
    electronics: electronics::Electronics,
    uncertainty: uncertainty::Uncertainty,
    programmer: programmer::Programmer,
    herbie: herbie::Herbie,
    pub(super) geometry: geometry::Geometry,
}

impl State {
    pub(super) fn show(&mut self, ui: &mut Ui, index: usize) {
        ui.push_id(("calc_extra", index), |ui| {
            let height = ui.available_height();
            if index == 4 {
                self.geometry.show(ui);
                return;
            }
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| match index {
                    0 => self.electronics.show(ui),
                    1 => self.uncertainty.show(ui, height),
                    2 => self.programmer.show(ui),
                    3 => self.herbie.show(ui),
                    _ => unreachable!("calculator tab index"),
                });
        });
    }
}

fn choice(ui: &mut Ui, current: &mut usize, labels: &[&str]) {
    ui.horizontal_wrapped(|ui| {
        for (i, label) in labels.iter().enumerate() {
            ui.selectable_value(current, i, *label);
        }
    });
}

fn card(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui)) {
    egui::Frame::group(ui.style())
        .inner_margin(10)
        .corner_radius(8)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.strong(title);
            ui.add_space(2.);
            body(ui);
        });
}

fn copy(ui: &mut Ui, value: &str) {
    if ui
        .link(
            RichText::new(value)
                .monospace()
                .color(ui.visuals().hyperlink_color),
        )
        .on_hover_text("Copy value")
        .clicked()
    {
        ui.ctx().copy_text(value.to_owned());
    }
}

fn field_label(ui: &mut Ui, label: &str) {
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width().min(154.), ui.spacing().interact_size.y),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(label);
        },
    );
}

fn row(ui: &mut Ui, label: &str, value: impl ToString) {
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = 22.;
        ui.horizontal_wrapped(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2((ui.available_width() * 0.42).clamp(125., 194.), 22.),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(label);
                },
            );
            copy(ui, &value.to_string());
        });
    });
}

fn field(ui: &mut Ui, label: &str, text: &mut String) {
    ui.horizontal(|ui| {
        field_label(ui, label);
        ui.add(
            TextEdit::singleline(text)
                .align(egui::Align2::LEFT_CENTER)
                .font(egui::TextStyle::Monospace)
                .desired_width(f32::INFINITY)
                .char_limit(256),
        );
    });
}

fn number(value: f64) -> String {
    if value == 0. {
        return "0".into();
    }
    if !(0.0001..1e8).contains(&value.abs()) {
        return format!("{value:.5e}");
    }
    let digits = (6. - value.abs().log10().floor()).max(0.) as usize;
    let s = format!("{value:.digits$}");
    if digits == 0 {
        s
    } else {
        s.trim_end_matches('0').trim_end_matches('.').into()
    }
}
