//! Internal units stay metric even while editing in inches and cubic feet.
use super::view;
use egui::{DragValue, Ui};
use std::ops::RangeInclusive;

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Units {
    #[default]
    Metric,
    Imperial,
}

impl Units {
    pub fn factor(self, unit: &str) -> (f64, &str) {
        match (self, unit) {
            (Self::Imperial, "mm") => (25.4, "in"),
            (Self::Imperial, "L") => (28.316846592, "ft³"),
            (Self::Imperial, "cm²") => (6.4516, "in²"),
            _ => (1., unit),
        }
    }
    pub fn length(self, v: f64) -> String {
        let (k, label) = self.factor("mm");
        let digits = if self == Self::Metric { 1 } else { 3 };
        format!("{:.*} {label}", digits, v / k)
    }
    pub fn volume(self, v: f64) -> String {
        let (k, label) = self.factor("L");
        let digits = if self == Self::Metric { 2 } else { 3 };
        format!("{:.*} {label}", digits, v / k)
    }
    pub fn dimensions(self, values: &[f64]) -> String {
        let (k, label) = self.factor("mm");
        let digits = if self == Self::Metric { 1 } else { 3 };
        let parts: Vec<_> = values
            .iter()
            .map(|v| {
                let text = format!("{:.*}", digits, v / k);
                text.trim_end_matches('0').trim_end_matches('.').to_string()
            })
            .collect();
        format!("{} {label}", parts.join(" × "))
    }
    pub fn edit(
        self,
        ui: &mut Ui,
        name: &str,
        n: &mut f64,
        range: RangeInclusive<f64>,
        step: f64,
        unit: &str,
    ) {
        let (factor, unit) = self.factor(unit);
        let mut display = *n / factor;
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 125.).clamp(108., 220.);
            let label = view::aligned(ui, w, ui.spacing().interact_size.y, egui::Label::new(name));
            let suffix = if unit.is_empty() {
                String::new()
            } else {
                format!(" {unit}")
            };
            let response = ui
                .add(
                    DragValue::new(&mut display)
                        .min_size(view::number_size(ui, "8888.88 mm"))
                        .speed(step / factor)
                        .range(*range.start() / factor..=*range.end() / factor)
                        .max_decimals(if factor == 1. { 3 } else { 5 })
                        .suffix(suffix),
                )
                .labelled_by(label.id);
            if response.changed() && display.is_finite() {
                *n = (display * factor).clamp(*range.start(), *range.end());
            }
        });
    }
}
