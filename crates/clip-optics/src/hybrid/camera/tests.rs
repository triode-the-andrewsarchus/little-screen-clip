use super::*;

fn detector(size: [usize; 2]) -> Detector {
    Detector {
        size,
        center_mm: [0.; 2],
        pitch_mm: 1.,
        fill: 1.,
        subsamples: 1,
    }
}
fn image(size: [usize; 2], irradiance: &[f32]) -> Source<'_> {
    Source {
        size,
        span_mm: size.map(|w| w as f64),
        irradiance,
    }
}

fn atlas(n: usize, size: [usize; 2], point: impl Fn([f64; 2], f64, f64) -> Option<Spot>) -> Atlas {
    let coord = |k: usize| k as f64 / (n - 1) as f64;
    let spots = (0..n * n)
        .map(|k| {
            let (x, y) = (coord(k % n), coord(k / n));
            point(
                [(x - 0.5) * size[0] as f64, (y - 0.5) * size[1] as f64],
                x,
                y,
            )
        })
        .collect();
    Atlas::new(n, spots).unwrap()
}

fn delta(at: [f64; 2], gain: f64) -> Option<Spot> {
    Some(Spot::sampled(at, gain, vec![[0., 0., 1.]]).unwrap())
}

fn close(a: f64, b: f64) {
    assert!(
        (a - b).abs() < 2e-6 * b.abs().max(1.),
        "got {a}, expected {b}"
    );
}

#[test]
fn pixel_area_vignetting_and_inversion_preserve_power_on_nondivisible_grids() {
    let size = [39, 27];
    let data: Vec<_> = (0..size[0] * size[1])
        .map(|i| (i % 11) as f32 / 11.)
        .collect();
    let a = atlas(5, size, |p, x, y| {
        delta(p.map(|v| -v), (0.5 + 0.3 * x) * (1. - y * 0.45))
    });
    for n in [1, 2, 4] {
        let mut d = detector(size);
        d.subsamples = n;
        let out = a.expose(image(size, &data), d, &false.into()).unwrap();
        for (i, (&v, &r)) in data.iter().zip(out.samples.iter().rev()).enumerate() {
            let u = (i % size[0]) as f64 + 0.5;
            let w = (i / size[0]) as f64 + 0.5;
            close(
                r.into(),
                f64::from(v) * (0.5 + 0.3 * u / size[0] as f64) * (1. - 0.45 * w / size[1] as f64),
            );
        }
        close(out.flux.transmitted, out.flux.collected);
        close(out.flux.truncated, 0.);
    }
}

#[test]
fn subpixel_translation_changes_the_edge_without_circular_wrap() {
    let size = [40, 40];
    let a = atlas(3, size, |p, _, _| delta([p[0] + 0.25, p[1] - 0.5], 1.));
    let mut data = vec![0.; 1600];
    data[39] = 1.;
    let out = a
        .expose(image(size, &data), detector(size), &false.into())
        .unwrap();
    close(out.flux.incident, 1.);
    close(out.flux.transmitted, 1.);
    close(out.flux.landed, 0.375);
    close(out.samples[39].into(), 0.375);
    assert_eq!(out.samples[0], 0.);
    assert_eq!(out.samples[1599], 0.);
    // A shift of the sensor by the same amount follows the image.
    let mut d = detector(size);
    d.center_mm = [0.25, -0.5];
    d.fill = 0.36;
    d.subsamples = 4;
    let out = a.expose(image(size, &data), d, &false.into()).unwrap();
    close(out.flux.landed, 1.);
    close(out.flux.collected, d.fill);
}

#[test]
fn rotation_and_distortion_conserve_the_integrated_source_flux() {
    let size = [21, 29];
    let a = atlas(5, size, |[x, y], u, v| {
        delta(
            [
                1.7 * x - 0.3 * y + 2. * u * v,
                0.7 * x + 1.4 * y - 4. * u * v,
            ],
            0.65,
        )
    });
    let mut d = detector([85, 87]);
    d.subsamples = 3;
    let src: Vec<_> = (0..609).map(|k| (k % 23) as f32).collect();
    let out = a.expose(image(size, &src), d, &false.into()).unwrap();
    close(out.flux.transmitted, out.flux.incident * 0.65);
    assert!((out.flux.landed - out.flux.transmitted).abs() < 1e-8);
    close(out.flux.collected, out.flux.landed);
    assert!(out.samples.iter().all(|x| *x >= 0.));
    for uv in [
        [0.44, 0.87],
        [0., 0.],
        [1., 0.],
        [0.5, 0.75],
        [0.2, 0.001],
        [0.8, 1.],
    ] {
        let recovered = a.object_at(a.position(uv).unwrap()).unwrap();
        for k in 0..2 {
            close(uv[k], recovered[k]);
        }
    }
    assert!(a.object_at([-300., 0.]).is_none());
    let [x, y] = a.position([0.44, 0.87]).unwrap();
    close(x, 1.7 * (-0.06 * 21.) - 0.3 * 0.37 * 29. + 2. * 0.44 * 0.87);
    close(y, 0.7 * (-0.06 * 21.) + 1.4 * 0.37 * 29. - 4. * 0.44 * 0.87);
}

#[test]
fn a_dark_corner_has_zero_power_and_continues_only_the_affine_coordinates() {
    let size = [32, 32];
    let a = atlas(
        2,
        size,
        |p, x, y| if x + y > 1.5 { None } else { delta(p, 1.) },
    );
    assert_eq!(a.position([1., 1.]), Some([16., 16.]));
    let out = a
        .expose(image(size, &[1.; 1024]), detector(size), &false.into())
        .unwrap();
    close(out.flux.transmitted, 768.);
    close(out.flux.landed, 768.);
    for i in 0..1024 {
        let (u, v) = ((i % 32) as f64 + 0.5, (i / 32) as f64 + 0.5);
        close(out.samples[i].into(), 1. - u * v / 1024.);
    }
}

#[test]
fn finite_kernel_losses_do_not_brighten_the_surviving_spot() {
    let size = [5, 5];
    let a = atlas(3, size, |p, _, _| {
        Some(Spot::sampled(p, 0.8, vec![[0., 0., 3.], [300., 0., 1.]]).unwrap())
    });
    let out = a
        .expose(image(size, &[1.; 25]), detector(size), &false.into())
        .unwrap();
    close(out.flux.transmitted, 20.);
    close(out.flux.truncated, 5.);
    close(out.flux.collected, 15.);
}

fn blur(x: f64, y: f64) -> Vec<[f64; 3]> {
    let mut taps = Vec::new();
    for j in -6..=6 {
        for i in -8..=8 {
            let [u, v] = [i, j].map(f64::from);
            let power = (-0.07 * (u - x * 5.).powi(2) - 0.18 * (v + y * 3.).powi(2)).exp();
            taps.push([u, v, power]);
        }
    }
    taps
}

#[test]
fn tiled_nonstationary_psfs_equal_a_direct_source_weighted_sum_at_seams_and_corners() {
    let size = [1046, 52];
    let [w, h] = size;
    let a = atlas(3, size, |p, x, y| {
        Some(Spot::sampled(p, 0.8 + 0.1 * y, blur(x, y)).unwrap())
    });
    let mut data = vec![0.; w * h];
    let mut reference = vec![0.; w * h];
    for (i, j) in [
        (0, 0),
        (w - 1, 33),
        (512, 21),
        (513, 27),
        (992, 49),
        (1024, 51),
        (520, 30),
    ] {
        data[i + j * w] = 1.;
        let u = (i as f64 + 0.5) * 2. / w as f64;
        let v = (j as f64 + 0.5) * 2. / h as f64;
        for ny in 0..3 {
            for nx in 0..3 {
                let (x, y) = (nx as f64, ny as f64);
                let basis = (1. - (x - u).abs()).max(0.) * (1. - (y - v).abs()).max(0.);
                let samples = blur(x * 0.5, y * 0.5);
                let norm = samples.iter().map(|q| q[2]).sum::<f64>();
                for [dx, dy, p] in samples {
                    let a = i.wrapping_add_signed(dx as isize);
                    let b = j.wrapping_add_signed(dy as isize);
                    if a < w && b < h {
                        reference[b * w + a] += basis * (0.8 + 0.05 * y) * p / norm;
                    }
                }
            }
        }
    }
    let out = a
        .expose(image(size, &data), detector(size), &false.into())
        .unwrap();
    for (i, (&q, r)) in out.samples.iter().zip(reference).enumerate() {
        assert!((f64::from(q) - r).abs() < 2e-9, "k={i} {q} vs {r}");
    }
}

#[test]
fn undersampled_inverted_or_invalid_field_sheets_are_rejected() {
    assert!(Atlas::new(2, vec![None, None, None, None]).is_err());
    assert!(
        Atlas::new(
            2,
            vec![
                delta([0., 0.], 1.),
                delta([1., 0.], 1.),
                delta([0., 1.], 1.),
                delta([-1., 1.], 1.)
            ]
        )
        .is_err()
    );
    let a = atlas(3, [3, 3], |p, _, _| delta(p, 1.));
    let source = image([3, 3], &[1.; 9]);
    assert!(a.expose(source, detector([5, 5]), &true.into()).is_err());
    assert!(
        a.expose(source, detector([usize::MAX, 2]), &false.into())
            .is_err()
    );
    assert!(
        a.expose(
            image([3, 3], &[f32::NAN; 9]),
            detector([3, 3]),
            &false.into()
        )
        .is_err()
    );
}

#[test]
fn thumbnail_resolves_asymmetric_rays_at_a_fixed_scale_and_leaves_edges_dark() {
    let spot = Spot::sampled([3., 6.], 0.9, vec![[0.0015, -0.002, 3.], [0.008, 0., 1.]]).unwrap();
    let image = spot.thumbnail(7, 0.001).unwrap();
    close(image[7 + 4], 0.375);
    close(image[7 + 5], 0.375);
    close(image.iter().sum(), 0.75);
    let wide = spot.thumbnail(9, 0.002).unwrap();
    close(wide.iter().sum(), 1.);
    close(wide[4 * 9 + 8], 0.25);
    for (n, pitch) in [(0, 1.), (2, 1.), (515, 1.), (3, 0.), (3, f64::NAN)] {
        assert!(spot.thumbnail(n, pitch).is_err());
    }
}

#[test]
fn magnified_wave_preview_has_the_same_center_and_physical_spacing_as_native_samples() {
    let grid = Grid::new(8, 0.001, 550.).unwrap();
    let mut data = vec![0.; grid.size()];
    data[4 * 8 + 4] = 0.75;
    data[4 * 8 + 6] = 0.25;
    let spot = Spot {
        center_mm: [0.; 2],
        power: 1.,
        blur: Blur::Regular(grid, data),
        transfer: None,
    };
    let preview = spot.thumbnail(21, 0.0005).unwrap();
    let native = spot.thumbnail(11, 0.001).unwrap();
    close(preview.iter().sum(), 1.);
    close(preview[10 * 21 + 10] * 4., 0.75);
    close(preview[10 * 21 + 11] * 4., 0.375);
    for (i, &v) in native.iter().enumerate() {
        close(preview[2 * (i / 11 * 21 + i % 11)] * 4., v);
    }
}
