//! 2D polar curve plotting `r = f(theta)` with polar gridguides, live parameter sliders,
//! and `(r, θ)` + `(x, y)` hover readout.

use super::{Result, measure};
use crate::tools::calculator::{check::value, expression::Expr};
use egui::{Color32, Ui};
use egui_plot::{Line, Plot, Points};
use std::collections::BTreeMap;

const STEPS: usize = 768;

#[derive(Clone)]
pub(super) struct PolarCurve {
    pub r_expr: Expr,
    r_bound: Expr,
    pub variable: String,
    pub domain: [f64; 2],
    pub params: BTreeMap<String, f64>,
    pub color: Color32,
    samples: Vec<(f64, f64, [f64; 2])>,
    segments: Vec<Vec<[f64; 2]>>,
    max_r: f64,
}

impl PolarCurve {
    pub fn new(e: &Expr, index: usize) -> Result<Self> {
        let [r_expr, bounds] = e.1.as_slice() else {
            return Err("Polar plot expects polar r(theta), theta=a..b.".into());
        };
        if bounds.0 != "list" || bounds.1.len() != 3 {
            return Err("Polar plot bounds must be [var, lo, hi].".into());
        }
        let var = bounds.1[0].0.clone();
        let lo = value(&bounds.1[1], "", 0.0).ok_or("Invalid lower angle bound.")?;
        let hi = value(&bounds.1[2], "", 0.0).ok_or("Invalid upper angle bound.")?;
        if lo >= hi || !(hi - lo).is_finite() {
            return Err("Enter an increasing, finite angle interval.".into());
        }
        let color = super::curve_color(index);
        let mut params = BTreeMap::new();
        let r_bound = measure::bind_with(r_expr, &[var.as_str()], &mut params);
        let mut curve = Self {
            r_expr: r_expr.clone(),
            r_bound,
            variable: var,
            domain: [lo, hi],
            params,
            color,
            samples: Vec::new(),
            segments: Vec::new(),
            max_r: 1.0,
        };
        curve.resample();
        if curve.segments.is_empty() {
            return Err("No real points for polar curve in this interval.".into());
        }
        Ok(curve)
    }

    pub fn resample(&mut self) {
        self.samples.clear();
        self.segments.clear();
        self.max_r = 0.0;
        let mut seg = Vec::new();
        for i in 0..=STEPS {
            let th = self.domain[0] + (self.domain[1] - self.domain[0]) * (i as f64 / STEPS as f64);
            match value(&self.r_bound, &self.variable, th) {
                Some(r) if r.is_finite() => {
                    let pt = [r * th.cos(), r * th.sin()];
                    self.max_r = self.max_r.max(r.abs());
                    self.samples.push((th, r, pt));
                    seg.push(pt);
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
        if self.max_r < 1e-6 {
            self.max_r = 1.0;
        }
    }

    pub fn rebind(&mut self) {
        self.r_bound =
            measure::bind_with(&self.r_expr, &[self.variable.as_str()], &mut self.params);
        self.resample();
    }

    pub fn nearest(&self, px: f64, py: f64) -> Option<(f64, f64, [f64; 2], f64)> {
        self.samples
            .iter()
            .map(|&(th, r, pt)| {
                let dx = pt[0] - px;
                let dy = pt[1] - py;
                (th, r, pt, dx * dx + dy * dy)
            })
            .min_by(|a, b| a.3.total_cmp(&b.3))
    }
}

pub(super) fn show(ui: &mut Ui, curves: &mut [PolarCurve], id: usize, generation: u64) {
    let inks: Vec<_> = curves
        .iter()
        .map(|c| crate::tools::view::trace_color(ui, c.color))
        .collect();
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        for (i, c) in curves.iter_mut().enumerate() {
            ui.push_id(("polar_curve", i), |ui| {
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
        ui.weak("Polar");
    });

    let max_r = curves.iter().map(|c| c.max_r).fold(1.0_f64, f64::max);
    let guide_color = ui.visuals().text_color().gamma_multiply(0.18);

    let plot = Plot::new(("calculator_polar_plot", generation, id))
        .show_grid(false)
        .height((ui.clip_rect().height() * 0.61).clamp(215.0, 525.0))
        .data_aspect(1.0)
        .allow_scroll(false)
        .show_x(false)
        .show_y(false)
        .show_crosshair(false);
    let resp = plot.show(ui, |p| {
        super::scale::wheel(p);
        // Concentric polar grid circles
        for k in 1..=4 {
            let rad = max_r * (k as f64 / 4.0);
            let circle: Vec<[f64; 2]> = (0..=96)
                .map(|i| {
                    let a = std::f64::consts::TAU * (i as f64 / 96.0);
                    [rad * a.cos(), rad * a.sin()]
                })
                .collect();
            p.line(Line::new("", circle).color(guide_color).width(1.0));
        }
        // Radial spoke guides every 30 degrees
        for deg in (0..180).step_by(30) {
            let a = (deg as f64).to_radians();
            let (s, c) = a.sin_cos();
            let spoke = vec![[-max_r * c, -max_r * s], [max_r * c, max_r * s]];
            p.line(Line::new("", spoke).color(guide_color).width(1.0));
        }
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
                .min_by(|a, b| a.1.3.total_cmp(&b.1.3));
            if let Some((idx, (_, _, pt, _))) = best {
                p.points(Points::new("", vec![pt]).color(inks[idx]).radius(4.5));
            }
        }
    });
    if let Some(pos) = resp.response.hover_pos() {
        let coord = resp.transform.value_from_position(pos);
        let r = coord.x.hypot(coord.y);
        let theta_deg = coord.y.atan2(coord.x).to_degrees();
        ui.monospace(format!(
            "r = {r:.4}   θ = {theta_deg:.2}° ({:.4} rad)   x = {:.4}   y = {:.4}",
            coord.y.atan2(coord.x),
            coord.x,
            coord.y
        ));
    }
}
