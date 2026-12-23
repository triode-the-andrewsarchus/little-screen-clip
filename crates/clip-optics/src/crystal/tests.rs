use super::*;
use crate::{
    C,
    field::{Field, Grid, jones::Jones, phasor},
};
use std::sync::atomic::AtomicBool;

fn plate(axis: V) -> Crystal {
    Crystal::new(Material::Calcite, 589.3, axis).unwrap()
}

#[test]
fn normal_incidence_matches_index_ellipsoid_walkoff_and_interface_admittance() {
    let c = plate(V::x() + V::y());
    let (no, ne) = (c.ordinary, c.extraordinary);
    assert!(
        (no - 1.6583).abs() < 0.00005 && (ne - 1.4861).abs() < 0.00005,
        "{no} {ne}"
    );
    let f = c.face(V::x(), V::zeros()).unwrap();
    let [a, o, e] = f.separate(None, [1., 0., 0., 0.]);
    let slope = (ne * ne - no * no) / (ne * ne + no * no);
    assert!((e.direction.y / e.direction.x - slope).abs() < 1e-12);
    assert!((o.direction - V::x()).norm() < 1e-12);
    assert!((e.wave_normal - V::x()).norm() < 1e-12);
    let admittance = (2. / (ne.powi(-2) + no.powi(-2))).sqrt();
    let t = |n: f64| 2. * n / (1. + n).powi(2);
    assert!((o.stokes[0] - t(no)).abs() < 1e-12 && (e.stokes[0] - t(admittance)).abs() < 1e-12);
    assert!((o.stokes[1] - o.stokes[0]).abs() < 1e-12 && (e.stokes[1] + e.stokes[0]).abs() < 1e-12);
    assert!((o.phase_index - no).abs() < 1e-12);
    assert!((e.phase_index / e.direction.x - admittance).abs() < 1e-12);
    assert!((a.stokes[0] + t(no) + t(admittance) - 1.).abs() < 1e-12);
}

#[test]
fn all_four_boundary_ports_are_orthogonal_and_preserve_flux_even_out_of_plane() {
    for axis in [V::x(), V::z(), V::new(0.7, 0.33, -0.18)] {
        for u in [V::zeros(), V::new(0., 0.001, -0.08), V::new(0., 0.55, 0.8)] {
            for n in [V::x(), -V::x()] {
                let f = plate(axis).face(n, u).unwrap();
                assert!((f.ports.adjoint() * f.ports - Matrix4::identity()).norm() < 1e-11);
                for input in [
                    None,
                    Some(Eigenwave::Ordinary),
                    Some(Eigenwave::Extraordinary),
                ] {
                    let arms = f.separate(input, [1., 0.3, 0.4, 0.7]);
                    assert!((arms.iter().map(|a| a.stokes[0]).sum::<f64>() - 1.).abs() < 1e-11);
                    assert!((arms.iter().map(|a| a.probability).sum::<f64>() - 1.).abs() < 1e-11);
                    for a in arms {
                        let [i, q, u, v] = a.stokes;
                        assert!(i + 1e-12 >= q.hypot(u).hypot(v));
                        assert_eq!(a.direction.dot(&n) > 0., a.mode.is_some());
                    }
                }
            }
        }
    }
}

#[test]
fn coherent_crystal_matches_two_airy_etalons_including_phase_and_resonance() {
    let c = plate(V::y());
    for w in [0., 0.25 / c.ordinary, 1.5 / c.extraordinary, 1012.34] {
        let t = c.transmission(V::x(), V::zeros(), w).unwrap();
        assert!(t[(0, 1)].norm() + t[(1, 0)].norm() < 1e-12);
        for (i, n) in [c.ordinary, c.extraordinary].into_iter().enumerate() {
            let r = ((n - 1.) / (n + 1.)).powi(2);
            let p = phasor(n * w);
            let expect = (1. - r) * p / (1. - r * p * p);
            assert!((t[(i, i)] - expect).norm() < 5e-11, "{w}: {t:?} {expect}");
        }
    }
}

#[test]
fn isotropic_limit_retains_arbitrary_elliptic_input_and_analytic_oblique_phase() {
    let n = 1.45;
    let c = Crystal::new(
        Material::Constant {
            ordinary: n,
            extraordinary: n,
        },
        500.,
        V::new(1., 2., 3.),
    )
    .unwrap();
    let u = 0.6;
    let q = (n * n - u * u).sqrt();
    let t = c.transmission(V::x(), V::y() * u, 7. / q).unwrap();
    assert!((t - nalgebra::Matrix2::<C>::identity()).norm() < 1e-12);
}

#[test]
fn angular_spectrum_gaussian_peak_follows_the_extraordinary_energy_ray() {
    let c = plate(V::x() + V::y());
    let g = Grid::new(128, 0.01, 589.3).unwrap();
    let beam = Field::generate(g, |x, y| C::from((-(x * x + y * y) / 0.003).exp()));
    let mut field = Jones::polarized(beam, 90., 0.);
    let initial = field.power();
    c.propagate(&mut field, 2., &AtomicBool::new(false))
        .unwrap();
    let peak = field
        .samples()
        .map(|v| v[1].norm_sqr())
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap()
        .0;
    let d = c.waves(V::x(), V::zeros())[1].ray;
    assert!((g.xy(peak)[1] - 2. * d.y / d.x).abs() < g.pitch_mm());
    assert!(field.power() < initial && field.power() > initial * 0.8);
}

#[test]
fn total_internal_reflection_conserves_flux_including_partial_mode_conversion_and_evanescent_e_mode()
 {
    let c = Crystal::new(Material::Calcite, 589.3, (V::x() + V::y()).normalize()).unwrap();
    let n = V::x();
    // |u| > 1.0 gives evanescent air; around 1.2..1.45 both internal modes can propagate while air is TIR;
    // around 1.56..1.65 ordinary reflects while extraordinary can become evanescent.
    for u_mag in [1.15, 1.38, 1.56] {
        let u = V::y() * u_mag;
        let f = c.face(n, u).unwrap();
        let [a, o, e] = f.separate(Some(Eigenwave::Ordinary), [1., 0., 0., 0.]);
        assert_eq!(a.stokes[0], 0., "air must not carry real power in TIR");
        assert!(
            (o.stokes[0] + e.stokes[0] - 1.).abs() < 1e-10,
            "u={u_mag}: o={} e={}",
            o.stokes[0],
            e.stokes[0]
        );
    }
}

#[test]
fn coated_isotropic_crystal_matches_fresnel_layers_exactly_and_ar_reduces_calcite_reflection() {
    use crate::fresnel::layers::{self, Layer};
    let n_glass = 1.52;
    let iso = Crystal::new(
        Material::Constant {
            ordinary: n_glass,
            extraordinary: n_glass,
        },
        550.,
        V::new(0.4, 0.7, 0.2),
    )
    .unwrap();
    let stacks = [
        [
            Layer {
                index: C::from(1.38),
                thickness_nm: 99.64,
            },
            Layer::default(),
        ],
        [
            Layer {
                index: C::from(1.38),
                thickness_nm: 95.0,
            },
            Layer {
                index: C::from(2.05),
                thickness_nm: 67.0,
            },
        ],
        [
            Layer {
                index: C::new(0.43, 3.2),
                thickness_nm: 19.0,
            },
            Layer::default(),
        ],
    ];
    for (idx, stack) in stacks.iter().enumerate() {
        for cos in [1.0_f64, 0.78, 0.45] {
            let sin = (1. - cos * cos).sqrt();
            let u = V::y() * sin;
            let f = iso.face_coated(V::x(), u, stack, 550.).unwrap();
            let resp = layers::solve(1.0, C::from(n_glass), *stack, cos, 550.);
            let [a_s, o_s, e_s] = f.separate(None, [1., 1., 0., 0.]);
            let [a_p, o_p, e_p] = f.separate(None, [1., -1., 0., 0.]);
            let r_s = resp.ports.r[0].norm_sqr();
            let t_s = resp.ports.t[0].norm_sqr();
            let r_p = resp.ports.r[1].norm_sqr();
            let t_p = resp.ports.t[1].norm_sqr();
            assert!(
                (a_s.stokes[0] - r_s).abs() < 1e-10
                    && ((o_s.stokes[0] + e_s.stokes[0]) - t_s).abs() < 1e-10,
                "stack={idx} cos={cos}: crystal S=({}, {}) vs layers=({r_s}, {t_s})",
                a_s.stokes[0],
                o_s.stokes[0] + e_s.stokes[0]
            );
            assert!(
                (a_p.stokes[0] - r_p).abs() < 1e-10
                    && ((o_p.stokes[0] + e_p.stokes[0]) - t_p).abs() < 1e-10,
                "stack={idx} cos={cos}: crystal P=({}, {}) vs layers=({r_p}, {t_p})",
                a_p.stokes[0],
                o_p.stokes[0] + e_p.stokes[0]
            );
            if idx < 2 {
                assert!((f.ports.adjoint() * f.ports - Matrix4::identity()).norm() < 1e-10);
            } else {
                // Absorbing lossy coating stays passive.
                assert!(a_s.stokes[0] + o_s.stokes[0] + e_s.stokes[0] < 0.99);
            }
        }
    }

    // Calcite with quarter-wave MgF2 coating reduces bare reflection cleanly.
    let calcite = plate(V::x() + V::y());
    let bare = calcite.face(V::x(), V::zeros()).unwrap();
    let ar = [Layer {
        index: C::from(1.38),
        thickness_nm: 550. / (4. * 1.38),
    }];
    let coated = calcite.face_coated(V::x(), V::zeros(), &ar, 550.).unwrap();
    assert!((coated.ports.adjoint() * coated.ports - Matrix4::identity()).norm() < 1e-10);
    let r_bare = bare.separate(None, [1., 0., 0., 0.])[0].stokes[0];
    let r_coat = coated.separate(None, [1., 0., 0., 0.])[0].stokes[0];
    assert!(r_coat < r_bare * 0.4, "bare={r_bare} coated={r_coat}");

    // Coherent asymmetric-2-layer coated calcite cavity stays strictly passive/unitary at |T| <= 1.
    let two = [
        Layer {
            index: C::from(1.38),
            thickness_nm: 95.0,
        },
        Layer {
            index: C::from(2.05),
            thickness_nm: 67.0,
        },
    ];
    let t = calcite
        .transmission_coated(V::x(), V::y() * 0.25, 12.5, &two, 550.)
        .unwrap();
    let max_gain = (t.adjoint() * t)
        .eigenvalues()
        .unwrap()
        .iter()
        .map(|z| z.re)
        .fold(0., f64::max);
    assert!(
        max_gain <= 1. + 1e-10,
        "non-passive coated cavity: {max_gain}"
    );
}
