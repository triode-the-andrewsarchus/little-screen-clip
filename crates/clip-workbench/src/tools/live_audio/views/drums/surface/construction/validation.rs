use super::*;
use nalgebra::{DMatrix, DVector};

fn brass() -> Disc {
    Disc {
        radius: 0.1016,
        thickness: 0.0012,
        taper: 0.,
        bore: 0.006,
        alloy: Alloy {
            young: 110e9,
            density: 8440.,
            poisson: 0.34,
        },
        support: 0.,
    }
}

// Reconstruct the meridian from the 5 mm survey in Fig. 2c of
// https://doi.org/10.3390/vibration7010008. Heights and radii in mm.
// The last point is read from the plotted line. Extrapolate the midsurface
// 0.6 mm to the outer face rather than introducing a right-angle fold.
fn measured_curve() -> impl Fn(f64) -> [f64; 2] {
    let height = [
        28., 28., 27., 26., 25.5, 24., 22.5, 21., 18.5, 16.5, 14.5, 12., 9.5, 7., 5.5, 3.5, 2.4,
        1.6, 0.9,
    ];
    let n = height.len();
    let x: Vec<f64> = std::iter::once(6.)
        .chain((0..n - 1).map(|j| 16. + 5. * j as f64))
        .collect();
    let h: Vec<f64> = x.windows(2).map(|a| a[1] - a[0]).collect();
    // Interpolating cubic with continuous third derivative at the
    // second and penultimate stations (not-a-knot end condition).
    let mut a = DMatrix::zeros(n, n);
    let mut b = DVector::zeros(n);
    for i in 1..n - 1 {
        a[(i, i - 1)] = h[i - 1];
        a[(i, i)] = 2. * (h[i - 1] + h[i]);
        a[(i, i + 1)] = h[i];
        b[i] = 6. * ((height[i + 1] - height[i]) / h[i] - (height[i] - height[i - 1]) / h[i - 1]);
    }
    for (row, i) in [(0, 0), (n - 1, n - 3)] {
        a[(row, i)] = -h[i + 1];
        a[(row, i + 1)] = h[i] + h[i + 1];
        a[(row, i + 2)] = -h[i];
    }
    let curvature = a.lu().solve(&b).unwrap();
    move |r| {
        let v = r * 101.6;
        let i = x.partition_point(|&s| s < v).saturating_sub(1).min(n - 2);
        let t = (v - x[i]) / h[i];
        let u = 1. - t;
        let slope = (height[i + 1] - height[i]) / h[i]
            + h[i] * ((1. - 3. * u * u) * curvature[i] + (3. * t * t - 1.) * curvature[i + 1]) / 6.;
        [slope, 101.6 * (u * curvature[i] + t * curvature[i + 1])]
    }
}

fn benchmark_frequencies(mesh: &Mesh, m: usize, clamped: bool) -> Vec<f64> {
    let mut forms = mesh.forms(m);
    if clamped {
        forms.mass = forms.mass.remove_rows(0, 6).remove_columns(0, 6);
        forms.stiffness = forms.stiffness.remove_rows(0, 6).remove_columns(0, 6);
    }
    let modes = forms.solve().unwrap();
    let mut hz: Vec<_> = modes
        .squared
        .iter()
        .map(|x| x.sqrt() / TAU)
        .filter(|&f| f > 1.)
        .collect();
    hz.sort_by(f64::total_cmp);
    hz
}

#[test]
fn measured_eight_inch_splash_resolves_the_first_ten_interferometry_modes() {
    let mesh = Mesh::new(&brass(), 32, measured_curve());
    let modes: Vec<_> = (1..=6)
        .map(|m| benchmark_frequencies(&mesh, m, true))
        .collect();
    // Table 3. Match by angular and radial order, never by nearest pitch.
    let observed = [
        (2, 0, 210.),
        (3, 0, 555.),
        (4, 0, 1040.),
        (5, 0, 1520.),
        (3, 1, 1630.),
        (4, 1, 1740.),
        (2, 1, 1760.),
        (1, 1, 1825.),
        (6, 0, 1885.),
        (5, 1, 2030.),
    ];
    let mut error = 0.;
    for (m, i, hz) in observed {
        let computed = modes[m - 1][i];
        let relative = (computed / hz - 1.).abs();
        eprintln!("({m},{i}) measured {hz} Hz, calculated {computed:.1} Hz");
        assert!(relative < 0.11);
        error += relative;
    }
    assert!(error / 10. < 0.05);
}

#[test]
fn flat_free_disc_matches_the_bessel_solution() {
    let mut disc = brass();
    disc.alloy.poisson = 0.33;
    disc.bore = 1e-5;
    let mesh = Mesh::new(&disc, 18, |_| [0.; 2]);
    let speed =
        (disc.alloy.young / (disc.alloy.density * (1. - disc.alloy.poisson.powi(2)))).sqrt();
    for (m, z) in [
        (2, 2.29391302),
        (3, 3.49912764),
        (4, 4.63974323),
        (6, 6.84168947),
    ] {
        let measured = benchmark_frequencies(&mesh, m, false)[0];
        let expected = speed * disc.thickness * (z / disc.radius).powi(2) / (12_f64.sqrt() * TAU);
        assert!(
            (measured / expected - 1.).abs() < 0.002,
            "m={m}, {measured} vs {expected}"
        );
    }
}

fn crash_request(template: metalwork::Template) -> Request {
    let p = Kit::default().pieces[CRASH];
    let mut d = Design::from_piece(p);
    d.top = template.face();
    Request::new(CRASH, p, d)
}

#[test]
fn aperture_count_selects_split_orders_and_cyclic_blocks() {
    for (template, order) in [
        (metalwork::Template::Six, 3),
        (metalwork::Template::Eight, 4),
    ] {
        let s = crash_request(template).solve(&|| false).unwrap();
        assert_eq!(s.top.blocks, order + 1);
        for f in &s.families[..5] {
            let [a, b] = f.frequencies();
            if f.order == order {
                assert!((a - b).abs() > 0.001 * f.hz, "m={order}, {a} {b}");
            } else {
                assert!((a - b).abs() < 0.0001 * f.hz, "m={}, {a} {b}", f.order);
            }
        }
    }
}

#[test]
fn rotating_a_punch_rotates_the_response_without_retuning_the_blank() {
    // Quarter turn on the angular quadrature. Compare invariant residues,
    // as either sign and either ordering of a split pair are legitimate.
    let mut q = crash_request(metalwork::Template::Plain);
    let punch = metalwork::Cut {
        center: [0.65, 0.],
        tool: metalwork::Cutter::round(0.147),
    };
    q.design.top.hand.push(punch);
    let x = q.solve(&|| false).unwrap();
    q.design.top.hand[0].center = [0., 0.65];
    let y = q.solve(&|| false).unwrap();
    assert_eq!(x.top.blocks, 1);
    let residue = |s: &Solution, angle: f32| {
        let a = s.sample(0.74, angle);
        let b = s.sample(0.83, angle + 0.4);
        std::array::from_fn::<_, PARTS, _>(|i| {
            let f = s.families[i].frequencies();
            (0..2)
                .map(|j| a[i][j] * b[i][j] / (1. + (f[j] / 800.).powi(2)))
                .sum::<f32>()
        })
    };
    let diff = |a: [f32; PARTS], b: [f32; PARTS]| {
        a.into_iter()
            .zip(b)
            .map(|(x, y)| (x - y).abs())
            .sum::<f32>()
    };
    let original = residue(&x, 0.61);
    let rotated = residue(&y, 0.61 + PI / 2.);
    let stationary = residue(&y, 0.61);
    let error = diff(original, rotated);
    assert!(
        error < 0.01 && diff(original, stationary) > 0.02,
        "{error} / {}",
        diff(original, stationary)
    );
    for (a, b) in x.families.iter().zip(y.families) {
        assert!((a.hz - b.hz).abs() < 0.00025 * a.hz, "{} {}", a.hz, b.hz);
    }
}

#[test]
fn fine_perforations_reduce_mass_but_retain_individual_playable_boundaries() {
    let q = crash_request(metalwork::Template::Practice);
    let original = q.stock.mesh(&q.design.top).mass as f32;
    let s = q.solve(&|| false).unwrap();
    let face = &s.top.sheet;
    assert!(s.top.homogenized);
    assert_eq!(s.top.finish.coarse, 0.);
    assert_eq!(s.top.flight, [0.; 4]);
    assert!((1. - s.top.mass / original - face.open()).abs() < 0.04);
    let hole = face.cuts[40].bore.center;
    assert!(!face.metal(hole));
    let (r, a) = face.nearest(hole.norm(), hole.y.atan2(hole.x));
    assert!(face.metal(r * metalwork::unit(a)));
}

#[test]
fn surface_relief_and_prestress_have_separate_effects() {
    let mut q = crash_request(metalwork::Template::Clusters);
    let mesh = q.stock.mesh(&q.design.top);
    let with_both = q.solve(&|| false).unwrap();
    q.design.top.hammer.stress_mpa = 0.;
    let relief = q.solve(&|| false).unwrap();
    let mut changes = [0.; 2];
    for (a, b) in with_both.families.iter().zip(relief.families) {
        changes[0] += (a.hz - b.hz).abs();
        changes[1] += b.hz * b.split.abs();
    }
    assert!((f64::from(relief.top.mass) - mesh.mass).abs() < 1e-5);
    assert!(changes[0] > 1. && changes[1] > 1., "{changes:?}");
    assert!(with_both.top.stress > 0.);
}

#[test]
fn mic_and_pedal_edits_reuse_geometry_and_cancellation_can_interrupt_a_solve() {
    let mut p = Kit::default().pieces[HAT];
    let d = Design::from_piece(p);
    let make = |p| Request::new(HAT, p, d.clone());
    let first = make(p);
    p.azimuth += 5.;
    p.close += 4.;
    p.open = 1. - p.open;
    p.foot_pressure = 1. - p.foot_pressure;
    assert!(first == make(p));
    p.plate.bottom_ratio += 0.05;
    assert!(first != make(p));
    let calls = std::cell::Cell::new(0);
    assert!(
        first
            .solve(&|| {
                calls.set(calls.get() + 1);
                calls.get() == 4
            })
            .is_none()
    );
    assert_eq!(calls.get(), 4);
}

#[test]
fn contact_bands_use_distinct_unretained_branches_of_the_current_blank() {
    let request = crash_request(metalwork::Template::Plain);
    let solve = |diameter, hats| {
        let stock = blank::Stock {
            diameter,
            ..request.stock
        };
        let mesh = stock.mesh(&request.design.top);
        let list = blank::candidates(&mesh, &|| false).unwrap();
        let mask = blank::select(&list, if hats { PARTS / 2 } else { PARTS });
        let bands = blank::contact_bands(&mesh, stock.plate.bell, &list, &mask, hats);
        let count = if hats { CONTACT_BANDS } else { CONTACT_WAVES };
        for (i, b) in bands[..count].iter().enumerate() {
            assert!(bands[..i].iter().all(|prev| prev.hz != b.hz));
            assert!(
                list.iter()
                    .zip(&mask)
                    .any(|(m, &used)| !used && m.hz() as f32 == b.hz)
            );
            assert!(b.at(0., true).is_finite() && b.at(1., false).is_finite());
        }
        let hz = bands.map(|b| b.hz);
        assert!(hz[..CONTACT_BANDS].windows(2).all(|x| x[1] > x[0]));
        if hats {
            assert_eq!(hz[CUP_START..], [0.; CONTACT_BANDS]);
        } else {
            assert!(hz[CUP_START..].windows(2).all(|x| x[1] > x[0]));
            for b in &bands[CUP_START..] {
                assert!((980.0..5500.).contains(&b.hz));
                assert_eq!(b.at(0.6, false), 0.);
                assert!(b.at(0.6, true) > 0.);
            }
        }
        for k in 0..CONTACT_BANDS {
            let a = bands[k].projection;
            let b = bands[k + CONTACT_BANDS].projection;
            assert!(a > 0. && b <= 0.);
            assert_eq!(b == 0., hats);
            assert!((a * a + b * b - 1.).abs() < 1e-6);
        }
        hz
    };
    assert_ne!(solve(18., false), solve(21., false));
    assert_ne!(solve(13., true), solve(15., true));
}

#[test]
fn cuts_shorten_bending_paths_and_thicker_stock_speeds_their_return() {
    let q = crash_request(metalwork::Template::Six);
    let stock = q.stock;
    let profile = q.design.top.profile(stock.plate);
    let sheet = q.design.top.resolve(stock.diameter * 12.7);
    let mut intact = q.design.top.clone();
    intact.patterns.clear();
    let solid = paths::flights(
        &intact.resolve(stock.diameter * 12.7),
        stock.disc(),
        profile,
    );
    let cut = paths::flights(&sheet, stock.disc(), profile);
    let thick = paths::flights(
        &sheet,
        Disc {
            thickness: stock.disc().thickness * 1.44,
            ..stock.disc()
        },
        profile,
    );
    assert!(cut.iter().sum::<f32>() < solid.iter().sum::<f32>());
    for (a, b) in cut.into_iter().zip(thick) {
        assert!((a / b - 1.2).abs() < 1e-4);
    }
}
