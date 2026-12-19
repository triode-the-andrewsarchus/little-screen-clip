use super::*;
use clip_optics::{archive::Samples, field::jones::stokes, illumination::Profile};
use display::View;

fn settings() -> Settings {
    let mut s = Settings {
        samples: 64,
        padding: 1,
        width_mm: 1.6,
        ..Default::default()
    };
    s.polarized.jones = true;
    s
}

#[test]
fn vector_import_preserves_both_components_through_the_ideal_relay_and_exports() {
    let mut s = settings();
    let g = s.grid(550.).unwrap();
    let field = Jones::new(
        Field::generate(g, |x, y| C::new(x * y, x + 0.2)),
        Field::generate(g, |x, y| C::new(0.4 - y, 2. * x - y)),
    )
    .unwrap();
    let assets = Assets {
        complex: Some(Arc::new(field.clone())),
        ..Default::default()
    };
    s.input = Input::Complex;
    let ctx = egui::Context::default();
    let r = process::render(&ctx, &s, &assets, 550., Default::default(), &false.into()).unwrap();
    assert!(r.jones_relay && r.coherent);
    for view in [
        View::Spectrum,
        View::Filtered,
        View::Log,
        View::Mask,
        View::Phase,
        View::OutputPhase,
        View::Polarization,
        View::Circular,
        View::Psf,
        View::Mtf,
    ] {
        assert!(r.tile(view).is_some(), "{view:?}");
    }
    assert!(r.difference.iter().all(|x| x.abs() < 1e-6));
    let output = r.plane(Plane::Output).unwrap();
    let (header, out) = decode(&output.encode(Plane::Output).unwrap()).unwrap();
    assert_eq!(header.samples, Samples::Jones64);
    let expected = field.samples().map(stokes).collect::<Vec<_>>();
    for (i, light) in out.samples().map(stokes).enumerate() {
        for (a, b) in light.into_iter().zip(expected[g.opposite(i)]) {
            assert!((a - b).abs() < 1e-11, "#{i} {a} {b}");
        }
    }
    let mut scalar = s.clone();
    scalar.polarized.jones = false;
    scalar.analyzer = 90.;
    let projected = process::render(&ctx, &scalar, &assets, 550., r.cache, &false.into()).unwrap();
    for (&i, v) in projected.detected.iter().zip(
        expected
            .iter()
            .enumerate()
            .map(|(j, _)| expected[g.opposite(j)]),
    ) {
        assert!((i - 0.5 * (v[0] - v[1])).abs() < 1e-11);
    }
}

#[test]
fn extended_jones_sources_retain_stokes_and_hide_complex_phase() {
    let mut s = settings();
    s.illumination.profile = Profile::Pair;
    s.illumination.radius = 1.;
    s.polarized.launch.angle_deg = 45.;
    s.polarized.degree = 0.36;
    s.coherent = 0.43;
    s.polarized.pupil.delay_nm = 137.5;
    let r = process::render(
        &egui::Context::default(),
        &s,
        &Assets::default(),
        550.,
        Default::default(),
        &false.into(),
    )
    .unwrap();
    assert!(r.jones_relay && !r.coherent && r.output_light.is_some());
    assert!(r.tile(View::Phase).is_none() && r.tile(View::OutputPhase).is_none());
    assert!(r.tile(View::Polarization).is_some() && r.tile(View::Circular).is_some());
    assert!(!r.exportable_plane(View::Output));
    assert!(r.exportable_plane(View::Mask));
    let g = s.grid(550.).unwrap();
    for i in 0..g.size() {
        let v = r.observed(Plane::Output, i);
        let u = r.observed(Plane::Object, g.opposite(i));
        assert!((v[0] - u[0]).abs() < 1e-9);
        assert!((v[3] - 0.36 * u[0]).abs() < 1e-9);
        let a = r.observed(Plane::Spectrum, i);
        let b = r.observed(Plane::Filtered, i);
        assert!((a[2] - 0.36 * a[0]).abs() < 1e-9 * a[0].max(1.));
        assert!((b[3] - a[2]).abs() < 1e-9 * a[0].max(1.));
    }
    s.relay.model = Model::Angular;
    let finite = process::render(
        &egui::Context::default(),
        &s,
        &Assets::default(),
        550.,
        r.cache,
        &false.into(),
    )
    .unwrap();
    assert!(finite.tile(View::SamplingError).is_some());
    assert!(finite.tile(View::Phase).is_none());
    assert!(finite.emitter.is_some() && finite.uncertainty.is_some());
    assert!(finite.output_light.is_some() && !finite.coherent);
    s.coherent = 1.;
    assert!(!s.phase_sampling());
    assert!(process::validate(&s).is_ok());
    s.mask.preset = Preset::Matched;
    assert!(process::validate(&s).is_err());
    s.illumination.profile = Profile::Point;
    assert!(process::validate(&s).is_err());
    s.polarized.degree = 1.;
    assert!(process::validate(&s).is_ok());
}
