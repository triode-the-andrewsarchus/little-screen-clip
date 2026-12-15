//! Bounded coordinate search. Every score uses the same spatial sweep
//! used by Graphs. The worker never edits the live design or its pin.
use super::super::{Curve, Model, Units, acoustics, simulation::Settings};
use super::{Geometry, Layout, Material, Project};
use crate::BackgroundJobs;
use egui::Ui;
use little_clip_core::jobs::task::Task;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

#[derive(Default, Clone, Copy, PartialEq)]
enum Goal {
    Low,
    Flat,
    Headroom,
    Quiet,
    #[default]
    Balanced,
}
#[derive(Clone, Copy, PartialEq)]
struct Options {
    goal: Goal,
    low: f64,
    high: f64,
    panels: bool,
    duct: bool,
    lining: bool,
    volume: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            goal: Goal::Balanced,
            low: 35.,
            high: 150.,
            panels: true,
            duct: true,
            lining: false,
            volume: false,
        }
    }
}
#[derive(Clone, Copy)]
struct Metrics {
    cutoff: f64,
    ripple: f64,
    mean: f64,
    travel: f64,
    air: f64,
}
impl Options {
    fn controls(&mut self, ui: &mut Ui, p: &Project) {
        ui.strong("Response target");
        ui.horizontal_wrapped(|ui| {
            for (goal, label) in [
                (Goal::Low, "Deeper"),
                (Goal::Balanced, "Balanced"),
                (Goal::Flat, "Flatter"),
                (Goal::Headroom, "Less excursion"),
            ] {
                ui.selectable_value(&mut self.goal, goal, label);
            }
            if p.vented {
                ui.selectable_value(&mut self.goal, Goal::Quiet, "Lower port speed");
            } else if self.goal == Goal::Quiet {
                self.goal = Goal::Balanced;
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Band");
            ui.add(
                egui::DragValue::new(&mut self.low)
                    .range(10.0..=250.)
                    .suffix(" Hz"),
            );
            ui.label("to");
            ui.add(
                egui::DragValue::new(&mut self.high)
                    .range(self.low + 10.0..=300.)
                    .suffix(" Hz"),
            );
        });
        self.high = self.high.max(self.low + 10.);
        ui.separator();
        ui.strong("Allow changes to");
        ui.checkbox(&mut self.panels, "Panel layout and openings");
        if p.vented {
            ui.checkbox(
                &mut self.duct,
                if p.fixed {
                    "Duct length and bends"
                } else {
                    "Tuning and bends"
                },
            );
        }
        ui.checkbox(&mut self.lining, "Lining depth and coverage")
            .on_hover_text("Uses polyester if the cabinet is bare.");
        if !p.fixed {
            ui.checkbox(&mut self.volume, "Net volume (±20%)");
        }
        ui.separator();
    }
    fn measure(self, c: &Curve) -> Metrics {
        let index = |hz| (acoustics::fraction(hz) * acoustics::N as f64).round() as usize;
        let band = &c.points[index(self.low)..=index(self.high)];
        let mean = band.iter().map(|p| p.db).sum::<f64>() / band.len() as f64;
        let variance = band.iter().map(|p| (p.db - mean).powi(2)).sum::<f64>() / band.len() as f64;
        let mut edge = acoustics::LOW;
        // First sustained entry into the pass band, relative to its mean.
        for window in c.points[..=index(self.high)].windows(6).enumerate() {
            edge = acoustics::freq(window.0 as f64 / acoustics::N as f64);
            if window.1.iter().all(|p| p.db >= mean - 3.) {
                break;
            }
        }
        Metrics {
            cutoff: edge,
            ripple: variance.sqrt(),
            mean,
            travel: c.peak,
            air: c.speed,
        }
    }
    fn cost(self, m: Metrics, base: Metrics, xmax: f64) -> f64 {
        let (bass, flat) = match self.goal {
            Goal::Low => (8., 0.4),
            Goal::Flat => (0.3, 3.),
            Goal::Balanced => (3., 1.5),
            Goal::Headroom | Goal::Quiet => (1., 0.8),
        };
        let excess = |v: f64, b: f64| (v / b.max(0.01) - 1.).max(0.);
        let priority = match self.goal {
            Goal::Headroom => 12. * m.travel / base.travel.max(0.01),
            Goal::Quiet => 12. * m.air / base.air.max(0.01),
            _ => 0.,
        };
        priority
            + bass * (m.cutoff / self.low).log2()
            + flat * m.ripple
            + (base.mean - m.mean - 0.5).max(0.) * 2.
            + 4. * excess(m.travel, base.travel.max(xmax))
            + 3. * excess(m.air, base.air.max(0.05 * acoustics::SPEED))
    }
    fn candidates(self, p: Project, initial: &Project, round: usize) -> Vec<Project> {
        let step = [0.16, 0.075, 0.035][round];
        let mut list = vec![];
        if self.panels && p.interior.count == 0 && round == 0 {
            for layout in [
                Layout::Deflector,
                Layout::Partition,
                Layout::Dual,
                Layout::Maze,
            ] {
                let mut candidate = p;
                layout.install(&mut candidate, 1, 0.22);
                candidate.brace = p.brace;
                candidate.interior.bends = p.interior.bends;
                candidate.interior.turn = p.interior.turn;
                candidate.interior.rise = p.interior.rise;
                list.push(candidate);
            }
        }
        if self.duct && p.vented && round == 0 {
            alternate_routes(&mut list, p);
        }
        for d in [-step, step] {
            if self.panels {
                panel_trials(&mut list, p, d);
            }
            if self.duct && p.vented {
                duct_trials(&mut list, p, d);
            }
            if self.volume && !p.fixed {
                let net = (p.net * (1. + d))
                    .clamp(initial.net * 0.8, initial.net * 1.2)
                    .clamp(0.1, 5000.);
                list.push(Project { net, ..p });
            }
            if self.lining {
                lining_trials(&mut list, p, d);
            }
        }
        list.retain(|candidate| *candidate != p);
        list
    }
}
fn panel_trials(list: &mut Vec<Project>, p: Project, d: f64) {
    for i in 0..p.interior.count {
        let board = p.interior.panels[i];
        let mut moved = p;
        let axis = usize::from(
            (board.ends[0][0] - board.ends[1][0]).abs()
                > (board.ends[0][1] - board.ends[1][1]).abs(),
        );
        for pt in &mut moved.interior.panels[i].ends {
            pt[axis] = (pt[axis] + d * 0.5).clamp(0., 1.);
        }
        list.push(moved);
        let mut resized = p;
        let item = &mut resized.interior.panels[i];
        if board.gap > 0. {
            item.gap = (item.gap + d).clamp(0.08, 0.75);
        } else {
            let axis = 1 - axis;
            let end = if (0.001..0.999).contains(&item.ends[0][axis]) {
                0
            } else {
                1
            };
            item.ends[end][axis] = (item.ends[end][axis] + d).clamp(0., 1.);
        }
        list.push(resized);
    }
}
fn alternate_routes(list: &mut Vec<Project>, p: Project) {
    let Ok(size) = p.size() else { return };
    for bends in 0..=2 {
        if p.interior.bends == bends {
            continue;
        }
        let mut trial = p;
        let route = &mut trial.interior;
        route.bends = bends;
        if bends > 0 {
            route.turn = (size.length * 0.56)
                .min(size.depth * 0.79)
                .clamp(1., 10000.);
            route.rise = ((size.length - route.turn) * 0.6).clamp(1., 10000.);
        }
        list.push(trial);
    }
}
fn duct_trials(list: &mut Vec<Project>, p: Project, d: f64) {
    let mut tuned = p;
    if p.fixed {
        tuned.length = (p.length * (1. + d)).clamp(p.wall + 1., 10000.);
    } else {
        tuned.fb = (p.fb * (1. + d)).clamp(5., 300.);
    }
    list.push(tuned);
    if p.interior.bends > 0 {
        let mut trial = p;
        trial.interior.turn = (p.interior.turn * (1. + d)).clamp(1., 10000.);
        list.push(trial);
    }
    if p.interior.bends == 2 {
        let mut trial = p;
        trial.interior.rise = (p.interior.rise * (1. + d)).clamp(1., 10000.);
        list.push(trial);
    }
}
fn lining_trials(list: &mut Vec<Project>, p: Project, d: f64) {
    let mut trial = p;
    let l = &mut trial.interior.lining;
    if l.material == Material::Bare {
        l.material = Material::Polyester;
    }
    l.coverage = (l.coverage + d).clamp(0., 1.);
    list.push(trial);
    trial.interior.lining.thickness = (p.interior.lining.thickness * (1. + 2. * d)).clamp(1., 150.);
    list.push(trial);
}

#[derive(Clone, Copy, PartialEq)]
struct Request {
    base: Project,
    options: Options,
    settings: Settings,
}
struct Proposal {
    design: Project,
    curve: Curve,
    before: Metrics,
    after: Metrics,
    valid: usize,
}
type Outcome = Result<Proposal, String>;
impl Request {
    fn evaluate(&self, p: &Project, cancel: &AtomicBool) -> Result<Curve, String> {
        let size = p.size()?;
        let g = Geometry::new(p, size);
        let m = Model::new(p, size)?;
        m.spatial(p, &g, self.settings.angle, self.settings.q, cancel)
    }
    fn run(self, cancel: &AtomicBool, progress: &AtomicUsize) -> Outcome {
        let options = self.options;
        let curve = self.evaluate(&self.base, cancel)?;
        let before = options.measure(&curve);
        let mut best = Proposal {
            design: self.base,
            curve,
            before,
            after: before,
            valid: 0,
        };
        let cost = |m| options.cost(m, before, self.base.driver.xmax);
        for round in 0..3 {
            for p in options.candidates(best.design, &self.base, round) {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Cancelled".into());
                }
                progress.fetch_add(1, Ordering::Relaxed);
                let Ok(curve) = self.evaluate(&p, cancel) else {
                    continue;
                };
                best.valid += 1;
                let m = options.measure(&curve);
                if cost(m) + 1e-5 < cost(best.after) {
                    best.design = p;
                    best.curve = curve;
                    best.after = m;
                }
            }
        }
        if best.valid == 0 {
            return Err(
                "No valid alternatives. Check the layout or enable another variable.".into(),
            );
        }
        Ok(best)
    }
}

#[derive(Default)]
pub(super) struct Search {
    options: Options,
    request: Option<Request>,
    task: Option<Task<Outcome>>,
    progress: Arc<AtomicUsize>,
    result: Option<Outcome>,
}
impl Search {
    pub fn sync(&mut self, ui: &Ui, p: Project, settings: Settings) {
        let req = Request {
            base: p,
            options: self.options,
            settings,
        };
        if self.request != Some(req) {
            self.request = Some(req);
            self.task = None;
            self.result = None;
        }
        if let Some(result) = self.task.as_ref().and_then(Task::poll) {
            self.result = Some(result.unwrap_or_else(|err| Err(err.to_string())));
            self.task = None;
        }
        if self.task.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(80));
        }
    }
    pub fn proposal(&self) -> Option<Project> {
        self.preview()?;
        Some(self.result.as_ref()?.as_ref().ok()?.design)
    }
    pub fn preview(&self) -> Option<&Curve> {
        let best = self.result.as_ref()?.as_ref().ok()?;
        (best.design != self.request?.base).then_some(&best.curve)
    }
    pub fn controls(&mut self, ui: &mut Ui, p: &mut Project, settings: Settings, u: Units) {
        self.options.controls(ui, p);
        self.sync(ui, *p, settings);
        ui.horizontal_wrapped(|ui| {
            if self.task.is_some() {
                if ui
                    .button(format!(
                        "Stop · {} tried",
                        self.progress.load(Ordering::Relaxed)
                    ))
                    .clicked()
                {
                    self.task = None;
                }
            } else if ui
                .add_enabled(
                    self.options.panels
                        || self.options.lining
                        || (p.vented && self.options.duct)
                        || (!p.fixed && self.options.volume),
                    egui::Button::new("Optimize response"),
                )
                .clicked()
            {
                self.result = None;
                self.progress = Arc::default();
                let counter = self.progress.clone();
                let req = Request {
                    base: *p,
                    options: self.options,
                    settings,
                };
                self.task = Some(Task::start_unbounded(
                    BackgroundJobs::global(),
                    move |cancel| req.run(cancel, &counter),
                ));
                ui.ctx().request_repaint();
            }
            if self.result.is_some() && ui.button("Discard").clicked() {
                self.result = None;
            }
        });
        match &self.result {
            Some(Ok(best)) => best.show(ui, p, u),
            Some(Err(e)) => {
                ui.colored_label(ui.visuals().warn_fg_color, e);
            }
            _ => {
                ui.weak("Compares nearby designs at the same input power. The band sets the reference level for bass extension and ripple.");
            }
        }
    }
}
impl Proposal {
    fn show(&self, ui: &mut Ui, p: &mut Project, u: Units) {
        if self.design == *p {
            ui.label(format!("No improvement in {} valid trials.", self.valid));
            return;
        }
        ui.horizontal(|ui| {
            if ui.button("Apply design").clicked() {
                *p = self.design;
            }
            ui.weak(format!("{} valid trials", self.valid));
        });
        let (a, b) = (self.before, self.after);
        if b.travel > p.driver.xmax {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!(
                    "Over Xmax · reduce to ≈ {:.1} W",
                    self.curve.excursion_power()
                ),
            );
        }
        if b.air > acoustics::SPEED * 0.05 {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Check port noise above Mach 0.05",
            );
        }
        egui::Grid::new("optimizer_change")
            .spacing(egui::vec2(8., 4.))
            .striped(true)
            .show(ui, |ui| {
                ui.weak("Metric");
                ui.weak("Current");
                ui.weak("Proposed");
                ui.end_row();
                for (label, old, new) in [
                    (
                        "Band −3 dB",
                        format!("{:.1} Hz", a.cutoff),
                        format!("{:.1} Hz", b.cutoff),
                    ),
                    (
                        "Ripple RMS",
                        format!("{:.2} dB", a.ripple),
                        format!("{:.2} dB", b.ripple),
                    ),
                    ("Travel", u.length(a.travel), u.length(b.travel)),
                    (
                        "Port peak",
                        format!("{:.1} m/s", a.air),
                        format!("{:.1} m/s", b.air),
                    ),
                ] {
                    ui.label(label);
                    ui.monospace(old);
                    ui.monospace(new);
                    ui.end_row();
                }
            });
        let inside = self.design.interior;
        ui.label(format!("{} panels · {} bends", inside.count, inside.bends));
        if inside.lining != p.interior.lining {
            let l = inside.lining;
            ui.label(format!(
                "{:?} · {} · {:.0}%",
                l.material,
                u.length(l.thickness),
                l.coverage * 100.
            ));
        }
        if let Ok(s) = self.design.size() {
            ui.weak(format!(
                "{} net · {} depth",
                u.volume(s.net),
                u.length(s.depth)
            ));
            if self.design.vented {
                ui.weak(format!(
                    "{:.1} Hz tuning · {} port",
                    s.fb,
                    u.length(s.length)
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn target_changes_the_preferred_tradeoff() {
        let mut options = Options::default();
        let deeper = Metrics {
            cutoff: 27.,
            ripple: 1.6,
            mean: 0.,
            travel: 3.,
            air: 9.,
        };
        let flatter = Metrics {
            cutoff: 35.,
            ripple: 0.6,
            ..deeper
        };
        for (goal, prefer_deep) in [(Goal::Low, true), (Goal::Flat, false)] {
            options.goal = goal;
            assert_eq!(
                options.cost(deeper, flatter, 4.) < options.cost(flatter, flatter, 4.),
                prefer_deep
            );
        }
    }
    #[test]
    fn search_preserves_locks_and_reproduces_the_proposed_curve() {
        let base = Project::default();
        let options = Options {
            panels: false,
            high: 300.,
            goal: Goal::Flat,
            ..Default::default()
        };
        let req = Request {
            options,
            base,
            settings: Settings::default(),
        };
        let count = AtomicUsize::new(0);
        let best = req.run(&false.into(), &count).unwrap();
        assert!(best.valid > 0);
        assert!(
            options.cost(best.after, best.before, base.driver.xmax)
                <= options.cost(best.before, best.before, base.driver.xmax)
        );
        let mut locked = best.design;
        locked.fb = base.fb;
        locked.interior.bends = base.interior.bends;
        locked.interior.turn = base.interior.turn;
        locked.interior.rise = base.interior.rise;
        assert_eq!(locked, base);
        let check = req.evaluate(&best.design, &false.into()).unwrap();
        assert!((options.measure(&check).ripple - best.after.ripple).abs() < 1e-9);
        assert!(req.run(&true.into(), &count).is_err());
    }
}
