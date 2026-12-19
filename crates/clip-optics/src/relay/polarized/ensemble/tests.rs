use super::*;
use crate::field::phasor;
use crate::relay::Lens;
use crate::relay::polarized::{Action, Orientation, Pattern as Texture};

fn system(model: Model) -> Relay {
    let mut relay = Relay {
        model,
        lenses: [Lens {
            radius_mm: 0.075,
            focal_mm: 3.,
            ..Default::default()
        }; 2],
    };
    relay.lenses[0].center_mm = [0.012, -0.005];
    relay.lenses[1].offsets_mm = [0.17, -0.08];
    relay
}

fn instrument(mask: &Field, model: Model, cycle: usize) -> Ensemble<'_> {
    static CANCEL: AtomicBool = AtomicBool::new(false);
    Ensemble {
        relay: system(model),
        mask,
        pupil: None,
        gate: None,
        sampling: Sampling {
            cycle,
            ..Default::default()
        },
        cancel: &CANCEL,
    }
}

fn close(a: Stokes, b: Stokes) {
    for (x, y) in a.into_iter().zip(b) {
        assert!((x - y).abs() < 3e-10, "{a:?} vs {b:?}")
    }
}

#[test]
fn even_one_pair_preserves_the_local_coherency_and_each_probe_preserves_power() {
    let sampling = Sampling {
        cycle: 2,
        ..Default::default()
    };
    for s in [
        [1., 1., 0., 0.],
        [1., -1., 0., 0.],
        [1., 0., 0., 1.],
        [1., 0., 0., -1.],
        [1., 0., 0., 0.],
        [2., 0.13, -0.89, -1.13],
        [2., -0.71, -0.05, 1.13],
        [0.; 4],
    ] {
        let samples = [0, 1].map(|row| {
            let p = Pattern::new(sampling, 16, true, 1, row).pair(25, s);
            let v = stokes(p);
            assert!((v[0] - s[0]).abs() < 1e-12);
            v
        });
        close(
            std::array::from_fn(|i| 0.5 * (samples[0][i] + samples[1][i])),
            s,
        );
    }
}

#[test]
fn dense_walsh_cycle_matches_full_mueller_convolution_with_magnification_and_a_vortex() {
    let g = Grid::new(8, 0.02, 570.).unwrap();
    let mut relay = system(Model::Ideal);
    relay.lenses[1].focal_mm = 4.5;
    let mask = Field::generate(g.focal(3.).unwrap(), |x, y| phasor(4. * x - y) * 0.71);
    let light = Emitter::new(
        g,
        (0..64)
            .map(|i| {
                [
                    1. + (i % 11) as f64 * 0.2,
                    0.3 * ((i % 3) as f64 - 1.),
                    0.19,
                    0.57,
                ]
            })
            .collect(),
    )
    .unwrap();
    let pupil = PolarMask {
        action: Action::Retarder,
        delay_nm: 173.,
        pattern: Texture {
            orientation: Orientation::Azimuth,
            order: 1,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut sim = instrument(&mask, Model::Ideal, 128);
    sim.relay = relay;
    sim.pupil = Some(pupil);
    let result = sim.preview(&light).unwrap();
    let exact = relay.image(&light, &mask, pupil, &false.into()).unwrap();
    for (a, b) in result.detector.iter().zip(exact.detector) {
        close(*a, b);
    }
    let (_, before) = light.spectrum(3.).unwrap();
    for &v in &result.spectrum {
        close(v, before);
    }
    assert!(result.relative_error() < 1e-13);
}

#[test]
fn every_finite_lens_model_agrees_with_the_incoherent_sum_of_individual_points() {
    let g = Grid::new(16, 0.012, 545.).unwrap();
    let mask = Field::generate(g, |x, y| phasor(5. * y) * (0.7 + x));
    let points = [(120, 1.), (121, 0.5), (122, 0.8), (136, 0.4), (139, 3.)];
    let mut src = vec![[0.; 4]; g.size()];
    for (i, power) in points {
        src[i][0] = power;
    }
    let light = Emitter::new(g, src).unwrap();
    for model in [Model::Fresnel, Model::Angular, Model::BandLimited] {
        let sim = instrument(&mask, model, 8);
        let estimate = sim.preview(&light).unwrap();
        let mut sum = vec![0.; g.size()];
        let mut spectrum = vec![0.; g.size()];
        for (i, power) in points {
            let mut input = Field::generate(g, |_, _| C::default());
            input.samples_mut()[i] = C::from(power.sqrt());
            let front = sim.relay.prepare(input, sim.cancel).unwrap();
            for (s, z) in spectrum.iter_mut().zip(front.spectrum.samples()) {
                *s += z.norm_sqr()
            }
            let image = sim
                .relay
                .finish(&front, mask.clone(), 1., sim.cancel)
                .unwrap();
            for (s, v) in sum.iter_mut().zip(image.detected) {
                *s += v;
            }
        }
        assert!(sum.iter().sum::<f64>() > 0.001);
        for i in 0..g.size() {
            close([sum[i], 0., 0., 0.], estimate.detector[i]);
            close([spectrum[i], 0., 0., 0.], estimate.spectrum[i]);
        }
    }
}

#[test]
fn distinct_screens_estimate_sampling_noise_and_more_repeats_reduce_it() {
    let g = Grid::new(8, 0.01, 550.).unwrap();
    let mask = Field::generate(g.focal(3.).unwrap(), |x, y| {
        phasor(300. * (x * x + 1.3 * y * y))
    });
    let mut sim = instrument(&mask, Model::Ideal, 2);
    let light = Emitter::new(g, vec![[1., 0., 0., 0.]; 64]).unwrap();
    let mut summary = [[0.; 2]; 2];
    for (j, count) in [2, 16].into_iter().enumerate() {
        sim.sampling.repeats = count;
        for seed in 0..12 {
            sim.sampling.seed = seed;
            let image = sim.preview(&light).unwrap();
            summary[j][0] += image
                .detector
                .iter()
                .map(|s| (s[0] - 1.).powi(2))
                .sum::<f64>();
            summary[j][1] += image.error.iter().map(|s| s * s).sum::<f64>();
        }
        let ratio = summary[j][1] / summary[j][0];
        assert!((0.78..1.22).contains(&ratio), "{summary:?}");
    }
    assert!(
        (5.0..12.).contains(&(summary[0][0] / summary[1][0])),
        "{summary:?}"
    );
}

#[test]
fn rectangular_native_samples_and_progress_match_a_padded_polarized_preview() {
    let layout = Layout::new([9, 7], 1.5).unwrap();
    let grid = layout.grid(0.11, 510.).unwrap();
    let mask = Field::generate(grid, |x, y| phasor(11. * x - 3. * y));
    let mut sim = instrument(&mask, Model::Angular, 8);
    sim.pupil = Some(PolarMask::default());
    let source = |i: usize| [1. + i as f64 / 20., 0.1, 0.3, -0.45];
    let obj = Emitter::new(
        grid,
        (0..grid.size())
            .map(|i| layout.source(i).map_or([0.; 4], source))
            .collect(),
    )
    .unwrap();
    let preview = sim.preview(&obj).unwrap();
    for upright in [false, true] {
        let mut frames = 0;
        let print = sim
            .photograph(grid, layout, upright, source, || frames += 1)
            .unwrap();
        assert_eq!(frames, 16);
        for (i, s) in print.detector.iter().enumerate() {
            let k = layout.detector(i, upright);
            close(*s, preview.detector[k]);
            assert_eq!(print.error[i], preview.error[k]);
        }
    }
    sim.pupil = None;
    assert!(sim.preview(&obj).is_err());
    sim.pupil = Some(PolarMask::default());
    let stop = true.into();
    sim.cancel = &stop;
    assert!(sim.preview(&obj).is_err());
    sim.sampling.cycle = 7;
    assert!(!sim.sampling.valid());
}

#[test]
fn streamed_and_partially_cached_fields_are_identical_including_warnings() {
    use crate::relay::polarized::{Axis, Launch};
    use std::sync::Arc;
    let g = Grid::new(16, 0.011, 540.).unwrap();
    let f = Field::generate(g, |x, y| phasor(x * 4.) * (0.53 + y));
    let mut sim = instrument(&f, Model::Fresnel, 4);
    let front = sim.relay.prepare(f.clone(), sim.cancel).unwrap();
    let modes = Modes {
        primary: &front,
        partner: None,
        launch: Launch {
            degree: 0.51,
            axis: Axis {
                angle_deg: 45.,
                ellipticity_deg: -23.,
            },
            share: 0.27,
        },
    };
    for vector in [false, true] {
        sim.pupil = vector.then_some(PolarMask::default());
        let light = if vector {
            modes.object().unwrap()
        } else {
            Emitter::new(g, vec![[1., 0., 0., 0.]; g.size()]).unwrap()
        };
        let light = Arc::new(light);
        let bytes = g.size() * std::mem::size_of::<C>() * if vector { 2 } else { 1 };
        let prepare = |limit| {
            sim.sampling
                .prepare(light.clone(), &sim.relay, vector, limit, sim.cancel)
                .unwrap()
        };
        let streamed = sim.mixed(&prepare(0), modes).unwrap();
        for count in [1, 3, 4, 8, 15] {
            let bank = prepare((count + 1) * bytes - 1);
            assert_eq!(bank.cached_count(), count.min(sim.sampling.exposures()));
            let image = sim.mixed(&bank, modes).unwrap();
            assert_eq!(image.spectrum, streamed.spectrum);
            assert_eq!(image.detector, streamed.detector);
            assert_eq!(image.error, streamed.error);
            assert_eq!(image.warnings, streamed.warnings);
        }
    }
}

#[test]
fn stale_or_cancelled_prefixes_cannot_drive_a_new_detector() {
    use crate::relay::polarized::Launch;
    use std::sync::Arc;
    let g = Grid::new(16, 0.011, 540.).unwrap();
    let f = Field::generate(g, |_, _| C::from(1.));
    let stopped = AtomicBool::new(false);
    let mut sim = instrument(&f, Model::Angular, 4);
    sim.cancel = &stopped;
    let front = sim.relay.prepare(f.clone(), sim.cancel).unwrap();
    let modes = Modes {
        primary: &front,
        partner: None,
        launch: Launch {
            share: 0.,
            ..Default::default()
        },
    };
    let light = Arc::new(Emitter::new(g, vec![[1., 0., 0., 0.]; g.size()]).unwrap());
    let bank = sim
        .sampling
        .prepare(light, &sim.relay, false, usize::MAX, sim.cancel)
        .unwrap();
    sim.relay.lenses[1].focal_mm += 0.7;
    assert!(sim.mixed(&bank, modes).is_ok());
    sim.sampling.seed += 1;
    assert!(sim.mixed(&bank, modes).is_err());
    sim.sampling.seed -= 1;
    sim.pupil = Some(PolarMask::default());
    assert!(sim.mixed(&bank, modes).is_err());
    sim.pupil = None;
    sim.relay.lenses[0].center_mm[1] = 0.;
    assert!(sim.mixed(&bank, modes).is_err());
    sim.relay = system(Model::Angular);
    stopped.store(true, Ordering::Relaxed);
    assert_eq!(sim.mixed(&bank, modes).err().as_deref(), Some("Cancelled"));
}
