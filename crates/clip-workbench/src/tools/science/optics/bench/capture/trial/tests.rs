use super::*;
#[test]
fn all_chart_states_are_physical_and_the_fast_axis_winds_once() {
    for k in 0..(CHART[0] * CHART[1]) as usize {
        let p = chart(k);
        clip_optics::archive::Origin::Generated
            .validate([p.i, p.q, p.u, p.v])
            .unwrap();
    }
    let at = |x: usize, y: usize| chart(640 * y + x);
    assert!(at(192, 192).v[0] > 0.999);
    assert!(at(282, 192).q[0] > 0.999);
    assert!(at(192, 282).q[0] < -0.999);
    assert!(at(371, 192).v[0] < -0.999);
    assert_eq!(at(600, 340).v[0], 3.8);
}

use super::super::{input, solve::View};
use clip_optics::archive::Origin;

fn run(state: Pixel, options: Options, seed: u32, size: [u32; 2]) -> Arc<Map> {
    let mut target = Map::new(
        size,
        vec![state; (size[0] * size[1]) as usize],
        Origin::Generated,
    );
    target.pitch_mm = Some(0.008);
    let trial = Trial {
        target: Some(Arc::new(target)),
        options,
        seed,
    };
    let batch = input::run(
        &Context::default(),
        vec![],
        Options::default(),
        Request::Trial(Box::new(trial)),
        &false.into(),
        &Progress::default(),
    )
    .unwrap()
    .unwrap();
    assert!(batch.error.is_none(), "{:?}", batch.error);
    batch.result.unwrap().map
}

#[test]
fn quarter_exposure_bracket_recovers_full_stokes_even_if_every_long_frame_clips() {
    let state = Pixel {
        i: [3.4; 3],
        q: [0.25; 3],
        u: [0.4; 3],
        v: [-0.8; 3],
        confidence: 1.,
    };
    let mut o = Settings::default().options(Options::default());
    o.noise = 0.;
    let m = run(state, o, 1, [12, 12]);
    assert_eq!(m.origin, Origin::Generated);
    assert_eq!(m.pitch_mm, Some(0.008));
    assert_eq!(m.incident(3), Some(state));
    assert_eq!(m.quality[0].clipped, 7);
    assert_eq!(m.quality[0].recovered, 7);
    assert_eq!(m.quality[0].exact, 0);
    for (v, e) in m.pixels[0].state(None).into_iter().zip(state.state(None)) {
        assert!((v - e).abs() < 5e-7);
    }
    for a in [0., 45., 94.] {
        assert_eq!(m.image(View::Incident, a), m.image(View::Analyzer, a));
    }
    assert_eq!(m.image(View::StateError, 0.)[(1, 1)].0, [0, 0, 0, 255]);
    let back = Map::decode(&m.encode().unwrap()).unwrap();
    assert_eq!(m.source_name(), back.source_name());
    assert_eq!(back.origin, Origin::Generated);
    assert!(!View::StateError.available(Some(&back)));
    o.recover_clipped = false;
    let bad = run(state, o, 1, [12, 12]);
    assert_eq!(bad.quality[0].confidence, [0; 3]);
    assert_eq!(bad.image(View::StateError, 0.)[(1, 1)].0, [255; 4]);
}

#[test]
fn white_noise_trials_reproduce_covariance_and_linear_fit_omits_known_circular_component() {
    let state = Pixel {
        i: [0.8; 3],
        q: [0.3; 3],
        u: [0.2; 3],
        v: [0.45; 3],
        confidence: 1.,
    };
    let options = Options {
        linear: true,
        noise: 0.01,
        align: false,
        protect: false,
        ..Default::default()
    };
    let m = run(state, options, 9, [96, 96]);
    let back = run(state, options, 9, [96, 96]);
    assert_eq!(m.pixels, back.pixels);
    assert!(m.source_name().contains("V assumed zero"));
    assert!(m.pixels.iter().all(|p| p.v == [0.; 3]));
    assert_eq!(m.image(View::StateError, 0.)[(1, 1)].0, [255; 4]);
    let samples = m.pixels.len() as f64;
    for (k, ratio) in [1., 2., 2.].into_iter().enumerate() {
        let variance = m
            .pixels
            .iter()
            .map(|p| (p.state(Some(0))[k] - state.state(Some(0))[k]).powi(2))
            .sum::<f64>()
            / samples;
        assert!(
            (variance / (options.noise.powi(2) * ratio) - 1.).abs() < 0.05,
            "{k} {variance}"
        );
    }
    let different = run(state, options, 10, [96, 96]);
    assert_ne!(m.pixels, different.pixels);
}
