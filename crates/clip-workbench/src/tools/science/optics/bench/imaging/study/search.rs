use super::super::{super::V, spots::Spot, train::Train};
use super::{
    Options, Project, Variable,
    merit::{Objective, Reading},
};
use rand::{Rng, SeedableRng, rngs::StdRng};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};

#[derive(Clone, Copy, Default)]
pub(super) struct Metrics {
    pub rms: [f64; 5],
    pub probes: Reading,
    pub color: f64,
    pub distortion: f64,
    pub light: f64,
    pub magnification: f64,
    pub length: f64,
    pub working_f: f64,
}
impl Metrics {
    fn measure(t: &Train, p: &Project, n: usize) -> Option<Self> {
        let half = t.source.half;
        let point = |y: f64| Spot::trace(t, V::new(0., half * y), (!p.rgb).then_some(p.nm), n);
        let center = point(0.)?;
        let mut m = Self {
            length: t.plate.pos.x - t.source.pos.x,
            working_f: center.fit.fnumber(),
            light: f64::MAX,
            ..Self::default()
        };
        let origin = center.fit.center;
        let axis = point(0.2)?.fit.center - origin;
        m.magnification = axis.norm() / (0.2 * half);
        if m.magnification < 1e-5 {
            return None;
        }
        for (i, y) in [0., -0.5, 0.5, -1., 1.].into_iter().enumerate() {
            let s = point(y)?;
            m.rms[i] = 1000. * s.fit.rms(0.);
            m.color = m.color.max(s.color_shift * 1000.);
            let ideal = axis * (y / 0.2);
            if i != 0 {
                m.distortion = m
                    .distortion
                    .max(100. * (s.fit.center - origin - ideal).norm() / ideal.norm());
            }
            let edge = (s.fit.center.y.abs() - t.plate.half).max(0.) / t.plate.half;
            m.light = m.light.min(s.throughput * (1. - edge * 2.).max(0.));
        }
        Some(m)
    }
    pub fn worst(self) -> f64 {
        self.rms.into_iter().fold(0., f64::max)
    }
    fn tolerance(self, kind: Objective) -> f64 {
        if kind == Objective::Spot {
            self.worst()
        } else {
            self.probes.worst
        }
    }
    fn cost(self, o: &Options, base: Self) -> f64 {
        let edge = self.rms[1..].iter().map(|v| v * v).sum::<f64>() / 4.;
        let blur = ((1. - o.edge) * self.rms[0].powi(2) + o.edge * edge).sqrt();
        let scale = o.scale.unwrap_or(base.magnification);
        let target = match o.merit.kind {
            Objective::Spot => blur,
            kind => kind.loss(self.probes.mean),
        };
        target
            + o.color * self.color
            + o.distortion * self.distortion
            + (self.magnification - scale).abs() * 2000.
            + (base.light * o.min_light - self.light).max(0.) * 10000.
            + o.length
                .map_or(0., |max| (self.length - max).max(0.) * 100.)
            + o.fnumber.map_or(0., |f| (self.working_f - f).abs() * 100.)
    }
}

pub(super) struct Report {
    pub before: Metrics,
    pub after: Metrics,
    pub project: Project,
    pub samples: Vec<f64>,
    pub invalid: usize,
    pub sensitivity: Vec<(String, f64)>,
}
struct Run<'a> {
    options: &'a Options,
    vars: &'a [Variable],
    original: &'a Project,
    cancel: &'a AtomicBool,
    progress: &'a AtomicUsize,
    best_bits: &'a AtomicU64,
}
pub(super) fn run(
    p: &Project,
    vars: &[Variable],
    o: &Options,
    cancel: &AtomicBool,
    progress: &AtomicUsize,
    best_bits: &AtomicU64,
) -> Result<Report, String> {
    let job = Run {
        original: p,
        vars,
        options: o,
        cancel,
        progress,
        best_bits,
    };
    let base = job.measure(p, !o.tolerance)?;
    let mut report = Report {
        before: base,
        after: base,
        project: p.clone(),
        samples: vec![],
        invalid: 0,
        sensitivity: vec![],
    };
    if o.tolerance {
        job.monte_carlo(&mut report)?;
    } else {
        job.optimize(&mut report)?;
    }
    Ok(report)
}
impl Run<'_> {
    fn measure(&self, p: &Project, verify: bool) -> Result<Metrics, String> {
        if self.cancel.load(Relaxed) {
            return Err("Stopped".into());
        }
        let scene = p.traced_scene();
        let train = Train::build(&scene, &p.imaging).map_err(|e| e.1)?;
        let mut metrics = Metrics::measure(&train, p, if verify { 192 } else { 64 }).ok_or(
            "Some field points are blocked or have no magnification. Check the apertures and source cone.",
        )?;
        let merit = &self.options.merit;
        let side = merit.grid * if verify { 2 } else { 1 };
        metrics.probes = merit.measure(&train, side, self.cancel)?;
        Ok(metrics)
    }
    fn evaluate(&self, p: &Project) -> Result<Option<Metrics>, String> {
        if self.cancel.load(Relaxed) {
            return Err("Stopped".into());
        }
        self.progress.fetch_add(1, Relaxed);
        if p.check_image().is_err() {
            return Ok(None);
        }
        let result = self.measure(p, false);
        if self.cancel.load(Relaxed) {
            return Err("Stopped".into());
        }
        Ok(result.ok())
    }
    fn optimize(&self, out: &mut Report) -> Result<(), String> {
        let o = self.options;
        let base = self.measure(self.original, false)?;
        let mut score = base.cost(o, base);
        self.best_bits.store(score.to_bits(), Relaxed);
        let mut step = 0.5;
        out.samples.push(score);
        for _ in 0..o.iterations {
            let old = score;
            for &v in self.vars {
                let center = v.value(self.original);
                let current = v.value(&out.project);
                for sign in [-1., 1.] {
                    let next = current + step * sign * v.extent;
                    if (next - center).abs() > v.extent + 1e-10 {
                        continue;
                    }
                    let mut trial = out.project.clone();
                    if !v.set(&mut trial, next) {
                        continue;
                    }
                    if let Some(m) = self.evaluate(&trial)? {
                        let cost = m.cost(o, base);
                        if cost < score {
                            score = cost;
                            self.best_bits.store(score.to_bits(), Relaxed);
                            out.project = trial;
                        }
                    }
                }
            }
            out.samples.push(score);
            if score >= old - 1e-8 {
                step *= 0.5;
            }
            if step < 1e-5 {
                break;
            }
        }
        let result = self
            .measure(&out.project, true)
            .map_err(|e| format!("Higher-density check failed · {e}"))?;
        if result.cost(o, out.before) <= out.before.cost(o, out.before) {
            out.after = result;
        } else {
            out.project = self.original.clone();
        }
        Ok(())
    }
    fn sensitivity(&self, v: Variable, base: f64) -> Result<f64, String> {
        let mut delta = 0_f64;
        for sign in [-1., 1.] {
            let mut trial = self.original.clone();
            if !v.set(&mut trial, v.value(self.original) + sign * v.extent) {
                return Ok(f64::INFINITY);
            }
            let Some(m) = self.evaluate(&trial)? else {
                return Ok(f64::INFINITY);
            };
            delta = delta.max((m.tolerance(self.options.merit.kind) - base).abs());
        }
        Ok(delta)
    }
    fn monte_carlo(&self, out: &mut Report) -> Result<(), String> {
        let mut rng = StdRng::seed_from_u64(self.options.seed);
        let kind = self.options.merit.kind;
        let base = out.before.tolerance(kind);
        for &v in self.vars {
            out.sensitivity
                .push((v.label(), self.sensitivity(v, base)?));
        }
        out.sensitivity.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut worst = -1.;
        for _ in 0..self.options.trials {
            let mut p = self.original.clone();
            let valid = self.vars.iter().all(|&v| {
                v.set(
                    &mut p,
                    v.value(self.original) + rng.random_range(-1.0..=1.0) * v.extent,
                )
            });
            if !valid {
                out.invalid += 1;
                continue;
            }
            let Some(m) = self.evaluate(&p)? else {
                out.invalid += 1;
                continue;
            };
            let value = m.tolerance(kind);
            out.samples.push(value);
            if kind.loss(value) > worst {
                worst = kind.loss(value);
                out.project = p;
                out.after = m;
            }
        }
        if out.samples.is_empty() {
            return Err("All variations were invalid. Reduce tolerances.".into());
        }
        out.samples.sort_by(f64::total_cmp);
        Ok(())
    }
}
