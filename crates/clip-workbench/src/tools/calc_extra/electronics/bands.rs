use super::{Ui, row, unit};
use egui::{Color32, Rect, Stroke, StrokeKind, pos2, vec2};
const NAMES: [&str; 12] = [
    "Black", "Brown", "Red", "Orange", "Yellow", "Green", "Blue", "Violet", "Gray", "White",
    "Gold", "Silver",
];
const RGB: [[u8; 3]; 12] = [
    [23, 23, 25],
    [117, 58, 31],
    [225, 42, 47],
    [243, 126, 29],
    [248, 219, 56],
    [32, 150, 74],
    [34, 90, 201],
    [157, 68, 196],
    [116, 120, 127],
    [246, 246, 244],
    [202, 159, 45],
    [191, 194, 199],
];
const TOL: [f64; 12] = [0., 1., 2., 0., 0., 0.5, 0.25, 0.1, 0.05, 0., 5., 10.];
fn tint(index: usize) -> Color32 {
    let [r, g, b] = RGB[index];
    Color32::from_rgb(r, g, b)
}
pub(super) struct Bands {
    values: [usize; 5],
    active: usize,
    five: bool,
}
impl Default for Bands {
    fn default() -> Self {
        Self {
            values: [4, 7, 0, 2, 10],
            active: 0,
            five: false,
        }
    }
}
impl Bands {
    fn value(&self) -> f64 {
        let [a, b, c, m, _] = self.values;
        let n = if self.five {
            100 * a + 10 * b + c
        } else {
            10 * a + b
        };
        n as f64
            * 10f64.powi(match m {
                10 => -1,
                11 => -2,
                _ => m as i32,
            })
    }
    fn diagram(&mut self, ui: &mut Ui) {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 76.), egui::Sense::hover());
        let body = r.shrink2(vec2(r.width() * 0.12, 10.));
        ui.painter()
            .hline(r.x_range(), r.center().y, Stroke::new(5., Color32::GRAY));
        ui.painter()
            .rect_filled(body, 18., Color32::from_rgb(218, 186, 141));
        let centers = if self.five {
            [0.12, 0.28, 0.44, 0.60, 0.86]
        } else {
            [0.14, 0.34, 0., 0.54, 0.84]
        };
        for (i, c) in centers.into_iter().enumerate() {
            if c == 0. {
                continue;
            }
            let band = Rect::from_center_size(
                pos2(body.left() + body.width() * c, body.center().y),
                vec2(body.width() * 0.075, body.height()),
            );
            ui.painter().rect_filled(band, 1., tint(self.values[i]));
            let response = ui
                .interact(
                    band.expand(4.),
                    ui.scope_id().with(("band", i)),
                    egui::Sense::click(),
                )
                .on_hover_text(NAMES[self.values[i]]);
            if response.clicked() {
                self.active = i;
            }
            if response.hovered() || self.active == i {
                ui.painter().rect_stroke(
                    band.expand(3.),
                    3.,
                    Stroke::new(2., ui.visuals().selection.bg_fill),
                    StrokeKind::Outside,
                );
            }
        }
    }
    pub(super) fn show(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.five, false, "4 bands");
            ui.selectable_value(&mut self.five, true, "5 bands");
        });
        if !self.five && self.active == 2 {
            self.active = 1;
        }
        self.diagram(ui);
        ui.horizontal_wrapped(|ui| {
            for (i, label) in ["First", "Second", "Third", "Multiplier", "Tolerance"]
                .iter()
                .enumerate()
            {
                if i != 2 || self.five {
                    ui.selectable_value(&mut self.active, i, *label);
                }
            }
        });
        let active = self.active;
        ui.label(format!("Selected band  ·  {}", NAMES[self.values[active]]));
        ui.horizontal_wrapped(|ui| {
            for (i, name) in NAMES.iter().enumerate() {
                let label = match active {
                    0 if i == 0 => continue,
                    0..=2 if i >= 10 => continue,
                    3 => format!(
                        "×{}",
                        unit(
                            10f64.powi(match i {
                                10 => -1,
                                11 => -2,
                                _ => i as i32,
                            }),
                            ""
                        )
                        .trim()
                    ),
                    4 if TOL[i] == 0. => continue,
                    4 => format!("±{}%", TOL[i]),
                    _ => i.to_string(),
                };
                let text = if matches!(i, 0 | 1 | 2 | 5 | 6 | 7 | 8) {
                    Color32::WHITE
                } else {
                    Color32::BLACK
                };
                let button = egui::Button::new(egui::RichText::new(label).color(text).strong())
                    .fill(tint(i))
                    .min_size(vec2(34., 32.));
                if ui.add(button).on_hover_text(*name).clicked() {
                    self.values[active] = i;
                }
            }
        });
        ui.separator();
        let r = self.value();
        let tolerance = TOL[self.values[4]];
        ui.heading(format!("{}   ±{tolerance}%", unit(r, "Ω")));
        row(ui, "Minimum", unit(r * (1. - tolerance / 100.), "Ω"));
        row(ui, "Maximum", unit(r * (1. + tolerance / 100.), "Ω"));
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn four_and_five_bands() {
        let mut b = Bands::default();
        assert_eq!(b.value(), 4700.);
        b.five = true;
        b.values = [1, 0, 5, 10, 2];
        assert_eq!(b.value(), 10.5);
    }
}
