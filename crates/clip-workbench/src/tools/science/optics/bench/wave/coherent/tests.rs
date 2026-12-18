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
fn reject_angular_ensembles_before_attempting_a_coherent_projection() {
    let mut s = settings();
    s.coherent = 0.5;
    assert!(process::validate(&s).is_err());
    s.coherent = 1.;
    s.illumination.profile = Profile::Pair;
    s.illumination.radius = 1.;
    assert!(process::validate(&s).is_err());
    s.illumination.profile = Profile::Point;
    assert!(process::validate(&s).is_ok());
}
