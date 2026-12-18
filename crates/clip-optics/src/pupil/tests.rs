use super::*;
#[test]
fn circular_mtf_matches_disk_overlap_and_airy_first_ring_energy() {
    let g = Grid::new(512, 0.01, 550.).unwrap();
    let radius = 0.64;
    let f = 100.;
    let p = circular(g, radius, Aberration::default());
    let r = Response::new(&p, f).unwrap();
    assert!((r.strehl - 1.).abs() < 1e-10);
    let cutoff = 2. * radius / (f * g.wavelength_mm());
    for j in 0..=10 {
        let u = j as f64 / 10.;
        let exact = 2. / PI * (u.acos() - u * (1. - u * u).sqrt());
        let measured = r.transfer(u * cutoff, 0., 0.).unwrap();
        assert!((measured.re - exact).abs() < 0.008);
        assert!(measured.im.abs() < 1e-10);
    }
    let first = 0.61 * g.wavelength_mm() * f / radius;
    let enc = r.encircled();
    let energy = enc[(first / r.psf.grid().pitch_mm()).round() as usize];
    assert!((energy - 0.838).abs() < 0.015, "{energy}");
    assert!(
        r.transfer(0.5 * cutoff, 0., 0.02).unwrap().norm()
            < r.transfer(0.5 * cutoff, 0., 0.).unwrap().norm()
    );
}

#[test]
fn zernike_recovery_and_small_error_strehl() {
    let g = Grid::new(128, 0.01, 550.).unwrap();
    let mut a = Aberration::default();
    a.0[3] = 0.012;
    a.0[7] = 0.009;
    let data = (0..g.size()).filter_map(|i| {
        let [x, y] = g.xy(i).map(|v| v / 0.42);
        (x * x + y * y <= 1.).then(|| ([x, y], a.opd_um(x, y), 1.))
    });
    let recovered = Aberration::fit(data).unwrap();
    for (x, y) in recovered.0.iter().zip(a.0) {
        assert!((x - y).abs() < 1e-10);
    }
    let p = circular(g, 0.42, a);
    let response = Response::new(&p, 100.).unwrap();
    let marechal = (-(2. * PI * 0.015 / 0.55).powi(2)).exp();
    assert!((response.strehl - marechal).abs() < 0.002);
}

#[test]
fn increasing_padding_refines_airy_zero_without_changing_the_pupil() {
    let g = Grid::new(128, 0.01, 500.).unwrap();
    let p = circular(g, 0.4, Aberration::default());
    let mut error = Vec::new();
    for side in [128, 256, 512] {
        let r = Response::new(&p.resize_window(side).unwrap(), 50.).unwrap();
        let distance = 0.61 * 0.0005 * 50. / 0.4;
        let index = (distance / r.psf.grid().pitch_mm()).round() as usize;
        let middle = (side + 1) * side / 2;
        error.push(r.psf.data[middle + index].re / r.psf.data[middle].re);
    }
    assert!(error[2] < 1e-3 && error[2] <= error[0] + 1e-9, "{error:?}");
}

#[test]
fn circle_cell_integrals_preserve_area_across_subpixel_sizes_and_offsets() {
    for r in [1e-5_f64, 0.037, 0.5, 0.71, 1.8, 13.723, 63.997] {
        for (cx, cy) in [(0., 0.), (0.5, 0.5), (-0.123, 0.457)] {
            let limit = r.ceil() as i32 + 2;
            let mut area = 0.;
            for j in -limit..=limit {
                for i in -limit..=limit {
                    let (x, y) = (f64::from(i) - cx, f64::from(j) - cy);
                    let a = disk(x, y, r, 1.);
                    assert!((0.0..=1.).contains(&a));
                    assert_eq!(a, disk(-y, x, r, 1.));
                    area += a;
                }
            }
            let ratio = area / (PI * r * r);
            assert!(
                (ratio - 1.).abs() < 2e-12,
                "r {r} center {cx} {cy} area ratio {ratio}"
            );
        }
    }
    assert!((disk(0., 0., 0.5, 1.) - PI / 4.).abs() < 1e-14);
    assert!((disk(1., 0., 1., 1e-7) - 0.5).abs() < 1e-7);
}

#[test]
fn energy_includes_exact_radii_independently_of_physical_pitch() {
    for pitch in [0.1, 0.0540645, 0.0034] {
        let g = Grid::new(64, pitch, 532.).unwrap();
        let mut psf = Field::generate(g, |_, _| C::default());
        for (x, y) in [(0, 0), (3, 0), (5, 12), (19, 0), (21, 20), (21, 21)] {
            psf.samples_mut()[(32 + y) * 64 + 32 + x] = C::from(1.);
        }
        let energy = Response::from_intensity(psf, 1.).encircled();
        for (j, e) in energy.iter().enumerate() {
            let expected = [0, 3, 13, 19, 29, 30].iter().filter(|&&r| r <= j).count() as f64 / 6.;
            assert!((e - expected).abs() < 1e-12, "pitch {pitch} at r={j}");
        }
    }
}

#[test]
fn subpixel_strehl_removes_pure_tilt_even_across_the_fft_boundary() {
    let g = Grid::new(64, 0.015, 550.).unwrap();
    for [dx, dy] in [[3.35, -2.42], [0.5, 0.5], [-31.6, 31.9], [0., 0.]] {
        for f in [-40., 87.] {
            let pupil = Field::generate(g, |x, y| phasor((dx * x + dy * y) / g.span_mm()));
            let (r, peak) = Response::with_peak(&pupil, f).unwrap();
            if dx != 0. {
                assert!(r.strehl < 0.7, "{}", r.strehl);
            }
            assert!((peak.strehl - 1.).abs() < 1e-12, "{peak:?}");
            for (v, s) in peak.offset_mm.into_iter().zip([dx, dy]) {
                let delta = v / r.psf.grid().pitch_mm() - s * f.signum();
                assert!(
                    delta.abs() < 1e-7,
                    "{dx} {dy} f={f}, {peak:?}, delta={delta}"
                );
            }
        }
    }
    let dark = Field::generate(g, |_, _| C::default());
    assert!(Response::with_peak(&dark, 100.).is_err());
}
