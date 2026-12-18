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
    let first = cache.0[0].clone();
    scene[3].light.delay = 0.;
    let b = cache.run(&s, &scene, &mut beam(), &false.into()).unwrap();
    assert!(Arc::ptr_eq(&first, &cache.0[0]));
    assert_ne!(a.stokes()[0], b.stokes()[0]);
    scene[1].light.axis = 90.;
    let c = cache.run(&s, &scene, &mut beam(), &false.into()).unwrap();
    assert!(!Arc::ptr_eq(&first, &cache.0[0]));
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
        let current = cache.0[0].clone();
        if let Some(old) = prev {
            assert!(!Arc::ptr_eq(&old, &current));
        }
        prev = Some(current);
    }
    scene[1].thick = 11.;
    assert!(order(&scene).is_err());
}
