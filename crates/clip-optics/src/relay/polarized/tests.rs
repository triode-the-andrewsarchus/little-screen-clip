mod pattern;
use super::*;
use crate::field::jones::{stokes, vector};

fn near(a: Stokes, b: Stokes) {
    for (x, y) in a.into_iter().zip(b) {
        assert!((x - y).abs() < 3e-11, "{a:?} versus {b:?}");
    }
}

const AXIS: Axis = Axis {
    angle_deg: 32.,
    ellipticity_deg: -17.,
};

#[test]
fn analyzer_is_the_complex_jones_inner_product_and_rejects_orthogonal_states() {
    let a = vector(AXIS.angle_deg, AXIS.ellipticity_deg);
    let b = [-a[1].conj(), a[0].conj()];
    let frame = AXIS.basis();
    near(frame.resolve(stokes(a)), [1., 1., 0., 0.]);
    near(frame.resolve(stokes(b)), [1., -1., 0., 0.]);
    for v in [vector(45., 5.), vector(0., 45.), a, b] {
        let expected = (v[0] * a[0].conj() + v[1] * a[1].conj()).norm_sqr();
        assert!((frame.analyze(stokes(v)) - expected).abs() < 1e-12);
        near(frame.restore(frame.resolve(stokes(v))), stokes(v));
    }
}

#[test]
fn open_relay_inverts_every_component_and_conserves_area_integrated_flux() {
    let g = Grid::new(32, 0.012, 540.).unwrap();
    let mut light = vec![[0.; 4]; g.size()];
    light[123] = [3., 1.1, -0.7, 2.];
    light[310] = [1., 0., 0., 0.];
    let source = Emitter::new(g, light).unwrap();
    let mut relay = Relay::default();
    relay.lenses[1].focal_mm = 200.;
    let (fg, mean) = source.spectrum(100.).unwrap();
    let energy = mean[0] * fg.size() as f64 * fg.pitch_mm().powi(2);
    assert!((energy - 4. * g.pitch_mm().powi(2)).abs() < 1e-12);
    let mask = Field::generate(fg, |_, _| C::from(1.));
    let out = relay
        .image(
            &source,
            &mask,
            PolarMask {
                axis: AXIS,
                ..Default::default()
            },
            &false.into(),
        )
        .unwrap();
    for (i, &p) in out.detector.iter().enumerate() {
        near(p, source.states()[g.opposite(i)].map(|v| v / 4.));
    }
    assert!((out.response.gain - 1.).abs() < 1e-12);
    assert!((out.response.strehl - 1.).abs() < 1e-12);
    assert!((out.response.psf.grid().pitch_mm() - 0.024).abs() < 1e-12);
}

#[test]
fn retardance_generates_circular_light_and_analyzer_obeys_malus() {
    let g = Grid::new(8, 0.1, 600.).unwrap();
    let mask = Field::generate(g.focal(100.).unwrap(), |_, _| C::from(1.));
    let source = Emitter::new(g, vec![[1., 0., 1., 0.]; g.size()]).unwrap();
    let run = |element| {
        Relay::default()
            .image(&source, &mask, element, &false.into())
            .unwrap()
    };
    let circular = run(PolarMask {
        delay_nm: 150.,
        ..Default::default()
    });
    near(circular.detector[11], [1., 0., 0., 1.]);
    let axis = Axis {
        angle_deg: 15.,
        ellipticity_deg: 0.,
    };
    let passed = run(PolarMask {
        action: Action::Polarizer,
        axis,
        ..Default::default()
    });
    assert!((passed.detector[10][0] - 30f64.to_radians().cos().powi(2)).abs() < 1e-12);
    assert!((passed.response.gain - 0.5).abs() < 1e-12);
    let stopped = Axis {
        angle_deg: 105.,
        ..axis
    }
    .basis()
    .analyze(passed.detector[10]);
    assert!(stopped < 1e-12);
}

// Independent slow reference. Send a separate two-component coherent delta
// through both lenses for each emitter and sum the detected Stokes vectors.
// Independent Jones construction for a single, fully polarized point.
// No Mueller, impulse-response or incoherent detector code is shared.
fn reference_point(g: Grid, mask: &Field, idx: usize, v: [C; 2]) -> Vec<Stokes> {
    let e = vector(AXIS.angle_deg, AXIS.ellipticity_deg);
    let f = [-e[1].conj(), e[0].conj()];
    let retard = phasor(100. / g.nm());
    let mut fields = [e, f].map(|axis| {
        let mut h = Field::generate(g, |_, _| C::default());
        h.samples_mut()[idx] = v[0] * axis[0].conj() + v[1] * axis[1].conj();
        h.focal_transform(100.).unwrap();
        h
    });
    for (z, m) in fields[0].samples_mut().iter_mut().zip(mask.samples()) {
        *z *= m;
    }
    for z in fields[1].samples_mut() {
        *z *= retard;
    }
    for h in &mut fields {
        h.focal_transform(75.).unwrap();
    }
    (0..g.size())
        .map(|i| {
            let [a, b] = fields.each_ref().map(|h| h.samples()[i]);
            stokes([e[0] * a + f[0] * b, e[1] * a + f[1] * b])
        })
        .collect()
}

#[test]
fn anisotropic_pupil_matches_separate_coherent_propagation_of_each_point() {
    let g = Grid::new(8, 0.007, 635.).unwrap();
    let mut relay = Relay::default();
    relay.lenses[1].focal_mm = 75.;
    let mut mask = Field::generate(g.focal(100.).unwrap(), |_, _| C::default());
    for (i, z) in mask.samples_mut().iter_mut().enumerate() {
        *z = C::from_polar((i % 7) as f64 / 7., 0.23 * i as f64);
    }
    let points = [
        (17, vector(42., -41.)),
        (48, vector(-18., 32.)),
        (4, vector(0., 0.)),
        (4, vector(90., 0.)),
    ];
    let mut object = vec![[0.; 4]; g.size()];
    let mut expected = object.clone();
    for (idx, v) in points {
        for (sum, value) in object[idx].iter_mut().zip(stokes(v)) {
            *sum += value;
        }
        let pair = reference_point(g, &mask, idx, v);
        for (i, p) in expected.iter_mut().enumerate() {
            let state = pair[i];
            for (sum, v) in p.iter_mut().zip(state) {
                *sum += v;
            }
        }
    }
    let source = Emitter::new(g, object).unwrap();
    let mask_settings = PolarMask {
        action: Action::Reference,
        axis: AXIS,
        delay_nm: 100.,
        ..Default::default()
    };
    let image = relay
        .image(&source, &mask, mask_settings, &false.into())
        .unwrap();
    for (p, q) in image.detector.iter().zip(expected) {
        near(*p, q);
        assert!(p[1].hypot(p[2]).hypot(p[3]) < p[0] + 1e-12);
    }
    let input_power = image.masked.iter().sum::<f64>() * mask.grid().pitch_mm().powi(2);
    let out_power = image.detector.iter().map(|p| p[0]).sum::<f64>()
        * image.response.psf.grid().pitch_mm().powi(2);
    assert!((input_power - out_power).abs() < 1e-12);
}

#[test]
fn emitter_rejects_invalid_measurements_and_unsupported_relays() {
    let g = Grid::new(8, 0.05, 520.).unwrap();
    for p in [[1., 2., 0., 0.], [1., 0., f64::NAN, 0.], [-1., 0., 0., 0.]] {
        assert!(Emitter::new(g, vec![p; g.size()]).is_err());
    }
    let mask = Field::generate(g.focal(100.).unwrap(), |_, _| C::from(1.));
    let source = Emitter::new(g, vec![[1., 0., 0., 0.]; g.size()]).unwrap();
    let run = |model, cancel| {
        Relay {
            model,
            ..Default::default()
        }
        .image(&source, &mask, Default::default(), &AtomicBool::new(cancel))
    };
    assert!(run(Model::Angular, false).is_err());
    assert!(run(Model::Ideal, true).is_err());
}

#[test]
fn stokes_at_an_anisotropic_pupil_matches_two_incoherent_input_states() {
    use crate::field::jones::Jones;
    let grid = Grid::new(8, 0.03, 632.8).unwrap();
    let mask = Field::generate(grid, |x, y| C::new(0.41 + x, -0.6 + y));
    let source = Field::generate(grid, |_, _| C::from(1.));
    let beams = [
        Jones::polarized(source.clone(), 13., 22.),
        Jones::polarized(source, -58., -37.),
    ];
    let mix = |v: &[Jones; 2], i: usize| {
        let [a, b] = v.each_ref().map(|v| stokes(v.samples().nth(i).unwrap()));
        std::array::from_fn(|k| 0.31 * a[k] + 0.69 * b[k])
    };
    let input = mix(&beams, 0);
    for action in [
        Action::Both,
        Action::Polarizer,
        Action::Reference,
        Action::Retarder,
        Action::Complement,
    ] {
        let pupil = PolarMask {
            action,
            axis: AXIS,
            delay_nm: 248.7,
            ..Default::default()
        };
        let mut filtered = beams.clone();
        for beam in &mut filtered {
            pupil.filter(beam, &mask, &false.into()).unwrap();
        }
        for (i, &value) in mask.samples().iter().enumerate() {
            near(
                pupil.transmit(input, value, grid.nm(), grid.xy(i)),
                mix(&filtered, i),
            );
        }
    }
}
