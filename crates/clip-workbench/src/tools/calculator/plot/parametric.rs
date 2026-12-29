//! 2D parametric curve sampling, live parameter sliders, and `(t, x, y)` hover probe.

use super::{Result, measure};
use crate::tools::calculator::{check::value, expression::Expr};
use egui::{Color32, Ui};
use egui_plot::{Line, Plot, Points};
use std::collections::BTreeMap;

const STEPS: usize = 768;

#[derive(Clone)]
pub(super) struct ParametricCurve {
    pub x_expr: Expr,
    pub y_expr: Expr,
    x_bound: Expr,
    y_bound: Expr,
    pub variable: String,
    pub domain: [f64; 2],
    pub params: BTreeMap<String, f64>,
    pub color: Color32,
    samples: Vec<(f64, [f64; 2])>,
    segments: Vec<Vec<[f64; 2]>>,
}

impl ParametricCurve {
    pub fn new(e: &Expr, index: usize) -> Result<Self> {
        let [x_expr, y_expr, bounds] = e.1.as_slice() else {
            return Err("Parametric plot expects (x(t), y(t)), t=a..b.".into());
        };
        if bounds.0 != "list" || bounds.1.len() != 3 {
            return Err("Parametric plot bounds must be [var, lo, hi].".into());
        }
        let var = bounds.1[0].0.clone();
        let lo = value(&bounds.1[1], "", 0.0).ok_or("Invalid lower parameter bound.")?;
        let hi = value(&bounds.1[2], "", 0.0).ok_or("Invalid upper parameter bound.")?;
        if lo >= hi || !(hi - lo).is_finite() {
            return Err("Enter an increasing, finite parameter interval.".into());
        }
        let color = super::curve_color(index);
        let mut params = BTreeMap::new();
        let x_bound = measure::bind_with(x_expr, &[var.as_str()], &mut params);
        let y_bound = measure::bind_with(y_expr, &[var.as_str()], &mut params);
        let mut curve = Self {
            x_expr: x_expr.clone(),
            y_expr: y_expr.clone(),
            x_bound,
            y_bound,
            variable: var,
            domain: [lo, hi],
            params,
            color,
            samples: Vec::new(),
            segments: Vec::new(),
        };
        curve.resample();
        if curve.segments.is_empty() {
            return Err("No real points for parametric curve in this domain.".into());
        }
        Ok(curve)
    }

    pub fn resample(&mut self) {
        self.samples.clear();
        self.segments.clear();
        let mut seg = Vec::new();
        for i in 0..=STEPS {
            let t = self.domain[0] + (self.domain[1] - self.domain[0]) * (i as f64 / STEPS as f64);
            let x = value(&self.x_bound, &self.variable, t);
            let y = value(&self.y_bound, &self.variable, t);
            match (x, y) {
                (Some(xv), Some(yv)) if xv.is_finite() && yv.is_finite() => {
                    self.samples.push((t, [xv, yv]));
                    seg.push([xv, yv]);
                }
                _ => {
                    if seg.len() > 1 {
                        self.segments.push(std::mem::take(&mut seg));
                    } else {
                        seg.clear();
                    }
                }
            }
        }
        if seg.len() > 1 {
            self.segments.push(seg);
        }
    }

    pub fn rebind(&mut self) {
        self.x_bound =
            measure::bind_with(&self.x_expr, &[self.variable.as_str()], &mut self.params);
        self.y_bound =
            measure::bind_with(&self.y_expr, &[self.variable.as_str()], &mut self.params);
        self.resample();
    }

    pub fn nearest(&self, px: f64, py: f64) -> Option<(f64, [f64; 2], f64)> {
        self.samples
            .iter()
            .map(|&(t, pt)| {
                let dx = pt[0] - px;
                let dy = pt[1] - py;
                (t, pt, dx * dx + dy * dy)
            })
            .min_by(|a, b| a.2.total_cmp(&b.2))
    }
}

pub(super) fn show(ui: &mut Ui, curves: &mut [ParametricCurve], id: usize, generation: u64) {
    let inks: Vec<_> = curves
        .iter()
        .map(|c| crate::tools::view::trace_color(ui, c.color))
        .collect();
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        for (i, c) in curves.iter_mut().enumerate() {
            ui.push_id(("param_curve", i), |ui| {
                for (name, v) in &mut c.params {
                    let r = ui
                        .add(
                            egui::Slider::new(v, -10.0..=10.0)
                                .text(egui::RichText::new(name).color(inks[i]))
                                .clamping(egui::SliderClamping::Never),
                        )
                        .on_hover_text("Double-click or middle-click to reset to 1");
                    changed |= r.changed();
                    if crate::tools::view::slider_double_clicked(ui, &r) {
                        *v = 1.0;
                        changed = true;
                    }
                }
            });
        }
        if changed {
            for c in curves.iter_mut() {
                c.rebind();
            }
        }
        ui.weak("Parametric");
    });

    let plot = Plot::new(("calculator_parametric_plot", generation, id))
        .grid_spacing(22.0..=330.0)
        .grid_color(ui.visuals().text_color().gamma_multiply(0.52))
        .height((ui.clip_rect().height() * 0.61).clamp(215.0, 525.0))
        .data_aspect(1.0)
        .allow_scroll(false)
        .show_x(false)
        .show_y(false)
        .show_crosshair(false);
    let resp = plot.show(ui, |p| {
        super::scale::wheel(p);
        for (curve, &ink) in curves.iter().zip(&inks) {
            for seg in &curve.segments {
                p.line(Line::new("", seg.clone()).color(ink).width(2.0));
            }
        }
        if let Some(pos) = p.pointer_coordinate() {
            let best = curves
                .iter()
                .enumerate()
                .filter_map(|(idx, c)| c.nearest(pos.x, pos.y).map(|hit| (idx, hit)))
                .min_by(|a, b| a.1.2.total_cmp(&b.1.2));
            if let Some((idx, (_, pt, _))) = best {
                p.points(Points::new("", vec![pt]).color(inks[idx]).radius(4.5));
            }
        }
    });
    if let Some(pos) = resp.response.hover_pos() {
        let coord = resp.transform.value_from_position(pos);
        let best = curves
            .iter()
            .enumerate()
            .filter_map(|(idx, c)| c.nearest(coord.x, coord.y).map(|hit| (idx, hit)))
            .min_by(|a, b| a.1.2.total_cmp(&b.1.2));
        if let Some((idx, (t, pt, _))) = best {
            let vname = &curves[idx].variable;
            ui.monospace(format!(
                "{vname} = {:.4}   x = {:.4}   y = {:.4}",
                t, pt[0], pt[1]
            ));
        }
    }
}
