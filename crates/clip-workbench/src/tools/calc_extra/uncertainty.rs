//! Independent normally distributed estimates with deterministic Monte Carlo sampling.
use super::super::calculator::expression::{Expr, parse};
use super::{Cache, Ui, card, choice, number, row};
use egui::{Color32, Pos2, Rect, Stroke, TextEdit};
use rand::{Rng, SeedableRng, rngs::StdRng};
use regex::Regex;
use std::sync::{
    LazyLock,
    atomic::{AtomicBool, Ordering},
};

const EXAMPLES: [(&str, &str); 3] = [
    ("Travel time", "(120~150 / 55~65) * 60 + 10~20"),
    ("Savings", "50000~80000 * 0.10~0.20 * 5~10 - 20000~50000"),
    ("Height", "100 * tan(70~80)"),
];
const COVERAGES: [f64; 4] = [0.5, 0.8, 0.95, 0.99];
#[derive(Clone, PartialEq)]
struct Query {
    expression: String,
    radians: bool,
    seed: u64,
}
pub(super) struct Uncertainty {
    query: Query,
    coverage: usize,
    data: Cache<Query, Distribution>,
    threshold: Option<f64>,
}
impl Default for Uncertainty {
    fn default() -> Self {
        Self {
            query: Query {
                expression: EXAMPLES[0].1.into(),
                radians: false,
                seed: 42,
            },
            coverage: 2,
            data: Cache::default(),
            threshold: None,
        }
    }
}
fn expand(s: &str) -> String {
    static RANGE: LazyLock<Regex> = LazyLock::new(|| {
        let n = r"(?:[0-9]+\.?[0-9]*|\.[0-9]+)(?:[eE][+-]?[0-9]+)?";
        Regex::new(&format!(r"({n})\s*~\s*([+-]?{n})")).unwrap()
    });

    let s = s
        .replace('×', "*")
        .replace('÷', "/")
        .replace('−', "-")
        .replace('π', "pi");
    let s = s
        .char_indices()
        .map(|(i, c)| {
            if c == 'x' && !s[..i].ends_with(|a: char| a.is_ascii_alphabetic()) {
                '*'
            } else {
                c
            }
        })
        .collect::<String>();
    let mut out = String::new();
    let mut pos = 0;
    for c in RANGE.captures_iter(&s) {
        let span = c.get(0).unwrap();
        let prefix = &s[pos..span.start()];
        let negative = prefix.trim_end().strip_suffix('-').filter(|before| {
            let before = before.trim_end();
            (before.is_empty() && pos == 0) || before.ends_with(['(', '+', '-', '*', '/', '^', ','])
        });
        out.push_str(negative.unwrap_or(prefix));
        let sign = if negative.is_some() { "-" } else { "" };
        out.push_str(&format!("range({sign}{},{})", &c[1], &c[2]));
        pos = span.end();
    }
    out.push_str(&s[pos..]);
    out
}

enum Op {
    Fixed(f64),
    Normal(f64, f64),
    Unary(fn(f64) -> f64),
    Binary(fn(f64, f64) -> f64),
}
fn literal(expr: &Expr) -> Result<f64, String> {
    match (expr.0.as_str(), expr.1.as_slice()) {
        ("neg", [a]) => Ok(-literal(a)?),
        ("pi", []) => Ok(std::f64::consts::PI),
        ("e", []) => Ok(std::f64::consts::E),
        (n, []) => n
            .parse::<f64>()
            .ok()
            .filter(|x| x.is_finite())
            .ok_or_else(|| format!("Unknown number {n}")),
        _ => Err("Range bounds must be numbers.".into()),
    }
}
fn compile(expr: &Expr, rad: bool, ops: &mut Vec<Op>) -> Result<(), String> {
    let op = match (expr.0.as_str(), expr.1.as_slice()) {
        (_, []) => Op::Fixed(literal(expr)?),
        ("range", [a, b]) => {
            let (a, b) = (literal(a)?, literal(b)?);
            if a > b {
                return Err("Enter a range from low to high.".into());
            }
            Op::Normal(a / 2. + b / 2., b / 4. - a / 4.)
        }
        (name, [a]) => {
            compile(a, rad, ops)?;
            Op::Unary(match name {
                "neg" => |a| -a,
                "abs" => f64::abs,
                "sqrt" => f64::sqrt,
                "ln" => f64::ln,
                "log" | "log10" => f64::log10,
                "exp" => f64::exp,
                "sin" if rad => f64::sin,
                "cos" if rad => f64::cos,
                "tan" if rad => f64::tan,
                "sin" => |a| a.to_radians().sin(),
                "cos" => |a| a.to_radians().cos(),
                "tan" => |a| a.to_radians().tan(),
                _ => return Err(format!("Unsupported function {name}")),
            })
        }
        (name, [a, b]) => {
            compile(a, rad, ops)?;
            compile(b, rad, ops)?;
            Op::Binary(match name {
                "+" => |a, b| a + b,
                "-" => |a, b| a - b,
                "*" => |a, b| a * b,
                "/" => |a, b| a / b,
                "^" | "pow" => f64::powf,
                "max" => f64::max,
                "min" => f64::min,
                _ => return Err(format!("Unsupported operation {name}")),
            })
        }
        _ => return Err("Check the number of function arguments.".into()),
    };
    ops.push(op);
    Ok(())
}
const SAMPLES: usize = 100_000;
struct Distribution {
    sorted: Vec<f64>,
    mean: f64,
    deviation: f64,
}
fn simulate(query: Query, cancel: &AtomicBool) -> Result<Distribution, String> {
    let mut ops = Vec::new();
    compile(&parse(&expand(&query.expression))?, query.radians, &mut ops)?;
    let mut rng = StdRng::seed_from_u64(query.seed);
    let mut sorted = Vec::with_capacity(SAMPLES);
    let mut stack = Vec::<f64>::with_capacity(ops.len());
    let (mut mean, mut m2) = (0., 0.);
    for i in 0..SAMPLES {
        if i % 256 == 0 && cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        stack.clear();
        for op in &ops {
            let value = match *op {
                Op::Fixed(x) => x,
                Op::Normal(mid, sd) => {
                    let r = (-2. * (1. - rng.random::<f64>()).ln()).sqrt();
                    mid + sd * r * (std::f64::consts::TAU * rng.random::<f64>()).cos()
                }
                Op::Unary(f) => f(stack.pop().unwrap()),
                Op::Binary(f) => {
                    let b = stack.pop().unwrap();
                    f(stack.pop().unwrap(), b)
                }
            };
            stack.push(value);
        }
        let x = stack[0];
        if x.is_finite() {
            sorted.push(x);
            let delta = x - mean;
            mean += delta / sorted.len() as f64;
            m2 += delta * (x - mean);
        }
    }
    if sorted.is_empty() {
        return Err("No finite samples. Check the expression’s domain.".into());
    }
    sorted.sort_unstable_by(f64::total_cmp);
    let deviation = (m2 / sorted.len() as f64).sqrt();
    Ok(Distribution {
        sorted,
        mean,
        deviation,
    })
}
impl Distribution {
    fn q(&self, p: f64) -> f64 {
        self.sorted[((self.sorted.len() - 1) as f64 * p).round() as usize]
    }
    fn chart(&self, ui: &mut Ui, height: f32, threshold: &mut Option<f64>, interval: (f64, f64)) {
        const N: usize = 100;
        let (lo, hi) = (self.q(0.001), self.q(0.999));
        if lo >= hi || !(hi - lo).is_finite() {
            row(ui, "Typical value", number(self.q(0.5)));
            return;
        }
        let mut bins = [0usize; N];
        for x in &self.sorted {
            if (lo..=hi).contains(x) {
                bins[(((x - lo) / (hi - lo) * N as f64) as usize).min(N - 1)] += 1;
            }
        }
        let max = *bins.iter().max().unwrap() as f32;
        let (r, response) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), height),
            egui::Sense::click_and_drag(),
        );
        let p = ui.painter_at(r);
        let step = r.width() / N as f32;
        let color = ui.visuals().selection.bg_fill;
        for (i, n) in bins.iter().enumerate() {
            let x = r.left() + i as f32 * step;
            let v = lo + (hi - lo) * (i as f64 + 0.5) / N as f64;
            let tint = if (interval.0..=interval.1).contains(&v) {
                color
            } else {
                ui.visuals().weak_text_color()
            };
            p.rect_filled(
                Rect::from_min_max(
                    Pos2::new(x, r.bottom() - r.height() * *n as f32 / max),
                    Pos2::new(x + (step - 1.).max(1.), r.bottom()),
                ),
                1.,
                tint,
            );
        }
        if let Some(point) = response.interact_pointer_pos() {
            *threshold =
                Some(lo + (hi - lo) * ((point.x - r.left()) / r.width()).clamp(0., 1.) as f64);
        }
        let target = threshold.get_or_insert(self.q(0.5));
        let x = r.left() + r.width() * ((*target - lo) / (hi - lo)) as f32;
        p.vline(
            x,
            r.y_range(),
            Stroke::new(2., Color32::from_rgb(237, 161, 42)),
        );
        ui.horizontal(|ui| {
            ui.monospace(number(lo));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.monospace(number(hi));
            });
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Probability at or below");
            ui.add(
                egui::DragValue::new(target)
                    .speed((hi - lo) / 500.)
                    .max_decimals(12),
            );
            let n = self.sorted.partition_point(|v| v <= target);
            ui.strong(format!(
                "{:.2}%",
                100. * n as f64 / self.sorted.len() as f64
            ));
            ui.weak("Drag in the chart to set the threshold");
        });
    }
}
impl Uncertainty {
    pub(super) fn show(&mut self, ui: &mut Ui, height: f32) {
        let old = self.query.clone();
        ui.horizontal_wrapped(|ui| {
            ui.strong("Estimate with ranges");
            for (label, s) in EXAMPLES {
                if ui.button(label).clicked() {
                    self.query.expression = s.into();
                }
            }
        });
        ui.add(
            TextEdit::singleline(&mut self.query.expression)
                .font(egui::TextStyle::Monospace)
                .char_limit(512)
                .desired_width(f32::INFINITY),
        );
        ui.horizontal_wrapped(|ui| {
            ui.label("Each a~b is an independent normal estimate, ±2σ (about 95%).");
            ui.selectable_value(&mut self.query.radians, false, "Degrees");
            ui.selectable_value(&mut self.query.radians, true, "Radians");
            if ui.button("Resample").clicked() {
                self.query.seed = self.query.seed.wrapping_add(1);
            }
        });
        if old != self.query {
            self.threshold = None;
        }
        let Some(d) = self.data.get(ui, false, self.query.clone(), simulate) else {
            return;
        };
        ui.add_space(8.);
        ui.columns(2, |cols| {
            card(&mut cols[0], "Central interval", |ui| {
                choice(ui, &mut self.coverage, &["50%", "80%", "95%", "99%"]);
                let tail = (1. - COVERAGES[self.coverage]) / 2.;
                ui.heading(format!(
                    "{}  to  {}",
                    number(d.q(tail)),
                    number(d.q(1. - tail))
                ));
            });
            card(&mut cols[1], "Summary", |ui| {
                row(ui, "Median", number(d.q(0.5)));
                row(ui, "Mean", number(d.mean));
                row(ui, "Std. deviation", number(d.deviation));
            });
        });
        if d.sorted.len() != SAMPLES {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!(
                    "Excluded {} non-finite results from {SAMPLES} samples.",
                    SAMPLES - d.sorted.len()
                ),
            );
        }
        ui.add_space(8.);
        let tail = (1. - COVERAGES[self.coverage]) / 2.;
        card(
            ui,
            "Frequency  ·  100,000 trials  ·  0.1 to 99.9 percentile",
            |ui| {
                d.chart(
                    ui,
                    (height - 420.).clamp(100., 480.),
                    &mut self.threshold,
                    (d.q(tail), d.q(1. - tail)),
                )
            },
        );
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signs_and_scientific_notation() {
        assert_eq!(expand("-2~5 - 1e-3~2e-3"), "range(-2,5) - range(1e-3,2e-3)");
        assert_eq!(expand("3~4-1~2"), "range(3,4)-range(1,2)");
        assert_eq!(expand("10 x exp(1)"), "10 * exp(1)");
        assert_eq!(expand("2x3x4"), "2*3*4");
    }
    #[test]
    fn independent_normals() {
        let run = |s: &str| {
            simulate(
                Query {
                    expression: s.into(),
                    radians: false,
                    seed: 42,
                },
                &AtomicBool::new(false),
            )
        };
        let d = run("2~6 - 2~6 + sin(90)").unwrap();
        assert!((d.mean - 1.).abs() < 0.02);
        assert!((d.deviation - 2f64.sqrt()).abs() < 0.02);
        assert!(run("sqrt(-1)").is_err());
        assert!(run("5~2").is_err());
    }
}
