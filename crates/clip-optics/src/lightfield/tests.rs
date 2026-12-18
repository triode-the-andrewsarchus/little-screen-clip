use super::*;

#[test]
fn two_plane_shear_reprojects_the_same_feature_through_every_aperture() {
    let distance = 173.;
    let array = Array {
        count: [4, 7],
        plane: Plane::Pupil {
            distance_mm: distance,
        },
        center: [1.7, -3.1],
        step: [4., 2.],
    };
    for z_mm in [-140., 0., 52.] {
        let point = [11., -15.];
        let projection = Projection::new(
            array,
            Focus {
                z_mm,
                ..Default::default()
            },
        )
        .unwrap();
        let mut center = [0.; 2];
        for &tap in &projection.taps {
            let pupil = array.position(tap.view);
            let slopes = std::array::from_fn(|k| (pupil[k] - point[k]) / (distance - z_mm));
            let xy = std::array::from_fn(|k| point[k] - z_mm * slopes[k]);
            let uv = array.project(xy, slopes);
            for (k, value) in uv.into_iter().enumerate() {
                assert!((value - [tap.view % 4, tap.view / 4][k] as f64).abs() < 1e-12);
                center[k] += (xy[k] - tap.offset_mm[k]) * projection.weight(tap, xy);
            }
        }
        for k in 0..2 {
            assert!((center[k] - point[k] * distance / (distance - z_mm)).abs() < 1e-12);
        }
        assert!(
            (Projection::depth(array.plane, projection.shift_per_view_mm[0] / array.step[0])
                .unwrap()
                - z_mm)
                .abs()
                < 1e-12
        );
    }
}

#[test]
fn rectangular_angular_interpolation_is_affine_and_never_wraps() {
    let array = Array {
        count: [4, 3],
        ..Default::default()
    };
    let integral = |uv| {
        array
            .weights(uv)
            .map(|(k, w)| (k + 1) as f64 * w)
            .sum::<f64>()
    };
    assert_eq!(integral([0.5, 1.25]), 6.5);
    assert_eq!(integral([3., 2.]), 12.);
    assert_eq!(integral([0., -1e-5]), 0.);
    assert_eq!(integral([3.01, 2.]), 0.);
    assert_eq!(integral([f64::NAN, 1.]), 0.);
    let row = Array {
        count: [4, 1],
        ..array
    };
    assert_eq!(
        row.weights([1.25, -7.]).collect::<Vec<_>>(),
        vec![(1, 0.75), (2, 0.25)]
    );
}

#[test]
fn parallel_views_shift_with_depth_and_off_axis_disk_selects_two_neighbors() {
    let array = Array {
        plane: Plane::Slopes,
        step: [0.05, 0.06],
        ..Default::default()
    };
    let focus = Focus {
        aperture: Aperture::Disk {
            center: [0.075, 0.],
            radius: 0.03,
        },
        z_mm: -7.,
        irradiance: true,
    };
    let p = Projection::new(array, focus).unwrap();
    assert_eq!(p.taps.len(), 2);
    for tap in p.taps.iter().copied() {
        let [s, t] = array.position(tap.view);
        assert!((tap.offset_mm[0] - 7. * s).abs() < 1e-15);
        assert_eq!(tap.offset_mm[1], 0.);
        let cos = (1. + s * s + t * t).sqrt().recip();
        assert!((p.weight(tap, [100., 200.]) - 0.003 * cos.powi(4)).abs() < 1e-16);
    }
}

#[test]
fn projected_solid_angle_converges_to_the_rectangular_radiometer_solution() {
    // Differential area facing a parallel square with half-side a and
    // separation d. Integrate d²/(x²+y²+d²)² over [−a,a]².
    let a: f64 = 30.;
    let d: f64 = 60.;
    let k = a / a.hypot(d);
    let exact = 4. * k * k.atan();
    let error = |n| {
        let array = Array {
            count: [n; 2],
            step: [2. * a / n as f64; 2],
            plane: Plane::Pupil {
                distance_mm: d + 20.,
            },
            center: [0.; 2],
        };
        let p = Projection::new(
            array,
            Focus {
                z_mm: 20.,
                irradiance: true,
                ..Default::default()
            },
        )
        .unwrap();
        let estimated: f64 = p.taps.iter().map(|&tap| p.weight(tap, [0.; 2])).sum();
        (estimated - exact).abs() / exact
    };
    assert!(error(15) < 0.001 && error(15) < 0.05 * error(3));
}

#[test]
fn invalid_arrays_singular_depths_and_empty_stops_report_errors() {
    let a = Array::default();
    for bad in [
        Array { count: [0, 4], ..a },
        Array {
            count: [usize::MAX, 2],
            ..a
        },
        Array {
            step: [0., 1.],
            ..a
        },
        Array {
            center: [f64::NAN, 1.],
            ..a
        },
        Array {
            plane: Plane::Pupil { distance_mm: -4. },
            ..a
        },
    ] {
        assert!(Projection::new(bad, Focus::default()).is_err());
    }
    assert!(a.shear(140.).is_err());
    assert!(Projection::depth(a.plane, -1.).is_none());
    assert!(
        Projection::new(
            a,
            Focus {
                aperture: Aperture::View(25),
                ..Default::default()
            }
        )
        .is_err()
    );
}
