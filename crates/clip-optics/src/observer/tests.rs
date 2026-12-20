use super::*;
#[test]
fn area_and_angular_scale_agree_with_circular_diffraction() {
    let p = Pupil::default();
    let s = p.diffraction(512, 550., &false.into()).unwrap();
    assert!((s.area - 1.).abs() < 0.001);
    assert!((s.energy.iter().sum::<f64>() - 1.).abs() < 1e-10);
    let center = 256 * 513;
    // Squared jinc at pi/3 and 4pi/3.
    let v = |i| s.energy[center + i] / s.energy[center];
    assert!((v(1) - 0.7558).abs() < 0.002);
    assert!(v(4) < 0.005);
    assert!((s.step_rad * 3. - 0.00055 / 4.).abs() < 1e-15);
    let mut image = vec![0.; 128 * 96];
    image[48 * 128 + 64] = 1.;
    let lost = s.blur(&mut image, [128, 96], s.step_rad).unwrap();
    assert!((image[48 * 128 + 64] as f64 - s.energy[center] / (1. - lost)).abs() < 1e-6);
    assert!(image.iter().sum::<f32>() > 0.97);
}
#[test]
fn the_eighteen_segments_have_independent_double_pass_piston() {
    let mut p = Pupil {
        shape: Shape::Segments,
        strut: 0.,
        obstruction: 0.,
        gap: 0.,
        ..Pupil::default()
    };
    for i in 0..18 {
        let [x, y] = segment_center(i);
        assert_eq!(segment_at(x, y, 0.), Some(i));
        assert_eq!(p.sample(x, y), Some(0.));
    }
    let a = p.diffraction(512, 550., &false.into()).unwrap();
    p.piston_nm = 137.5;
    let b = p.diffraction(512, 550., &false.into()).unwrap();
    let center = 256 * 513;
    assert!((b.energy[center] / a.energy[center] - (16f64 / 18.).powi(2)).abs() < 0.005);
    p.missing = true;
    assert!(
        p.sample(segment_center(0)[0], segment_center(0)[1])
            .is_none()
    );
}
#[test]
fn squint_broadens_the_vertical_response_and_rotation_swaps_axes() {
    let mut p = Pupil {
        shape: Shape::Eye,
        opening: 0.15,
        spherical_um: 0.,
        ..Pupil::default()
    };
    let a = p.diffraction(256, 540., &false.into()).unwrap();
    p.angle_deg = 90.;
    let b = p.diffraction(256, 540., &false.into()).unwrap();
    let c = 128 * 257;
    // Independent quadrature of the open chord at 4/3 cycles per diameter.
    assert!((a.energy[c + 4 * 256] / a.energy[c] - 0.886972).abs() < 0.008);
    assert!((a.energy[c + 4] / a.energy[c] - 0.031169).abs() < 0.003);
    assert!((a.energy[c + 4 * 256] - b.energy[c + 4]).abs() < 1e-10);
}

#[test]
fn polygon_area_and_double_pass_trefoil_follow_the_rotated_mirror() {
    let mut p = Pupil {
        sides: 4,
        ..Default::default()
    };
    let spot = p.diffraction(512, 550., &false.into()).unwrap();
    assert!((spot.area - std::f64::consts::FRAC_2_PI).abs() < 0.005);
    p.surface.0[9] = 0.1;
    assert!(p.sample(0.4, 0.).is_none());
    let expected = 200. * 8f64.sqrt() / 8.;
    assert!((p.sample(0.25, 0.).unwrap() - expected).abs() < 1e-10);
    p.angle_deg = 90.;
    assert!((p.sample(0., 0.25).unwrap() - expected).abs() < 1e-10);
}

#[test]
fn broadband_point_spread_is_normalized_and_retains_the_center() {
    let spot = Pupil::default().band(256, 550., &false.into()).unwrap();
    assert!((spot.energy.iter().sum::<f64>() - 1.).abs() < 1e-10);
    let mid = 128 * 257;
    assert_eq!(
        spot.energy[mid],
        spot.energy.iter().copied().fold(0., f64::max)
    );
    assert!((spot.energy[mid + 7] - spot.energy[mid - 7]).abs() < 1e-12);
}
