//! Correlated normal estimates with deterministic Monte Carlo sampling.
use super::super::calculator::expression::{Expr, parse};
use super::super::view;
use super::{Cache, Ui, copy, number, row};
use egui::{Pos2, Rect, Stroke, TextEdit};
use rand::{Rng, SeedableRng, rngs::StdRng};
use regex::Regex;
use std::sync::{
    LazyLock,
    atomic::{AtomicBool, Ordering},
};

mod sensitivity;
const SYNTAX: [&str; 5] = [
    "10~20",
    "(120~150 / 55~65) * 60",
    "sqrt(4~9) + 2^3",
    "min(8, 5~10)",
    "sin(30~60)",
];
const COVERAGES: [f64; 4] = [0.5, 0.8, 0.95, 0.99];
#[derive(Clone, PartialEq)]
struct Query {
    expression: String,
    radians: bool,
    seed: u64,
    links: sensitivity::Links,
}
pub(super) struct Uncertainty {
    query: Query,
    pair: [usize; 2],
    coverage: usize,
    data: Cache<Query, Distribution>,
    threshold: Option<f64>,
}
impl Default for Uncertainty {
    fn default() -> Self {
        Self {
            query: Query {
                expression: "(120~150 / 55~65) * 60 + 10~20".into(),
                radians: false,
                seed: 42,
                links: Default::default(),
            },
            pair: [0, 1],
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
const BINS: usize = 100;
struct Distribution {
    bins: [usize; BINS],
    sorted: Vec<f64>,
    mean: f64,
    deviation: f64,
    effects: Vec<(String, f64)>,
}
fn simulate(query: Query, cancel: &AtomicBool) -> Result<Distribution, String> {
    let mut ops = Vec::new();
    compile(&parse(&expand(&query.expression))?, query.radians, &mut ops)?;
    let mut rng = StdRng::seed_from_u64(query.seed);
    let mut sorted = Vec::with_capacity(SAMPLES);
    let mut program = sensitivity::Program::new(ops, &query.links)?;
    let mut peak = 0_f64;
    for i in 0..SAMPLES {
        if i % 256 == 0 && cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let x = program.sample(&mut rng);
        if x.is_finite() {
            sorted.push(x);
            peak = peak.max(x.abs());
        }
    }
    if sorted.is_empty() {
        return Err("No finite samples. Check the expression’s domain.".into());
    }
    // Scale by an exact power of two before squaring differences. Both
    // variance and sensitivity can overflow or underflow at the original scale.
    let scale = 2_f64.powi(peak.log2().floor().clamp(-1022., 1023.) as i32);
    let (mut mean, mut m2) = (0., 0.);
    for (i, &value) in sorted.iter().enumerate() {
        let x = value / scale;
        let delta = x - mean;
        mean += delta / (i + 1) as f64;
        m2 += delta * (x - mean);
    }
    sorted.sort_unstable_by(f64::total_cmp);
    let deviation = (m2 / sorted.len() as f64).sqrt() * scale;
    let mut result = Distribution {
        effects: if sorted.len() == SAMPLES && deviation > 0. {
            program.effects(&query.links, &mut rng, cancel, scale)?
        } else {
            vec![]
        },
        sorted,
        mean: mean * scale,
        deviation,
        bins: [0; BINS],
    };
    result.fill_bins();
    Ok(result)
}
impl Distribution {
    fn fill_bins(&mut self) {
        let (lo, hi) = (self.q(0.001), self.q(0.999));
        if lo < hi && (hi - lo).is_finite() {
            for &x in &self.sorted {
                if (lo..=hi).contains(&x) {
                    let bin = (((x - lo) / (hi - lo) * BINS as f64) as usize).min(BINS - 1);
                    self.bins[bin] += 1;
                }
            }
        }
    }

    fn q(&self, p: f64) -> f64 {
        self.sorted[((self.sorted.len() - 1) as f64 * p).round() as usize]
    }
    fn chart(&self, ui: &mut Ui, height: f32, threshold: &mut Option<f64>, interval: (f64, f64)) {
        let (lo, hi) = (self.q(0.001), self.q(0.999));
        if lo >= hi || !(hi - lo).is_finite() {
            row(ui, "Typical value", number(self.q(0.5)));
            return;
        }
        let (bounds, response) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), height),
            egui::Sense::click_and_drag(),
        );
        let r = Rect::from_min_max(
            bounds.min + egui::vec2(68., 16.),
            bounds.max - egui::vec2(68., 30.),
        );
        let p = ui.painter_at(bounds);
        p.rect_filled(bounds, 6., view::plot_bg(ui));
        let max = *self.bins.iter().max().unwrap() as f32;
        let ink = ui.visuals().text_color();
        let font = egui::TextStyle::Small.resolve(ui.style());
        let percent = |n: f32| format!("{:.2}%", 100. * n / self.sorted.len() as f32);
        for frac in [0., 0.5, 1.] {
            let y = r.bottom() - r.height() * frac;
            p.hline(r.x_range(), y, Stroke::new(1., view::plot_grid(ui)));
            p.text(
                Pos2::new(r.left() - 9., y),
                egui::Align2::RIGHT_CENTER,
                percent(frac * max),
                font.clone(),
                ink,
            );
        }
        for i in 0..=4 {
            let t = i as f64 / 4.;
            p.text(
                Pos2::new(r.left() + r.width() * t as f32, r.bottom() + 15.),
                egui::Align2::CENTER_CENTER,
                number(lo + (hi - lo) * t),
                font.clone(),
                ink,
            );
        }
        let step = r.width() / BINS as f32;
        for (i, n) in self.bins.iter().enumerate() {
            let x = r.left() + i as f32 * step;
            let v = lo + (hi - lo) * (i as f64 + 0.5) / BINS as f64;
            let color = if (interval.0..=interval.1).contains(&v) {
                ui.visuals().hyperlink_color
            } else {
                ui.visuals().weak_text_color()
            };
            p.rect_filled(
                Rect::from_min_max(
                    Pos2::new(x, r.bottom() - r.height() * *n as f32 / max),
                    Pos2::new(x + (step - 1.).max(1.), r.bottom()),
                ),
                1.,
                color,
            );
        }
        let value = |x: f32| lo + (hi - lo) * ((x - r.left()) / r.width()).clamp(0., 1.) as f64;
        if let Some(point) = response.interact_pointer_pos() {
            *threshold = Some(value(point.x));
        }
        if response.double_clicked() {
            *threshold = None;
        }
        if let Some(point) = response.hover_pos().filter(|p| r.contains(*p)) {
            let i = (((point.x - r.left()) / step) as usize).min(BINS - 1);
            let x = r.left() + i as f32 * step;
            response
                .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
                .on_hover_text(format!(
                    "{} to {}\n{} samples  ·  {}",
                    number(value(x)),
                    number(value(x + step)),
                    self.bins[i],
                    percent(self.bins[i] as f32)
                ));
        }
        let target = threshold.get_or_insert(self.q(0.5));
        let x = r.left() + r.width() * ((*target - lo) / (hi - lo)) as f32;
        if (lo..=hi).contains(target) {
            p.vline(x, r.y_range(), Stroke::new(2., ui.visuals().warn_fg_color));
        }
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(ui.visuals().warn_fg_color, "Threshold");
            ui.add(
                egui::DragValue::new(target)
                    .speed((hi - lo) / 500.)
                    .max_decimals(12),
            );
            let n = self.sorted.partition_point(|v| v <= target);
            ui.strong(format!("{} at or below", percent(n as f32)));
            ui.label(format!("{} above", percent((self.sorted.len() - n) as f32)));
            if ui.button("Use median").clicked() {
                *target = self.q(0.5);
            }
        });
    }
}

impl Uncertainty {
    pub(super) fn show(&mut self, ui: &mut Ui, height: f32) {
        let old = self.query.clone();
        ui.horizontal(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.query.expression)
                    .font(egui::TextStyle::Monospace)
                    .hint_text("Expression with ranges")
                    .char_limit(512)
                    .desired_width((ui.available_width() - 340.).max(120.)),
            );
            ui.selectable_value(&mut self.query.radians, false, "Degrees");
            ui.selectable_value(&mut self.query.radians, true, "Radians");
            if ui.button("Resample").clicked() {
                self.query.seed = self.query.seed.wrapping_add(1);
            }
        });
        if old.expression != self.query.expression {
            self.query.links.clear();
        }
        self.query.correlations(ui, &mut self.pair);
        if old != self.query {
            self.threshold = None;
        }
        self.results(ui, height);
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.strong("Ranges");
            ui.monospace(SYNTAX[0]);
            ui.label(
                "A normal estimate centered on 15. About 95% falls in this range (±2σ). Ranges are independent at 0 correlation. Editing the expression clears links.",
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.strong("Combine");
            for (i, s) in SYNTAX[1..].iter().enumerate() {
                if i > 0 {
                    ui.weak("·");
                }
                ui.monospace(*s);
            }
        });
    }
    fn results(&mut self, ui: &mut Ui, height: f32) {
        let Some(d) = self.data.get(ui, false, self.query.clone(), simulate) else {
            return;
        };
        ui.separator();
        let mut tail = (1. - COVERAGES[self.coverage]) / 2.;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Central interval");
            for (i, name) in ["50%", "80%", "95%", "99%"].into_iter().enumerate() {
                ui.selectable_value(&mut self.coverage, i, name);
            }
            tail = (1. - COVERAGES[self.coverage]) / 2.;
            copy(
                ui,
                &format!("{} to {}", number(d.q(tail)), number(d.q(1. - tail))),
            );
        });
        ui.horizontal_wrapped(|ui| {
            for (label, value) in [
                ("Median", d.q(0.5)),
                ("Mean", d.mean),
                ("Std. deviation", d.deviation),
            ] {
                ui.label(label);
                copy(ui, &number(value));
                ui.add_space(10.);
            }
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
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.strong("Share of samples per bin");
            ui.weak("100,000 trials   ·   0.1 to 99.9 percentile   ·   Drag to set the threshold");
        });
        let mut draw = |ui: &mut Ui| {
            d.chart(
                ui,
                (height - 405.).max(150.),
                &mut self.threshold,
                (d.q(tail), d.q(1. - tail)),
            )
        };
        if d.effects.is_empty() {
            draw(ui);
        } else if ui.available_width() > 900. {
            let w = ui.available_width() * 0.66;
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(w, 0.),
                    egui::Layout::top_down(egui::Align::Min),
                    &mut draw,
                );
                ui.vertical(|ui| sensitivity::chart(ui, &d.effects));
            });
        } else {
            draw(ui);
            sensitivity::chart(ui, &d.effects);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guide_expressions_simulate() {
        for s in SYNTAX {
            let d = simulate(
                Query {
                    expression: s.to_owned(),
                    radians: false,
                    seed: 42,
                    links: Default::default(),
                },
                &AtomicBool::new(false),
            )
            .unwrap_or_else(|e| panic!("{s}: {e}"));
            assert!(d.mean.is_finite() && d.deviation > 0.);
        }
    }
    #[test]
    fn signs_and_scientific_notation() {
        assert_eq!(expand("-2~5 - 1e-3~2e-3"), "range(-2,5) - range(1e-3,2e-3)");
        assert_eq!(expand("3~4-1~2"), "range(3,4)-range(1,2)");
        assert_eq!(expand("10 x exp(1)"), "10 * exp(1)");
        assert_eq!(expand("2x3x4"), "2*3*4");
    }
    #[test]
    fn statistics_preserve_large_and_small_scales() {
        for scale in [1e200, 1e-200] {
            let data = simulate(
                Query {
                    expression: format!("(0~4 + 0~4) * {scale:e}"),
                    radians: true,
                    seed: 42,
                    links: Default::default(),
                },
                &AtomicBool::new(false),
            )
            .unwrap();
            assert!((data.mean / scale - 4.).abs() < 0.02);
            assert!((data.deviation / scale - 2_f64.sqrt()).abs() < 0.02);
            assert_eq!(data.effects.len(), 2);
            assert!((data.effects[0].1 - 0.5).abs() < 0.03);
        }
    }
    #[test]
    fn correlated_inputs_and_shapley_shares() {
        let mut q = Query {
            expression: "0~4 + 0~8".into(),
            seed: 42,
            radians: true,
            links: Default::default(),
        };
        let run = |q| simulate(q, &false.into());
        let d = run(q.clone()).unwrap();
        assert!((d.effects[0].1 - 0.8).abs() < 0.03);
        q.links.insert((0, 1), 0.5);
        assert!((run(q.clone()).unwrap().deviation - 7f64.sqrt()).abs() < 0.025);
        q.links.insert((0, 1), 1.);
        let d = run(q.clone()).unwrap();
        assert!((d.effects[0].1 - 0.5).abs() < 0.03);
        q.links.insert((0, 1), -1.);
        assert!((run(q.clone()).unwrap().deviation - 1.).abs() < 0.02);
        q.expression.push_str(" + 1~2");
        q.links.insert((0, 2), 0.8);
        q.links.insert((1, 2), 0.8);
        assert!(run(q).is_err());
    }
    #[test]
    fn independent_normals() {
        let run = |s: &str| {
            simulate(
                Query {
                    expression: s.into(),
                    radians: false,
                    seed: 42,
                    links: Default::default(),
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
