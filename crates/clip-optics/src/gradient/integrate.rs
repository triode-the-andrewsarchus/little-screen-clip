use super::{Medium, V};
use crate::field::jones::{reference, transport};

#[derive(Clone, Copy)]
pub struct Segment {
    pub start: V,
    pub end: V,
    /// Unit tangent and parallel-transported first axis at the start.
    /// These retain the local polarization frame at intermediate samples.
    pub direction: V,
    pub axis: V,
    /// Unit tangent at the end, before any boundary interaction.
    pub end_direction: V,
    pub length_mm: f64,
    pub opl_mm: f64,
}

pub struct Exit {
    pub last: Segment,
    pub normal: V,
    pub direction: V,
    pub index: f64,
    pub length_mm: f64,
    pub opl_mm: f64,
    pub rotation_deg: f64,
}

#[derive(Clone, Copy)]
struct State {
    r: V,
    p: V,
}

struct Rate {
    dr: V,
    dp: V,
    speed: f64,
    optical: f64,
}

struct Step {
    state: State,
    length: f64,
    optical: f64,
}

impl State {
    fn shift(self, rate: &Rate, dt: f64) -> Self {
        Self {
            r: self.r + rate.dr * dt,
            p: self.p + rate.dp * dt,
        }
    }
}

impl Medium {
    // Change parameter from arc length to dτ = ds/n. With optical
    // momentum p = n dr/ds the eikonal system becomes dr/dτ = p and
    // dp/dτ = n ∇n. No division by an axial component at a turning point.
    fn derivative(&self, s: State) -> Option<Rate> {
        let (n, grad) = self.sample(s.r)?;
        let speed = s.p.norm();
        Some(Rate {
            dr: s.p,
            dp: grad * n,
            speed,
            optical: speed * n,
        })
    }

    fn step(&self, s: State, h: f64) -> Option<Step> {
        let a = self.derivative(s)?;
        let b = self.derivative(s.shift(&a, 0.5 * h))?;
        let c = self.derivative(s.shift(&b, 0.5 * h))?;
        let d = self.derivative(s.shift(&c, h))?;
        let w = h / 6.;
        Some(Step {
            state: State {
                r: s.r + (a.dr + 2. * (b.dr + c.dr) + d.dr) * w,
                p: s.p + (a.dp + 2. * (b.dp + c.dp) + d.dp) * w,
            },
            length: (a.speed + 2. * (b.speed + c.speed) + d.speed) * w,
            optical: (a.optical + 2. * (b.optical + c.optical) + d.optical) * w,
        })
    }

    fn crossing(&self, a: V, b: V) -> Option<(usize, f64)> {
        (0..2)
            .filter_map(|i| {
                let limit = self.half[i].copysign(b[i]);
                let dr = b[i] - a[i];
                (b[i].abs() >= self.half[i] && dr * limit > 0.)
                    .then(|| (i, ((limit - a[i]) / dr).clamp(0., 1.)))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
    }

    // Re-integrate the fractional step. Linear clipping of a full step
    // introduces a first-order angular error at sharply curved exits.
    fn at_face(&self, state: State, dt: f64, next: Step) -> Option<(Step, Option<V>)> {
        let Some((axis, fraction)) = self.crossing(state.r, next.state.r) else {
            return Some((next, None));
        };
        let target = self.half[axis].copysign(next.state.r[axis]);
        let mut h = dt * fraction;
        let (mut lo, mut hi) = (0., dt);
        for _ in 0..24 {
            let mut exit = self.step(state, h)?;
            let error = exit.state.r[axis] - target;
            if error.abs() < 1e-10 {
                exit.state.r[axis] = target;
                let mut normal = V::zeros();
                normal[axis] = target.signum();
                return Some((exit, Some(normal)));
            }
            if error * target > 0. {
                hi = h;
            } else {
                lo = h;
            }
            let t = h - error / exit.state.p[axis];
            h = if t > lo && t < hi { t } else { (lo + hi) * 0.5 };
        }
        None
    }

    /// Bound the local rotation of optical momentum as well as arc length.
    /// The zero-gradient case is governed solely by the spatial step.
    fn advance(&self, state: State, step: f64) -> Option<(Step, Option<V>)> {
        let (n, g) = self.sample(state.r)?;
        let dt = (step / n).min(0.04 / g.norm());
        self.at_face(state, dt, self.step(state, dt)?)
    }

    /// Integrates one uninterrupted traverse, stopping *before* the surface
    /// interaction. The caller owns the Fresnel split and launch budget.
    /// Intermediate steps are sent to `visit`, and the final step is returned
    /// with the exact surface normal for inspection at the same endpoint.
    pub fn traverse(
        &self,
        start: V,
        direction: V,
        resolution: usize,
        budget: &mut usize,
        mut visit: impl FnMut(Segment),
    ) -> Option<Exit> {
        let index = self.sample(start)?.0;
        let mut state = State {
            r: start,
            p: direction * index,
        };
        let step = (2. * self.half[0].min(self.half[1]) / resolution.clamp(8, 512) as f64).min(2.);
        let mut axis = reference(direction);
        let mut previous = direction;
        let (mut length_mm, mut opl_mm) = (0., 0.);
        while *budget > 0 {
            *budget -= 1;
            let (leg, face) = self.advance(state, step)?;
            let direction = leg.state.p.try_normalize(1e-10)?;
            let segment = Segment {
                start: state.r,
                end: leg.state.r,
                direction: previous,
                end_direction: direction,
                axis,
                length_mm: leg.length,
                opl_mm: leg.optical,
            };
            length_mm += leg.length;
            opl_mm += leg.optical;
            state = leg.state;
            axis = transport(axis, previous, direction)?;
            previous = direction;
            if let Some(normal) = face {
                let index = self.sample(state.r)?.0;
                // Large drift indicates an unresolved or discontinuous
                // profile. Never turn trapped or invalid paths into air rays.
                if (state.p.norm() - index).abs() > 1e-3 || leg.length <= 1e-14 {
                    return None;
                }
                let s = reference(direction);
                let angle = axis.dot(&direction.cross(&s)).atan2(axis.dot(&s));
                return Some(Exit {
                    last: segment,
                    normal,
                    direction,
                    index,
                    length_mm,
                    opl_mm,
                    rotation_deg: angle.to_degrees(),
                });
            }
            visit(segment);
        }
        None
    }
}
