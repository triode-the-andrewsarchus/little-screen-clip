//! A second Rayleigh–Ritz step couples angular orders on the actual
//! blank. Congruent positive/negative orders form independent blocks.
//! A single off-axis punch normally collapses these to one system.
use super::{
    Mesh, TAU,
    blank::Trial,
    eigen::Forms,
    element::State,
    metalwork::Sheet,
    work::{Integration, Moments},
};
use nalgebra::DMatrix;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Default, Debug)]
pub(super) struct Axis {
    pub mode: usize,
    pub sine: usize,
}

pub(super) struct Branch {
    pub squared: f64,
    pub weights: Vec<(Axis, f64)>,
}

pub(super) struct Reduced {
    pub branches: Vec<[Option<Branch>; 2]>,
    pub mass: f64,
    pub blocks: usize,
    pub stress: f64,
    pub homogenized: bool,
}

struct Block {
    axes: Vec<Axis>,
    forms: Forms,
    stress: DMatrix<f64>,
}

impl Block {
    fn new(axes: Vec<Axis>, trial: &[Trial]) -> Self {
        let n = axes.len();
        let mut forms = Forms::new(n);
        for (i, a) in axes.iter().enumerate() {
            forms.stiffness[(i, i)] = trial[a.mode].squared;
            forms.mass[(i, i)] = 1.;
        }
        Self {
            axes,
            forms,
            stress: DMatrix::zeros(n, n),
        }
    }

    fn station(
        &mut self,
        p: &super::element::Station,
        trial: &[Trial],
        states: &[State],
        w: &Moments,
    ) {
        for (j, &b) in self.axes.iter().enumerate() {
            let right = &states[b.mode];
            for (i, &a) in self.axes[..=j].iter().enumerate() {
                let left = &states[a.mode];
                let [mut d, mut q, dq, qd] =
                    w.pair(trial[a.mode].order, trial[b.mode].order, a.sine, b.sine);
                // Smooth-shell energy is already diagonal. Subtract the
                // uniform angular integral, retaining the washer term.
                if trial[a.mode].order == trial[b.mode].order && a.sine == b.sine {
                    for k in 0..3 {
                        d[k] -= 1.;
                        q[k] -= 1.;
                    }
                }
                let [[m, n], [e, f], [g, h]] = p.forms(left, right);
                self.forms.mass[(i, j)] += d[0] * m + q[0] * n;
                self.forms.stiffness[(i, j)] += d[1] * e + q[1] * f + d[2] * g + q[2] * h;
                let ([x, y], [u, v]) = (left.rotation, right.rotation);
                self.stress[(i, j)] +=
                    p.volume * (d[3] * x * u + q[4] * y * v + dq[5] * x * v + qd[5] * y * u);
            }
        }
    }

    fn solve(mut self, out: &mut Reduced) -> Option<()> {
        self.forms.mass.fill_lower_triangle_with_upper_triangle();
        self.forms
            .stiffness
            .fill_lower_triangle_with_upper_triangle();
        self.stress.fill_lower_triangle_with_upper_triangle();
        let n = self.axes.len();
        // Residual stress is an estimate. At an extreme setting restrict
        // the prestress instead of integrating a buckled, unstable mode.
        let mut scale = 1.;
        let k = &self.forms.stiffness;
        let stiffness = loop {
            let test = k + scale * &self.stress;
            if test.clone().cholesky().is_some() {
                break test;
            }
            if scale == 0. {
                return None;
            }
            scale = if scale <= 1. / 64. { 0. } else { scale * 0.5 };
        };
        out.stress = out.stress.min(scale);
        let mass = self.forms.mass;
        let system = Forms {
            mass: mass.clone(),
            stiffness,
        }
        .solve()?;
        let projections = &mass * &system.vectors;
        // Assign by mass overlap, not by nearest frequency. At avoided
        // crossings this retains two distinct physical eigenvectors for
        // a family instead of copying one peak into both lanes.
        let mut scores = Vec::new();
        for (i, &axis) in self.axes.iter().enumerate() {
            if axis.mode >= out.branches.len() {
                continue;
            }
            for j in 0..n {
                let overlap = projections[(i, j)] / mass[(i, i)].sqrt();
                scores.push((overlap.abs(), i, j));
            }
        }
        scores.sort_unstable_by(|x, y| y.0.total_cmp(&x.0));
        let mut used = vec![false; n];
        for (_, i, j) in scores {
            let a = self.axes[i];
            let slot = &mut out.branches[a.mode][a.sine];
            if used[j] || slot.is_some() {
                continue;
            }
            used[j] = true;
            let sign = projections[(i, j)].signum();
            let weights = self
                .axes
                .iter()
                .enumerate()
                .map(|(h, &axis)| (axis, sign * system.vectors[(h, j)]))
                .filter(|(_, v)| v.abs() > 1e-9)
                .collect();
            *slot = Some(Branch {
                squared: system.squared[j],
                weights,
            });
        }
        Some(())
    }
}

fn sectors(trial: &[Trial], symmetry: usize) -> Vec<Block> {
    let mut groups: BTreeMap<usize, Vec<Axis>> = BTreeMap::new();
    for (mode, t) in trial.iter().enumerate() {
        let n = t.order % symmetry;
        let group = groups.entry(n.min(symmetry - n)).or_default();
        group.push(Axis { mode, sine: 0 });
        if t.order != 0 {
            group.push(Axis { mode, sine: 1 });
        }
    }
    groups
        .into_values()
        .map(|axes| Block::new(axes, trial))
        .collect()
}

impl Reduced {
    pub fn project(
        mesh: &Mesh,
        sheet: &Sheet,
        trial: &[Trial],
        keep: usize,
        cancel: &impl Fn() -> bool,
    ) -> Option<Self> {
        let mut out = Self {
            branches: (0..keep).map(|_| [None, None]).collect(),
            mass: mesh.mass,
            blocks: 0,
            stress: 1.,
            homogenized: false,
        };
        if sheet.symmetry == 0 {
            for (mode, b) in out.branches.iter_mut().enumerate() {
                let t = &trial[mode];
                for (sine, slot) in b.iter_mut().enumerate().take(1 + usize::from(t.order > 0)) {
                    *slot = Some(Branch {
                        squared: t.squared,
                        weights: vec![(Axis { mode, sine }, 1.)],
                    });
                }
            }
            return Some(out);
        }
        let mut blocks = sectors(trial, sheet.symmetry);
        let integration = Integration::new(sheet);
        out.homogenized = integration.homogenized();
        out.blocks = blocks.len();
        out.mass = 0.;
        let mut states = vec![State::default(); trial.len()];
        for station in &mesh.points {
            if cancel() {
                return None;
            }
            let w = integration.at(station);
            out.mass += TAU * station.mass * w.mass();
            for (a, t) in states.iter_mut().zip(trial) {
                *a = station.evaluate(t.order, &t.vector);
            }
            for block in &mut blocks {
                block.station(station, trial, &states, &w);
            }
        }
        for block in blocks {
            if cancel() {
                return None;
            }
            block.solve(&mut out)?;
        }
        Some(out)
    }
}
