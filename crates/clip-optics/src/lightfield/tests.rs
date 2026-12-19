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

use crate::archive::{Origin, Samples};
use std::sync::Arc;

fn depth_target() -> Stack {
    // Two additive point emitters at different depths, one +Q and one +V.
    // Project each onto the reference grid by intersecting the ray from
    // its physical position to the aperture with z = 0.
    let array = Array {
        count: [5, 3],
        plane: Plane::Pupil { distance_mm: 40. },
        step: [2.; 2],
        center: [0.; 2],
    };
    let frames = (0..array.views())
        .map(|i| {
            let [u, v] = array.position(i);
            let xy = |x: f64, y: f64, z: f64| {
                [
                    (40. * x - z * u) / (40. - z) + 10.,
                    (40. * y - z * v) / (40. - z) + 6.,
                ]
            };
            let near = xy(-2., 0., 20.);
            let far = xy(8., 0., -40.);
            Arc::new(
                Frame::stokes([21, 13], Origin::Generated, None, &false.into(), |k| {
                    let pos = [(k % 21) as f64, (k / 21) as f64];
                    let a = f32::from(pos == near);
                    let b = f32::from(pos == far);
                    [[a + b; 3], [a; 3], [0.; 3], [b; 3]]
                })
                .unwrap(),
            )
        })
        .collect();
    Stack::new(array, 1., frames).unwrap()
}

#[test]
fn two_depths_refocus_at_predicted_positions_with_orthogonal_signal_channels() {
    let s = depth_target();
    let at = |z_mm| {
        s.refocus(
            Focus {
                z_mm,
                ..Default::default()
            },
            &false.into(),
        )
        .unwrap()
    };
    let a = at(20.);
    let b = at(-40.);
    assert_eq!(a[6 * 21 + 6], [[1.; 3], [1.; 3], [0.; 3], [0.; 3]]);
    assert_eq!(b[6 * 21 + 14], [[1.; 3], [0.; 3], [0.; 3], [1.; 3]]);
    for (focused, other) in [(&a, 3), (&b, 1)] {
        let max = focused.iter().map(|v| v[other][0]).fold(0., f32::max);
        assert!((max - 1. / 15.).abs() < 1e-6);
        let flux: f32 = focused.iter().map(|v| v[0][0]).sum();
        assert!((flux - 2.).abs() < 1e-6);
    }
    let horizontal = s.slice(false, 6, 1).unwrap();
    let vertical = s.slice(true, 6, 2).unwrap();
    for row in 0..5 {
        assert_eq!(horizontal[row * 21 + 10 - 2 * row][1], [1.; 3]);
        assert_eq!(horizontal[row * 21 + 12 + row][3], [1.; 3]);
    }
    for row in 0..3 {
        assert_eq!(vertical[row * 13 + 8 - 2 * row][1], [1.; 3]);
    }
    assert!(s.slice(false, 13, 0).is_err());
    assert!(s.refocus(Focus::default(), &true.into()).is_err());
}

#[test]
fn archives_preserve_signed_radiance_and_cannot_mix_provenance() {
    let field = depth_target();
    let bytes = field.encode().unwrap();
    let s = Stack::decode(&bytes, &false.into()).unwrap();
    assert_eq!(s.encode().unwrap(), bytes);
    assert_eq!(s.view(7, &false.into()).unwrap()[6 * 21 + 14][3], [1.; 3]);
    assert!(Stack::decode(&bytes, &true.into()).is_err());
    let mut frames = s.frames().to_vec();
    frames[1] = Arc::new(
        Frame::stokes(
            [21, 13],
            Origin::MeasuredLinear,
            None,
            &false.into(),
            |_| [[1.; 3], [-1.; 3], [0.; 3], [0.; 3]],
        )
        .unwrap(),
    );
    assert!(Stack::new(s.array(), 1., frames).is_err());
    let mut corrupt = bytes;
    let end = corrupt.len();
    corrupt[end - 4..].copy_from_slice(&f32::NAN.to_le_bytes());
    assert!(Stack::decode(&corrupt, &false.into()).is_err());
}

#[test]
fn reduced_radiance_is_linear_and_angular_motion_is_subpixel() {
    let a = Array {
        count: [2, 1],
        ..Default::default()
    };
    let data = [1., 5.].map(|level| {
        Arc::new(
            Frame::rgb([4, 4], &false.into(), |i| {
                if i % 2 == 0 { [0.; 3] } else { [level; 3] }
            })
            .unwrap(),
        )
    });
    let scene = Stack::new(a, 0.05, Vec::from(data)).unwrap();
    let reduced = scene.resized([2, 2], &false.into()).unwrap();
    assert_eq!(reduced.pitch_mm(), 0.1);
    assert_eq!(reduced.channel(1, 2, [0.25, 0.]), [1., 0., 0., 0.]);
    assert_eq!(reduced.channel(1, 0, [-0.25, 0.]), [0.; 4]);
    assert_eq!(reduced.header().samples, Samples::RadianceRgb32);
    let b = reduced.encode().unwrap();
    let again = Stack::decode(&b, &false.into()).unwrap();
    assert_eq!(
        again.refocus(Focus::default(), &false.into()).unwrap()[0][0],
        [1.5; 3]
    );
    assert!(scene.resized([1, 3], &false.into()).is_err());
    assert!(Frame::rgb([4, 4], &false.into(), |_| [-1.; 3]).is_err());
}

#[test]
fn aiming_at_a_view_recovers_it_and_nearer_pupils_vary_across_the_field() {
    let s = depth_target();
    let aim = Aim::Point {
        offset_mm: [-2., 2.],
        distance_mm: 40.,
    };
    let rays = s.illuminate(aim, 13., 0, &false.into()).unwrap();
    for (k, ray) in rays.into_iter().enumerate() {
        assert_eq!(ray, s.frames()[11].at(k).map(|v| v[0]));
    }
    let image = s
        .illuminate(
            Aim::Point {
                offset_mm: [0.; 2],
                distance_mm: 20.,
            },
            13.,
            0,
            &false.into(),
        )
        .unwrap();
    for (k, ray) in image.into_iter().enumerate() {
        let x = (k % 21) as f64 - 10.;
        let y = (k / 21) as f64 - 6.;
        assert_eq!(ray, s.channel(k, 0, [2. - x * 0.5, 1. - y * 0.5]));
    }
    let image = s
        .illuminate(Aim::Parallel([1., 0.]), 13., 0, &false.into())
        .unwrap();
    assert!(image.iter().all(|v| v == &[0.; 4]));
}

#[test]
fn resolution_target_changes_focus_at_ten_mm_in_front_and_behind() {
    assert!(target(&true.into()).is_err());
    let scene = target(&false.into()).unwrap();
    let contrast = |z_mm| {
        let img = scene
            .refocus(
                Focus {
                    z_mm,
                    ..Default::default()
                },
                &false.into(),
            )
            .unwrap();
        let variation = |cx: usize, cy: usize, c: usize| {
            let mut edges = 0.;
            for y in cy - 36..cy + 36 {
                for x in cx - 36..cx + 36 {
                    let i = y * 384 + x;
                    edges += (img[i][0][c] - img[i - 1][0][c]).abs();
                }
            }
            edges
        };
        [variation(111, 110, 0), variation(273, 146, 2)]
    };
    let [near, other] = contrast(10.);
    let [blur, far] = contrast(-10.);
    assert!(
        near > 2. * blur && far > 2. * other,
        "{near} {blur} {far} {other}"
    );
}
