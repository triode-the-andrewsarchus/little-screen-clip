//! Browse nominal values in a decade and see their application to a target.
use super::{E24, E96, Ui, choice, input, number, unit, view, warn};
use egui::{Align2, FontId, Rect, Sense, vec2};

pub(super) struct Reference {
    series: usize,
    target: String,
}
impl Default for Reference {
    fn default() -> Self {
        Self {
            series: 2,
            target: "4k7".into(),
        }
    }
}
fn series(index: usize) -> Vec<f64> {
    if index == 3 {
        E96.iter().map(|n| f64::from(*n) / 100.).collect()
    } else {
        E24.iter()
            .step_by([4, 2, 1][index])
            .map(|n| f64::from(*n) / 10.)
            .collect()
    }
}
fn nearest(values: &[f64], target: f64) -> (usize, f64) {
    values
        .iter()
        .copied()
        .chain([10.])
        .enumerate()
        .min_by(|(_, a), (_, b)| (a - target).abs().total_cmp(&(b - target).abs()))
        .unwrap()
}
const LETTERS: [(&str, &str); 9] = [
    ("Z", "×0.001"),
    ("Y/R", "×0.01"),
    ("X/S", "×0.1"),
    ("A", "×1"),
    ("B/H", "×10"),
    ("C", "×100"),
    ("D", "×1k"),
    ("E", "×10k"),
    ("F", "×100k"),
];

fn marking(index: usize, best: f64) -> Option<String> {
    let digits = E96[index % E96.len()];
    let power = (best / f64::from(digits)).log10().round() as i32;
    let letter = LETTERS
        .get(usize::try_from(power + 3).ok()?)?
        .0
        .chars()
        .next()?;
    Some(format!("{:02}{letter}", index % E96.len() + 1))
}
impl Reference {
    pub(super) fn show(&mut self, ui: &mut Ui) {
        let columns = if ui.available_width() < 930. { 1 } else { 2 };
        ui.columns(columns, |cols| {
            let left = &mut cols[0];
            left.horizontal_wrapped(|ui| {
                ui.strong("Preferred values");
                choice(ui, &mut self.series, &["E6", "E12", "E24", "E96"]);
            });
            let target = input(left, "Target", &mut self.target, "Ω");
            if let Some(t) = target {
                let values = series(self.series);
                let decade = 10f64.powf(t.log10().floor());
                let (index, factor) = nearest(&values, t / decade);
                let best = factor * decade;
                left.horizontal_wrapped(|ui| {
                    ui.label("Nearest");
                    super::super::copy(ui, &unit(best, "Ω"));
                    ui.strong(format!("{:+.2}%", (best / t - 1.) * 100.));
                    if self.series == 3
                        && let Some(code) = marking(index, best)
                    {
                        ui.weak("EIA-96");
                        super::super::copy(ui, &code);
                    }
                });
                left.add_space(4.);
                if let Some(v) = self.table(left, &values, index, decade) {
                    self.target = number(decade * v);
                }
                let scale = if self.series == 3 { 100. } else { 10. };
                let tip = if self.series == 3 {
                    "Index · base"
                } else {
                    "Base"
                };
                left.weak(format!(
                    "{tip}  ×  {}. Click a value to set the target.",
                    unit(decade / scale, "Ω")
                ));
                if index == values.len() {
                    left.weak("The nearest part starts the next decade.");
                }
            } else {
                warn(left, "Enter a positive resistance, for example 47k or 4R7.");
            }
            references(&mut cols[columns - 1]);
        });
    }
    fn table(&self, ui: &mut Ui, values: &[f64], index: usize, decade: f64) -> Option<f64> {
        let count = if self.series == 3 {
            (ui.available_width() / 72.).floor().clamp(1., 8.) as usize
        } else {
            6
        };
        let width = ui.available_width() / count as f32;
        let rows = values.len().div_ceil(count);
        let h = ((ui.clip_rect().height() - 206.) / rows as f32).clamp(27., 74.);
        let (rect, _) =
            ui.allocate_exact_size(vec2(width * count as f32, h * rows as f32), Sense::hover());
        let mut clicked = None;
        for (i, v) in values.iter().enumerate() {
            let pos = rect.min + vec2((i % count) as f32 * width, (i / count) as f32 * h);
            let cell = Rect::from_min_size(pos, vec2(width, h)).shrink(1.5);
            let response = ui
                .interact(cell, ui.scope_id().with(("nominal", i)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(unit(decade * v, "Ω"));
            let selected = i == index;
            let fill = if selected {
                ui.visuals().selection.bg_fill
            } else if response.hovered() {
                ui.visuals().widgets.hovered.bg_fill
            } else {
                view::plot_bg(ui)
            };
            let ink = if selected {
                ui.visuals().selection.stroke.color
            } else {
                ui.visuals().text_color()
            };
            let p = ui.painter();
            p.rect_filled(cell, 4., fill);
            let mut center = cell.center();
            if self.series == 3 {
                p.text(
                    cell.left_center() + vec2(4., 0.),
                    Align2::LEFT_CENTER,
                    format!("{:02}", i + 1),
                    FontId::monospace(13.),
                    if selected {
                        ink
                    } else {
                        ui.visuals().weak_text_color()
                    },
                );
                center.x += 11.;
            }
            p.text(
                center,
                Align2::CENTER_CENTER,
                if self.series == 3 {
                    E96[i].to_string()
                } else {
                    format!("{:.0}", v * 10.)
                },
                FontId::monospace(if self.series == 3 { 16. } else { 19. }),
                ink,
            );
            if response.clicked() {
                clicked = Some(*v);
            }
        }
        clicked
    }
}

fn codes(ui: &mut Ui, entries: &[(&str, &str)], columns: usize) {
    let width = ui.available_width() / columns as f32;
    let h = if super::room(ui) > 510. { 38. } else { 30. };
    for group in entries.chunks(columns) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
        for (i, (key, value)) in group.iter().enumerate() {
            let cell = Rect::from_min_size(rect.min + vec2(i as f32 * width, 0.), vec2(width, h))
                .shrink(1.);
            let p = ui.painter();
            p.rect_filled(cell, 3., view::plot_bg(ui));
            p.text(
                cell.left_center() + vec2(10., 0.),
                Align2::LEFT_CENTER,
                key,
                FontId::monospace(16.),
                ui.visuals().hyperlink_color,
            );
            p.text(
                cell.right_center() - vec2(10., 0.),
                Align2::RIGHT_CENTER,
                value,
                FontId::monospace(16.),
                ui.visuals().text_color(),
            );
        }
    }
}
fn references(ui: &mut Ui) {
    ui.strong("Passive part markings");
    ui.label("The last digit gives the power of ten. Use two preceding digits as the base, or three for a four-digit resistor.");
    ui.monospace("472  →  47 × 10²  →  4.7 kΩ · 4.7 nF · 4.7 mH");
    ui.separator();
    ui.strong("EIA-96  ·  index 01–96 and multiplier letter");
    codes(ui, &LETTERS, 3);
    ui.add_space(4.);
    ui.strong("Tolerance suffixes");
    codes(ui, &super::TOLERANCES, 5);
    ui.separator();
    ui.strong("Two ideal components  ·  uncoupled inductors");
    egui::Grid::new("combined_components")
        .num_columns(3)
        .min_col_width((ui.available_width() - 44.) / 3.)
        .spacing(vec2(20., 5.))
        .show(ui, |ui| {
            for [label, a, b] in [
                ["Component", "Series", "Parallel"],
                ["R or L", "a + b", "ab / (a + b)"],
                ["C", "ab / (a + b)", "a + b"],
            ] {
                ui.label(label);
                if label == "Component" {
                    ui.strong(a);
                    ui.strong(b);
                } else {
                    ui.monospace(a);
                    ui.monospace(b);
                }
                ui.end_row();
            }
        });
}
#[test]
fn eia96_markings_round_trip() {
    for (i, base) in E96.iter().enumerate() {
        for power in -3..=5 {
            let value = f64::from(*base) * 10f64.powi(power);
            let code = marking(i, value).unwrap();
            assert!((super::eia96(&code).unwrap() - value).abs() < value * 1e-12);
        }
    }
    assert_eq!(marking(96, 10000.).as_deref(), Some("01C"));
    assert!(marking(0, 1e15).is_none());
}
#[test]
fn matching_includes_the_next_decade() {
    let values = series(3);
    assert_eq!(nearest(&values, 9.99), (96, 10.));
    assert_eq!(nearest(&values, 1.021), (1, 1.02));
    assert_eq!(series(0), vec![1., 1.5, 2.2, 3.3, 4.7, 6.8]);
}
