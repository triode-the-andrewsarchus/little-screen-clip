//! 4×4 complex Redheffer S-matrix composition for isotropic exterior coatings on crystals.
use super::{C, Crystal, Face, V, Wave, air_modes, evanescent_air_modes, reference};
use crate::fresnel::layers::Layer;
use nalgebra::{Matrix2, Matrix4, Vector4};
use std::f64::consts::TAU;

fn block(m: &Matrix4<C>, row: usize, col: usize) -> Matrix2<C> {
    Matrix2::from_fn(|r, c| m[(row + r, col + c)])
}

fn assemble(s11: Matrix2<C>, s12: Matrix2<C>, s21: Matrix2<C>, s22: Matrix2<C>) -> Matrix4<C> {
    let mut out = Matrix4::zeros();
    for r in 0..2 {
        for c in 0..2 {
            out[(r, c)] = s11[(r, c)];
            out[(r, c + 2)] = s12[(r, c)];
            out[(r + 2, c)] = s21[(r, c)];
            out[(r + 2, c + 2)] = s22[(r, c)];
        }
    }
    out
}

/// 4×4 block Redheffer star product for 4-port scattering matrices partitioned into
/// `[front (rows/cols 0..2), back (rows/cols 2..4)]`.
pub(super) fn star4(a: Matrix4<C>, b: Matrix4<C>) -> Option<Matrix4<C>> {
    let a11 = block(&a, 0, 0);
    let a12 = block(&a, 0, 2);
    let a21 = block(&a, 2, 0);
    let a22 = block(&a, 2, 2);
    let b11 = block(&b, 0, 0);
    let b12 = block(&b, 0, 2);
    let b21 = block(&b, 2, 0);
    let b22 = block(&b, 2, 2);
    let id = Matrix2::identity();
    let d1 = (id - b11 * a22).try_inverse()?;
    let d2 = (id - a22 * b11).try_inverse()?;
    let c11 = a11 + a12 * d1 * b11 * a21;
    let c12 = a12 * d1 * b12;
    let c21 = b21 * d2 * a21;
    let c22 = b22 + b21 * d2 * a22 * b12;
    Some(assemble(c11, c12, c21, c22))
}

fn star2(a: Matrix2<C>, b: Matrix2<C>) -> Option<Matrix2<C>> {
    // General 2×2 Redheffer star product (`S[(0,0)]=r_front`, `S[(0,1)]=t_back`, `S[(1,0)]=t_fwd`, `S[(1,1)]=r_back`).
    let denom = C::from(1.) - a[(1, 1)] * b[(0, 0)];
    if denom.norm_sqr() < 1e-24 {
        return None;
    }
    let inv = C::from(1.) / denom;
    let s11 = a[(0, 0)] + a[(0, 1)] * b[(0, 0)] * inv * a[(1, 0)];
    let s12 = a[(0, 1)] * inv * b[(0, 1)];
    let s21 = b[(1, 0)] * inv * a[(1, 0)];
    let s22 = b[(1, 1)] + b[(1, 0)] * a[(1, 1)] * inv * b[(0, 1)];
    Some(Matrix2::new(s11, s12, s21, s22))
}

/// 2×2 symmetric layer S-matrices (`S_s` and `S_p`) embedded inside
/// a lossless propagating reference medium of index `n0` and normal wave number `q0`.
fn layer_sp(n0: f64, q0: f64, u2: f64, layer: Layer, nm: f64) -> (Matrix2<C>, Matrix2<C>) {
    if layer.thickness_nm <= 0. {
        let id = Matrix2::new(C::default(), C::from(1.), C::from(1.), C::default());
        return (id, id);
    }
    let n2 = layer.index * layer.index;
    let q2 = n2 - C::from(u2);
    let mut q = q2.sqrt();
    if q.im < 0. || (q.im == 0. && q.re < 0.) {
        q = -q;
    }
    let k = TAU * layer.thickness_nm / nm;
    let phase = q * k;
    let p = C::from_polar((-phase.im).exp(), phase.re);
    let round = p * p;
    let diag = (C::from(1.) + round) * 0.5;
    let y_sinc = if phase.norm_sqr() < 1e-6 {
        let z = phase * phase;
        -C::i() * k * p * (C::from(1.) - z / 6. + z * z / 120.)
    } else {
        (C::from(1.) - round) / (2. * q)
    };
    let solve = |y0: f64, m01: C, m10: C| -> Matrix2<C> {
        let a = diag + m01 * y0;
        let b = m10 / y0 + diag;
        let den = a + b;
        let r = (a - b) / den;
        let t = (2. * p) / den;
        Matrix2::new(r, t, t, r)
    };
    let rs_ts = solve(q0, y_sinc, y_sinc * q2);
    let rp_tp = solve(q0 / (n0 * n0), y_sinc * n2, y_sinc * q2 / n2);
    (rs_ts, rp_tp)
}

fn stack_s_matrix(n0: f64, q0: f64, u2: f64, layers: &[Layer], nm: f64) -> Option<Matrix4<C>> {
    let mut acc_s = Matrix2::new(C::default(), C::from(1.), C::from(1.), C::default());
    let mut acc_p = acc_s;
    for &layer in layers {
        if layer.thickness_nm <= 0. {
            continue;
        }
        let (ls, lp) = layer_sp(n0, q0, u2, layer, nm);
        acc_s = star2(acc_s, ls)?;
        acc_p = star2(acc_p, lp)?;
    }
    let s11 = Matrix2::new(acc_s[(0, 0)], C::default(), C::default(), acc_p[(0, 0)]);
    let s12 = Matrix2::new(acc_s[(0, 1)], C::default(), C::default(), acc_p[(0, 1)]);
    let s21 = Matrix2::new(acc_s[(1, 0)], C::default(), C::default(), acc_p[(1, 0)]);
    let s22 = Matrix2::new(acc_s[(1, 1)], C::default(), C::default(), acc_p[(1, 1)]);
    Some(assemble(s11, s12, s21, s22))
}

fn sp_modes(n: V, tangent: V, q0: f64, s_hat: V) -> [Wave; 2] {
    let k = tangent + n * q0;
    let ray = k.normalize();
    let e_p = ray.cross(&s_hat);
    [
        Wave {
            k: k.cast(),
            ray,
            e: s_hat.cast(),
            propagating: true,
        },
        Wave {
            k: k.cast(),
            ray,
            e: e_p.cast(),
            propagating: true,
        },
    ]
}

impl Crystal {
    /// Solve the 4×4 boundary matrix for an air/crystal interface coated with isotropic
    /// multi-layer thin films (`layers` ordered from air toward crystal).
    pub fn face_coated(self, n: V, tangent: V, layers: &[Layer], nm: f64) -> Option<Face> {
        if layers.iter().all(|l| l.thickness_nm <= 0.) || !nm.is_finite() || nm <= 0. {
            return self.face(n, tangent);
        }
        if !tangent.iter().all(|v| v.is_finite())
            || tangent.dot(&n).abs() > 1e-7
            || (n.norm_squared() - 1.).abs() > 1e-7
        {
            return None;
        }
        let u2 = tangent.norm_squared();
        let n0 = (u2.sqrt() + 0.5).max(1.25);
        let q0 = (n0 * n0 - u2).sqrt();
        let s_hat = tangent
            .try_normalize(1e-12)
            .map_or_else(|| reference(n), |u| u.cross(&n).normalize());
        let a = reference(n);
        let b = n.cross(&a);
        let mat = |left: [Wave; 2], right: [Wave; 2]| {
            let [l0, l1] = left.map(|w| w.boundary(n, a, b));
            let [r0, r1] = right.map(|w| w.boundary(n, a, b));
            Matrix4::from_columns(&[l0, l1, -r0, -r1])
        };

        // Left block: air <-> reference medium n0.
        let c2 = 1. - u2;
        let air_propagating = c2 > 1e-14;
        let n0_fwd = sp_modes(n, tangent, q0, s_hat);
        let n0_bwd = sp_modes(n, tangent, -q0, s_hat);
        let (air_out_dir, s_left) = if air_propagating {
            let axial = n * c2.sqrt();
            let air_out = tangent - axial;
            let air_in = tangent + axial;
            let out_m = mat(air_modes(air_out), n0_fwd);
            let in_m = mat(air_modes(air_in), n0_bwd);
            (air_out, -out_m.lu().solve(&in_m)?)
        } else {
            let out_m = mat(evanescent_air_modes(n, tangent, c2), n0_fwd);
            let [r0, r1] = n0_bwd.map(|w| w.boundary(n, a, b));
            let z = Vector4::zeros();
            let in_m = Matrix4::from_columns(&[z, z, -r0, -r1]);
            (n, -out_m.lu().solve(&in_m)?)
        };

        // Film stack embedded in n0 <-> n0.
        let s_films = stack_s_matrix(n0, q0, u2, layers, nm)?;

        // Right block: reference medium n0 <-> crystal.
        let inner = self.waves(n, tangent);
        let out_r = mat(n0_bwd, inner);
        let in_r = mat(n0_fwd, self.waves(-n, tangent));
        let s_right = -out_r.lu().solve(&in_r)?;

        let ports = star4(star4(s_left, s_films)?, s_right)?;
        Some(Face {
            ports,
            air: air_out_dir,
            air_propagating,
            inner,
        })
    }
}
