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

#[test]
fn biaxial_solver_matches_uniaxial_across_orientations_and_obliquities() {
    use nalgebra::Matrix3;
    for mat in [Material::Calcite, Material::Quartz] {
        let [no, ne] = mat.indices(589.3).unwrap();
        let axes = [
            V::x(),
            V::y(),
            V::z(),
            V::new(0.4, -0.7, 0.59).normalize(),
            V::new(-0.2, 0.3, 0.93).normalize(),
        ];
        for axis in axes {
            let uni = Crystal::new(mat, 589.3, axis).unwrap();
            let x = reference(axis);
            let y = axis.cross(&x);
            let bia = Crystal::from_basis(
                Material::Biaxial {
                    nx: no,
                    ny: no,
                    nz: ne,
                },
                589.3,
                Matrix3::from_columns(&[x, y, axis]),
            )
            .unwrap();
            assert!(bia.is_biaxial());
            for (n, u) in [
                (V::x(), V::zeros()),
                (V::x(), V::new(0., 0.35, -0.25)),
                (V::y(), V::new(0.42, 0., 0.51)),
                (axis, V::zeros()),
                (
                    V::new(0.6, 0.8, 0.).normalize(),
                    V::new(-0.8, 0.6, 0.) * 0.72,
                ),
            ] {
                let mut wu = uni.waves(n, u);
                let mut wb = bia.waves(n, u);
                wu.sort_by(|a, b| a.k.norm_squared().total_cmp(&b.k.norm_squared()));
                wb.sort_by(|a, b| a.k.norm_squared().total_cmp(&b.k.norm_squared()));
                for (a, b) in wu.iter().zip(&wb) {
                    assert_eq!(a.propagating, b.propagating);
                    assert!(
                        (a.k - b.k).norm() < 1e-10,
                        "k mismatch for {mat:?}: {} vs {}",
                        a.k,
                        b.k
                    );
                    assert!(
                        (a.ray - b.ray).norm() < 1e-10,
                        "ray mismatch for {mat:?}: {} vs {}",
                        a.ray,
                        b.ray
                    );
                }

                // Air-side reflection & slab transmission matrices must match to < 1e-10.
                let fu = uni.face(n, u).unwrap();
                let fb = bia.face(n, u).unwrap();
                let ru = fu.ports.fixed_view::<2, 2>(0, 0);
                let rb = fb.ports.fixed_view::<2, 2>(0, 0);
                assert!((ru - rb).norm() < 1e-10, "R mismatch: {ru} vs {rb}");

                let tu = uni.transmission_coated(n, u, 8.5, &[], 589.3).unwrap();
                let tb = bia.transmission_coated(n, u, 8.5, &[], 589.3).unwrap();
                assert!((tu - tb).norm() < 1e-10, "T mismatch: {tu} vs {tb}");
            }
        }
    }
}

#[test]
fn biaxial_aragonite_and_ktp_conserve_flux_including_optic_axis_and_tir() {
    use nalgebra::Rotation3;
    // Rotate crystal axes into an arbitrary 3D orientation (yaw, pitch, roll).
    let basis = Rotation3::from_euler_angles(0.37, -0.52, 0.81).into_inner();
    for mat in [
        Material::Ktp,
        Material::Aragonite,
        Material::Topaz,
        Material::Mica,
    ] {
        let [nx, ny, nz] = mat.principal_indices(532.0).unwrap();
        assert!(nx <= ny && ny <= nz);
        let c = Crystal::from_basis(mat, 532.0, basis).unwrap();
        for (n, u) in [
            (V::x(), V::zeros()),
            (V::x(), V::new(0., 0.45, -0.35)),
            (V::y(), V::new(-0.5, 0., 0.6)),
        ] {
            let f = c.face(n, u).unwrap();
            assert!(
                (f.ports.adjoint() * f.ports - Matrix4::identity()).norm() < 1e-10,
                "unitarity failed for {mat:?}"
            );
            // Generic oblique propagation in biaxial crystal exhibits two distinct walk-off rays.
            if u.norm() > 0.1 {
                assert!(
                    (f.inner[0].k - f.inner[1].k).norm() > 1e-4,
                    "{mat:?} split collapsed"
                );
            }
        }
    }

    // Optic-axis incidence in aragonite: k aligned along primary optic axis in x-z plane
    // where n_eff == ny for both orthogonal D polarizations (conical refraction degeneracy).
    let [nx, ny, nz] = Material::Aragonite.principal_indices(589.3).unwrap();
    let sin2 = (nx.powi(-2) - ny.powi(-2)) / (nx.powi(-2) - nz.powi(-2));
    let omega = V::new(sin2.sqrt(), 0., (1. - sin2).sqrt());
    let aragonite = Crystal::from_basis(Material::Aragonite, 589.3, Matrix3::identity()).unwrap();
    let optic_waves = aragonite.waves(omega, V::zeros());
    assert!(optic_waves[0].propagating && optic_waves[1].propagating);
    assert!((optic_waves[0].k.norm() - ny).abs() < 1e-8);
    assert!((optic_waves[1].k.norm() - ny).abs() < 1e-8);
    let optic_face = aragonite.face(omega, V::zeros()).unwrap();
    assert!((optic_face.ports.adjoint() * optic_face.ports - Matrix4::identity()).norm() < 1e-10);

    // Crystal-to-air TIR and single-mode cutoff in aragonite (`nx = 1.530, nz = 1.686`):
    // - `|u| = 1.25 < nx`: both crystal modes propagate and experience 2x2 unitary TIR at air.
    let tir_both = aragonite.face(V::x(), V::y() * 1.25).unwrap();
    assert!(tir_both.inner[0].propagating && tir_both.inner[1].propagating);
    let r_cryst = tir_both.ports.fixed_view::<2, 2>(2, 2);
    assert!((r_cryst.adjoint() * r_cryst - nalgebra::Matrix2::identity()).norm() < 1e-10);

    // - `nx < |u| = 1.60 < nz`: fast mode is evanescent or slow mode propagates; single
    //   propagating crystal channel reflects with unit flux back into the crystal.
    let partial = aragonite.face(V::x(), V::y() * 1.60).unwrap();
    assert!(partial.inner[0].propagating && !partial.inner[1].propagating);
    assert!((partial.ports[(2, 2)].norm_sqr() - 1.).abs() < 1e-10);

    // - `|u| = 1.75 > nz`: both crystal eigenwaves become evanescent.
    let full = aragonite.face(V::x(), V::y() * 1.75).unwrap();
    assert!(!full.inner[0].propagating && !full.inner[1].propagating);
}
