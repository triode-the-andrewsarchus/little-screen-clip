//! 4x4 Berreman transfer-matrix eigensolver for arbitrary lossless biaxial crystals.
//! Solves for the two forward-propagating (or forward-decaying under TIR) eigenwaves
//! given a world-space symmetric dielectric tensor `epsilon`, unit inward normal `n`,
//! and real tangential wave vector `u`.

use super::{Wave, reference};
use crate::C;
use nalgebra::{Matrix3, Matrix4, Vector3};

type V = Vector3<f64>;
type Vc = Vector3<C>;

fn poynting_pair(n: V, k: V, e1: V, e2: V) -> f64 {
    let h1 = k.cross(&e1);
    let h2 = k.cross(&e2);
    n.dot(&(e1.cross(&h2) + e2.cross(&h1)))
}

fn build_wave_operator_real(tensor: &Matrix3<f64>, k: V) -> Matrix3<f64> {
    let kk = k * k.transpose();
    let k2 = k.norm_squared();
    kk - Matrix3::identity() * k2 + tensor
}

fn build_wave_operator_complex(tensor: &Matrix3<f64>, k: Vc) -> Matrix3<C> {
    let kk = Matrix3::from_fn(|i, j| k[i] * k[j]);
    let k2 = k[0] * k[0] + k[1] * k[1] + k[2] * k[2];
    kk - Matrix3::identity() * k2 + tensor.cast::<C>()
}

fn smallest_right_singular_vectors_real(mat: Matrix3<f64>) -> Option<[(f64, V); 3]> {
    let svd = mat.svd(false, true);
    let v_t = svd.v_t?;
    let mut pairs = [
        (svd.singular_values[0], v_t.row(0).transpose().into_owned()),
        (svd.singular_values[1], v_t.row(1).transpose().into_owned()),
        (svd.singular_values[2], v_t.row(2).transpose().into_owned()),
    ];
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    Some(pairs)
}

fn smallest_right_singular_vectors_complex(mat: Matrix3<C>) -> Option<[(f64, Vc); 3]> {
    let svd = mat.svd(false, true);
    let v_t = svd.v_t?;
    let col = |r: usize| v_t.row(r).transpose().map(|z| z.conj());
    let mut pairs = [
        (svd.singular_values[0], col(0)),
        (svd.singular_values[1], col(1)),
        (svd.singular_values[2], col(2)),
    ];
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    Some(pairs)
}

/// Builds the 4x4 Berreman propagation matrix `Delta` where `Delta * psi = q * psi`
/// for tangential field vector `psi = [E_a, E_b, H_a, H_b]^T` in orthonormal frame `(a, b, n)`.
fn berreman_matrix(tensor: &Matrix3<f64>, n: V, u: V) -> Matrix4<f64> {
    let a = reference(n);
    let b = n.cross(&a);
    let frame = Matrix3::from_columns(&[a, b, n]);
    let eps = frame.transpose() * tensor * frame;
    let ua = u.dot(&a);
    let ub = u.dot(&b);
    let e_aa = eps[(0, 0)];
    let e_ab = eps[(0, 1)];
    let e_an = eps[(0, 2)];
    let e_bb = eps[(1, 1)];
    let e_bn = eps[(1, 2)];
    let e_nn = eps[(2, 2)].max(1e-12);

    // E_n and H_n as linear combinations of [E_a, E_b, H_a, H_b]
    let en = [-e_an / e_nn, -e_bn / e_nn, ub / e_nn, -ua / e_nn];
    let hn = [-ub, ua, 0.0, 0.0];

    let mut delta = Matrix4::zeros();
    for j in 0..4 {
        let da = (if j == 0 {
            e_aa
        } else if j == 1 {
            e_ab
        } else {
            0.0
        }) + e_an * en[j];
        let db = (if j == 0 {
            e_ab
        } else if j == 1 {
            e_bb
        } else {
            0.0
        }) + e_bn * en[j];
        delta[(0, j)] = ua * en[j] + if j == 3 { 1.0 } else { 0.0 };
        delta[(1, j)] = ub * en[j] - if j == 2 { 1.0 } else { 0.0 };
        delta[(2, j)] = ua * hn[j] - db;
        delta[(3, j)] = ub * hn[j] + da;
    }
    delta
}

/// Solves for the 2 forward eigenwaves (`[fast, slow]`) into `+n` for a lossless crystal
/// with symmetric dielectric tensor `tensor`.
pub(super) fn waves_biaxial(tensor: &Matrix3<f64>, n: V, u: V) -> [Wave; 2] {
    waves_biaxial_attempt(tensor, n, u, 0)
}

fn waves_biaxial_attempt(tensor: &Matrix3<f64>, n: V, u: V, depth: u8) -> [Wave; 2] {
    let delta = berreman_matrix(tensor, n, u);
    let evals = delta.complex_eigenvalues();

    let mut reals = Vec::with_capacity(4);
    let mut complex_fwd = Vec::with_capacity(2);
    for q in evals.iter().copied() {
        if q.im.abs() <= 1e-8 {
            reals.push(q.re);
        } else if q.im > 0.0 {
            complex_fwd.push(q);
        }
    }
    reals.sort_by(f64::total_cmp);

    let mut forward = Vec::with_capacity(2);

    // Group real eigenvalues within 1e-7 to catch 2D optic-axis / isotropic degeneracies.
    let mut i = 0;
    while i < reals.len() {
        if i + 1 < reals.len() && (reals[i + 1] - reals[i]).abs() <= 1e-7 {
            let q_avg = 0.5 * (reals[i] + reals[i + 1]);
            let k = u + n * q_avg;
            if let Some(pairs) =
                smallest_right_singular_vectors_real(build_wave_operator_real(tensor, k))
            {
                let (s0, e1_raw) = pairs[0];
                let (s1, e2_raw) = pairs[1];
                let e1 = e1_raw.normalize();
                if s1 < 1e-5 && s0 <= s1 {
                    // 2D degenerate forward (or backward) eigenspace
                    let h1 = k.cross(&e1);
                    let sn1 = n.dot(&e1.cross(&h1));
                    if sn1 > 0.0 {
                        let denom = poynting_pair(n, k, e1, e1).max(1e-12);
                        let e2 = (e2_raw.normalize()
                            - e1 * (poynting_pair(n, k, e1, e2_raw.normalize()) / denom))
                            .try_normalize(1e-12)
                            .unwrap_or_else(|| k.cross(&e1).normalize());
                        for e in [e1, e2] {
                            let h = k.cross(&e);
                            let s_vec = e.cross(&h);
                            if n.dot(&s_vec) > 0.0 {
                                forward.push(Wave {
                                    k: k.cast(),
                                    ray: s_vec.normalize(),
                                    e: e.cast(),
                                    propagating: true,
                                });
                            }
                        }
                    }
                } else {
                    let h = k.cross(&e1);
                    let s_vec = e1.cross(&h);
                    if n.dot(&s_vec) > 1e-12 {
                        forward.push(Wave {
                            k: k.cast(),
                            ray: s_vec.normalize(),
                            e: e1.cast(),
                            propagating: true,
                        });
                    }
                }
            }
            i += 2;
        } else {
            let k = u + n * reals[i];
            if let Some(pairs) =
                smallest_right_singular_vectors_real(build_wave_operator_real(tensor, k))
            {
                let e = pairs[0].1.normalize();
                let h = k.cross(&e);
                let s_vec = e.cross(&h);
                if n.dot(&s_vec) > 0.0 {
                    forward.push(Wave {
                        k: k.cast(),
                        ray: s_vec.normalize(),
                        e: e.cast(),
                        propagating: true,
                    });
                }
            }
            i += 1;
        }
    }

    // Extract forward-decaying evanescent modes.
    if complex_fwd.len() == 2 && (complex_fwd[0] - complex_fwd[1]).norm() <= 1e-7 {
        let q_avg = (complex_fwd[0] + complex_fwd[1]) * 0.5;
        let k = u.cast::<C>() + n.cast::<C>() * q_avg;
        if let Some(pairs) =
            smallest_right_singular_vectors_complex(build_wave_operator_complex(tensor, k))
        {
            let e1 = pairs[0].1.normalize();
            let e2 = (pairs[1].1 - e1 * e1.dot(&pairs[1].1)).normalize();
            for e in [e1, e2] {
                forward.push(Wave {
                    k,
                    ray: n,
                    e,
                    propagating: false,
                });
            }
        }
    } else {
        for q in complex_fwd {
            let k = u.cast::<C>() + n.cast::<C>() * q;
            if let Some(pairs) =
                smallest_right_singular_vectors_complex(build_wave_operator_complex(tensor, k))
            {
                forward.push(Wave {
                    k,
                    ray: n,
                    e: pairs[0].1.normalize(),
                    propagating: false,
                });
            }
        }
    }

    // At an exact critical-angle turning point, two roots coalesce (Jordan block);
    // nudge tangential magnitude slightly inside or outside TIR once so 2 modes exist.
    if forward.len() != 2 && depth == 0 {
        let u_nudged = u * (1.0 - 1e-10);
        if (u_nudged - u).norm() > 0.0 {
            return waves_biaxial_attempt(tensor, n, u_nudged, 1);
        }
    }

    if forward.len() >= 2 {
        let mut modes = [forward[0], forward[1]];
        modes.sort_by(|a, b| {
            b.propagating
                .cmp(&a.propagating)
                .then_with(|| a.k.norm_squared().total_cmp(&b.k.norm_squared()))
        });
        modes
    } else {
        let fallback = Wave {
            k: (u + n).cast(),
            ray: n,
            e: reference(n).cast(),
            propagating: true,
        };
        [forward.first().copied().unwrap_or(fallback), fallback]
    }
}
