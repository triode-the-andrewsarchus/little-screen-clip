use super::*;
use jones::{Jones, element, stokes, vector};
fn pattern(side: usize) -> Field {
    Field::generate(Grid::new(side, 0.01, 532.).unwrap(), |x, y| {
        C::new((x * 101. + y * 14.).sin(), (x * 70. - y * 108.).cos())
    })
}

fn relative(a: &Field, b: &Field) -> f64 {
    let residual = a
        .data
        .iter()
        .zip(&b.data)
        .map(|(x, y)| (x - y).norm_sqr())
        .sum::<f64>();
    (residual * a.grid.pitch_mm.powi(2) / a.power()).sqrt()
}

#[test]
fn centered_fft_matches_direct_complex_quadrature() {
    let a = pattern(8);
    let g = a.grid;
    let mut b = a.clone();
    b.fft(false);
    for (i, y) in b.data.iter().enumerate() {
        let [u, v] = g.frequency(i);
        let direct = a
            .data
            .iter()
            .enumerate()
            .map(|(j, x)| {
                let [s, t] = g.xy(j);
                x * C::from_polar(1., -TAU * (s * u + t * v))
            })
            .sum::<C>()
            / 8.;
        assert!((direct - y).norm() < 2e-14);
    }
}

#[test]
fn parseval_round_trip_and_padding_hold_in_parallel_too() {
    for n in [8, 32, 256, 512] {
        let a = pattern(n);
        let mut b = a.clone();
        b.fft(false);
        assert!((b.power() / a.power() - 1.).abs() < 1e-11);
        b.fft(true);
        assert!(relative(&a, &b) < 2e-14);
        let pad = a.resize_window(2 * n).unwrap();
        assert_eq!(a.power(), pad.power());
        assert_eq!(pad.resize_window(n).unwrap().data, a.data);
    }
}

#[test]
fn tilted_plane_wave_acquires_the_analytic_longitudinal_phase() {
    let g = Grid::new(64, 0.002, 500.).unwrap();
    let fx = 5. / g.span_mm();
    let a = Field::generate(g, |x, _| phasor(fx * x));
    for mode in [Propagation::Fresnel, Propagation::Angular] {
        let mut b = a.clone();
        let z = 0.143;
        b.propagate(z, mode).unwrap();
        let lambda = g.wavelength_mm();
        let kz = if mode == Propagation::Fresnel {
            1. / lambda - 0.5 * lambda * fx * fx
        } else {
            (1. / lambda.powi(2) - fx.powi(2)).sqrt()
        };
        for (v, w) in b.data.iter().zip(&a.data) {
            assert!((v - w * phasor(kz * z)).norm() < 1e-11);
        }
        b.propagate(-z, mode).unwrap();
        assert!(relative(&a, &b) < 1e-12);
    }
}

#[test]
fn evanescent_modes_decay_without_growth_on_inverse_steps() {
    let g = Grid::new(32, 0.0001, 550.).unwrap();
    let mut f = Field::generate(g, |x, _| phasor(x * 0.5 / g.pitch_mm));
    let initial = f.power();
    f.propagate(0.001, Propagation::Angular).unwrap();
    assert!(f.power() / initial < 1e-20);
    f.propagate(-10., Propagation::Angular).unwrap();
    assert!(f.power().is_finite() && f.power() / initial < 1e-20);
}

#[test]
fn focal_plane_matches_fresnel_lens_integral_at_balanced_pitch() {
    let n = 128;
    let f = 80.;
    let pitch = (f * 0.00055f64 / n as f64).sqrt();
    let g = Grid::new(n, pitch, 550.).unwrap();
    let a = Field::generate(g, |x, y| {
        C::from((-((x - 0.08).powi(2) + y * y) / 0.023).exp())
    });
    let mut analytic = a.clone();
    analytic.focal_transform(f).unwrap();
    let mut propagated = a;
    propagated.propagate(f, Propagation::Fresnel).unwrap();
    propagated.lens(f, [0., 0.], None).unwrap();
    propagated.propagate(f, Propagation::Fresnel).unwrap();
    let residual = relative(&analytic, &propagated);
    assert!(residual < 1e-9, "{residual}");
}

#[test]
fn two_lenses_invert_magnify_and_preserve_physical_flux() {
    let a = pattern(64);
    let mut b = a.clone();
    let f1 = 73.;
    let f2 = 121.;
    b.focal_transform(f1).unwrap();
    let lambda = a.grid.wavelength_mm();
    assert!((b.grid.pitch_mm - lambda * f1 / a.grid.span_mm()).abs() < 1e-14);
    b.focal_transform(f2).unwrap();
    let m = f2 / f1;
    let piston = -phasor(2. * (f1 + f2) / lambda);
    for (i, v) in b.data.iter().enumerate() {
        assert!((v - a.data[a.grid.opposite(i)] * piston / m).norm() < 2e-9);
    }
    assert!((b.power() / a.power() - 1.).abs() < 1e-12);
    assert!((b.grid.pitch_mm / a.grid.pitch_mm - m).abs() < 1e-12);
}

#[test]
fn fraunhofer_slit_samples_follow_the_finite_dirichlet_kernel() {
    let n = 256;
    let width = 16;
    let g = Grid::new(n, 0.005, 500.).unwrap();
    let mut f = Field::generate(g, |x, _| C::from(f64::from((-0.04..0.04).contains(&x))));
    f.propagate(500., Propagation::FarField).unwrap();
    let center = (n + 1) * n / 2;
    for j in 1..100 {
        let t = PI * j as f64 / n as f64;
        let expected = ((width as f64 * t).sin() / (width as f64 * t.sin())).powi(2);
        let value = f.data[center + j].norm_sqr() / f.data[center].norm_sqr();
        assert!(
            (value - expected).abs() < 1e-12,
            "{j}: {value} vs {expected}"
        );
    }
}

#[test]
fn jones_element_uses_positive_slow_axis_phase_and_malus_power() {
    let light = vector(45., 0.);
    let circular = element(light, 0., [C::from(1.), C::i()]);
    assert!((stokes(circular)[3] - 1.).abs() < 1e-12);
    let mut pair = Jones::polarized(pattern(16), 0., 0.);
    let power = pair.power();
    pair.analyzer(60., 0.);
    assert!((pair.power() / power - 0.25).abs() < 1e-12);
    pair.plate(0., 133.);
    assert!((pair.power() / power - 0.25).abs() < 1e-12);
}

#[test]
fn unwrapping_resets_on_opaque_gaps() {
    let g = Grid::new(32, 0.001, 550.).unwrap();
    let f = Field::generate(g, |x, _| {
        if x == 0. {
            C::default()
        } else {
            phasor(x * 250.)
        }
    });
    let unwrapped = f.phase_cut(16, true);
    assert!(unwrapped[16].is_nan());
    for pair in unwrapped
        .windows(2)
        .filter(|v| v.iter().all(|a| a.is_finite()))
    {
        assert!((pair[1] - pair[0] - PI / 2.).abs() < 1e-12);
    }
}

#[test]
fn band_limited_angular_spectrum_uses_the_gradient_along_both_axes() {
    // λ = 0.55 µm, pitch = 0.50 µm. At this z the on-axis cutoff
    // is 750 lp/mm. A bin at 718.75 lp/mm passes on axis but the
    // corresponding diagonal bin violates the gradient condition.
    let g = Grid::new(64, 0.0005, 550.).unwrap();
    let lambda = g.wavelength_mm();
    let z = g.span_mm() * 0.5 * ((750. * lambda).powi(-2) - 1.).sqrt();
    assert!((g.angular_cutoff(z) - 750.).abs() < 1e-10);
    for (u, v, pass) in [
        (23., 0., true),
        (23., 23., false),
        (0., 25., false),
        (-18., 9., true),
    ] {
        let mut f = Field::generate(g, |x, y| phasor((x * u + y * v) / g.span_mm()));
        let source = f.clone();
        f.propagate(z, Propagation::BandLimited).unwrap();
        f.propagate(-z, Propagation::BandLimited).unwrap();
        if pass {
            assert!(relative(&source, &f) < 1e-10);
        } else {
            assert!(f.power() < 1e-20 * source.power());
        }
    }
    let corner = Grid::new(64, 0.00035, 550.).unwrap();
    assert!(
        corner
            .sampling_warning(z, Propagation::Angular)
            .unwrap()
            .contains("evanescent")
    );
    assert!(
        g.sampling_warning(z, Propagation::BandLimited)
            .unwrap()
            .contains("750.00")
    );
    assert!(g.sampling_warning(0., Propagation::FarField).is_none());
}

#[test]
fn gaussian_diffraction_converges_in_complex_amplitude_with_pitch_and_padding() {
    // Infinite Gaussian Fresnel solution including Gouy and carrier phase.
    let error = |g: Grid, side: usize, waist: f64, z: f64| {
        let lambda = g.wavelength_mm();
        let q = C::new(1., lambda * z / (0.5 * TAU * waist * waist));
        let exact = Field::generate(g, |x, y| {
            phasor(z / lambda) * (-C::from((x * x + y * y) / waist.powi(2)) / q).exp() / q
        });
        let mut field =
            Field::generate(g, |x, y| C::from((-(x * x + y * y) / waist.powi(2)).exp()))
                .resize_window(side)
                .unwrap();
        field.propagate(z, Propagation::Fresnel).unwrap();
        relative(&exact, &field.resize_window(g.side()).unwrap())
    };
    let sampled =
        [32, 64, 128].map(|n| error(Grid::new(n, 1.28 / n as f64, 500.).unwrap(), n, 0.042, 8.));
    assert!(
        sampled[0] > 1e-3 && sampled[1] < sampled[0] * 0.01 && sampled[2] < 2e-12,
        "pitch {sampled:?}"
    );
    let g = Grid::new(64, 0.00625, 500.).unwrap();
    let padded = [64, 128, 256, 512].map(|n| error(g, n, 0.036, 36.));
    assert!(
        padded[0] > 0.05 && padded[1] < padded[0] * 0.01 && padded[2] < 1e-10 && padded[3] < 1e-10,
        "padding {padded:?}"
    );
    assert!(g.sampling_warning(36., Propagation::Fresnel).is_some());
    assert!(
        Grid::new(512, g.pitch_mm(), 500.)
            .unwrap()
            .sampling_warning(36., Propagation::Fresnel)
            .is_none()
    );
}

#[test]
fn power_retains_faint_rows_after_a_dominant_peak() {
    let grid = Grid::new(512, 1., 550.).unwrap();
    let mut f = Field::generate(grid, |_, _| C::from(1e-8));
    f.samples_mut()[0] = C::from(1.);
    let expected = 1. + (grid.size() - 1) as f64 * 1e-16;
    assert!((f.power() - expected).abs() < 2e-13);
}

#[test]
fn partial_column_strips_keep_the_sign_and_phase_of_a_translated_impulse() {
    for n in [10, 36, 50, 270, 324, 1080] {
        let grid = Grid::sampled(n, 0.005, 488.).unwrap();
        let mut field = Field::generate(grid, |_, _| C::default());
        let (dx, dy) = (n / 2 - 1, n / 2 - 2);
        field.data[(n / 2 - dy) * n + (n / 2 + dx)] = C::new(0.1, 1.);
        field.fft(false);
        for (k, &value) in field.samples().iter().enumerate() {
            let x = (k % n) as f64 - n as f64 / 2.;
            let y = (k / n) as f64 - n as f64 / 2.;
            let expected =
                C::new(0.1, 1.) * phasor((y * dy as f64 - x * dx as f64) / n as f64) / n as f64;
            assert!((value - expected).norm() < 2e-14, "{n}² index {k}");
        }
    }
}

#[test]
fn arbitrary_phase_profile_reports_signed_path_difference_and_breaks_at_gaps() {
    let g = Grid::new(32, 0.001, 550.).unwrap();
    let f = Field::generate(g, |x, y| phasor(150. * x - 70. * y));
    let diagonal = (0..32).map(|i| i * 32 + 31 - i);
    let cut = f.phase_profile(diagonal.clone(), true);
    let opd = (cut[31] - cut[0]) * g.nm() / TAU;
    assert!((opd + 0.22 * 31. * 550.).abs() < 1e-10);
    let reverse = f.phase_profile(diagonal.rev(), true);
    assert!((reverse[31] - reverse[0] + opd * TAU / g.nm()).abs() < 1e-11);
    let missing = f.phase_profile([0, usize::MAX, 1023], true);
    assert!(missing[1].is_nan());
    assert_eq!(missing[2], f.samples()[1023].arg());
    assert!(f.phase_cut(usize::MAX, true).is_empty());
}
