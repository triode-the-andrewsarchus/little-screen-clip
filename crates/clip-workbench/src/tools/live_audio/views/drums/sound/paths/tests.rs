use super::*;
use acoustics::Material;

#[test]
fn floor_return_in_the_audio_signal_has_the_predicted_comb_spacing() {
    let mut signal = Wave::default();
    let p = Point::new(1., 1., 0.8);
    let q = Point::new(1., 1., 2.);
    let b = placement::Bounds::new(&Kit::default());
    let taps = [
        Ray::direct(p, q),
        Ray::reflected(&b, p, q, Wall::Floor, None).unwrap(),
    ]
    .map(|ray| {
        Arrival {
            ray,
            gain: [1.; 3],
            cancellation: 0.,
        }
        .tap(0.)
    });
    for (i, t) in taps.iter().enumerate() {
        let expected = travel([1.2, 2.8][i]);
        assert!((t.delay as f32 + t.fraction - expected).abs() < 0.001);
    }
    signal.emit(0, 1., 0.);
    let response = |hz: f32| {
        let mut part = [0.; 2];
        for i in 0..700 {
            let x = taps
                .iter()
                .map(|t| t.sample(&signal, i).reduce_add())
                .sum::<f32>();
            let (s, c) = (i as f32 * std::f32::consts::TAU * hz / RATE).sin_cos();
            part[0] += s * x;
            part[1] += c * x;
        }
        part[0].hypot(part[1])
    };
    assert!(response(107.1875) < 0.0001);
    assert!(response(214.375) > 1.999);
    assert!(response(321.5625) < 0.001);
    assert!(response(428.75) > 1.998);
}

#[test]
fn reflection_budgets_keep_the_floor_and_bound_every_history_read() {
    let mut kit = Kit::default();
    kit.space.width = 10.;
    kit.space.depth = 12.;
    kit.space.ceiling = 7.;
    let g = Geometry::new(&kit);
    use Quality::*;
    for (quality, count) in [
        (Direct, [0, 0, 0]),
        (Live, [1, 1, 6]),
        (Studio, [2, 6, 10]),
        (Detailed, [6, 10, 24]),
    ] {
        kit.space.treatment.quality = quality;
        for (target, n) in [
            Destination::Close(SNARE, false),
            Destination::Overhead(0),
            Destination::Room(0),
        ]
        .into_iter()
        .zip(count)
        {
            let p = Projector {
                id: SNARE,
                target,
                geometry: &g,
                kit: &kit,
            };
            let paths = p.images(false);
            assert_eq!(paths.len(), n);
            if n > 0 {
                assert_eq!(paths[0].ray.bounces[0].unwrap().wall, Wall::Floor);
            }
            for arrival in paths {
                assert!(arrival.tap(0.).delay + 1 < HISTORY);
                assert!(arrival.ray.distance > p.ray(p.origin(false)).distance);
            }
        }
    }
}

#[test]
fn underside_wire_pressure_uses_its_own_floor_image_at_the_overheads() {
    let mut kit = Kit {
        room: 0.,
        bleed: 0.,
        ..Default::default()
    };
    kit.space.treatment.quality = Quality::Live;
    kit.bar.pattern = Polar::Omni;
    let g = Geometry::new(&kit);
    let floor = Ray::reflected(
        &g.bounds,
        g.instruments[SNARE].faces[1],
        g.overhead[0].position,
        Wall::Floor,
        None,
    )
    .unwrap();
    let t = travel(floor.distance) as usize;
    let bounce = floor.bounces[0].unwrap().point;
    let rug = &mut kit.space.treatment.rug;
    rug.centre = [bounce.x, bounce.y];
    rug.material = Material::Panel;
    let mut voice = Voice::new(SNARE, kit.pieces[SNARE]);
    let waves = [false, true].map(|on| {
        kit.space.treatment.rug.enabled = on;
        let mut mic = Mics::new();
        mic.set(SNARE, &kit, 3);
        let mut wave = Vec::new();
        for n in 0..t + 6 {
            voice.under_detail = f32::from(n == 0);
            let mut bus = Levels::default();
            mic.capture(SNARE, [0.; 2], &voice, &mut bus);
            wave.push(bus[OVERHEAD][0]);
        }
        wave
    });
    assert_eq!(waves[0][..t], waves[1][..t]);
    let peak = |x: &[f32]| x[t..].iter().map(|v| v.abs()).fold(0., f32::max);
    assert!(peak(&waves[0]) > 0.01);
    assert!(peak(&waves[1]) < 0.2 * peak(&waves[0]));
}

#[test]
fn raising_the_ceiling_and_moving_a_room_mic_change_only_the_expected_flights() {
    let mut kit = Kit::default();
    let distances = |kit: &Kit| {
        let g = Geometry::new(kit);
        let p = Projector {
            id: RIDE,
            target: Destination::Room(0),
            geometry: &g,
            kit,
        };
        [Wall::Floor, Wall::Ceiling, Wall::Left].map(|wall| {
            p.images(false)
                .into_iter()
                .find(|v| v.ray.bounces[0].unwrap().wall == wall)
                .unwrap()
                .ray
                .distance
        })
    };
    let a = distances(&kit);
    kit.space.ceiling += 0.5;
    let b = distances(&kit);
    assert!(b[1] > a[1] && b[0] == a[0] && b[2] == a[2]);
    kit.placement.room_x -= 0.25;
    let c = distances(&kit);
    assert!(c[2] < b[2]);
}

#[test]
fn free_field_falls_by_six_db_and_a_plate_flips_its_low_lobe() {
    let kit = Kit::default();
    let mut g = Geometry::new(&kit);
    let body = g.instruments[RIDE];
    g.room[0].pattern = Polar::Omni;
    let mut values = Vec::new();
    for d in [1., 2., -1.] {
        g.room[0].position = body.anchor + body.axes.normal * d;
        let p = Projector {
            id: RIDE,
            target: Destination::Room(0),
            geometry: &g,
            kit: &kit,
        };
        values.push(p.arrival(p.ray(body.anchor), false).gain[0]);
    }
    assert!((values[0] / values[1] - 2.).abs() < 0.001);
    assert!((values[0] + values[2]).abs() < 1e-5);
}

#[test]
fn kick_air_converts_translation_to_signed_pressure_before_room_paths() {
    let kit = Kit::default();
    let mut g = Geometry::new(&kit);
    let body = g.instruments[KICK];
    g.room[0].pattern = Polar::Omni;
    let [front, rear] = [1., -1.].map(|side| {
        g.room[0].position = body.anchor + body.axes.normal * side;
        let p = Projector {
            id: KICK,
            target: Destination::Room(0),
            geometry: &g,
            kit: &kit,
        };
        p.arrival(p.ray(body.anchor), false).tap(0.)
    });
    let mut m = Mics::new();
    m.set(KICK, &kit, 0);
    let voice = Voice::new(KICK, kit.pieces[KICK]);
    // Constant head velocity radiates a transient, then no distant sound.
    // The pressure proxy for mechanical coupling stays independent.
    let mut peak = 0_f32;
    for i in 0..1500 {
        m.capture(KICK, [0.5, 0.], &voice, &mut Levels::default());
        let a = front.sample(&m.history.air, i).reduce_add();
        let b = rear.sample(&m.history.air, i).reduce_add();
        peak = peak.max(a.abs());
        assert!((a + b).abs() < 1e-4);
        if i > 1200 {
            assert!(a.abs() < 1e-5);
        }
    }
    assert!(peak > 0.1);
    assert_eq!(m.history.pressure(1), 0.5);
    assert_eq!(m.raw, 0.5);
}

#[test]
fn batched_paths_are_causal_and_match_scalar_samples_at_wrap_and_reset() {
    let mut m = Mics::new();
    let h = &mut m.history;
    for delay in [0, 1, 2, 3, 183, HISTORY - 2] {
        let tap = Tap {
            delay,
            fraction: 0.718,
            weight: f32x4::new([0.04, 0.18, 0.72, -0.08]),
        };
        let mut paths = PickupPaths {
            flights: Arc::new(Flights {
                front: vec![
                    tap,
                    Tap {
                        delay: HISTORY - 2,
                        fraction: 0.6,
                        ..tap
                    },
                ],
                rear: vec![Tap {
                    fraction: 0.15,
                    ..tap
                }],
            }),
            span: (delay + 1).min(4),
            ..Default::default()
        };
        paths.reset();
        h.air = Wave::default();
        h.back = Wave::default();
        for frame in 0..HISTORY * 2 {
            if frame == HISTORY + 7 {
                paths.reset();
            }
            h.pos = frame % HISTORY;
            let pulse = (frame as f32 * 0.0381).sin();
            h.air.emit(h.pos, pulse, 0.28 * pulse);
            h.back.emit(h.pos, pulse * 0.4, 0.);
            let expected = (paths.flights.front[0].sample(&h.air, h.pos)
                + paths.flights.front[1].sample(&h.air, h.pos)
                + paths.flights.rear[0].sample(&h.back, h.pos))
            .reduce_add();
            assert_eq!(paths.sample(h), expected, "{frame}, delay {delay}");
            assert_eq!(
                tap.spill(&h.air, h.pos).to_array()[0],
                tap.sample(&h.air, h.pos).reduce_add()
            );
        }
    }
}

#[test]
fn predicted_air_transfer_matches_rendered_impulses_with_signed_reflections() {
    use rustfft::num_complex::Complex32;
    let mut k = Kit::preset(1);
    k.space.treatment.quality = Quality::Detailed;
    k.placement.room_pattern = Polar::Eight;
    k.placement.room_yaw = 47.;
    let g = Geometry::new(&k);
    let projector = Projector {
        id: RIDE,
        target: Destination::Room(1),
        kit: &k,
        geometry: &g,
    };
    let mut paths = projector.images(false);
    paths.push(projector.arrival(projector.ray(projector.origin(false)), false));
    assert!(paths.iter().any(|a| a.gain[1] < 0.));
    assert!(paths.iter().any(|a| a.gain[1] > 0.));
    let taps: Vec<_> = paths.iter().map(|p| p.tap(0.)).collect();
    let mut wave = Wave::default();
    let signal: Vec<f32> = (0..HISTORY)
        .map(|i| {
            wave.emit(i, f32::from(i == 0), 0.);
            taps.iter()
                .map(|tap| tap.sample(&wave, i).reduce_add())
                .sum()
        })
        .collect();
    for hz in [29., 111., 441., 888., 2015., 5300., 12480., 17910.] {
        let radians = std::f32::consts::TAU * hz / RATE;
        let measured: Complex32 = signal
            .iter()
            .enumerate()
            .map(|(i, &v)| Complex32::from_polar(v, -radians * i as f32))
            .sum();
        let predicted: Complex32 = paths.iter().map(|p| p.transfer(hz)).sum();
        assert!(
            (measured - predicted).norm() < 8e-5,
            "{hz} Hz: {measured} vs {predicted}"
        );
    }
}

#[test]
fn predicted_spill_matches_the_rendered_front_and_floor_at_both_high_qualities() {
    use rustfft::num_complex::Complex32;
    for quality in [Quality::Studio, Quality::Detailed] {
        let mut k = Kit::default();
        k.space.treatment.quality = quality;
        let geometry = Geometry::new(&k);
        for id in [SNARE, CRASH] {
            let p = Projector {
                kit: &k,
                geometry: &geometry,
                id,
                target: Destination::Close(4, false),
            };
            let (front, model) = p.direct(false);
            let images = p.images(false);
            assert_eq!(images.len(), 1);
            assert!(p.images(true).is_empty());
            let mut spill = Spill::between(id, 4, &k, false, &geometry).unwrap();
            let mut h = History::new();
            let mut response = Vec::new();
            for i in 0..4096 {
                h.pos = i;
                let pulse = f32::from(i == 0);
                h.line[i][0] = pulse;
                h.air.emit(i, pulse, 0.);
                let mut bus = [0.; 2];
                spill.feed(&h, &mut bus);
                response.push(bus[0]);
            }
            for hz in [40., 250., 3000., 11000.] {
                let w = std::f32::consts::TAU * hz / RATE;
                let measured: Complex32 = response
                    .iter()
                    .enumerate()
                    .map(|(i, &v)| Complex32::from_polar(v, -w * i as f32))
                    .sum();
                let expected = model.transfer(&front, hz) + model.transfer(&images[0], hz);
                assert!(
                    (measured - expected).norm() < 0.0001,
                    "{id} {hz} {measured} {expected}"
                );
            }
        }
    }
}

#[test]
fn the_snare_screens_the_floor_return_to_the_batter_capsule_only() {
    let kit = Kit::default();
    let g = Geometry::new(&kit);
    let p = Projector {
        id: SNARE,
        kit: &kit,
        geometry: &g,
        target: Destination::Close(SNARE, false),
    };
    assert_eq!(p.head_screen(p.ray(p.origin(false))), [1.; 3]);
    let floor = p.images(true)[0];
    let [low, mid, high] = p.head_screen(floor.ray);
    assert!(low > 0.94 && low > mid && mid > high && high < 0.3);
    let bottom = Projector {
        target: Destination::Close(SNARE, true),
        ..p
    };
    assert_eq!(bottom.head_screen(bottom.images(true)[0].ray), [1.; 3]);
}
