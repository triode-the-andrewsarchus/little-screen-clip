use super::super::controls::{reset_drag, reset_slider, section};
mod merit;
use merit::{Merit, Objective};
mod search;
mod variables;
use super::{
    super::{Project, view},
    plots::{AQUA, Chart, GOLD, metric, panels},
};
use crate::BackgroundJobs;
use egui::{DragValue, Ui};
use little_clip_core::jobs::task::Task;
use search::Report;
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    time::Duration,
};
use variables::{Param, Variable};

#[derive(Clone, PartialEq)]
struct Options {
    tolerance: bool,
    merit: Merit,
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
            merit: Merit::default(),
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
    saved_enabled: HashMap<(usize, Param), bool>,
    saved_extents: [HashMap<(usize, Param), f64>; 2],
    options: Options,
    job: Option<Task<Result<Report, String>>>,
    progress: Arc<AtomicUsize>,
    best_bits: Arc<AtomicU64>,
    expected_evals: usize,
    report: Option<Report>,
    error: Option<String>,
    candidate: bool,
    section: usize,
    limit: f64,
}
impl Study {
    pub fn load(&mut self, project: &Project, plan: super::probe::Plan) -> super::Page {
        let page = plan.page;
        self.sync(project, page == super::Page::Tolerances);
        self.clear_results();
        self.options.merit = Merit::from(plan);
        self.limit = self.options.merit.kind.default_limit();
        page
    }

    fn clear_results(&mut self) {
        self.job = None;
        self.report = None;
        self.error = None;
        self.candidate = false;
        self.section = 0;
    }

    pub fn sync(&mut self, p: &Project, tolerance: bool) {
        if self.original.as_ref() == Some(p) && self.options.tolerance == tolerance {
            return;
        }
        let initialized = self.original.is_some();
        if initialized {
            let mode = usize::from(self.options.tolerance);
            for v in &self.vars {
                let key = (v.part, v.param);
                self.saved_enabled.insert(key, v.enabled);
                self.saved_extents[mode].insert(key, v.extent);
            }
        } else {
            self.limit = 100.;
        }
        let mut next = Variable::list(p, tolerance);
        if initialized {
            let mode = usize::from(tolerance);
            for v in &mut next {
                let key = (v.part, v.param);
                if let Some(&en) = self.saved_enabled.get(&key) {
                    v.enabled = en;
                }
                if let Some(&ex) = self.saved_extents[mode].get(&key) {
                    v.extent = ex;
                }
            }
        }
        self.original = Some(p.clone());
        self.options.tolerance = tolerance;
        self.vars = next;
        self.clear_results();
    }
    pub fn config(&mut self, ui: &mut Ui, p: &Project, tolerance: bool) {
        self.sync(p, tolerance);
        self.run_controls(ui, p, tolerance);
        let old = self.options.clone();
        ui.add_enabled_ui(self.job.is_none(), |ui| {
            let merit_summary = match self.options.merit.kind {
                Objective::Spot => "Spot radius".to_owned(),
                Objective::Wavefront => format!("RMS WFE · {}²", self.options.merit.grid),
                Objective::Contrast => format!("MTF · {}²", self.options.merit.grid),
            };
            section(
                ui,
                ("study-merit", tolerance),
                "Merit & targets",
                &merit_summary,
                false,
                true,
                |ui| {
                    self.options.merit.controls(ui, p, tolerance);
                    let kind = self.options.merit.kind;
                    if kind != old.merit.kind {
                        self.limit = kind.default_limit();
                    }
                    ui.separator();
                    if tolerance {
                        self.tolerance_controls(ui, kind);
                    } else {
                        self.options.targets(ui);
                    }
                },
            );
            let active = self.vars.iter().filter(|v| v.enabled).count();
            let mut changed = false;
            section(
                ui,
                ("study-vars", tolerance),
                if tolerance {
                    "Perturbations ±"
                } else {
                    "Adjust within ±"
                },
                &format!("{active}/{} active", self.vars.len()),
                active > 0,
                true,
                |ui| {
                    ui.horizontal(|ui| {
                        if ui.small_button("All").clicked() {
                            for v in &mut self.vars {
                                v.enabled = true;
                            }
                            changed = true;
                        }
                        if ui.small_button("None").clicked() {
                            for v in &mut self.vars {
                                v.enabled = false;
                            }
                            changed = true;
                        }
                        ui.weak("Unchecked values stay fixed.");
                    });
                    let mut previous = usize::MAX;
                    for v in &mut self.vars {
                        let name = v.name();
                        if v.part != previous {
                            previous = v.part;
                            ui.add_space(3.);
                            ui.strong(format!("{}   {}", v.part + 1, p.scene[v.part].name()));
                        }
                        let nominal = v.value(p);
                        ui.horizontal(|ui| {
                            changed |= ui.checkbox(&mut v.enabled, name).changed();
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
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
                                    ui.weak(format!("{nominal:.2}"));
                                },
                            );
                        });
                    }
                },
            );
            if changed || old != self.options {
                self.report = None;
                self.error = None;
            }
        });
    }
    fn tolerance_controls(&mut self, ui: &mut Ui, kind: Objective) {
        ui.strong("Independent uniform errors");
        ui.horizontal(|ui| {
            let d = Options::default();
            reset_drag(ui, "Trials", &mut self.options.trials, d.trials, |v| {
                v.range(10..=5000)
            });
            reset_drag(ui, "Seed", &mut self.options.seed, d.seed, |v| v);
        });
        ui.horizontal(|ui| {
            let direction = if kind == Objective::Contrast {
                "Pass at or above"
            } else {
                "Pass at or below"
            };
            reset_drag(ui, direction, &mut self.limit, kind.default_limit(), |v| {
                v.range(0.0..=kind.max_limit())
                    .suffix(format!(" {}", kind.unit()))
                    .speed(0.1)
            });
        });
        if kind == Objective::Spot {
            ui.weak("Worst RMS radius across five field points. Invalid builds count as failures.");
        }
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
                let evals = self.progress.load(Ordering::Relaxed);
                let frac = if self.expected_evals > 0 {
                    (evals as f32 / self.expected_evals as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let best = f64::from_bits(self.best_bits.load(Ordering::Relaxed));
                let best_text = if !tolerance && best.is_finite() {
                    format!(" · best {best:.2}")
                } else {
                    String::new()
                };
                ui.horizontal(|ui| {
                    ui.spinner();
                    if ui.button("Stop").clicked() {
                        self.job = None;
                    }
                    ui.weak(format!("{evals} evals{best_text}"));
                });
                ui.add(egui::ProgressBar::new(frac).animate(true));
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
        self.expected_evals = if options.tolerance {
            vars.len() * 2 + options.trials
        } else {
            options.iterations * vars.len() * 2
        };
        self.progress = Arc::default();
        self.best_bits = Arc::new(AtomicU64::new(f64::INFINITY.to_bits()));
        let progress = self.progress.clone();
        let best_bits = self.best_bits.clone();
        self.job = Some(Task::start_unbounded(
            BackgroundJobs::global(),
            move |stop| search::run(&original, &vars, &options, stop, &progress, &best_bits),
        ));
    }
    fn preview_choice(ui: &mut Ui, candidate: &mut bool, tolerance: bool) {
        ui.strong("Preview");
        ui.selectable_value(candidate, false, "Current");
        ui.selectable_value(
            candidate,
            true,
            if tolerance {
                "Worst valid trial"
            } else {
                "Proposal"
            },
        );
    }
    pub fn peek_controls(&mut self, ui: &mut Ui) {
        if self.report.is_some() {
            ui.separator();
            Self::preview_choice(ui, &mut self.candidate, self.options.tolerance);
        }
    }
    pub fn review(&mut self, ui: &mut Ui, h: f32) -> Option<Project> {
        let Some(r) = &self.report else {
            ui.weak("The geometric checks use the center, ±50% and ±100% vertical field. Review the result before applying changes.");
            if self.options.merit.kind != Objective::Spot {
                ui.weak("Wave probes use the same angular pupil as Hybrid quality. The plate preview remains geometric.");
            }
            return None;
        };
        let tolerance = self.options.tolerance;
        let mut apply = false;
        ui.horizontal_wrapped(|ui| {
            Self::preview_choice(ui, &mut self.candidate, tolerance);
            if !tolerance {
                let changed = self.original.as_ref() != Some(&r.project);
                if changed {
                    apply = view::primary(ui, "Apply changes", true);
                } else {
                    ui.weak("No improvement within these bounds");
                }
            }
        });
        let kind = self.options.merit.kind;
        let labels = if tolerance {
            ["Results", "Yield", "Sensitivity"]
        } else {
            ["Results", "Error", "Changes"]
        };
        panels(ui, &mut self.section, labels, |ui, i| {
            if i == 1 {
                if tolerance {
                    distribution(ui, r, &mut self.limit, h, kind);
                } else {
                    let _ = Chart {
                        title: "Weighted error · lower is better",
                        x: "Pass",
                        range: [0., (r.samples.len() - 1) as f64],
                        cursor: None,
                        lines: vec![(AQUA, "Weighted error", r.samples.clone())],
                    }
                    .draw(ui, h);
                }
                return;
            }
            egui::ScrollArea::vertical()
                .id_salt(("study-report", i))
                .min_scrolled_height(0.)
                .max_height(h)
                .show(ui, |ui| {
                    if i == 0 {
                        compare(ui, r, kind, tolerance);
                    } else if tolerance {
                        sensitivity(ui, r, kind);
                    } else if let Some(original) = self.original.as_ref() {
                        changes(ui, &self.vars, original, r);
                    }
                });
        });
        apply.then(|| r.project.clone())
    }
    pub fn preview<'a>(&'a self, p: &'a Project, studying: bool) -> &'a Project {
        self.report
            .as_ref()
            .filter(|_| studying && self.candidate)
            .map_or(p, |r| &r.project)
    }
}
impl Options {
    fn targets(&mut self, ui: &mut Ui) {
        let d = Self::default();
        if self.merit.kind == Objective::Spot {
            ui.strong("Minimize spot radius");
            reset_slider(ui, &mut self.edge, d.edge, 0.0..=1., "Edge weight");
        } else {
            ui.strong("Geometric constraints");
            ui.weak("Penalties add to RMS error in nm or contrast loss in percentage points.");
        }
        reset_slider(ui, &mut self.color, d.color, 0.0..=5., "Color");
        reset_slider(
            ui,
            &mut self.distortion,
            d.distortion,
            0.0..=100.,
            "Distortion",
        );
        reset_slider(ui, &mut self.min_light, d.min_light, 0.0..=1., "Keep light");
        reset_slider(ui, &mut self.iterations, d.iterations, 4..=100, "Passes");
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
fn sensitivity(ui: &mut Ui, r: &Report, kind: Objective) {
    ui.strong("Largest change · one at a time");
    for (label, v) in &r.sensitivity {
        metric(
            ui,
            label,
            if v.is_finite() {
                format!("{v:.3} {}", kind.unit())
            } else {
                "Invalid".into()
            },
        );
    }
}

fn changes(ui: &mut Ui, vars: &[Variable], original: &Project, r: &Report) {
    ui.strong("Changed values");
    for &v in vars.iter().filter(|v| v.enabled) {
        let a = v.value(original);
        let b = v.value(&r.project);
        if a != b {
            let pct = if a.abs() > 1e-9 {
                format!(" ({:+.1}%)", (b - a) / a.abs() * 100.)
            } else {
                String::new()
            };
            metric(ui, &v.label(), format!("{a:.4} → {b:.4}{pct}"));
        }
    }
}

fn compare(ui: &mut Ui, r: &Report, kind: Objective, tolerance: bool) {
    ui.strong("Current → trial");
    let a = r.before;
    let b = r.after;
    if kind != Objective::Spot {
        let (measure, x, y) = if tolerance {
            ("Worst", a.probes.worst, b.probes.worst)
        } else {
            ("Mean", a.probes.mean, b.probes.mean)
        };
        metric(
            ui,
            &format!("{measure} {}", kind.label()),
            format!("{x:.3} → {y:.3}"),
        );
        for (i, (x, y)) in a.probes.values.iter().zip(b.probes.values).enumerate() {
            if let (Some(x), Some(y)) = (x, y) {
                metric(
                    ui,
                    &format!("Probe {} · {}", i + 1, kind.unit()),
                    format!("{x:.3} → {y:.3}"),
                );
                if let (Some(x), Some(y)) = (a.probes.transmission[i], b.probes.transmission[i]) {
                    metric(
                        ui,
                        "Probe power · %",
                        format!("{:.3} → {:.3}", x * 100., y * 100.),
                    );
                }
            }
        }
    }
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
        metric(
            ui,
            name,
            if x.abs() > 1e-9 {
                let pct = (y - x) / x.abs() * 100.;
                format!("{x:.3} → {y:.3} ({pct:+.1}%)")
            } else {
                format!("{x:.3} → {y:.3}")
            },
        );
    }
}
fn distribution(ui: &mut Ui, r: &Report, limit: &mut f64, h: f32, kind: Objective) {
    let s = &r.samples;
    let pass = kind.accepted(s, *limit);
    ui.strong(format!(
        "Yield {:.1}%  ·  {} invalid",
        100. * pass as f64 / (s.len() + r.invalid) as f64,
        r.invalid
    ));
    let quantile = |q: f64| s[((s.len() - 1) as f64 * q).round() as usize];
    ui.weak(format!(
        "Median {:.2} {} · P{} {:.2} {}",
        quantile(0.5),
        kind.unit(),
        if kind == Objective::Contrast { 5 } else { 95 },
        quantile(if kind == Objective::Contrast {
            0.05
        } else {
            0.95
        }),
        kind.unit()
    ));
    let lo = s[0];
    let hi = quantile(1.).max(lo + 0.001);
    let mut bins = vec![0.; 32];
    for v in s {
        bins[(((v - lo) / (hi - lo) * 32.) as usize).min(31)] += 1.;
    }
    if let Some(new_limit) = (Chart {
        title: "Trial count",
        x: kind.label(),
        range: [lo, hi],
        cursor: (lo..=hi).contains(limit).then_some(*limit),
        lines: vec![(GOLD, "Trial count", bins)],
    })
    .draw_scrub(ui, (h - 65.).max(140.))
    {
        *limit = new_limit.clamp(0., kind.max_limit());
    }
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
            &AtomicU64::new(f64::INFINITY.to_bits()),
        )
        .unwrap();
        assert_eq!(p.scene[2].pos.x, 307.);
        assert!(p.scene[1] == r.project.scene[1]);
        assert!(r.after.worst() < r.before.worst() * 0.01);
        assert!(r.samples.windows(2).all(|x| x[0] >= x[1]));
        let mut study = Study {
            candidate: true,
            report: Some(r),
            ..Default::default()
        };
        assert_ne!(study.preview(&p, true).scene[2].pos.x, 307.);
        assert!(std::ptr::eq(study.preview(&p, false), &p));
        study.candidate = false;
        assert!(std::ptr::eq(study.preview(&p, true), &p));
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
                &AtomicU64::new(f64::INFINITY.to_bits()),
            )
        };
        let r = run(false).unwrap();
        assert_eq!(r.samples, run(false).unwrap().samples);
        assert_eq!(r.samples.len() + r.invalid, 20);
        assert!(r.after.worst() > 0. && r.sensitivity[0].1 > 0.);
        assert!(run(true).is_err());
    }

    #[test]
    fn study_preserves_variable_selections_extents_and_options_across_edits_and_mode_switches() {
        let mut p = Project::default();
        let mut study = Study::default();
        study.sync(&p, false);
        study.options.iterations = 40;
        study.limit = 55.;
        let target_idx = 0;
        let was = study.vars[target_idx].enabled;
        study.vars[target_idx].enabled = !was;
        study.vars[target_idx].extent = 42.5;
        let tracked = (study.vars[target_idx].part, study.vars[target_idx].param);

        // Switching Optimize -> Tolerances preserves options, limit, and check state.
        study.sync(&p, true);
        assert_eq!(study.options.iterations, 40);
        assert_eq!(study.limit, 55.);
        let v_tol = study
            .vars
            .iter()
            .find(|v| (v.part, v.param) == tracked)
            .unwrap();
        assert_eq!(v_tol.enabled, !was);
        let custom_tol = 0.75;
        study
            .vars
            .iter_mut()
            .find(|v| (v.part, v.param) == tracked)
            .unwrap()
            .extent = custom_tol;

        // Tweak project & switch back to Optimize: both modes retain their custom extents!
        p.scene[2].pos.x += 5.;
        study.sync(&p, false);
        assert_eq!(study.options.iterations, 40);
        let v_opt = study
            .vars
            .iter()
            .find(|v| (v.part, v.param) == tracked)
            .unwrap();
        assert_eq!(v_opt.enabled, !was);
        assert_eq!(v_opt.extent, 42.5);

        study.sync(&p, true);
        let v_tol_again = study
            .vars
            .iter()
            .find(|v| (v.part, v.param) == tracked)
            .unwrap();
        assert_eq!(v_tol_again.extent, custom_tol);
    }
}
