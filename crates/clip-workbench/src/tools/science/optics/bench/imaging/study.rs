mod search;
mod variables;
use super::{
    super::{Project, view},
    plots::{AQUA, Chart, GOLD},
};
use crate::BackgroundJobs;
use egui::{DragValue, Ui};
use little_clip_core::jobs::task::Task;
use search::Report;
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use variables::Variable;

#[derive(Clone, PartialEq)]
struct Options {
    tolerance: bool,
    iterations: usize,
    edge: f64,
    color: f64,
    distortion: f64,
    min_light: f64,
    length: Option<f64>,
    scale: Option<f64>,
    fnumber: Option<f64>,
    trials: usize,
    seed: u64,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            tolerance: false,
            iterations: 24,
            edge: 0.6,
            color: 0.4,
            distortion: 10.,
            min_light: 0.9,
            length: None,
            scale: None,
            fnumber: None,
            trials: 250,
            seed: 42,
        }
    }
}
#[derive(Default)]
pub(in super::super) struct Study {
    original: Option<Project>,
    vars: Vec<Variable>,
    options: Options,
    job: Option<Task<Result<Report, String>>>,
    progress: Arc<AtomicUsize>,
    report: Option<Report>,
    error: Option<String>,
    candidate: bool,
    limit: f64,
}
impl Study {
    pub fn config(&mut self, ui: &mut Ui, p: &Project, tolerance: bool) {
        if self.original.as_ref() != Some(p) || self.options.tolerance != tolerance {
            *self = Self {
                original: Some(p.clone()),
                vars: Variable::list(p, tolerance),
                options: Options {
                    tolerance,
                    ..Default::default()
                },
                limit: 100.,
                ..Default::default()
            };
        }
        self.run_controls(ui, p, tolerance);
        ui.separator();
        let old = self.options.clone();
        ui.add_enabled_ui(self.job.is_none(), |ui| {
            if tolerance {
                ui.strong("Independent uniform errors");
                ui.horizontal(|ui| {
                    ui.label("Trials");
                    ui.add(DragValue::new(&mut self.options.trials).range(10..=5000));
                    ui.label("Seed");
                    ui.add(DragValue::new(&mut self.options.seed));
                });
                ui.horizontal(|ui| {
                    ui.label("Pass below");
                    ui.add(
                        DragValue::new(&mut self.limit)
                            .range(0.01..=50000.)
                            .suffix(" µm"),
                    );
                });
                ui.weak(
                    "Worst RMS radius across five field points. Invalid builds count as failures.",
                );
            } else {
                self.options.targets(ui);
            }
            ui.separator();
            ui.strong(if tolerance {
                "Tolerance ±"
            } else {
                "Adjust within ±"
            });
            ui.weak("Unchecked values stay fixed.");
            let mut previous = usize::MAX;
            let mut changed = false;
            for v in &mut self.vars {
                let name = v.name();
                if v.part != previous {
                    previous = v.part;
                    ui.strong(format!("{}   {}", v.part + 1, p.scene[v.part].name()));
                }
                ui.horizontal(|ui| {
                    changed |= ui.checkbox(&mut v.enabled, name).changed();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let speed = (v.extent * 0.02).max(0.000001);
                        changed |= ui
                            .add_enabled(
                                v.enabled,
                                DragValue::new(&mut v.extent)
                                    .range(0.000001..=20000.)
                                    .speed(speed)
                                    .max_decimals(6),
                            )
                            .changed();
                    });
                });
            }
            if changed || old != self.options {
                self.report = None;
                self.error = None;
            }
        });
    }
    fn run_controls(&mut self, ui: &mut Ui, p: &Project, tolerance: bool) {
        let active = self.vars.iter().filter(|v| v.enabled).count();
        if let Some(job) = &self.job {
            if let Some(r) = job.poll() {
                self.job = None;
                match r.map_err(|e| e.to_string()).and_then(|r| r) {
                    Ok(report) => {
                        self.report = Some(report);
                        self.candidate = true;
                    }
                    Err(e) => self.error = Some(e),
                }
            } else {
                ui.ctx().request_repaint_after(Duration::from_millis(25));
                ui.horizontal(|ui| {
                    if ui.button("Stop").clicked() {
                        self.job = None;
                    }
                    ui.weak(format!(
                        "{} evaluations",
                        self.progress.load(Ordering::Relaxed)
                    ));
                });
            }
        } else if view::primary(
            ui,
            if tolerance {
                "Run tolerances"
            } else {
                "Optimize"
            },
            active > 0,
        ) {
            self.start(p);
        }
        if let Some(e) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, e);
        }
    }
    fn start(&mut self, p: &Project) {
        self.report = None;
        self.error = None;
        let original = p.clone();
        let vars = self
            .vars
            .iter()
            .copied()
            .filter(|v| v.enabled)
            .collect::<Vec<_>>();
        let options = self.options.clone();
        self.progress = Arc::default();
        let progress = self.progress.clone();
        self.job = Some(Task::start_unbounded(
            BackgroundJobs::global(),
            move |stop| search::run(&original, &vars, &options, stop, &progress),
        ));
    }
    pub fn review(&mut self, ui: &mut Ui, h: f32) -> Option<Project> {
        let Some(r) = &self.report else {
            ui.weak("The study uses the nominal source plane at center, ±50% and ±100% vertical field. Review the result before applying changes.");
            return None;
        };
        let tolerance = self.options.tolerance;
        let mut apply = false;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Plate preview");
            ui.selectable_value(&mut self.candidate, false, "Current");
            ui.selectable_value(
                &mut self.candidate,
                true,
                if tolerance {
                    "Worst valid trial"
                } else {
                    "Proposal"
                },
            );
            if !tolerance {
                let changed = self.original.as_ref() != Some(&r.project);
                if changed {
                    apply = view::primary(ui, "Apply changes", true);
                } else {
                    ui.weak("No improvement within these bounds");
                }
            }
        });
        ui.columns(3, |cols| {
            compare(&mut cols[0], r);
            if tolerance {
                distribution(&mut cols[1], r, self.limit, h);
                cols[2].strong("Largest RMS change · one at a time");
                egui::ScrollArea::vertical()
                    .id_salt("rank")
                    .max_height(h - 36.)
                    .show(&mut cols[2], |ui| {
                        for (label, v) in &r.sensitivity {
                            metric(
                                ui,
                                label,
                                if v.is_finite() {
                                    format!("{v:.3} µm")
                                } else {
                                    "Invalid".into()
                                },
                            );
                        }
                    });
            } else {
                let _ = Chart {
                    title: "Weighted error · lower is better",
                    x: "Pass",
                    range: [0., (r.samples.len() - 1) as f64],
                    cursor: None,
                    lines: vec![(AQUA, r.samples.clone())],
                }
                .draw(&mut cols[1], h);
                cols[2].strong("Changed values");
                egui::ScrollArea::vertical()
                    .id_salt("changes")
                    .max_height(h - 36.)
                    .show(&mut cols[2], |ui| {
                        for &v in self.vars.iter().filter(|v| v.enabled) {
                            let a = v.value(self.original.as_ref().unwrap());
                            let b = v.value(&r.project);
                            if a != b {
                                metric(ui, &v.label(), format!("{a:.5} → {b:.5}"));
                            }
                        }
                    });
            }
        });
        apply.then(|| r.project.clone())
    }
    pub fn preview<'a>(&'a self, p: &'a Project) -> &'a Project {
        self.report
            .as_ref()
            .filter(|_| self.candidate)
            .map_or(p, |r| &r.project)
    }
}
impl Options {
    fn targets(&mut self, ui: &mut Ui) {
        ui.strong("Minimize spot radius");
        ui.add(egui::Slider::new(&mut self.edge, 0.0..=1.).text("Edge weight"));
        ui.add(egui::Slider::new(&mut self.color, 0.0..=5.).text("Color"));
        ui.add(egui::Slider::new(&mut self.distortion, 0.0..=100.).text("Distortion"));
        ui.add(egui::Slider::new(&mut self.min_light, 0.0..=1.).text("Keep light"));
        ui.add(egui::Slider::new(&mut self.iterations, 4..=100).text("Passes"));
        for (name, target, preset) in [
            ("Magnification", &mut self.scale, 1.),
            ("Max length · mm", &mut self.length, 280.),
            ("Working f/#", &mut self.fnumber, 4.),
        ] {
            ui.horizontal(|ui| {
                let mut on = target.is_some();
                if ui.checkbox(&mut on, name).changed() {
                    *target = on.then_some(preset);
                }
                if let Some(v) = target {
                    ui.add(DragValue::new(v).range(0.001..=20000.).speed(0.01));
                }
            });
        }
        ui.weak(
            "Preserves image scale unless a new target is set. Targets are weighted preferences.",
        );
    }
}
fn metric(ui: &mut Ui, name: &str, value: String) {
    ui.horizontal(|ui| {
        ui.weak(name);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.monospace(value)
        });
    });
}
fn compare(ui: &mut Ui, r: &Report) {
    ui.strong("Current → trial");
    let a = r.before;
    let b = r.after;
    for (name, x, y) in [
        ("Center RMS · µm", a.rms[0], b.rms[0]),
        ("Worst RMS · µm", a.worst(), b.worst()),
        ("Color · µm", a.color, b.color),
        ("Distortion · %", a.distortion, b.distortion),
        ("Throughput · %", 100. * a.light, 100. * b.light),
        ("Scale", a.magnification, b.magnification),
        ("Length · mm", a.length, b.length),
        ("Working f/#", a.working_f, b.working_f),
    ] {
        metric(ui, name, format!("{x:.3} → {y:.3}"));
    }
}
fn distribution(ui: &mut Ui, r: &Report, limit: f64, h: f32) {
    let s = &r.samples;
    let pass = s.partition_point(|v| *v <= limit);
    ui.strong(format!(
        "Yield {:.1}%  ·  {} invalid",
        100. * pass as f64 / (s.len() + r.invalid) as f64,
        r.invalid
    ));
    let quantile = |q: f64| s[((s.len() - 1) as f64 * q).round() as usize];
    ui.weak(format!(
        "Median {:.1} µm   ·   P95 {:.1} µm",
        quantile(0.5),
        quantile(0.95)
    ));
    let lo = s[0];
    let hi = quantile(1.).max(lo + 0.001);
    let mut bins = vec![0.; 32];
    for v in s {
        bins[(((v - lo) / (hi - lo) * 32.) as usize).min(31)] += 1.;
    }
    let _ = Chart {
        title: "Trial count",
        x: "Worst RMS · µm",
        range: [lo, hi],
        cursor: (lo..=hi).contains(&limit).then_some(limit),
        lines: vec![(GOLD, bins)],
    }
    .draw(ui, (h - 65.).max(140.));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    #[test]
    fn improves_focus_without_changing_locked_lens() {
        let mut p = Project::default();
        p.scene[2].pos.x += 7.;
        let variables: Vec<_> = Variable::list(&p, false)
            .into_iter()
            .filter(|v| v.enabled)
            .collect();
        let r = search::run(
            &p,
            &variables,
            &Options::default(),
            &AtomicBool::new(false),
            &AtomicUsize::new(0),
        )
        .unwrap();
        assert_eq!(p.scene[2].pos.x, 307.);
        assert!(p.scene[1] == r.project.scene[1]);
        assert!(r.after.worst() < r.before.worst() * 0.01);
        assert!(r.samples.windows(2).all(|x| x[0] >= x[1]));
    }
    #[test]
    fn repeatable_tolerance_trials_and_cancellation() {
        let p = Project::default();
        let variables: Vec<_> = Variable::list(&p, true)
            .into_iter()
            .filter(|v| v.enabled)
            .collect();
        let opts = Options {
            trials: 20,
            tolerance: true,
            ..Default::default()
        };
        let run = |c| {
            search::run(
                &p,
                &variables,
                &opts,
                &AtomicBool::new(c),
                &AtomicUsize::new(0),
            )
        };
        let r = run(false).unwrap();
        assert_eq!(r.samples, run(false).unwrap().samples);
        assert_eq!(r.samples.len() + r.invalid, 20);
        assert!(r.after.worst() > 0. && r.sensitivity[0].1 > 0.);
        assert!(run(true).is_err());
    }
}
