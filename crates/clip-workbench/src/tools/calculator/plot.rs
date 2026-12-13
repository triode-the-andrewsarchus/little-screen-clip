use super::{Result, check::value, expression::Expr};
use egui_plot::{Line, Plot};
mod snap;

pub struct Graph {
    domain: [f64; 2],
    range: [f64; 2],
    segments: Vec<Vec<[f64; 2]>>,
    targets: Vec<snap::Target>,
}
impl Graph {
    pub fn new(e: &Expr) -> Result<Self> {
        let domain = match e.1.as_slice() {
            [_, bounds] if bounds.0 == "list" => match bounds.1.as_slice() {
                [_, a, b] => [
                    value(a, "", 0.).ok_or("Invalid lower bound")?,
                    value(b, "", 0.).ok_or("Invalid upper bound")?,
                ],
                _ => return Err("Try plot sin(x) x=-pi..pi".into()),
            },
            [_] | [_, _] => [-10., 10.],
            _ => return Err("Plot one function at a time.".into()),
        };
        if domain[0] >= domain[1] || !(domain[1] - domain[0]).is_finite() {
            return Err("Enter an increasing, finite plot interval.".into());
        }
        let mut g = Self {
            domain,
            range: domain,
            segments: vec![],
            targets: vec![],
        };
        g.sample(e, domain);
        if g.segments.is_empty() {
            return Err("No real samples. Use one variable and elementary functions.".into());
        }
        Ok(g)
    }
    fn sample(&mut self, e: &Expr, range: [f64; 2]) {
        self.range = range;
        self.segments.clear();
        let mut line = Vec::<[f64; 2]>::new();
        for i in 0..=768 {
            let x = range[0] + (range[1] - range[0]) * (i as f64 / 768.);
            let y = value(&e.1[0], e.variable(), x);
            if y.is_none()
                || line
                    .last()
                    .is_some_and(|p| crosses_pole(&e.1[0], e.variable(), *p, x, y.unwrap()))
            {
                if line.len() > 1 {
                    self.segments.push(std::mem::take(&mut line))
                } else {
                    line.clear()
                }
            }
            if let Some(y) = y {
                line.push([x, y])
            }
        }
        if line.len() > 1 {
            self.segments.push(line)
        }
        self.targets.clear();
        for segment in &self.segments {
            snap::collect(
                segment,
                |x| value(&e.1[0], e.variable(), x),
                &mut self.targets,
            );
        }
    }
    pub fn show(&mut self, ui: &mut egui::Ui, e: &Expr, id: usize) {
        ui.small("Drag to pan  ·  Ctrl + scroll to zoom  ·  Double-click to reset");
        let plot = Plot::new(("calculator_plot", id))
            .height(230.)
            .default_x_bounds(self.domain[0], self.domain[1])
            .allow_scroll(false)
            .show_x(false)
            .show_y(false)
            .show_crosshair(false)
            .show(ui, |p| {
                let b = p.plot_bounds();
                let range = [b.min()[0], b.max()[0]];
                if range != self.range {
                    self.sample(e, range)
                }
                for s in &self.segments {
                    p.line(
                        Line::new(&e.1[0].0, s.clone())
                            .color(egui::Color32::from_rgb(44, 170, 217))
                            .width(2.),
                    );
                }
            });
        snap::overlay(ui, &plot, &self.targets, |x| {
            value(&e.1[0], e.variable(), x)
        });
    }
}
fn crosses_pole(f: &Expr, var: &str, [px, py]: [f64; 2], x: f64, y: f64) -> bool {
    py.signum() != y.signum()
        && value(f, var, (px + x) / 2.).is_none_or(|mid| mid.abs() > py.abs().max(y.abs()))
}
