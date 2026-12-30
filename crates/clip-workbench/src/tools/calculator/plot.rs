use super::{Result, check::value, expression::Expr};
use egui_plot::{Line, Plot};
use little_clip_core::{
    BackgroundJobs,
    jobs::{JobError, task::Task},
};
mod measure;
mod parametric;
mod polar;
mod scale;
mod snap;
mod surface3d;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

pub(super) fn has_loop_op(e: &Expr) -> bool {
    matches!(e.0.as_str(), "sum" | "product") || e.1.iter().any(has_loop_op)
}

pub(super) fn overlay_command(text: &str) -> Option<&str> {
    let text = text.trim();
    let end = text.find([' ', '\t', '(']).unwrap_or(text.len());
    if !text[..end].eq_ignore_ascii_case("onplot") {
        return None;
    }
    let rest = &text[end..];
    Some(
        rest.strip_prefix('(')
            .and_then(|s| s.strip_suffix(')'))
            .unwrap_or(rest)
            .trim(),
    )
}

pub(super) fn overlay_args(body: &str) -> Result<(Option<usize>, &str)> {
    let (first, rest) = body.split_at(body.find([',', ' ', '\t']).unwrap_or(body.len()));
    let number = first.strip_prefix('#').unwrap_or(first);
    let explicit = first.starts_with('#')
        || (rest.trim_start().starts_with(',')
            && !number.is_empty()
            && number.bytes().all(|b| b.is_ascii_digit()));
    let (id, function) = if explicit && !rest.is_empty() {
        let rest = rest.trim_start();
        (
            Some(
                number
                    .parse()
                    .map_err(|_| "Use a plot number such as #2.")?,
            ),
            rest.strip_prefix(',').unwrap_or(rest).trim(),
        )
    } else {
        (None, body)
    };
    if function.is_empty() || function.contains("..") {
        return Err("Use onplot cos(x) or onplot #2, cos(x). The plot supplies the range.".into());
    }
    Ok((id, function))
}

#[derive(Clone)]
struct Curve {
    expr: Expr,
    bound: Expr,
    params: std::collections::BTreeMap<String, f64>,
    variable: String,
    color: egui::Color32,
    data: Arc<Samples>,
    area: Option<([f64; 2], Option<f64>)>,
}
#[derive(Default)]
struct Samples {
    segments: Vec<Vec<[f64; 2]>>,
    targets: Vec<snap::Target>,
}
pub(super) fn curve_color(index: usize) -> egui::Color32 {
    match index {
        0 => egui::Color32::from_rgb(44, 170, 217),
        1 => egui::Color32::from_rgb(236, 142, 51),
        2 => egui::Color32::from_rgb(164, 108, 226),
        _ => egui::ecolor::Hsva::new(
            (0.36 + (index - 3) as f32 * 0.618034).fract(),
            0.7,
            0.84,
            1.,
        )
        .into(),
    }
}

impl Curve {
    fn new(e: &Expr, index: usize) -> Self {
        let color = curve_color(index);
        let mut params = Default::default();
        let bound = measure::bind(&e.1[0], e.variable(), &mut params);
        Self {
            bound,
            params,
            expr: e.1[0].clone(),
            variable: e.variable().into(),
            color,
            data: Default::default(),
            area: None,
        }
    }
    fn value(&self, x: f64) -> Option<f64> {
        value(&self.bound, &self.variable, x)
    }
}

enum Refresh {
    Ready,
    Waiting,
    Running(Task<(Vec<Arc<Samples>>, Vec<snap::Target>)>),
    Failed(JobError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PlotKind {
    Cartesian,
    Parametric,
    Polar,
    Surface3D,
}

pub struct Graph {
    kind: PlotKind,
    measure: bool,
    cursors: Vec<f64>,
    domain: [f64; 2],
    range: [f64; 2],
    curves: Vec<Curve>,
    parametric: Vec<parametric::ParametricCurve>,
    polar: Vec<polar::PolarCurve>,
    surface3d: Option<surface3d::Surface3D>,
    intersections: Vec<snap::Target>,
    axes: scale::Axes,
    refresh: Refresh,
}
impl Clone for Graph {
    fn clone(&self) -> Self {
        Self {
            kind: self.kind,
            measure: self.measure,
            cursors: self.cursors.clone(),
            domain: self.domain,
            range: self.range,
            curves: self.curves.clone(),
            parametric: self.parametric.clone(),
            polar: self.polar.clone(),
            surface3d: self.surface3d.clone(),
            intersections: self.intersections.clone(),
            axes: self.axes,
            refresh: match self.refresh {
                Refresh::Ready => Refresh::Ready,
                _ => Refresh::Waiting,
            },
        }
    }
}
impl Graph {
    pub fn new(e: &Expr) -> Result<Self> {
        match e.0.as_str() {
            "plot_parametric" => {
                let c = parametric::ParametricCurve::new(e, 0)?;
                return Ok(Self {
                    kind: PlotKind::Parametric,
                    measure: false,
                    cursors: Vec::new(),
                    domain: c.domain,
                    range: c.domain,
                    curves: vec![],
                    parametric: vec![c],
                    polar: vec![],
                    surface3d: None,
                    intersections: vec![],
                    axes: Default::default(),
                    refresh: Refresh::Ready,
                });
            }
            "plot_polar" => {
                let c = polar::PolarCurve::new(e, 0)?;
                return Ok(Self {
                    kind: PlotKind::Polar,
                    measure: false,
                    cursors: Vec::new(),
                    domain: c.domain,
                    range: c.domain,
                    curves: vec![],
                    parametric: vec![],
                    polar: vec![c],
                    surface3d: None,
                    intersections: vec![],
                    axes: Default::default(),
                    refresh: Refresh::Ready,
                });
            }
            "plot3d" => {
                let s = surface3d::Surface3D::new(e)?;
                let domain = s.x_domain;
                return Ok(Self {
                    kind: PlotKind::Surface3D,
                    measure: false,
                    cursors: Vec::new(),
                    domain,
                    range: domain,
                    curves: vec![],
                    parametric: vec![],
                    polar: vec![],
                    surface3d: Some(s),
                    intersections: vec![],
                    axes: Default::default(),
                    refresh: Refresh::Ready,
                });
            }
            _ => {}
        }
        let domain = match e.1.as_slice() {
            [_, bounds] if bounds.0 == "list" => match bounds.1.as_slice() {
                [_, a, b] => [
                    value(a, "", 0.).ok_or("Invalid lower bound")?,
                    value(b, "", 0.).ok_or("Invalid upper bound")?,
                ],
                _ => return Err("Try plot sin(x) x=-pi..pi".into()),
            },
            [_] | [_, _] => [-std::f64::consts::PI, std::f64::consts::PI],
            _ => return Err("Plot one function at a time.".into()),
        };
        if domain[0] >= domain[1] || !(domain[1] - domain[0]).is_finite() {
            return Err("Enter an increasing, finite plot interval.".into());
        }
        let mut g = Self {
            kind: PlotKind::Cartesian,
            domain,
            measure: false,
            cursors: Vec::new(),
            range: domain,
            curves: vec![],
            parametric: vec![],
            polar: vec![],
            surface3d: None,
            intersections: vec![],
            axes: Default::default(),
            refresh: Refresh::Ready,
        };
        g.add(e)?;
        Ok(g)
    }
    pub(super) fn overlay_prefix(&self) -> Option<&'static str> {
        match self.kind {
            PlotKind::Cartesian => Some(""),
            PlotKind::Polar => Some("polar "),
            PlotKind::Parametric => Some("("),
            PlotKind::Surface3D => None,
        }
    }

    pub fn add(&mut self, e: &Expr) -> Result<()> {
        match (self.kind, e.0.as_str()) {
            (PlotKind::Parametric, "plot_parametric") => {
                let c = parametric::ParametricCurve::new(e, self.parametric.len())?;
                self.parametric.push(c);
                return Ok(());
            }
            (PlotKind::Polar, "plot_polar") => {
                let c = polar::PolarCurve::new(e, self.polar.len())?;
                self.polar.push(c);
                return Ok(());
            }
            (PlotKind::Cartesian, "plot") => {}
            _ => {
                return Err(
                    "Overlay type must match the target plot (Cartesian, parametric, or polar)."
                        .into(),
                );
            }
        }
        let mut curve = Curve::new(e, self.curves.len());
        let was_heavy = self.has_loops();
        let heavy = was_heavy || has_loop_op(&curve.bound);
        curve.sample(self.axes, self.range, heavy, &AtomicBool::new(false));
        if curve.data.segments.is_empty() {
            return Err(
                "No real samples in this view. Check the interval, axis scales and variable."
                    .into(),
            );
        }
        // Intersections require every curve to use the same X grid.
        if !matches!(self.refresh, Refresh::Ready)
            || (!self.curves.is_empty() && heavy != was_heavy)
        {
            self.refresh = Refresh::Waiting;
        } else {
            for other in &self.curves {
                snap::intersections(other, &curve, self.axes, &mut self.intersections);
            }
        }
        self.curves.push(curve);
        Ok(())
    }

    fn has_loops(&self) -> bool {
        self.curves.iter().any(|curve| has_loop_op(&curve.bound))
    }

    fn sample(&mut self, range: [f64; 2]) {
        self.range = range;
        if self.has_loops() {
            // Dropping the previous task cancels it. Keep the requested viewport
            // and current parameters even if the queue is temporarily full.
            self.refresh = Refresh::Waiting;
        } else {
            self.resample(false, &AtomicBool::new(false));
            self.refresh = Refresh::Ready;
        }
    }

    fn resample(&mut self, heavy: bool, cancelled: &AtomicBool) {
        self.intersections.clear();
        for curve in &mut self.curves {
            curve.sample(self.axes, self.range, heavy, cancelled);
        }
        for (i, curve) in self.curves.iter().enumerate() {
            for other in &self.curves[..i] {
                if cancelled.load(Ordering::Relaxed) {
                    return;
                }
                snap::intersections(other, curve, self.axes, &mut self.intersections);
            }
        }
    }

    fn poll_refresh(&mut self, pool: &BackgroundJobs) {
        match &self.refresh {
            Refresh::Waiting => {
                let mut graph = self.clone();
                self.refresh = Refresh::Running(Task::start_unbounded(pool, move |cancelled| {
                    graph.resample(true, cancelled);
                    let samples = graph.curves.into_iter().map(|curve| curve.data).collect();
                    (samples, graph.intersections)
                }));
            }
            Refresh::Running(job) => {
                let Some(result) = job.poll() else {
                    return;
                };
                self.refresh = match result {
                    Ok((samples, intersections)) => {
                        for (curve, data) in self.curves.iter_mut().zip(samples) {
                            curve.data = data;
                        }
                        self.intersections = intersections;
                        Refresh::Ready
                    }
                    Err(JobError::QueueFull) => Refresh::Waiting,
                    Err(error) => Refresh::Failed(error),
                };
            }
            _ => {}
        }
    }
}
impl Curve {
    fn denominator_gap(&self, axes: scale::Axes, lo: f64, hi: f64) -> bool {
        fn gap(e: &Expr, var: &str, a: f64, b: f64) -> bool {
            if e.0 == "/"
                && let [_, den] = e.1.as_slice()
            {
                let base = if den.0 == "^" && den.1.len() == 2 {
                    &den.1[0]
                } else {
                    den
                };
                if let (Some(l), Some(r)) = (value(base, var, a), value(base, var, b))
                    && l.signum() != r.signum()
                {
                    return true;
                }
            }
            e.1.iter().any(|c| gap(c, var, a, b))
        }
        axes.x
            .original(lo)
            .zip(axes.x.original(hi))
            .is_some_and(|(a, b)| gap(&self.bound, &self.variable, a, b))
    }
    fn sample(&mut self, axes: scale::Axes, range: [f64; 2], heavy: bool, cancelled: &AtomicBool) {
        let mut data = Samples::default();
        let f = |u| self.value(axes.x.original(u)?);
        let mut line = Vec::<[f64; 2]>::new();
        let steps = if heavy { 192 } else { 768 };
        for i in 0..=steps {
            if cancelled.load(Ordering::Relaxed) {
                return;
            }
            let x = range[0] + (range[1] - range[0]) * (i as f64 / steps as f64);
            let y = f(x).filter(|&v| axes.y.project(v).is_some());
            if y.is_none()
                || line.last().is_some_and(|p| {
                    crosses_pole(f, *p, x, y.unwrap()) || self.denominator_gap(axes, p[0], x)
                })
            {
                if line.len() > 1 {
                    data.segments.push(std::mem::take(&mut line))
                } else {
                    line.clear()
                }
            }
            if let Some(y) = y {
                line.push([x, y])
            }
        }
        if line.len() > 1 {
            data.segments.push(line)
        }

        // Sample uniformly in screen X, detect features at the original Y,
        // then project Y so a log axis never treats y=1 as a zero.
        for segment in &mut data.segments {
            snap::collect(segment, f, &mut data.targets);
            for point in segment {
                point[1] = axes.y.project(point[1]).unwrap();
            }
        }
        self.data = Arc::new(data);
    }
}
impl Graph {
    pub fn show(&mut self, ui: &mut egui::Ui, id: usize, generation: u64) {
        match self.kind {
            PlotKind::Parametric => {
                parametric::show(ui, &mut self.parametric, id, generation);
                return;
            }
            PlotKind::Polar => {
                polar::show(ui, &mut self.polar, id, generation);
                return;
            }
            PlotKind::Surface3D => {
                if let Some(s) = &mut self.surface3d {
                    s.show(ui);
                }
                return;
            }
            PlotKind::Cartesian => {}
        }
        self.poll_refresh(BackgroundJobs::global());
        // Resolve once per curve in the current appearance. Markers, probe,
        // controls and labels must agree even when the user changes theme.
        let inks: Vec<_> = self
            .curves
            .iter()
            .map(|c| crate::tools::view::trace_color(ui, c.color))
            .collect();
        let reset = ui
            .horizontal_wrapped(|ui| {
                self.controls(ui, &inks);
                let reset = self.axes.menu(ui, self.domain);
                if self.curves.len() > 1 {
                    for (c, &ink) in self.curves.iter().zip(&inks) {
                        ui.colored_label(
                            ink,
                            egui::RichText::new(c.expr.source()).monospace().strong(),
                        );
                    }
                }
                reset
            })
            .inner;
        let domain = self.axes.x.domain(self.domain).unwrap_or(self.domain);
        if reset {
            self.sample(domain);
        }

        let plot = Plot::new(("calculator_plot", generation, id))
            .grid_spacing(22.0..=330.0)
            .grid_color(ui.visuals().text_color().gamma_multiply(0.52))
            .height((ui.clip_rect().height() * 0.61).clamp(215., 525.))
            .default_x_bounds(domain[0], domain[1])
            .allow_scroll(false)
            .show_x(false)
            .show_y(false)
            .show_crosshair(false);
        let plot = if reset { plot.reset() } else { plot };
        let mut next_range = None;
        let plot = self.axes.format(plot).show(ui, |p| {
            scale::wheel(p);
            let b = p.plot_bounds();
            let range = [b.min()[0], b.max()[0]];
            if range != self.range {
                next_range = Some(range);
            }
            if !matches!(self.refresh, Refresh::Ready) {
                return;
            }
            for (curve, &ink) in self.curves.iter().zip(&inks) {
                for segment in &curve.data.segments {
                    p.line(Line::new("", segment.clone()).color(ink).width(2.));
                }
            }
        });
        if let Some(range) = next_range {
            self.sample(range);
        }
        match &self.refresh {
            Refresh::Ready => {}
            Refresh::Failed(error) => {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    format!("Plot update failed. {error}"),
                );
                if ui.button("Retry plot update").clicked() {
                    self.refresh = Refresh::Waiting;
                    ui.ctx().request_repaint();
                }
                return;
            }
            Refresh::Waiting | Refresh::Running(_) => {
                ui.ctx().request_repaint_after(Duration::from_millis(25));
                ui.painter().text(
                    plot.transform.frame().center(),
                    egui::Align2::CENTER_CENTER,
                    "Updating plot…",
                    egui::FontId::proportional(15.),
                    ui.visuals().text_color(),
                );
                return;
            }
        }
        if self
            .curves
            .iter()
            .all(|curve| curve.data.segments.is_empty())
        {
            ui.painter().text(
                plot.transform.frame().center(),
                egui::Align2::CENTER_CENTER,
                "No values in this view",
                egui::FontId::proportional(15.),
                ui.visuals().text_color(),
            );
        }
        let hovered = snap::overlay(ui, &plot, self, &inks);
        self.measurements(ui, &plot, hovered, &inks);
    }
}

#[cfg(test)]
mod special_plot_tests {
    use super::*;
    use crate::tools::calculator::expression::Scope;

    #[test]
    fn named_surface_bounds_and_polar_variables_are_bound_before_the_formula() {
        let mut scope = Scope::default();
        scope.vars.insert("x".into(), "3".into());
        let polar = scope.compile("plot polar cos(x), x=0..pi").unwrap();
        assert_eq!(polar.expr.source(), "plot_polar(cos(x),[x,0,pi])");
        let surface = scope.compile("plot3d x+y, y=5..10").unwrap();
        assert_eq!(surface.expr.source(), "plot3d((x+y),[x,(-pi),pi],[y,5,10])");
        let reversed = scope.compile("plot3d x+y, y=5..10, x=-1..1").unwrap();
        assert_eq!(reversed.expr.source(), "plot3d((x+y),[x,(-1),1],[y,5,10])");
        assert!(
            Graph::new(&surface.expr)
                .unwrap()
                .overlay_prefix()
                .is_none()
        );
        for text in [
            "plot3d x+y, z=1..3",
            "plot3d x+y, x=1..3, x=4..5",
            "plot3d x+y, x=1..2, y=1..2, y=1..2",
            "plot polar 1, t=0..1, x=0..1",
        ] {
            assert!(scope.compile(text).is_err(), "{text}");
        }
    }

    #[test]
    fn graph_angles_use_radians_and_ranges_resolve_saved_bounds() {
        let mut scope = Scope::default();
        scope.vars.insert("end".into(), "180".into());
        scope.vars.insert("s".into(), "5".into());
        let polar = scope.compile("plot polar cos(θ°), θ=0..end").unwrap();
        let graph = Graph::new(&polar.expr).unwrap();
        let curve = &graph.polar[0];
        assert!(curve.params.is_empty());
        assert_eq!(curve.domain, [0., 180.]);
        assert_eq!(value(&curve.r_expr, "theta", 180.), Some(-1.));
        let arc = scope.compile("plot polar 1, theta=0°..180°").unwrap();
        assert_eq!(
            Graph::new(&arc.expr).unwrap().polar[0].domain,
            [0., std::f64::consts::PI]
        );
        let pair = scope.compile("plot (2 s,s^2), s=0..2").unwrap();
        assert_eq!(value(&pair.expr.1[0], "s", 2.), Some(4.));
        for formula in [
            scope.compile("plot3d sin(x°)*cos(y)").unwrap(),
            super::super::latex::compile(r"plot3d \sin(x^{\circ})\cos(y)", &scope).unwrap(),
        ] {
            assert!(!formula.expr.source().contains("unit__"));
            assert!(Graph::new(&formula.expr).is_ok());
        }
    }

    #[test]
    fn overlays_reuse_the_selected_range_and_binding_in_both_modes() {
        let mut calc = super::super::Calculator::default();
        calc.scope.vars.insert("u".into(), "3".into());
        for text in [
            "plot (u,u^2), u=0..1",
            "plot polar 1, u=0..pi",
            "onplot #1, (u,u)",
            r"$onplot #1, (\cos(u),\sin(u))$",
            "onplot #2, polar 2",
            r"$onplot #2, polar 1+\cos(u)$",
        ] {
            calc.prompt = text.into();
            if text == "onplot #1, (u,u)" {
                let preview = calc.current_plain_interpretation();
                assert_eq!(preview.expanded.as_deref(), Some("Plot #1 + (u,u)"));
            }
            calc.submit().unwrap_or_else(|err| panic!("{text}: {err}"));
        }
        for row in &calc.tape[2..4] {
            let graph = row.graph.as_ref().unwrap();
            let added = &graph.parametric[1];
            assert_eq!(added.domain, [0., 1.]);
            assert_eq!(added.variable, "u");
            assert!(added.x_expr.has_free("u") && added.y_expr.has_free("u"));
            assert!(added.params.is_empty());
        }
        for row in &calc.tape[4..6] {
            let graph = row.graph.as_ref().unwrap();
            let added = &graph.polar[1];
            assert_eq!(added.domain, [0., std::f64::consts::PI]);
            assert_eq!(added.variable, "u");
            assert!(added.params.is_empty());
        }
        assert!(
            calc.tape[5].graph.as_ref().unwrap().polar[1]
                .r_expr
                .has_free("u")
        );
        calc.prompt = "onplot #1, (u,u), u=0..2".into();
        assert!(calc.submit().is_err());
    }

    #[test]
    fn parametric_polar_and_3d_plots_parse_and_build() {
        let scope = Scope::default();

        let param = scope
            .compile("plot (a*cos(t), b*sin(t)), t=0..2*pi")
            .unwrap();
        assert_eq!(param.expr.0, "plot_parametric");
        let pg = Graph::new(&param.expr).unwrap();
        assert_eq!(pg.kind, PlotKind::Parametric);
        assert_eq!(pg.parametric[0].params.len(), 2);

        let polar1 = scope.compile("plot polar 1 + a*cos(theta)").unwrap();
        assert_eq!(polar1.expr.0, "plot_polar");
        let rg = Graph::new(&polar1.expr).unwrap();
        assert_eq!(rg.kind, PlotKind::Polar);
        assert!(rg.polar[0].params.contains_key("a"));

        let polar2 = scope.compile("plot r = 2*sin(theta)").unwrap();
        assert_eq!(polar2.expr.0, "plot_polar");
        assert!(Graph::new(&polar2.expr).is_ok());

        let surf1 = scope.compile("plot3d sin(x)*cos(y)").unwrap();
        assert_eq!(surf1.expr.0, "plot3d");
        let sg = Graph::new(&surf1.expr).unwrap();
        assert_eq!(sg.kind, PlotKind::Surface3D);

        let surf2 = scope
            .compile("plot z = x^2 - y^2, x=-2..2, y=-2..2")
            .unwrap();
        assert_eq!(surf2.expr.0, "plot3d");
        let sg2 = Graph::new(&surf2.expr).unwrap();
        assert_eq!(sg2.surface3d.unwrap().x_domain, [-2.0, 2.0]);
    }
}
fn crosses_pole(f: impl Fn(f64) -> Option<f64>, [px, py]: [f64; 2], x: f64, y: f64) -> bool {
    if py != 0. && y != 0. && py.signum() != y.signum() && snap::bisect(px, x, py, y, &f).is_none()
    {
        return true;
    }
    // Follow the larger half of a suspicious jump. Smooth steep edges shrink
    // under subdivision, while a step or a pole retains a finite gap.
    let (mut left, mut right, mut a, mut b) = (px, x, py, y);
    let initial = (y - py).abs();
    for depth in 0..10 {
        let mid = left.midpoint(right);
        let Some(v) = f(mid) else { return true };
        let l = (v - a).abs();
        let r = (v - b).abs();
        if depth == 0 && l.max(r) <= initial * 0.85 {
            return false;
        }
        if l > r {
            right = mid;
            b = v;
        } else {
            left = mid;
            a = v;
        }
    }
    (b - a).abs() > initial * 0.5 && (b - a).abs() > 1e-12
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::calculator::expression::Scope;
    #[test]
    fn overlays_stack_and_can_branch_from_an_earlier_plot() {
        let mut calc = super::super::Calculator {
            prompt: "onplot sin(x)".into(),
            ..Default::default()
        };
        assert!(calc.submit().is_err());
        for text in [
            "plot sin(x) x=-8..9",
            "onplot cos(x)",
            "onplot x^2",
            "onplot #1, x",
            "onplot(2, 2*x)",
            r"$onplot #2, \sin(x)$",
            r"\[onplot #1, x^{3}\]",
        ] {
            calc.prompt = text.into();
            calc.submit().unwrap_or_else(|e| panic!("{text}: {e}"));
        }
        for (row, count) in calc.tape.iter().zip([1, 2, 3, 2, 3, 3, 2]) {
            let g = row.graph.as_ref().unwrap();
            assert_eq!(g.domain, [-8., 9.]);
            assert_eq!(g.curves.len(), count);
            for (idx, c) in g.curves.iter().enumerate() {
                assert!(g.curves[..idx].iter().all(|other| other.color != c.color));
            }
        }
        for command in ["onplot #99 x", "onplot #0 x"] {
            calc.prompt = command.into();
            assert!(calc.submit().is_err());
        }
    }
    #[test]
    fn saturated_queue_and_overlay_retry_the_latest_parameters() {
        let jobs = BackgroundJobs::new(1, 1);
        let (started, running) = std::sync::mpsc::channel();
        let (release, wait) = std::sync::mpsc::channel();
        let timeout = Duration::from_secs(5);
        let _first = jobs.submit(Duration::MAX, move || {
            started.send(()).unwrap();
            wait.recv_timeout(timeout).unwrap();
        });
        running.recv_timeout(timeout).unwrap();
        let _queued = jobs.submit(Duration::MAX, || ());
        let scope = Scope::default();
        let input = super::super::latex::compile(r"plot \sum_{i=1}^2 a x", &scope).unwrap();
        let mut graph = Graph::new(&input.expr).unwrap();
        let curve = &mut graph.curves[0];
        curve.params.insert("a".into(), 3.);
        curve.bound = measure::bind(&curve.expr, &curve.variable, &mut curve.params);
        graph.sample([-1., 1.]);
        graph.poll_refresh(&jobs);
        graph.poll_refresh(&jobs);
        assert!(matches!(graph.refresh, Refresh::Waiting));
        let mut overlay = graph.clone();
        overlay.add(&scope.compile("plot 1").unwrap().expr).unwrap();
        release.send(()).unwrap();
        let start = std::time::Instant::now();
        for pending in [&mut graph, &mut overlay] {
            while !matches!(pending.refresh, Refresh::Ready) {
                assert!(start.elapsed() < timeout);
                pending.poll_refresh(&jobs);
                std::thread::yield_now();
            }
            assert_eq!(pending.curves[0].data.segments[0][0], [-1., -6.]);
        }
        assert_eq!(overlay.intersections.len(), 1);
        overlay.refresh =
            Refresh::Running(Task::start_unbounded(&jobs, |_| panic!("failed sample")));
        while matches!(overlay.refresh, Refresh::Running(_)) {
            assert!(start.elapsed() < timeout);
            overlay.poll_refresh(&jobs);
            std::thread::yield_now();
        }
        assert!(matches!(
            overlay.refresh,
            Refresh::Failed(JobError::Panicked)
        ));
    }
    #[test]
    fn offset_poles_break_lines_but_roots_do_not() {
        let scope = Scope::default();
        for (text, count) in [
            ("plot 1/(x-0.001)", 2),
            ("plot x-0.001", 1),
            ("plot sin(x)", 1),
        ] {
            let g = Graph::new(&scope.compile(text).unwrap().expr).unwrap();
            assert_eq!(g.curves[0].data.segments.len(), count, "{text}");
        }
    }
    #[test]
    fn discontinuity_and_parameter_regressions() {
        for (text, min) in [
            ("plot tan(x)", 3),
            ("plot floor(x)", 7),
            ("plot 1/x", 2),
            ("plot 1/(x-0.001)^2", 2),
        ] {
            let g = Graph::new(&Scope::default().compile(text).unwrap().expr).unwrap();
            assert!(g.curves[0].data.segments.len() >= min, "{text}");
        }
        let g = Graph::new(&Scope::default().compile("plot a*sin(b*x)").unwrap().expr).unwrap();
        assert_eq!(g.curves[0].params.len(), 2);
    }
    #[test]
    fn implicit_and_explicit_bounds() {
        let scope = Scope::default();
        for s in ["plot sin(x)", "plot t^2", "plot 3", "plot(sin(x))"] {
            let e = scope
                .compile(s)
                .unwrap_or_else(|err| panic!("{s}: {err}"))
                .expr;
            let g = Graph::new(&e).unwrap_or_else(|err| panic!("{s}: {err}"));
            assert_eq!(g.domain, [-std::f64::consts::PI, std::f64::consts::PI]);
        }
        let g = Graph::new(&scope.compile("plot sin(x) x=-2..7").unwrap().expr).unwrap();
        assert_eq!(g.domain, [-2., 7.]);
        assert!(scope.compile("plot sin(x), x=1").is_err());
    }

    #[test]
    fn piecewise_and_sum_plots_preserve_reserved_atoms_and_loop_vars() {
        let scope = Scope::default();

        let pw = crate::tools::calculator::latex::compile(
            r"plot \begin{cases} x^2 & x \ge 0 \\ -x & \text{otherwise} \end{cases}",
            &scope,
        )
        .unwrap();
        let g_pw = Graph::new(&pw.expr).unwrap();
        assert!(g_pw.curves[0].params.is_empty());
        assert_eq!(g_pw.curves[0].value(-2.0), Some(2.0));
        assert_eq!(g_pw.curves[0].value(3.0), Some(9.0));

        let sum_e =
            crate::tools::calculator::latex::compile(r"plot \sum_{k=1}^4 \frac{x^k}{k}", &scope)
                .unwrap();
        let g_sum = Graph::new(&sum_e.expr).unwrap();
        assert!(g_sum.curves[0].params.is_empty());
        let expected = 1.0 + 0.5 + 1.0 / 3.0 + 0.25;
        assert!((g_sum.curves[0].value(1.0).unwrap() - expected).abs() < 1e-12);

        let mixed =
            crate::tools::calculator::latex::compile(r"plot a \cdot \sum_{k=1}^3 k x", &scope)
                .unwrap();
        let g_mixed = Graph::new(&mixed.expr).unwrap();
        let keys: Vec<&str> = g_mixed.curves[0]
            .params
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys, ["a"]);
        assert!(has_loop_op(&g_sum.curves[0].bound));
        assert!(!has_loop_op(&g_pw.curves[0].bound));
    }
}
