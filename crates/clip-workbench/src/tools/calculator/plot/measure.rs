use super::{Curve, Expr, Graph, snap};
use egui::{Color32, Ui};
use egui_plot::{PlotPoint, PlotResponse};
use std::collections::BTreeMap;

pub fn bind(e: &Expr, var: &str, params: &mut BTreeMap<String, f64>) -> Expr {
    if e.1.is_empty()
        && e.0 != var
        && !matches!(e.0.as_str(), "pi" | "e")
        && e.0.starts_with(char::is_alphabetic)
    {
        let v = params.entry(e.0.clone()).or_insert(1.);
        return Expr(v.to_string(), vec![]);
    }
    Expr(
        e.0.clone(),
        e.1.iter().map(|child| bind(child, var, params)).collect(),
    )
}
impl Graph {
    pub(super) fn controls(&mut self, ui: &mut Ui) {
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            for (i, c) in self.curves.iter_mut().enumerate() {
                ui.push_id(i, |ui| {
                    for (name, v) in &mut c.params {
                        changed |= ui
                            .add(
                                egui::Slider::new(v, -10.0..=10.0)
                                    .text(egui::RichText::new(name).color(c.color))
                                    .clamping(egui::SliderClamping::Never),
                            )
                            .changed();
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
                c.bound = bind(&c.expr, &c.variable, &mut c.params);
            }
            self.sample(self.range);
        }
    }
    pub(super) fn measurements(
        &mut self,
        ui: &mut Ui,
        plot: &PlotResponse<()>,
        hovered: Option<f64>,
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
        for &x in &self.cursors {
            if let Some(v) = self.axes.x.project(x) {
                let px = t.position_from_point(&PlotPoint::new(v, 0.)).x;
                painter.vline(px, t.frame().y_range(), (1.5, Color32::ORANGE));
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
        for c in &self.curves {
            if let (Some(ya), Some(yb)) = (c.value(a), c.value(b)) {
                let area = area(c, a, b)
                    .map(snap::number)
                    .unwrap_or_else(|| "unresolved".into());
                ui.colored_label(
                    c.color,
                    format!(
                        "Δy {}    slope {}    signed area ≈ {area}",
                        snap::number(yb - ya),
                        snap::number((yb - ya) / (b - a))
                    ),
                );
            } else {
                ui.colored_label(c.color, "Undefined endpoint");
            }
        }
    }
}
fn area(c: &Curve, a: f64, b: f64) -> Option<f64> {
    let f = |x| c.value(x);
    let coarse = super::super::check::simpson(f, a, b, 128)?;
    let fine = super::super::check::simpson(f, a, b, 512)?;
    ((coarse - fine).abs() < 1e-6 * (1. + fine.abs())).then_some(fine)
}
