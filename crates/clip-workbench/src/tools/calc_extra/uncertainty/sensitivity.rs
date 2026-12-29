//! Monte Carlo Shapley effects. In each permutation, equal leading
//! Cholesky innovations give two conditionally independent draws with
//! that prefix of inputs in common (including singular correlations).
use super::{AtomicBool, Op, Ordering, Query, Rng, StdRng, Ui, number, view};
use rand::seq::SliceRandom;
use std::collections::BTreeMap;

pub(super) type Links = BTreeMap<(usize, usize), f64>;
const LIMIT: usize = 16;
pub(super) struct Program {
    ops: Vec<Op>,
    stack: Vec<f64>,
    labels: Vec<String>,
    factor: Factor,
    input: Vec<f64>,
}
struct Factor {
    rows: Vec<Vec<f64>>,
    order: Vec<usize>,
}
impl Factor {
    fn new(order: Vec<usize>, links: &Links) -> Result<Self, String> {
        let n = order.len();
        let mut rows = vec![vec![0.; n]; n];
        for i in 0..n {
            for j in 0..=i {
                let a = order[i].min(order[j]);
                let b = order[i].max(order[j]);
                let value = if i == j {
                    1.
                } else {
                    *links.get(&(a, b)).unwrap_or(&0.)
                };
                let dot = (0..j).map(|k| rows[i][k] * rows[j][k]).sum::<f64>();
                let delta = value - dot;
                rows[i][j] = if i == j && delta >= -1e-10 {
                    delta.max(0.).sqrt()
                } else if rows[j][j] > 1e-10 {
                    delta / rows[j][j]
                } else if delta.abs() < 1e-10 {
                    0.
                } else {
                    return Err(
                        "These correlations conflict. Reduce a link or clear correlations.".into(),
                    );
                };
            }
        }
        Ok(Self { order, rows })
    }
    fn draw(&self, rng: &mut StdRng, values: &mut [f64]) {
        values.fill(0.);
        for j in 0..self.order.len() {
            self.add(values, j, normal(rng));
        }
    }
    fn add(&self, values: &mut [f64], j: usize, z: f64) {
        for i in j..self.order.len() {
            values[self.order[i]] += z * self.rows[i][j];
        }
    }
}
fn normal(rng: &mut StdRng) -> f64 {
    let r = (-2. * (1. - rng.random::<f64>()).ln()).sqrt();
    r * (std::f64::consts::TAU * rng.random::<f64>()).cos()
}
pub(super) fn labels(ops: &[Op]) -> Vec<String> {
    ops.iter()
        .filter_map(|op| match op {
            Op::Normal(mid, sd) => Some(format!(
                "{}~{}",
                number(mid - 2. * sd),
                number(mid + 2. * sd)
            )),
            _ => None,
        })
        .enumerate()
        .map(|(i, s)| format!("{}  {s}", i + 1))
        .collect()
}
impl Program {
    pub(super) fn new(ops: Vec<Op>, links: &Links) -> Result<Self, String> {
        let labels = labels(&ops);
        let n = labels.len();
        Ok(Self {
            factor: Factor::new((0..n.min(LIMIT)).collect(), links)?,
            input: vec![0.; n],
            stack: Vec::with_capacity(ops.len()),
            ops,
            labels,
        })
    }
    pub(super) fn sample(&mut self, rng: &mut StdRng) -> f64 {
        if self.input.len() > LIMIT {
            self.input.fill_with(|| normal(rng));
        } else {
            self.factor.draw(rng, &mut self.input);
        }
        self.eval()
    }
    fn eval(&mut self) -> f64 {
        let stack = &mut self.stack;
        stack.clear();
        let mut vars = self.input.iter();
        for op in &self.ops {
            let x = match *op {
                Op::Fixed(x) => x,
                Op::Normal(mid, sd) => mid + sd * vars.next().unwrap(),
                Op::Unary(f) => f(stack.pop().unwrap()),
                Op::Binary(f) => {
                    let b = stack.pop().unwrap();
                    f(stack.pop().unwrap(), b)
                }
            };
            stack.push(x);
        }
        stack[0]
    }
    fn paired(&mut self, rng: &mut StdRng, factor: &Factor, scores: &mut [f64], scale: f64) {
        let mut other = [0.; LIMIT];
        let mut delta = [0.; LIMIT];
        self.input.fill(0.);
        for (j, d) in delta.iter_mut().enumerate().take(scores.len()) {
            let (a, b) = (normal(rng), normal(rng));
            factor.add(&mut self.input, j, a);
            factor.add(&mut other, j, b);
            *d = a - b;
        }
        let reference = self.eval() / scale;
        let n = scores.len();
        self.input.copy_from_slice(&other[..n]);
        let mut residual = (reference - self.eval() / scale).powi(2);
        for (j, &i) in factor.order.iter().enumerate() {
            factor.add(&mut self.input, j, delta[j]);
            let next = (reference - self.eval() / scale).powi(2);
            scores[i] += residual - next;
            residual = next;
        }
    }
    pub(super) fn effects(
        &mut self,
        links: &Links,
        rng: &mut StdRng,
        cancel: &AtomicBool,
        scale: f64,
    ) -> Result<Vec<(String, f64)>, String> {
        let n = self.labels.len();
        if !(2..=LIMIT).contains(&n) {
            return Ok(vec![]);
        }
        let mut scores = vec![0.; n];
        let mut order: Vec<_> = (0..n).collect();
        // Reverse each shuffle to balance which input enters first.
        for i in 0..48 {
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            if i % 2 == 0 {
                order.shuffle(rng);
            } else {
                order.reverse();
            }
            let factor = Factor::new(order.clone(), links)?;
            for _ in 0..384 {
                self.paired(rng, &factor, &mut scores, scale);
            }
        }
        if scores.iter().any(|s| !s.is_finite()) {
            return Ok(vec![]);
        }
        let total = scores.iter().map(|s| s.max(0.)).sum::<f64>();
        if total <= 0. {
            return Ok(vec![]);
        }
        let mut ranked: Vec<_> = self
            .labels
            .iter()
            .cloned()
            .zip(scores.into_iter().map(|s| s.max(0.) / total))
            .collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
        Ok(ranked)
    }
}

pub(super) fn chart(ui: &mut Ui, rows: &[(String, f64)]) {
    ui.strong("Share of output variance").on_hover_text("Estimated Shapley effects share interactions and correlated information among inputs. Small bars may vary with resampling.");
    for (label, share) in rows {
        ui.horizontal(|ui| {
            ui.label(label);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.monospace(format!("{:.1}%", share * 100.));
            });
        });
        let (r, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 11.), egui::Sense::hover());
        let mut bar = r;
        bar.set_width(r.width() * *share as f32);
        ui.painter().rect_filled(r, 3., view::plot_bg(ui));
        ui.painter()
            .rect_filled(bar, 3., ui.visuals().hyperlink_color);
        ui.add_space(5.);
    }
    ui.weak("Estimated Shapley effects · shared influences count toward both inputs.");
}

impl Query {
    pub(super) fn correlations(&mut self, ui: &mut Ui, current: &mut [usize; 2]) {
        let Ok(expr) = super::parse(&super::expand(&self.expression)) else {
            return;
        };
        let mut ops = vec![];
        if super::compile(&expr, self.radians, &mut ops).is_err() {
            return;
        }
        let vars = labels(&ops);
        if vars.len() > LIMIT {
            ui.weak("Correlation and sensitivity support up to 16 ranges.");
            return;
        }
        if vars.len() < 2 {
            return;
        }
        if current.iter().any(|&i| i >= vars.len()) {
            *current = [0, 1];
        }
        let selected = ui
            .horizontal_wrapped(|ui| {
                ui.label("Correlation");
                for slot in 0..2 {
                    egui::ComboBox::from_id_salt(("link", slot))
                        .selected_text(&vars[current[slot]])
                        .show_ui(ui, |ui| {
                            for (i, label) in vars.iter().enumerate() {
                                if i != current[1 - slot] {
                                    ui.selectable_value(&mut current[slot], i, label);
                                }
                            }
                        });
                }
                let [a, b] = *current;
                let key = (a.min(b), a.max(b));
                let mut r = *self.links.get(&key).unwrap_or(&0.);
                if ui
                    .add(
                        egui::Slider::new(&mut r, -1.0..=1.)
                            .step_by(0.01)
                            .fixed_decimals(2),
                    )
                    .changed()
                {
                    if r.abs() < 0.001 {
                        self.links.remove(&key);
                    } else {
                        self.links.insert(key, r);
                    }
                }
                if !self.links.is_empty() && ui.button("Clear all").clicked() {
                    self.links.clear();
                }
                key
            })
            .inner;
        if !self.links.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for (&(a, b), r) in &self.links {
                    if ui
                        .selectable_label(
                            selected == (a, b),
                            format!("{} ↔ {}   {r:+.2}", a + 1, b + 1),
                        )
                        .clicked()
                    {
                        *current = [a, b];
                    }
                }
            });
        }
    }
}
