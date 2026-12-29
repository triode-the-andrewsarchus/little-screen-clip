use super::{Curve, Expr, Graph, snap};
use egui::{Color32, Ui};
use egui_plot::{PlotPoint, PlotResponse};
use std::collections::BTreeMap;

pub fn bind(e: &Expr, var: &str, params: &mut BTreeMap<String, f64>) -> Expr {
    bind_with(e, &[var], params)
}

fn bind_with(e: &Expr, bound: &[&str], params: &mut BTreeMap<String, f64>) -> Expr {
    if e.1.is_empty() {
        if !bound.contains(&e.0.as_str())
            && !matches!(
                e.0.as_str(),
                "pi" | "e" | "otherwise" | "true" | "false" | "oo" | "infinity" | "i" | "I"
            )
            && e.0.starts_with(char::is_alphabetic)
        {
            let v = params.entry(e.0.clone()).or_insert(1.);
            return Expr(v.to_string(), vec![]);
        }
        return e.clone();
    }
    if matches!(e.0.as_str(), "sum" | "product")
        && let [body, loop_var, lo, hi] = e.1.as_slice()
        && loop_var.1.is_empty()
    {
        let mut inner = bound.to_vec();
        inner.push(loop_var.0.as_str());
        return Expr(
            e.0.clone(),
            vec![
                bind_with(body, &inner, params),
                loop_var.clone(),
                bind_with(lo, bound, params),
                bind_with(hi, bound, params),
            ],
        );
    }
    Expr(
        e.0.clone(),
        e.1.iter()
            .map(|child| bind_with(child, bound, params))
            .collect(),
    )
}
impl Graph {
    pub(super) fn controls(&mut self, ui: &mut Ui, inks: &[Color32]) {
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            for (i, c) in self.curves.iter_mut().enumerate() {
                ui.push_id(i, |ui| {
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
                            *v = 1.;
                            changed = true;
                        }
                    }
                });
            }
            ui.toggle_value(&mut self.measure, "Measure")
                .on_hover_text("Click twice to measure between two x coordinates");
            if self.measure && ui.small_button("Clear cursors").clicked() {
                self.cursors.clear();
            }
        });
        if changed {
            for c in &mut self.curves {
                c.area = None;
                c.bound = bind(&c.expr, &c.variable, &mut c.params);
            }
            self.request_sample(ui.ctx(), self.range, true);
        }
    }
    pub(super) fn measurements(
        &mut self,
        ui: &mut Ui,
        plot: &PlotResponse<()>,
        hovered: Option<f64>,
        inks: &[Color32],
    ) {
        if !self.measure {
            return;
        }
        let t = &plot.transform;
        if plot.response.clicked()
            && let Some(pos) = plot.response.interact_pointer_pos()
            && let Some(x) = self.axes.x.original(t.value_from_position(pos).x)
        {
            if self.cursors.len() == 2 {
                self.cursors.clear();
            }
            self.cursors.push(hovered.unwrap_or(x));
        }
        let painter = ui.painter().with_clip_rect(*t.frame());
        let mark = crate::tools::view::trace_color(ui, Color32::ORANGE);
        for &x in &self.cursors {
            if let Some(v) = self.axes.x.project(x) {
                let px = t.position_from_point(&PlotPoint::new(v, 0.)).x;
                painter.vline(px, t.frame().y_range(), (1.5, mark));
            }
        }
        let &[a, b] = self.cursors.as_slice() else {
            ui.weak("Click two points on the graph.");
            return;
        };
        ui.monospace(format!(
            "A {}   B {}   Δx {}",
            snap::number(a),
            snap::number(b),
            snap::number(b - a)
        ));
        if a == b {
            return;
        }
        for (c, &ink) in self.curves.iter_mut().zip(inks) {
            if let (Some(ya), Some(yb)) = (c.value(a), c.value(b)) {
                let value = match c.area {
                    Some((bounds, value)) if bounds == [a, b] => value,
                    _ => {
                        let value = area(c, a, b);
                        c.area = Some(([a, b], value));
                        value
                    }
                };
                let area = value
                    .map(snap::number)
                    .unwrap_or_else(|| "unresolved".into());
                ui.colored_label(
                    ink,
                    format!(
                        "Δy {}    slope {}    signed area ≈ {area}",
                        snap::number(yb - ya),
                        snap::number((yb - ya) / (b - a))
                    ),
                );
            } else {
                ui.colored_label(ink, "Undefined endpoint");
            }
        }
    }
}
fn area(c: &Curve, a: f64, b: f64) -> Option<f64> {
    let f = |x| c.value(x);
    let (coarse_n, fine_n) = if super::has_loop_op(&c.bound) {
        (32, 128)
    } else {
        (128, 512)
    };
    let coarse = super::super::check::simpson(f, a, b, coarse_n)?;
    let fine = super::super::check::simpson(f, a, b, fine_n)?;
    ((coarse - fine).abs() < 1e-6 * (1. + fine.abs())).then_some(fine)
}
