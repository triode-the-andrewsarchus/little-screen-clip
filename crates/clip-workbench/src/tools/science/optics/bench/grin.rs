//! Gradient-index (GRIN) glass and atmospheric mirage RK4 eikonal raytracer.
use super::{Part, V, light::Stokes, trace::Ray};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Default)]
pub(super) enum GrinProfile {
    #[default]
    ParabolicY,
    LinearY,
    Radial,
}

impl GrinProfile {
    pub fn label(self) -> &'static str {
        match self {
            Self::ParabolicY => "Parabolic GRIN lens",
            Self::LinearY => "Linear gradient / mirage",
            Self::Radial => "Radial GRIN (Luneburg-like)",
        }
    }
}

pub(super) fn index_and_grad(
    profile: GrinProfile,
    n0: f64,
    delta: f64,
    half_x: f64,
    half_y: f64,
    local: V,
) -> (f64, V) {
    let hx = half_x.max(1e-3);
    let hy = half_y.max(1e-3);
    let raw = match profile {
        GrinProfile::ParabolicY => {
            let uy = local.y / hy;
            let n = n0 - delta * uy * uy;
            let gy = -2. * delta * local.y / (hy * hy);
            (n, V::new(0., gy))
        }
        GrinProfile::LinearY => {
            let uy = local.y / hy;
            let n = n0 + delta * uy;
            let gy = delta / hy;
            (n, V::new(0., gy))
        }
        GrinProfile::Radial => {
            let ux = local.x / hx;
            let uy = local.y / hy;
            let n = n0 - delta * (ux * ux + uy * uy);
            let gx = -2. * delta * local.x / (hx * hx);
            let gy = -2. * delta * local.y / (hy * hy);
            (n, V::new(gx, gy))
        }
    };
    if raw.0 <= 1.001 {
        (1.001, V::zeros())
    } else {
        raw
    }
}

fn refract_dir(d: &mut V, n: V, ratio: f64) -> bool {
    let cos = d.dot(&n);
    let v = (*d - n * cos) * ratio;
    let k = 1. - v.norm_squared();
    if k < 0. {
        *d -= 2. * cos * n;
        *d = d.normalize();
        false
    } else {
        *d = (v + n * k.sqrt().copysign(cos)).normalize();
        true
    }
}

fn box_normal(p: V, hx: f64, hy: f64) -> V {
    let dx = (p.x.abs() - hx).abs();
    let dy = (p.y.abs() - hy).abs();
    if dx <= dy {
        V::new(if p.x >= 0. { 1. } else { -1. }, 0.)
    } else {
        V::new(0., if p.y >= 0. { 1. } else { -1. })
    }
}

fn clip_exit(a: V, b: V, hx: f64, hy: f64) -> Option<(f64, V)> {
    let delta = b - a;
    let mut best_t = f64::INFINITY;
    let mut best_n = V::new(1., 0.);
    if delta.x > 1e-12 && b.x > hx {
        let t = ((hx - a.x) / delta.x).clamp(0., 1.);
        if t < best_t {
            best_t = t;
            best_n = V::new(1., 0.);
        }
    } else if delta.x < -1e-12 && b.x < -hx {
        let t = ((-hx - a.x) / delta.x).clamp(0., 1.);
        if t < best_t {
            best_t = t;
            best_n = V::new(-1., 0.);
        }
    }
    if delta.y > 1e-12 && b.y > hy {
        let t = ((hy - a.y) / delta.y).clamp(0., 1.);
        if t < best_t {
            best_t = t;
            best_n = V::new(0., 1.);
        }
    } else if delta.y < -1e-12 && b.y < -hy {
        let t = ((-hy - a.y) / delta.y).clamp(0., 1.);
        if t < best_t {
            best_t = t;
            best_n = V::new(0., -1.);
        }
    }
    best_t.is_finite().then_some((best_t, best_n))
}

pub(super) fn trace_grin(
    p: &Part,
    nm: f64,
    ray: &mut Ray,
    light: &mut Stokes,
    draw: &mut impl FnMut(V, V, Stokes, f64),
) -> bool {
    let axis = p.axis();
    let tangent = p.tangent();
    let hx = 0.5 * p.thick;
    let hy = p.half;
    let n0 = p.ior(nm).max(1.001);
    let profile = p.grin_profile;
    let delta = p.grin_delta;

    let to_local_p = |w: V| V::new((w - p.pos).dot(&axis), (w - p.pos).dot(&tangent));
    let to_local_d = |d: V| V::new(d.dot(&axis), d.dot(&tangent));
    let to_world_p = |l: V| p.pos + axis * l.x + tangent * l.y;
    let to_world_d = |d: V| (axis * d.x + tangent * d.y).normalize();

    let mut cur_r = to_local_p(ray.p);
    let mut dir = to_local_d(ray.d).normalize();
    let entry_n = box_normal(cur_r, hx, hy);
    let (n_in, _) = index_and_grad(profile, n0, delta, hx, hy, cur_r);
    let cos_in = dir.dot(&entry_n).abs();
    let entered = refract_dir(&mut dir, entry_n, 1. / n_in);
    light.glass(1. / n_in, cos_in, entered.then(|| dir.dot(&entry_n).abs()));
    if !entered {
        ray.p = to_world_p(cur_r);
        ray.d = to_world_d(dir);
        return true;
    }

    let step_mm = (p.thick.min(p.half * 2.) / 32.).clamp(0.35, 2.0);
    let trans_per_10 = p.transmission(nm);
    let mut cur_p = dir * n_in;

    let deriv = |r: V, mom: V| -> (V, V) {
        let (n, g) = index_and_grad(profile, n0, delta, hx, hy, r);
        (mom, g * n)
    };

    // Allow several diagonal traversals, including internal reflections.
    // Exhaustion means the path is trapped, never an exit into air.
    let steps = (8. * hx.hypot(hy) / step_mm).ceil().clamp(180., 8192.) as usize;
    for _ in 0..steps {
        if light.i <= 1e-10 {
            return false;
        }
        let (n_cur, _) = index_and_grad(profile, n0, delta, hx, hy, cur_r);
        let h_tau = step_mm / n_cur.max(1.001);

        let (k1_r, k1_p) = deriv(cur_r, cur_p);
        let (k2_r, k2_p) = deriv(cur_r + k1_r * (0.5 * h_tau), cur_p + k1_p * (0.5 * h_tau));
        let (k3_r, k3_p) = deriv(cur_r + k2_r * (0.5 * h_tau), cur_p + k2_p * (0.5 * h_tau));
        let (k4_r, k4_p) = deriv(cur_r + k3_r * h_tau, cur_p + k3_p * h_tau);

        let next_r = cur_r + (k1_r + k2_r * 2. + k3_r * 2. + k4_r) * (h_tau / 6.);
        let next_p = cur_p + (k1_p + k2_p * 2. + k3_p * 2. + k4_p) * (h_tau / 6.);

        if let Some((frac, out_n)) = clip_exit(cur_r, next_r, hx, hy) {
            let exit_r = cur_r + (next_r - cur_r) * frac;
            let ds = (exit_r - cur_r).norm();
            if trans_per_10 < 1. {
                light.scale(trans_per_10.powf(ds / 10.));
            }
            draw(to_world_p(cur_r), to_world_p(exit_r), *light, n_cur);

            let (n_exit, _) = index_and_grad(profile, n0, delta, hx, hy, exit_r);
            let mut exit_dir = (cur_p + (next_p - cur_p) * frac).normalize();
            let cos_e = exit_dir.dot(&out_n).abs();
            let exited = refract_dir(&mut exit_dir, out_n, n_exit);
            light.glass(n_exit, cos_e, exited.then(|| exit_dir.dot(&out_n).abs()));
            if exited {
                ray.p = to_world_p(exit_r + out_n * 1e-4);
                ray.d = to_world_d(exit_dir);
                return true;
            }
            // Total internal reflection inside GRIN slab: continue stepping from boundary.
            cur_r = exit_r - out_n * 1e-4;
            cur_p = exit_dir * n_exit;
        } else {
            let ds = (next_r - cur_r).norm();
            if trans_per_10 < 1. {
                light.scale(trans_per_10.powf(ds / 10.));
            }
            draw(to_world_p(cur_r), to_world_p(next_r), *light, n_cur);
            let (n_next, _) = index_and_grad(profile, n0, delta, hx, hy, next_r);
            cur_r = next_r;
            cur_p = next_p.normalize() * n_next;
        }
    }

    false
}

#[cfg(test)]
mod tests {
    use super::super::{Kind, Part, trace};
    use super::*;

    #[test]
    fn long_slab_exits_before_returning_control_to_free_space() {
        let mut p = Part::new(Kind::Grin, 120.);
        p.thick = 200.;
        p.half = 10.;
        p.grin_delta = 0.;
        let src = Part::new(Kind::Source, 0.);
        let mut ray = src.launch(0.);
        ray.p = p.world(-100., 0.);
        let mut light = Stokes::emit(&src, 0., 550.);
        assert!(trace_grin(
            &p,
            550.,
            &mut ray,
            &mut light,
            &mut |_, _, _, _| {}
        ));
        assert!(ray.p.x > 220. && ray.d.x > 0.999);
    }
    #[test]
    fn parabolic_grin_focuses_and_linear_mirage_bends_toward_high_index() {
        let mut source = Part::new(Kind::Source, 0.);
        source.emission = super::super::Emission::SingleRay;
        source.pos.y = 14.;

        let mut grin = Part::new(Kind::Grin, 60.);
        grin.half = 29.;
        grin.thick = 45.;
        grin.grin_profile = GrinProfile::ParabolicY;
        grin.grin_delta = 0.2;

        let out = trace(std::slice::from_ref(&grin), source.launch(0.), 550.).unwrap();
        assert!(
            out.d.y < -0.05,
            "parabolic GRIN should bend +y ray downward: {:?}",
            out.d
        );

        grin.grin_profile = GrinProfile::LinearY;
        grin.grin_delta = 0.25;
        let mirage = trace(std::slice::from_ref(&grin), source.launch(0.), 550.).unwrap();
        assert!(
            mirage.d.y > 0.05,
            "linear +delta GRIN should bend ray toward +y: {:?}",
            mirage.d
        );
    }
}
