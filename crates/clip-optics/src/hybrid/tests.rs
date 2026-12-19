use super::{image::Kernel, *};
use std::f64::consts::{PI, TAU};

fn lens(side: usize, offset: [f64; 2], path: impl Fn(f64, f64) -> f64) -> Pupil {
    let m = (side / 4 - 1) as i32;
    let mut rays = vec![];
    for v in -m..=m {
        for u in -m..=m {
            if u * u + v * v > m * m {
                continue;
            }
            let [x, y] = [u, v].map(|v| v as f64 / m as f64);
            rays.push(Ray {
                pupil: [x, y],
                point: offset,
                slope: [-0.1 * x, -0.1 * y],
                power: 1.,
                path_mm: path(x, y),
            });
        }
    }
    Pupil::new(side, 550., Model::Paraxial, rays).unwrap()
}

#[test]
fn ideal_shifted_distant_object_has_circular_mtf_and_unity_strehl() {
    let p = lens(256, [3., -1.2], |_, _| 130.);
    assert!(p.statistics(0.).rms_um < 1e-9);
    for (x, y) in p.position(0.).into_iter().zip([3., -1.2]) {
        assert!((x - y).abs() < 1e-10)
    }
    let r = p.response(0., false).unwrap();
    assert!((p.cutoff() - 0.2 / 0.00055).abs() < 1e-9);
    assert!((r.strehl - 1.).abs() < 1e-10);
    for rho in [0., 0.2, 0.5, 0.8, 0.95, 1.] {
        let t = r.transfer(rho * p.cutoff(), 0., 0.).unwrap();
        let analytic = 2. / PI * (rho.acos() - rho * (1. - rho * rho).sqrt());
        assert!((t.re - analytic).abs() < 0.005, "{rho} {t:?} {analytic}");
        assert!(t.im.abs() < 1e-9);
    }
}

#[test]
fn defocus_matches_physical_path_and_zernike_fit_then_loses_sampling() {
    let p = lens(128, [0.; 2], |_, _| 150.);
    let z = 0.032;
    let expected = z * 0.1_f64.powi(2) * 1000. / (4. * 3f64.sqrt());
    assert!((p.statistics(z).rms_um - expected).abs() < 0.0006);
    let coeff = p.aberration(z).unwrap();
    assert!((coeff.0[3] + expected).abs() < 1e-9);
    assert!(!p.statistics(z).aliased());
    assert!(p.statistics(6.).aliased());
    let phase = TAU * 0.005 * z / 0.00055;
    let analytic = ((phase * 0.5).sin() / (phase * 0.5)).powi(2);
    assert!((p.response(z, false).unwrap().strehl - analytic).abs() < 0.004);
    assert!(
        p.intercepts(z)
            .all(|([x, y], _)| x.hypot(y) <= 0.1 * z + 1e-10)
    );
}

#[test]
fn non_paraxial_focus_uses_direction_cosine_and_exact_propagation_phase() {
    let mut rays = vec![];
    for i in -15..=15 {
        for j in -15..=15 {
            let slope = [i as f64 / 24., j as f64 / 24.];
            let d = Vector2::from(slope);
            let from_focus = (1. + d.norm_squared()).sqrt() * 0.08;
            rays.push(Ray {
                pupil: slope,
                point: (0.08 * d).into(),
                slope,
                path_mm: 13. + from_focus,
                power: 1.,
            });
        }
    }
    let p = Pupil::new(64, 550., Model::Refracted, rays).unwrap();
    assert!(p.statistics(-0.08).rms_um < 1e-9);
    assert!((p.minimum_rms_shift_mm().unwrap() + 0.08).abs() < 1e-12);
    assert!(p.statistics(0.).rms_um > 1.);
}

#[test]
fn transfer_convolution_obeys_pixel_aperture_and_geometric_limit() {
    let p = lens(128, [0.; 2], |_, _| 90.);
    let grid = Grid::new(64, 0.002, 550.).unwrap();
    let f = 8. / grid.span_mm();
    let target = Field::generate(grid, |x, _| C::from(1. + (TAU * f * x).cos()));
    let mut ideal = target.clone();
    let geo = p.geometric(0., grid);
    assert!((geo.contained - 1.).abs() < 1e-8);
    Kernel::geometric(&geo, 0.)
        .unwrap()
        .apply(&mut ideal)
        .unwrap();
    assert!(
        ideal
            .data
            .iter()
            .zip(&target.data)
            .all(|(a, b)| (a - b).norm() < 1e-8)
    );
    let response = p.response(0., false).unwrap();
    Kernel::diffraction(grid, &response, 0.004)
        .apply(&mut ideal)
        .unwrap();
    let a = response.transfer(f, 0., 0.).unwrap().re * (0.25 * PI).sin() / (0.25 * PI);
    assert!((ideal.data[0].re - 1. - a).abs() < 1e-10);
    assert!(ideal.data.iter().all(|v| v.im.abs() < 1e-10));
}

#[test]
fn degenerate_pupil_and_nonfinite_rays_are_rejected() {
    let ray = Ray {
        pupil: [0.; 2],
        point: [0.; 2],
        slope: [0.; 2],
        power: 1.,
        path_mm: 0.,
    };
    assert!(Pupil::new(64, 550., Model::Refracted, vec![ray; 14]).is_err());
    assert!(
        Pupil::new(
            64,
            550.,
            Model::Refracted,
            vec![
                Ray {
                    path_mm: f64::NAN,
                    ..ray
                };
                14
            ]
        )
        .is_err()
    );
}

#[test]
fn best_rms_focus_removes_tilt_and_defocus_but_keeps_other_aberrations() {
    let shift = 0.037;
    let p = lens(128, [1.2, 0.4], |x, y| {
        50. + 0.2 * x - 0.8 * y + (x * x + y * y) * 0.005 * shift + 0.00017 * (x * x - y * y)
    });
    let z = p.minimum_rms_shift_mm().unwrap();
    assert!((z - shift).abs() < 1e-12);
    let min = p.statistics(z).rms_um;
    assert!(min > 0.05 && min < 0.08);
    for dz in [-0.001, 0.001] {
        assert!(min < p.statistics(z + dz).rms_um);
    }
}

#[test]
fn a_single_angle_ring_cannot_determine_axial_focus() {
    let rays = (0..64)
        .map(|i| {
            let (s, c) = (TAU * f64::from(i) / 64.).sin_cos();
            Ray {
                pupil: [s, c],
                point: [0.; 2],
                slope: [s * 0.1, c * 0.1],
                power: 1.,
                path_mm: 3.,
            }
        })
        .collect();
    let p = Pupil::new(64, 550., Model::Refracted, rays).unwrap();
    assert_eq!(p.minimum_rms_shift_mm(), None);
}
