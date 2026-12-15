//! Exhaustive search over a bounded kit. A pair can use two equal parts.
use super::{E24, Ui, bench, choice, input, reading, row, unit, warn};

#[derive(Clone, Copy, PartialEq)]
struct Request {
    target: f64,
    kit: usize,
    mode: usize,
    min: f64,
    max: f64,
}
pub(super) struct Network {
    results: crate::tools::cache::Cache<Request, Vec<Pair>>,
    tolerance: f64,
    kit: usize,
    mode: usize,
    target: String,
    min: String,
    max: String,
}
impl Default for Network {
    fn default() -> Self {
        Self {
            results: Default::default(),
            tolerance: 1.,
            kit: 0,
            mode: 0,
            target: "12k5".into(),
            min: "1".into(),
            max: "10M".into(),
        }
    }
}
#[derive(Debug)]
struct Pair {
    a: f64,
    b: f64,
    parallel: bool,
    value: f64,
}
fn pairs(target: f64, kit: usize, mode: usize, min: f64, max: f64) -> Vec<Pair> {
    let values: Vec<_> = (-3..=9)
        .flat_map(|d| {
            E24.iter()
                .step_by(2 - kit)
                .map(move |&n| f64::from(n) * 10f64.powi(d - 1))
        })
        .filter(|x| *x >= min * (1. - 1e-12) && *x <= max * (1. + 1e-12))
        .collect();
    let mut results = vec![];
    for (i, &a) in values.iter().enumerate() {
        for &b in &values[i..] {
            if mode != 2 {
                results.push(Pair {
                    a,
                    b,
                    parallel: false,
                    value: a + b,
                });
            }
            if mode != 1 {
                results.push(Pair {
                    a,
                    b,
                    parallel: true,
                    value: a * b / (a + b),
                });
            }
        }
    }
    let by_error = |x: &Pair, y: &Pair| {
        (x.value - target)
            .abs()
            .total_cmp(&(y.value - target).abs())
            .then_with(|| (x.b / x.a).total_cmp(&(y.b / y.a)))
    };
    if results.len() > 12 {
        results.select_nth_unstable_by(12, by_error);
        results.truncate(12);
    }
    results.sort_by(by_error);
    results
}
impl Network {
    pub(super) fn show(&mut self, ui: &mut Ui) {
        bench(ui, |left, right, _| {
            left.strong("Target resistance");
            let t = input(left, "Target", &mut self.target, "Ω");
            choice(left, &mut self.mode, &["Either", "Series", "Parallel"]);
            left.separator();
            left.strong("Parts on hand");
            choice(left, &mut self.kit, &["E12", "E24"]);
            let lo = input(left, "Smallest", &mut self.min, "Ω");
            let hi = input(left, "Largest", &mut self.max, "Ω");
            super::adjust(left, "Tolerance", &mut self.tolerance, 0.0..=20., "%");
            left.weak(
                "Assumes two of each value, from 1 mΩ to 9.1 GΩ. Ranking uses nominal values.",
            );
            let (Some(t), Some(lo), Some(hi)) = (t, lo, hi) else {
                return warn(right, "Enter positive resistance values.");
            };
            let request = Request {
                target: t,
                kit: self.kit,
                mode: self.mode,
                min: lo,
                max: hi,
            };
            let Some(results) = self.results.get(right, true, request, |q, _| {
                Ok(pairs(q.target, q.kit, q.mode, q.min, q.max))
            }) else {
                return;
            };
            let Some(best) = results.first() else {
                return warn(
                    right,
                    "No standard values in this range. Check the kit limits.",
                );
            };
            reading(
                right,
                "Closest pair",
                format!(
                    "{} {} {} = {}",
                    unit(best.a, "Ω"),
                    if best.parallel { "∥" } else { "+" },
                    unit(best.b, "Ω"),
                    unit(best.value, "Ω")
                ),
            );
            row(
                right,
                "Difference",
                format!(
                    "{}  ({:+.5}%)",
                    unit(best.value - t, "Ω"),
                    (best.value / t - 1.) * 100.
                ),
            );
            let delta = best.value * self.tolerance * 0.01;
            row(
                right,
                "Worst-case range",
                format!(
                    "{}  –  {}",
                    unit(best.value - delta, "Ω"),
                    unit(best.value + delta, "Ω")
                ),
            );
            right.separator();
            let chart_width = (right.available_width() - 590.).clamp(0., 600.);
            let full = results
                .iter()
                .map(|p| (p.value - t).abs() + self.tolerance * 0.01 * p.value)
                .fold(f64::EPSILON, f64::max);
            egui::Grid::new("resistor_pairs")
                .spacing(egui::vec2(20., 6.))
                .striped(true)
                .show(right, |ui| {
                    for name in ["Connection", "R1", "R2", "Total", "Error"] {
                        ui.strong(name);
                    }
                    if chart_width > 100. {
                        ui.strong("Error and tolerance around target");
                    }
                    ui.end_row();
                    for pair in results {
                        ui.label(if pair.parallel { "Parallel" } else { "Series" });
                        for v in [pair.a, pair.b, pair.value] {
                            super::super::copy(ui, &unit(v, "Ω"));
                        }
                        ui.monospace(format!("{:+.5}%", (pair.value / t - 1.) * 100.));
                        if chart_width > 100. {
                            error_bar(
                                ui,
                                chart_width,
                                pair.value - t,
                                pair.value * self.tolerance * 0.01,
                                full,
                            );
                        }
                        ui.end_row();
                    }
                });
        });
    }
}
fn error_bar(ui: &mut Ui, width: f32, error: f64, delta: f64, extent: f64) {
    let (r, hover) = ui.allocate_exact_size(egui::vec2(width, 24.), egui::Sense::hover());
    let center = r.center();
    let x = |v: f64| center.x + (v / extent) as f32 * (width * 0.5 - 6.);
    let color = if error.abs() <= delta {
        ui.visuals().hyperlink_color
    } else {
        ui.visuals().warn_fg_color
    };
    let painter = ui.painter();
    painter.hline(
        x(error - delta)..=x(error + delta),
        center.y,
        egui::Stroke::new(7., color.gamma_multiply(0.48)),
    );
    painter.vline(
        center.x,
        r.y_range(),
        egui::Stroke::new(1., ui.visuals().weak_text_color()),
    );
    painter.circle_filled(egui::pos2(x(error), center.y), 4., color);
    hover.on_hover_text(format!(
        "{} to {} from target",
        unit(error - delta, "Ω"),
        unit(error + delta, "Ω")
    ));
}

#[test]
fn exact_pairs_respect_the_kit() {
    assert_eq!(pairs(50., 0, 2, 100., 200.)[0].value, 50.);
    assert_eq!(pairs(122., 0, 1, 10., 100.)[0].value, 122.);
    assert!(pairs(100., 1, 0, 101., 109.).is_empty());
}
