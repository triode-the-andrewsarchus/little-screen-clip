use super::*;
use acoustics::Material;

fn impulse(k: &Kit, g: &Geometry, frames: usize) -> Vec<[[f32; 2]; 3]> {
    receive(k, g, frames, KICK)
}

fn receive(k: &Kit, g: &Geometry, frames: usize, spot: usize) -> Vec<[[f32; 2]; 3]> {
    let mut mics: [Mics; N] = std::array::from_fn(|_| Mics::new());
    let mut f = Field::new();
    let mut p = Layout::new(k, g, 0);
    (0..frames)
        .map(|n| {
            let h = &mut mics[SNARE].history;
            if n < HISTORY {
                h.air.emit(n, f32::from(n == 0), 0.);
                h.pos = (n + 1) % HISTORY;
            }
            h.quiet = n;
            let mut buses = Levels::default();
            f.process(&mics, &mut buses, &mut p, None);
            [buses[ROOM], buses[OVERHEAD], buses[spot]]
        })
        .collect()
}

// Cascaded octave bandpasses and backwards energy integration. Estimate
// T60 by a least-squares line through -5 to -25 dB (T20).
fn schroeder(data: &[[[f32; 2]; 3]], hz: f32) -> f32 {
    let mut wave: Vec<_> = data.iter().map(|x| x[0][0]).collect();
    let (sin, cos) = (std::f32::consts::TAU * hz / RATE).sin_cos();
    let alpha = sin / (2. * std::f32::consts::SQRT_2);
    for _ in 0..3 {
        let (mut x1, mut x2, mut y1, mut y2) = (0., 0., 0., 0.);
        for x in &mut wave {
            let y = ((*x - x2) * alpha + 2. * cos * y1 - (1. - alpha) * y2) / (1. + alpha);
            (x2, x1, y2, y1) = (x1, *x, y1, y);
            *x = y;
        }
    }
    let mut e = 0.;
    for x in wave.iter_mut().rev() {
        e += *x * *x;
        *x = e;
    }
    let [mut n, mut sx, mut sy, mut sxx, mut sxy] = [0_f64; 5];
    for (i, v) in wave.into_iter().enumerate() {
        let y = f64::from(10. * (v / e).log10());
        if (-25. ..=-5.).contains(&y) {
            let x = i as f64 / f64::from(RATE);
            n += 1.;
            sx += x;
            sy += y;
            sxx += x * x;
            sxy += x * y;
        }
    }
    (-60. * (n * sxx - sx * sx) / (n * sxy - sx * sy)) as f32
}

#[test]
fn measured_octave_decays_track_boundary_losses() {
    for preset in Room::PRESETS.into_iter().take(4).chain([Room::LOFT]) {
        let (name, mut space) = (preset.name, preset.room);
        // The diffuse-field decay law applies above the modal crossover.
        space.treatment.modes = false;
        let k = Kit {
            space,
            ..Default::default()
        };
        let target = space.decay().seconds;
        let frames = (RATE * target[0].max(target[1]).max(target[2]).max(0.6)) as usize;
        let data = impulse(&k, &Geometry::new(&k), frames);
        let measured = [125., 1000., 4000.].map(|hz| schroeder(&data, hz));
        eprintln!("{name} {target:?} {measured:?}");
        for (t, y) in target.into_iter().zip(measured) {
            // Very short rooms have few arrivals within a 20 dB fit.
            assert!(
                (t - y).abs() < 0.023_f32.max(t * 0.12),
                "{name}: {t} vs {y}"
            );
        }
    }
}

// Compare the crossover band against a separate long-image calculation.
// Same 32 placements, a 500 ms response without a taper, low-band wall
// losses and a late gate one room diagonal from emission. See calibration.
#[test]
fn crossover_energy_agrees_with_long_reflections_over_a_volume() {
    use rustfft::{FftPlanner, num_complex::Complex32};
    let count = RATE as usize / 2;
    let fft = FftPlanner::new().plan_fft_forward(count);
    let mut wave = vec![Complex32::default(); count];
    for (index, reference_db) in [
        (0, 4.50),
        (1, -1.44),
        (2, 7.23),
        (3, -1.29),
        (10, 0.91),
        (11, -3.69),
    ] {
        let preset = Room::PRESETS[index];
        let (name, space) = (preset.name, preset.room);
        let mut k = Kit {
            space,
            overhead: 0.,
            bleed: 0.,
            ..Kit::default()
        };
        k.channels[SNARE].room = 1.;
        let mut g = Geometry::new(&k);
        let fc = space.spectrum().crossover;
        let lo = (fc * 0.75 / 2.).ceil() as usize;
        let hi = (fc * 1.25 / 2.).floor() as usize;
        let size = g.bounds.size;
        let mut power = 0.;
        for i in 1..=16 {
            let point = |offset: f32| {
                let q = i as f32 + offset;
                Point::new(q * 0.754_877_7, q * 0.569_840_3, q * 0.413_793_1)
                    .map(|v| 0.04 + 0.92 * v.fract())
                    .component_mul(&size)
            };
            g.instruments[SNARE].anchor = point(0.);
            for (j, mic) in g.room.iter_mut().enumerate() {
                mic.position = point(32.386 + j as f32 * 7.81);
                mic.pattern = Polar::Omni;
            }
            let response = impulse(&k, &g, count);
            for side in 0..2 {
                for (x, taps) in wave.iter_mut().zip(&response) {
                    *x = Complex32::from(taps[0][side]);
                }
                fft.process(&mut wave);
                power += wave[lo..=hi].iter().map(Complex32::norm_sqr).sum::<f32>();
            }
        }
        let db = 10. * (power / (32 * (hi + 1 - lo)) as f32).log10();
        assert!(
            (db - reference_db).abs() < 1.75,
            "{name} {db} vs {reference_db} dB"
        );
    }
}

fn correlation(data: &[[[f32; 2]; 3]]) -> f64 {
    let (mut ll, mut rr, mut lr) = (0., 0., 0.);
    for frame in data {
        let [l, r] = frame[0].map(f64::from);
        ll += l * l;
        rr += r * r;
        lr += l * r;
    }
    lr / (ll * rr).sqrt()
}

#[test]
fn nearby_capsules_share_the_field_and_far_ones_decorrelate() {
    let k = Kit {
        overhead: 1.,
        reflections: 1.,
        bleed: 1.,
        ..Default::default()
    };
    let mut g = Geometry::new(&k);
    g.room[1] = g.room[0];
    g.overhead[0] = g.room[0];
    let along = |d: f32| {
        let mut g = g.clone();
        g.room[1].position.x += d;
        impulse(&k, &g, 12000)
    };
    let same = along(0.);
    let mut energy = 0.;
    for [room, overhead, _] in &same {
        assert_eq!(room[0], room[1]);
        assert!((room[0] * 0.74 - overhead[0]).abs() < 1e-6);
        energy += room[0] * room[0];
    }
    assert!(energy > 0.001);
    let rho = [0., 0.001, 0.01, 0.1, 1.0].map(|d| correlation(&along(d)));
    eprintln!("coherence {rho:?}");
    assert!(rho[1] > 0.95 && rho[2] > rho[4] && rho[4].abs() < 0.25);
    let first = same.iter().position(|x| x[0][0] != 0.).unwrap();
    let direct = Ray::direct(g.instruments[SNARE].anchor, g.room[0].position);
    assert!(first as f32 > travel(direct.distance));
}

#[test]
fn open_boundaries_have_no_tail_and_largest_reflective_room_stays_bounded() {
    let mut k = Kit::default();
    k.space.treatment.walls = [Material::Open; 6];
    k.space.treatment.rug.enabled = false;
    let open = impulse(&k, &Geometry::new(&k), 4096);
    assert!(open.iter().flatten().flatten().all(|&v| v == 0.));
    k.space.treatment.walls = [Material::Concrete; 6];
    k.space.width = 10.;
    k.space.depth = 12.;
    k.space.ceiling = 7.;
    let data = impulse(&k, &Geometry::new(&k), 96000);
    let energy = |frames: &[[[f32; 2]; 3]]| frames.iter().map(|v| v[0][0].powi(2)).sum::<f32>();
    let initial = energy(&data[..48000]);
    assert!(initial.is_finite() && initial > 0.);
    assert!(energy(&data[48000..]) < 0.5 * initial);
}

#[test]
fn stereo_capture_keeps_its_fixed_view_and_never_convolves_the_virtual_field() {
    let k = Kit {
        ambience: Ambience::Wide,
        room: 1.,
        ..Default::default()
    };
    let mut m = [0; N].map(|_| Mics::new());
    let h = &mut m[SNARE].history;
    h.quiet = 0;
    h.pos = 1;
    h.line[0][4] = 0.1; // Wire bed only.
    let current = Capture::new(&k, 4);
    assert!((current.dry(&m) - 0.21).abs() < 1e-6);

    let mut moved = k;
    moved.space = Room::PRESETS[3].room;
    moved.placement.kit_x += 0.35;
    let prior = Capture::new(&moved, 4);
    let (mut one, mut two) = (Captured::new(), Captured::new());
    let mut peak = 0_f32;
    for n in 0..8192 {
        let reference = one.mix(&m, [0., 0.], &current, None);
        let changed = two.mix(&m, [1., -2.], &current, Some((&prior, 0.5)));
        assert_eq!(reference, changed);
        if n < 256 {
            assert_eq!(changed, [0.; 2]);
        }
        m[SNARE].history.line[0] = [0.; 6];
        peak = peak.max(changed[0].abs());
    }
    assert!(peak > 0.001);
}

#[test]
fn unmuting_a_spot_during_a_tail_reveals_the_current_scene() {
    let k = Kit {
        bleed: 1.,
        ..Kit::default()
    };
    let g = Geometry::new(&k);
    let mut m = [0; N].map(|_| Mics::new());
    let mut full = Layout::new(&k, &g, 0);
    let mut restored = Layout::new(&k, &g, 0);
    let mut silent = Layout::new(&Kit { overhead: 0., ..k }, &g, 3);
    let (mut a, mut b) = (Field::new(), Field::new());
    let mut tail = 0.;
    for n in 0..11000 {
        if n == 4200 {
            restored.inherit(&silent);
        }
        let h = &mut m[SNARE].history;
        h.quiet = n;
        h.air.emit(n % HISTORY, f32::from(n == 0), 0.);
        h.pos = (n + 1) % HISTORY;
        let mut x = Levels::default();
        let mut y = Levels::default();
        a.process(&m, &mut x, &mut full, None);
        b.process(
            &m,
            &mut y,
            if n < 4200 { &mut silent } else { &mut restored },
            None,
        );
        if n < 4200 {
            assert_eq!(y, Levels::default());
        } else if n >= 8000 {
            // The newly audible capsule has a cold crossover. Once it
            // has settled, both hear the same ringing room coordinates.
            assert!((x[KICK][0] - y[KICK][0]).abs() < 1e-7);
            tail += y[KICK][0].abs();
        }
    }
    assert!(tail > 0.);
}

#[test]
fn changing_a_live_room_starts_on_the_old_sample_and_finishes_the_latest_edit() {
    let s = Setup::default();
    let mut live = RoomSound::new();
    let mut fixed = RoomSound::new();
    let g = Geometry::new(&s.kit);
    let mut mics = [0; N].map(|_| Mics::new());
    for f in [&mut live, &mut fixed] {
        f.offer(Plan::prepare(&s, Survey::new(&s.kit, &g).as_ref()));
    }
    let mut target = s;
    let mut changed = 0.;
    for n in 0..16400 {
        let h = &mut mics[SNARE].history;
        h.quiet = n;
        if n < HISTORY {
            h.air.emit(n, f32::from(n == 0), 0.);
            h.pos = n + 1;
        }
        if (2800..6200).contains(&n) && n % 100 == 0 {
            target.kit.space = Room::PRESETS[(n / 100) % Room::PRESETS.len()].room;
            target.kit.room = n as f32 / 7000.;
            target.kit.ambience = if n < 5000 {
                Ambience::ALL[(n / 100) % 4].0
            } else {
                Ambience::Modeled
            };
            live.offer(Plan::prepare(
                &target,
                Survey::new(&target.kit, &Geometry::new(&target.kit)).as_ref(),
            ));
        }
        let mut reference = Levels::default();
        let mut moving = Levels::default();
        fixed.process(&mics, &mut reference);
        live.process(&mics, &mut moving);
        if n <= 2800 {
            assert_eq!(reference, moving);
        }
        changed += (reference[ROOM][0] - moving[ROOM][0]).abs();
        assert!(
            moving
                .iter()
                .flatten()
                .all(|v| v.is_finite() && v.abs() < 1.)
        );
    }
    assert!(changed > 0.01);
    assert_eq!(live.plan.pair.level, target.kit.room);
    assert!(!live.motion.moving());
}

#[test]
fn batched_receiver_reads_match_scalar_feedback_across_wrap_and_retirement() {
    let mut b = Bank::new();
    let losses = [[1.; 3]; LINES];
    for n in 0..CAPACITY * 3 {
        if n == CAPACITY + 69 {
            b.reset();
        }
        let frame = std::array::from_fn(|i| {
            f32x4::new(std::array::from_fn(|x| (n + i * 11 + x * 23) as f32))
        });
        b.scatter(frame, [f32x4::ZERO; LINES], losses);
        if n % 7 == 0 || b.cursor < 6 {
            for age in [4, 17, 583, 2300, CAPACITY - 1] {
                for lane in 0..4 {
                    let burst = b.listen(3, lane, age, 0.35).to_array();
                    for (j, &sample) in burst.iter().enumerate() {
                        let a = b.read(3, age - j).to_array()[lane];
                        let p = b.read(3, age + 1 - j).to_array()[lane];
                        assert_eq!(sample, a + (p - a) * 0.35);
                    }
                }
            }
        }
    }
}

#[test]
fn close_room_retains_own_source_and_scales_only_other_instruments() {
    let mut k = Kit::default();
    let g = Geometry::new(&k);
    let mut response = |bleed, spot| {
        k.bleed = bleed;
        receive(&k, &g, 9000, spot)
            .into_iter()
            .map(|r| r[2][0])
            .collect::<Vec<_>>()
    };
    for spot in [SNARE, KICK] {
        let full = response(1., spot);
        assert!(full.iter().any(|x| x.abs() > 1e-7));
        for bleed in [0., 0.37] {
            let gain = if spot == SNARE { 1. } else { bleed };
            for (dry, wet) in response(bleed, spot).iter().zip(&full) {
                assert!((dry - gain * wet).abs() < 2e-6);
            }
        }
    }
}
