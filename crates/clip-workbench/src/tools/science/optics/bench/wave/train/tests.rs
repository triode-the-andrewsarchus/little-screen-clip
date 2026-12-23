use super::*;
use crate::tools::science::optics::bench::{light::Stokes, trace::Kind};
use clip_optics::field::jones::stokes;
fn beam() -> Jones {
    let g = Grid::new(64, 0.02, 550.).unwrap();
    Jones::polarized(Field::generate(g, |_, _| C::from(1.)), 0., 0.)
}
fn parts(kinds: &[Kind]) -> Vec<Part> {
    kinds
        .iter()
        .enumerate()
        .map(|(i, k)| Part::new(*k, 5. * i as f64))
        .collect()
}

#[test]
fn unpolarized_modes_agree_with_the_ray_engine_through_a_rotated_plate_and_analyzer() {
    let mut scene = parts(&[Source, Polarizer, Retarder, Rotator, Polarizer, Plate]);
    scene[1].light.axis = 34.;
    scene[1].light.leakage = 0.03;
    scene[2].light.axis = 17.;
    scene[2].light.thickness_um = 9.;
    scene[3].light.axis = 23.;
    scene[4].light.axis = -16.;
    let mut expected = Stokes::emit(&scene[0], 0., 550.);
    for part in &scene[1..5] {
        expected.filter(part, 0., 550.);
    }
    let mut s = Settings::default();
    s.train.use_polarization = true;
    s.train.station = 3;
    let a = PrefixCache::default()
        .run(&s, &scene, &mut beam(), &false.into())
        .unwrap();
    for [i, q, u, v] in a.ensemble.unwrap() {
        assert!((i - expected.i).abs() < 1e-11);
        assert!(
            (q - expected.q).abs() < 1e-11
                && (u - expected.u).abs() < 1e-11
                && (v - expected.v).abs() < 1e-11
        );
    }
}

#[test]
fn absorbing_slab_transmits_both_interface_amplitudes_and_retains_the_optical_phase() {
    let mut scene = parts(&[Source, Slab, Plate]);
    let p = &mut scene[1];
    p.thick = 4.;
    p.light.tint = [160; 3];
    let n = p.ior(550.);
    let amp = (1. - ((n - 1.) / (n + 1.)).powi(2)) * p.transmission(550.).powf(0.2);
    let phase = clip_optics::field::phasor((10. + p.thick * (n - 1.)) / 0.00055);
    let a = PrefixCache::default()
        .run(&Settings::default(), &scene, &mut beam(), &false.into())
        .unwrap();
    let e = a.detector.samples().next().unwrap();
    assert!((e[0] - phase * amp).norm() < 1e-10);
    assert!((stokes(e)[0] - amp.powi(2)).abs() < 1e-10);
}

#[test]
fn the_checkpoint_is_reused_for_later_edits_and_invalidated_when_the_incident_path_changes() {
    let mut cache = PrefixCache::default();
    let mut scene = parts(&[Source, Polarizer, Probe, Retarder, Plate]);
    let mut s = Settings::default();
    s.train.station = 2;
    let a = cache.run(&s, &scene, &mut beam(), &false.into()).unwrap();
    let first = cache.straight[0].clone();
    scene[3].light.delay = 0.;
    let b = cache.run(&s, &scene, &mut beam(), &false.into()).unwrap();
    assert!(Arc::ptr_eq(&first, &cache.straight[0]));
    assert_ne!(a.stokes()[0], b.stokes()[0]);
    scene[1].light.axis = 90.;
    let c = cache.run(&s, &scene, &mut beam(), &false.into()).unwrap();
    assert!(!Arc::ptr_eq(&first, &cache.straight[0]));
    assert!(c.detector.power() < 1e-24);
    scene[3].kind = Splitter;
    assert!(order(&scene).is_err());
    scene[3].muted = true;
    assert!(order(&scene).is_ok());
}

#[test]
fn coherent_plate_replaces_air_and_shifted_input_face_invalidates_cache() {
    use clip_optics::crystal::Material;
    let mut scene = parts(&[Source, Slab, Plate]);
    scene[1].crystal = Some(crate::tools::science::optics::bench::crystal::Plate {
        axis_deg: 90.,
        material: Material::Constant {
            ordinary: 1.5,
            extraordinary: 1.6,
        },
        ..Default::default()
    });
    let mut cache = PrefixCache::default();
    let mut prev = None;
    for count in [2500., 3400.] {
        let d = count * 0.00055 / 1.5;
        scene[1].thick = d;
        let obs = cache
            .run(&Settings::default(), &scene, &mut beam(), &false.into())
            .unwrap();
        let expected = clip_optics::field::phasor((10. - d) / 0.00055 + count);
        assert!((obs.detector.samples().next().unwrap()[0] - expected).norm() < 1e-9);
        let current = cache.straight[0].clone();
        if let Some(old) = prev {
            assert!(!Arc::ptr_eq(&old, &current));
        }
        prev = Some(current);
    }
    scene[1].thick = 11.;
    assert!(order(&scene).is_err());
}

#[test]
fn stress_plate_matches_the_ray_ellipse_and_crossed_polariscope_at_each_point() {
    use crate::tools::science::optics::bench::lens::Vec3;
    let mut plate = Part::new(Retarder, 0.);
    plate.half = 1.;
    plate.light.axis = 23.;
    let stress = clip_optics::photoelastic::Plate::default();
    plate.light.stress = Some(stress);
    let mut wave = beam();
    let g = wave.grid();
    let mut warnings = vec![];
    element::apply(&mut wave, &plate, 0., &mut warnings, &false.into()).unwrap();
    let mut src = Part::new(Source, 0.);
    src.light.degree = 1.;
    for (i, v) in wave.samples().enumerate() {
        let [x, y] = g.xy(i);
        let mut s = Stokes::emit(&src, y, g.nm());
        s.filter_at(&plate, [x, y], g.nm(), Vec3::x());
        for (a, b) in stokes(v).into_iter().zip([s.i, s.q, s.u, s.v]) {
            assert!((a - b).abs() < 1e-11);
        }
        let t = stress.at([x, y], plate.light.axis);
        let expected = (2. * t.axis_deg.to_radians()).sin().powi(2)
            * (std::f64::consts::PI * t.difference_nm / g.nm())
                .sin()
                .powi(2);
        assert!((v[1].norm_sqr() - expected).abs() < 1e-11);
    }
    assert!(warnings.iter().any(|n| n.contains("half a cycle")));
}

#[test]
fn gradient_screen_uses_index_formula_at_both_faces_and_integrated_phase() {
    use clip_optics::gradient::Profile;
    let mut p = Part::new(Grin, 0.);
    p.thick = 8.;
    p.grin_profile = Profile::Formula("x / 4 + y / 2".into());
    p.grin_delta = 0.1;
    let mut wave = beam();
    let g = wave.grid();
    element::apply(&mut wave, &p, 0., &mut vec![], &false.into()).unwrap();
    let t = |n: f64| 2. * n.sqrt() / (1. + n);
    for (i, v) in wave.samples().enumerate() {
        let n = p.ior(g.nm()) + 0.05 * g.xy(i)[1];
        let expected =
            clip_optics::field::phasor(8. * (n - 1.) / g.wavelength_mm()) * t(n - 0.1) * t(n + 0.1);
        assert!((v[0] - expected).norm() < 2e-10);
    }
}

#[test]
fn a_spectral_doublet_uses_two_optical_lengths_and_separate_absorption_coefficients() {
    use crate::tools::science::optics::bench::lens::Prescription;
    use clip_optics::fresnel::dispersion::{Curve, Source as Model};
    let mut scene = parts(&[Source, Thick, Plate]);
    let p = &mut scene[1];
    p.thick = 4.;
    let mut lens = Prescription::from_part(p);
    lens.set_layers(2);
    lens.joins[0] = 0.25;
    lens.faces = [Default::default(); 4];
    p.lens = Some(lens);
    let mut cache = PrefixCache::default();
    let mut expected_power = None;
    for k in [0.2, 0.4] {
        let index = |value: &str, loss: f64| {
            Some(
                Curve::new(Model::Formula {
                    n: value.into(),
                    k: format!("{loss}*nm/(4*pi*1e6)"),
                })
                .unwrap(),
            )
        };
        scene[1].spectra.bulk = [index("1.5", 0.01), index("1.65", k), None];
        let field = cache
            .run(&Settings::default(), &scene, &mut beam(), &false.into())
            .unwrap()
            .detector;
        let actual = field.samples().next().unwrap()[0];
        let mut power = (-0.01 - 3. * k).exp();
        for (a, b) in [(1f64, 1.5), (1.5, 1.65), (1.65, 1.)] {
            power *= 4. * a * b / (a + b).powi(2);
        }
        let expected = clip_optics::field::phasor((10. + 0.5 + 3. * 0.65) / 0.00055) * power.sqrt();
        assert!((actual - expected).norm() < 8e-11, "{actual} vs {expected}");
        assert!(expected_power.is_none_or(|prev| prev > actual.norm_sqr()));
        expected_power = Some(actual.norm_sqr());
    }
}
