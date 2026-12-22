use super::*;

fn engine(kit: Kit) -> Engine {
    Engine::new(
        Setup {
            kit,
            ..Default::default()
        },
        Default::default(),
    )
}

#[test]
fn every_kit_round_trips_and_all_pieces_ring() {
    for (j, kit_name) in KITS.iter().enumerate() {
        let kit = Kit::preset(j);
        assert!(kit.valid(), "{}", kit_name);
        let saved = serde_json::to_string(&kit).unwrap();
        assert!(serde_json::from_str::<Kit>(&saved).unwrap() == kit);
        for (id, p) in kit.pieces.into_iter().enumerate() {
            let mut voice = Voice::new(id, p);
            voice.hit(p, 0.45, 0.8, 0.);
            let energy: f32 = (0..4800)
                .flat_map(|_| voice.frame(p, 0.))
                .map(|x| x * x)
                .sum();
            assert!(
                energy.is_finite() && energy > 0.05,
                "{} {}",
                kit_name,
                NAMES[id]
            );
        }
    }
}

#[test]
fn existing_kits_start_even_and_retain_individual_tap_offsets() {
    let mut kit = Kit::default();
    let mut legacy = serde_json::to_value(kit).unwrap();
    for piece in legacy["pieces"].as_array_mut().unwrap() {
        piece.as_object_mut().unwrap().remove("offsets");
        piece.as_object_mut().unwrap().remove("beater");
        piece.as_object_mut().unwrap().remove("rim_tip");
    }
    assert!(serde_json::from_value::<Kit>(legacy).unwrap() == kit);
    kit.pieces[SNARE].offsets[1][3] = -45;
    kit.pieces[SNARE].rim_tip = 86.;
    assert!(serde_json::from_slice::<Kit>(&serde_json::to_vec(&kit).unwrap()).unwrap() == kit);
    kit.pieces[SNARE].rim_tip = 91.;
    assert!(!kit.valid());
    kit.pieces[SNARE].rim_tip = 48.;
    kit.pieces[SNARE].offsets[0][0] = 301;
    assert!(!kit.valid());
}

#[test]
fn corrupt_kit_cannot_index_a_missing_alloy_or_load_nan() {
    let mut kit = Kit::default();
    kit.pieces[CHINA].material = ALLOYS.len();
    assert!(!kit.valid());
    kit.pieces[CHINA].material = 0;
    kit.pieces[TAIKO].edge[1] = f32::NAN;
    assert!(!kit.valid());
}

#[test]
fn legacy_kits_start_without_pads_and_reject_bad_positions_and_masses() {
    let mut kit = Kit::default();
    let mut json = serde_json::to_value(kit.pieces[2]).unwrap();
    json.as_object_mut().unwrap().remove("gels");
    assert!(serde_json::from_value::<Piece>(json).unwrap() == kit.pieces[2]);
    kit.pieces[2].gels[0] = Gel {
        xy: [0.4, 0.5],
        grams: 4.2,
    };
    assert!(kit.valid());
    assert!(serde_json::from_str::<Kit>(&serde_json::to_string(&kit).unwrap()).unwrap() == kit);
    kit.pieces[2].gels[0].xy = [0.8, 0.8];
    assert!(!kit.valid());
    kit.pieces[2].gels[0] = Gel {
        xy: [0., 0.],
        grams: f32::NAN,
    };
    assert!(!kit.valid());
}

#[test]
fn new_strike_preserves_existing_motion_and_choking_damps_it() {
    let p = Kit::default().pieces[2];
    let mut a = Voice::new(2, p);
    let mut b = a.clone();
    a.hit(p, 0.22, 0.84, 0.);
    for _ in 0..960 {
        a.frame(p, 0.);
    }
    a.hit(p, 0.22, 0.84, 0.);
    b.hit(p, 0.22, 0.84, 0.);
    assert_ne!(a.frame(p, 0.)[0], b.frame(p, 0.)[0]);
    a.choke();
    for _ in 0..2400 {
        a.frame(p, 0.);
    }
    assert!(a.frame(p, 0.)[0].abs() < 0.001);
}

fn energy(v: &mut Voice, p: Piece, n: usize) -> f32 {
    (0..n).flat_map(|_| v.frame(p, 0.)).map(|x| x * x).sum()
}
#[test]
fn shoulder_wash_builds_and_closing_the_hat_quenches_it() {
    let mut kit = Kit::default();
    kit.pieces[HAT].open = 0.25;
    let p = kit.pieces[HAT];
    let mut e = engine(kit);
    e.articulate(Action::Shoulder(0.95, 0.73), 0., false);
    assert!(e.voices[HAT].shoulder);
    assert!(e.state.kit == kit);
    let v = &mut e.voices[HAT];
    let onset = energy(v, p, 480);
    energy(v, p, 960);
    let peak = energy(v, p, 480);
    let mut shut = v.clone();
    shut.pedal(p.open, 0., 1.);
    let closed = Piece { open: 0., ..p };
    shut.configure(closed);
    energy(&mut shut, closed, 12000);
    let muted = energy(&mut shut, closed, 480);
    energy(v, p, 12000);
    let ringing = energy(v, p, 480);
    energy(v, p, 33600);
    let late = energy(v, p, 480);
    e.articulate(Action::Hit(HAT, 0.95, 0.73), 0., false);
    assert!(!e.voices[HAT].shoulder);
    assert!(peak > onset && ringing > muted * 20.);
    assert!(late > 0.005 * peak && late < 0.06 * peak);
}
#[test]
fn partial_pedal_controls_a_ringing_hat_and_fast_release_splashes() {
    let mut p = Kit::default().pieces[HAT];
    p.open = 1.;
    let mut v = Voice::new(HAT, p);
    v.hit(p, 0.78, 0.86, 0.);
    energy(&mut v, p, 2400);
    let tails = [0., 0.5, 1.].map(|o| {
        let mut w = v.clone();
        let q = Piece { open: o, ..p };
        w.pedal(1., o, 1.);
        w.configure(q);
        energy(&mut w, q, 14400);
        energy(&mut w, q, 4800)
    });
    assert!(tails[0] < tails[1] && tails[1] < tails[2], "{tails:?}");
    v.pedal(1., 0., 1.);
    p.open = 0.;
    v.configure(p);
    energy(&mut v, p, 720);
    let [slow, fast] = [0.01, 1.].map(|speed| {
        let mut w = v.clone();
        w.pedal(0., 1., speed);
        let q = Piece { open: 1., ..p };
        w.configure(q);
        energy(&mut w, q, 4800)
    });
    assert!(fast > slow);
}

fn link(e: &Engine, to: usize, from: usize) -> sympathy::Path {
    e.transfer.rows[to]
        .iter()
        .flat_map(|g| &g.paths)
        .find(|p| p.from == from)
        .copied()
        .unwrap()
}

#[test]
fn cached_pressure_matches_raw_radiation_across_the_stage_and_buffer_wraps() {
    let mut k = Kit::default();
    k.positions.0[SNARE] = [0., 0.];
    k.positions.0[RIDE] = [1., 0.72];
    let mut e = engine(k);
    let delay = link(&e, SNARE, RIDE).delay;
    assert!((300..=PRESSURE_HISTORY).contains(&delay));
    e.strike(RIDE, 0.4, 0.9);
    for _ in 0..8192 {
        e.frame();
        let m = &e.mics[RIDE];
        for lag in [1, delay, PRESSURE_HISTORY] {
            let [body, detail, ..] =
                m.history.line[m.history.pos.wrapping_sub(lag) & (HISTORY - 1)];
            assert_eq!(
                m.history.pressure(lag),
                (body + 0.22 * detail).clamp(-1., 1.)
            );
        }
    }
}

#[test]
fn a_tom_rings_most_when_a_neighbour_matches_its_pitch() {
    let response = |from: usize, to: usize, pitch, coupling| {
        let mut kit = Kit {
            bleed: 0.,
            coupling,
            ..Default::default()
        };
        kit.pieces[from].transpose(from, pitch);
        let mut e = engine(kit);
        e.strike(from, if from == KICK { 0.1 } else { 0.23 }, 0.73);
        let delay = link(&e, to, from).delay;
        let mut source = 0.;
        let mut receiver = 0.;
        for n in 0..18720 {
            e.frame();
            if n < delay {
                assert_eq!(e.mics[to].history.pressure(1), 0.);
            }
            if n < 3840 {
                source += e.mics[from].direct.powi(2);
            } else if n >= 5280 {
                receiver += e.mics[to].direct.powi(2);
            }
        }
        receiver / (3.5 * source)
    };
    assert_eq!(response(3, 2, 131., 0.), 0.);
    let matched = response(3, 2, 131., 0.38);
    assert!((0.0001..0.02).contains(&matched), "{matched}");
    assert!(matched > 10. * response(3, 2, 100., 0.38));

    // A unison kick still excites the floor tom, with less coherent
    // buildup than the longer wave from another tom.
    let note = Kit::default().pieces[4].pitch(4);
    let db = 10. * response(KICK, 4, note, 0.38).log10();
    assert!((-39.0..-26.0).contains(&db), "{db} dB");
}

#[test]
fn stacked_tom_rolls_settle_at_full_sympathy() {
    let mut kit = Kit {
        coupling: 1.,
        bleed: 0.,
        ..Default::default()
    };
    kit.space.treatment.reflected_coupling = true;
    kit.space.treatment.quality = acoustics::Quality::Detailed;
    for i in 2..HAT {
        kit.pieces[i].transpose(i, 131.);
        kit.positions.0[i] = [0.5, 0.5];
    }
    let mut e = engine(kit);
    for n in 0..144000 {
        if n < 24000 && n % 1200 == 0 {
            for i in 2..HAT {
                e.strike(i, 0.23, 1.);
            }
        }
        assert!(e.frame().iter().all(|v| v.is_finite()));
    }
    for mic in &e.mics[2..HAT] {
        assert!(mic.history.pressure(1).abs() < 0.005);
    }
}

#[test]
fn pressure_excites_snare_independently_of_mic_bleed_and_decays() {
    for coupling in [0., 1.] {
        let mut e = engine(Kit {
            coupling,
            bleed: 0.,
            mono: true,
            ..Default::default()
        });
        e.strike(2, 0.25, 0.94);
        let mut peak = 0f32;
        for _ in 0..4800 {
            let [l, r] = e.frame();
            assert_eq!(l, r);
            peak = peak.max(e.mics[SNARE].history.pressure(1).abs());
        }
        assert_eq!(peak > 0.001, coupling > 0.);
        assert_eq!(e.mics[TAIKO].history.pressure(1), 0.);
        for _ in 0..144000 {
            e.frame();
        }
        assert!(
            e.mics
                .each_ref()
                .map(|m| m.history.pressure(1))
                .iter()
                .all(|v| v.abs() < 0.005),
            "{:?}",
            e.mics.each_ref().map(|m| m.history.pressure(1))
        );
    }
}

#[test]
fn repositioning_moves_the_acoustic_source_and_keeps_the_same_instrument() {
    let mut k = Kit::default();
    let old = k.pieces[HAT];
    let before = engine(k);
    let [x, y] = k.positions.0[HAT];
    let [l, r] = overheads(HAT, &k).map(|p| p.distance);
    let source = Geometry::new(&k).instruments[HAT].anchor;
    k.move_piece(HAT, [1. - x, y]);
    let after = engine(k);
    let [a, b] = overheads(HAT, &k).map(|p| p.distance);
    assert!((a - r).abs() < 0.001 && (b - l).abs() < 0.001);
    assert!(source[0] < Geometry::new(&k).instruments[HAT].anchor[0]);
    assert!(k.pieces[HAT] == old && k.channels[HAT].pan > 0.);
    let left = link(&before, SNARE, HAT);
    let right = link(&after, SNARE, HAT);
    assert!(right.delay > left.delay && right.gain.abs() < left.gain.abs());
    k.channels[HAT].pan = 0.2;
    k.move_piece(HAT, [x, y]);
    assert_eq!(k.channels[HAT].pan, 0.2);
    let mut data = serde_json::to_value(k).unwrap();
    data.as_object_mut().unwrap().remove("positions");
    let legacy: Kit = serde_json::from_value(data).unwrap();
    assert!(legacy.positions == Positions::default());
    k.positions.0[HAT][1] = f32::NAN;
    assert!(!k.valid());
}
#[test]
fn bow_and_hat_attacks_follow_the_nearer_overhead_without_changing_coincident_mics() {
    let capture = |id: usize, x: f32, spread: f32, radius: f32| {
        let mut k = Kit {
            spread,
            ..Kit::default()
        };
        // Mirror the source as well as the distance. A tilted plate
        // does not have equal radiation on these two sight lines.
        k.placement.stands[id].tilt = 0.;
        k.move_piece(id, [x, 0.15]);
        let p = k.pieces[id];
        let mut v = Voice::new(id, p);
        let mut m = Mics::new();
        m.set(id, &k, 3);
        v.hit(p, radius, 0.73, 0.);
        let mut energy = [[0.; 2]; 2];
        for n in 0..4800 {
            let mut buses = Levels::default();
            let audio = v.frame(p, 0.);
            m.capture(id, audio, &v, &mut buses);
            for (side, value) in buses[OVERHEAD].into_iter().enumerate() {
                energy[usize::from(n >= 900)][side] += value * value;
            }
        }
        energy.map(|[l, r]| 10. * (r / l).log10())
    };
    let [early, late] = capture(RIDE, 0.85, 90., 0.59);
    assert!(early > late + 2. && late > 1., "{early} {late}");
    let [other, _] = capture(RIDE, 0.15, 90., 0.59);
    assert!((early + other).abs() < 0.05);
    let [bell, tail] = capture(RIDE, 0.85, 90., 0.12);
    assert!((bell - tail).abs() < 1.);
    assert_eq!(capture(RIDE, 0.85, 0., 0.59), [0., 0.]);
    let [attack, wash] = capture(HAT, 0.85, 90., 0.59);
    let [opposite, _] = capture(HAT, 0.15, 90., 0.59);
    assert!(attack > wash && wash > 0., "{attack} {wash}");
    assert!((attack + opposite).abs() < 0.05);
    assert_eq!(capture(HAT, 0.85, 0., 0.59), [0., 0.]);
}

#[test]
fn spaced_cymbal_pickups_spread_the_impulse_without_changing_energy_or_arrival() {
    let mut m = Mics::new();
    let mut kit = Kit::default();
    m.set(RIDE, &kit, 3);
    let mut energy = [0.; 2];
    let mut moment = [0.; 2];
    let mut cross = 0.;
    for n in 0..4096 {
        let input = f32::from(n == 0);
        let [a, b] = m.current.scatter.each_mut().map(|s| s.phase(input, n));
        assert!(n > 0 || (a > 0. && b > 0.));
        cross += a * b;
        for (i, v) in [a, b].into_iter().enumerate() {
            energy[i] += v * v;
            moment[i] += n as f32 * v;
        }
    }
    assert!(energy.into_iter().all(|x| (x - 1.).abs() < 1e-4));
    assert!((moment[0] - moment[1]).abs() < 0.001);
    assert!(cross.abs() < 0.5);
    kit.spread = 0.;
    m.set(RIDE, &kit, 3);
    for (n, sample) in [0.25, -0.9, 0.].into_iter().enumerate() {
        assert_eq!(
            m.current.scatter.each_mut().map(|s| s.phase(sample, n)),
            [sample; 2]
        );
    }
}

#[test]
fn overheads_keep_the_pitched_tom_arrival_and_reset_when_the_pair_collapses() {
    let mut m = Mics::new();
    let mut kit = Kit {
        reflections: 0.,
        ..Default::default()
    };
    let v = Voice::new(2, kit.pieces[2]);
    m.set(2, &kit, 3);
    let arrival = [m.current.taps[2], m.current.taps[3]];
    let mut area = [0.; 2];
    for n in 0..512 {
        let mut buses = Levels::default();
        m.capture(2, [f32::from(n == 0), 0.], &v, &mut buses);
        for (side, t) in arrival.iter().enumerate() {
            let sample = buses[OVERHEAD][side];
            area[side] += sample;
            if n < t.delay {
                assert_eq!(sample, 0.);
            } else if n == t.delay {
                let expected = (1. - t.fraction) * (1. - m.current.corner) * t.level[side];
                assert!((sample - expected).abs() < 1e-6);
            } else if n == t.delay + 1 {
                let expected = (t.fraction - (1. - t.fraction) * m.current.corner)
                    * (1. - m.current.corner)
                    * t.level[side];
                assert!((sample - expected).abs() < 1e-6);
            } else {
                assert!(sample <= 0.);
            }
        }
    }
    assert!(area.into_iter().all(|x: f32| x.abs() < 1e-5));
    for n in 0..512 {
        m.capture(2, [0., f32::from(n == 0)], &v, &mut Levels::default());
    }
    kit.spread = 0.;
    m.set(2, &kit, 3);
    kit.spread = 90.;
    m.set(2, &kit, 3);
    for _ in 0..64 {
        let mut buses = Levels::default();
        m.capture(2, [0.; 2], &v, &mut buses);
        assert!(buses[OVERHEAD].iter().all(|x| x.abs() < 1e-9));
    }
}

#[test]
fn snare_overheads_hear_the_wire_path_after_the_direct_arrival() {
    let mut kit = Kit {
        spread: 0.,
        ..Kit::default()
    };
    kit.pieces[SNARE].bottom = 0.;
    let mut m = Mics::new();
    let mut last = 0;
    for depth in [4., 8.] {
        kit.pieces[SNARE].depth = depth;
        m.set(SNARE, &kit, 3);
        let tap = m.current.taps[2];
        assert!(tap.rear_delay > last);
        last = tap.rear_delay;
        m.history.line[0][4] = 1.;
        m.history.pos = tap.delay;
        let mut pair = [0.; 2];
        m.current.capture_overheads(&m.history, SNARE, &mut pair);
        assert_eq!(pair, [0.; 2]);
        m.history.pos += tap.rear_delay;
        m.current.capture_overheads(&m.history, SNARE, &mut pair);
        assert!(pair[0] > 0.);
        assert_eq!(pair[0], pair[1]);
    }
}

#[test]
fn kick_overheads_reduce_off_axis_bass_and_keep_the_geometric_arrival() {
    // Isolate the direct path. Reflections arrive on other axes.
    let mut k = Kit {
        reflections: 0.,
        ..Default::default()
    };
    k.pieces[KICK].inside = Some(0.5);
    let v = Voice::new(KICK, k.pieces[KICK]);
    let mut m = Mics::new();
    let [near, far] = [45., 220.].map(|height| {
        k.height = height;
        m.set(KICK, &k, 3);
        let tap = m.current.taps[2];
        let mut energy = 0.;
        for n in 0..4800 {
            let x = (std::f32::consts::TAU * 55. * n as f32 / RATE).cos();
            let mut buses = Levels::default();
            m.capture(KICK, [x, 0.], &v, &mut buses);
            if n >= 2400 {
                energy += (buses[OVERHEAD][0] / tap.level[0]).powi(2);
            }
        }
        energy
    });
    assert!(far > 0. && far < near * 0.55);
    k.align = true;
    k.spread = 0.;
    m.set(KICK, &k, 3);
    assert_eq!(m.current.taps[2].delay, m.current.taps[0].delay);
    for _ in 0..512 {
        let mut buses = Levels::default();
        m.capture(KICK, [0., 1.], &v, &mut buses);
        assert_eq!(buses[OVERHEAD][0], buses[OVERHEAD][1]);
    }
}

#[test]
fn overhead_alignment_respects_distance_and_preserves_stereo_difference() {
    let mut m = Mics::new();
    let mut kit = Kit::default();
    m.set(HAT, &kit, 3);
    let dt = m.current.taps[3].delay - m.current.taps[2].delay;
    assert!(dt > 0);
    assert_eq!(m.current.taps[0].level, [0., 0.]);
    kit.align = true;
    m.set(HAT, &kit, 3);
    assert_eq!(m.current.taps[3].delay - m.current.taps[2].delay, dt);
    assert_eq!(m.current.taps[2].delay, m.current.taps[0].delay);
}

#[test]
fn decay_trace_uses_complete_rms_blocks_from_a_single_hit() {
    let mut meter = Envelope::default();
    for tick in 1..=960 {
        let level = meter.push(SNARE, 7, tick, if tick % 2 == 0 { 1. } else { 0. });
        if tick % 480 == 0 {
            let Some(Trace::Level {
                id: SNARE,
                serial: 7,
                block,
                rms,
            }) = level
            else {
                panic!("missing level")
            };
            assert_eq!(block, tick as usize / 480 - 1);
            assert!((rms - 0.5f32.sqrt()).abs() < 1e-6);
        } else {
            assert!(level.is_none());
        }
    }
    for tick in 961..=1440 {
        assert!(
            meter
                .push(if tick == 1100 { KICK } else { SNARE }, 7, tick, 0.5)
                .is_none()
        );
    }
    for tick in 1..480 {
        assert!(meter.push(SNARE, 8, tick, 0.).is_none());
    }
    assert!(matches!(
        meter.push(SNARE, 8, 480, 0.),
        Some(Trace::Level {
            block: 0,
            rms: 0.,
            ..
        })
    ));
    assert!(meter.push(SNARE, 8, u32::MAX, 0.).is_none());
}

fn comparison_kit(id: usize, r: f32, n: &str) -> Kit {
    let mut kit = Kit {
        bleed: 0.,
        coupling: 0.,
        ..Default::default()
    };
    if id == TIMP {
        kit.pieces[id].mallet = match n {
            "hard" => 1,
            "leather" => 2,
            "wood" => 3,
            _ => 0,
        };
        kit.pieces[id].transpose(id, 142.);
    }
    if n.starts_with("gel") {
        kit.pieces[id].gels[0] = Gel {
            xy: [if n == "gelrim" { 0.83 } else { 0. }, 0.],
            grams: 3.,
        };
    }
    if n.starts_with("brush") {
        kit.pieces[id].stick = BRUSH;
    }
    if n == "snareoff" {
        kit.pieces[SNARE].wires = 0;
    }
    if n == "pinstripe" {
        kit.pieces[id].heads[0] = 2;
        kit.pieces[id].transpose(id, 287.);
    }
    if n == "released" {
        kit.pieces[KICK].buried = false;
    }
    if id == HAT {
        kit.pieces[id].open = r;
    }
    kit
}

fn comparison_plates(id: usize, kit: &Kit) -> Plates {
    use super::super::surface::construction::Request;
    let mut plates = Plates::default();
    if metal(id) {
        let piece = kit.pieces[id];
        let design = metalwork::Design::preview(id, piece);
        let solution = Request::new(id, piece, design).solve(&|| false).unwrap();
        plates.set(id, Some(Arc::new(solution)));
    }
    plates
}

#[test]
#[ignore = "write comparison WAVs to a new DRUM_RENDER_DIR"]
fn render_drum_comparisons() {
    let dir = std::path::PathBuf::from(std::env::var_os("DRUM_RENDER_DIR").unwrap());
    std::fs::create_dir(&dir).unwrap();
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE as u32,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    const SPOT: usize = 1;
    const OVERHEADS: usize = 3;
    for (id, r, n, solo) in [
        (KICK, 0.1, "kick", SPOT),
        (KICK, 0.1, "released", SPOT),
        (SNARE, 0.3, "snare", SPOT),
        (SNARE, 0.3, "snareoff", SPOT),
        (SNARE, 0.3, "buzzshort", SPOT),
        (SNARE, 0.3, "buzzmedium", SPOT),
        (SNARE, 0.3, "buzzlong", SPOT),
        (SNARE, 0.7, "snareouter", SPOT),
        (SNARE, 0.3, "brush", SPOT),
        (4, 0.27, "brushfloor", SPOT),
        (RIDE, 0.6, "brushride", SPOT),
        (2, 0.27, "tom1", SPOT),
        (2, 0.27, "gelrim", SPOT),
        (2, 0.27, "gelcenter", SPOT),
        (3, 0.27, "tom2", SPOT),
        (4, 0.27, "tom3", SPOT),
        (HAT, 0., "closed", SPOT),
        (HAT, 0., "hatroll", SPOT),
        (HAT, 0.15, "slightlyopen", SPOT),
        (HAT, 0.5, "semi", SPOT),
        (HAT, 0.75, "threequarter", SPOT),
        (HAT, 1., "open", SPOT),
        (HAT, 0., "oh_closed", OVERHEADS),
        (HAT, 1., "oh_open", OVERHEADS),
        (CRASH, 0.82, "crash", OVERHEADS),
        (CRASH, 0.82, "crashroll", OVERHEADS),
        (RIDE, 0.6, "rideroll", SPOT),
        (CRASH, 0.82, "crashgrab", OVERHEADS),
        (RIDE, 0.6, "ridegrab", SPOT),
        (CHINA, 0.75, "chinagrab", OVERHEADS),
        (SPLASH, 0.8, "splashgrab", OVERHEADS),
        (RIDE, 0.6, "ride", SPOT),
        (RIDE, 0.12, "bell", SPOT),
        // Match overhead libraries without losing the close pair used
        // for spot-mic calibration. Same stick, radius and velocity.
        (RIDE, 0.6, "oh_ride", OVERHEADS),
        (RIDE, 0.12, "oh_bell", OVERHEADS),
        (RIDE, 0.12, "bellroll", SPOT),
        (SNARE, 0.48, "rimshot", SPOT),
        (SNARE, 0.98, "side", SPOT),
        (HAT, 0., "foot", SPOT),
        (SPLASH, 0.8, "splash", OVERHEADS),
        (CHINA, 0.75, "china", OVERHEADS),
        (TIMP, 0.66, "timpani", SPOT),
        (TIMP, 0.66, "hard", SPOT),
        (TIMP, 0.66, "leather", SPOT),
        (TIMP, 0.66, "wood", SPOT),
        (TAIKO, 0.35, "taiko", SPOT),
        (ROTO, 0.5, "roto", SPOT),
        (ROTO, 0.5, "pinstripe", SPOT),
    ] {
        let kit = comparison_kit(id, r, n);
        let plates = if std::env::var_os("DRUM_RENDER_SOLVED").is_some() {
            comparison_plates(id, &kit)
        } else {
            Plates::default()
        };
        let kit = plates.voiced(kit);
        let radius = if id == HAT { 0.64 } else { r };
        let play = Play {
            solo,
            ..Default::default()
        };
        let state = Setup { kit, play };
        let mut cache = scene::Cache::default();
        for (j, velocity) in [0.4, 0.73, 1.].into_iter().enumerate() {
            let mut e = Engine::prepared(state, Default::default(), cache.start(&state, &plates));
            match n {
                "rimshot" | "side" => e.voices[id].rim(kit.pieces[id], n == "side", velocity, 0.),
                "foot" => e.voices[id].foot(velocity),
                "buzzshort" | "buzzmedium" | "buzzlong" => {
                    let grip = match n {
                        "buzzshort" => Buzz::Short,
                        "buzzlong" => Buzz::Long,
                        _ => Buzz::Medium,
                    };
                    e.articulate(Action::Press(grip, r, velocity), 0., false);
                }
                _ => e.strike(id, radius, velocity),
            }
            let mut writer =
                hound::WavWriter::create(dir.join(format!("{n}-{j}.wav")), spec).unwrap();
            // Four spaced intervals followed by eight at double time.
            let step = spec.sample_rate * 315 / 1000;
            let mut strikes = [2, 4, 6, 8, 9, 10, 11, 12, 13, 14, 15, 16]
                .into_iter()
                .filter(|_| n.ends_with("roll"))
                .map(|index| index * step);
            let mut next = strikes.next();
            for tick in 0..spec.sample_rate * if metal(id) { 9 } else { 4 } {
                if next == Some(tick) {
                    e.strike(id, radius, velocity);
                    next = strikes.next();
                }
                if tick == spec.sample_rate * 290 / 1000 && n.ends_with("grab") {
                    e.voices[id].choke();
                }
                let [a, b] = e.frame();
                writer.write_sample((a + b) * 0.5).unwrap();
            }
            writer.finalize().unwrap();
        }
    }
}

#[test]
fn radial_position_balances_fundamental_and_overtones() {
    let mut p = Kit::default().pieces[2];
    let levels = [0., 0.85].map(|radial| {
        p.radial = radial;
        p.angle = 0.;
        p.azimuth = 0.;
        let root = super::super::surface::pickup(2, 0, p.into())[0];
        let overtone = super::super::surface::pickup(2, 1, p.into())[0];
        root / (overtone.abs() + 1e-6)
    });
    assert!(levels[0] > 1. && levels[1] < 1.);
}

#[test]
fn solved_ride_bell_projects_over_the_bow_at_equal_stick_speed() {
    let kit = comparison_kit(RIDE, 0.12, "bell");
    let plates = comparison_plates(RIDE, &kit);
    let state = Setup {
        kit: plates.voiced(kit),
        play: Play {
            solo: 1,
            ..Default::default()
        },
    };
    let mut cache = scene::Cache::default();
    for velocity in [0.4, 0.73, 1.] {
        let [bell, bow] = [0.12, 0.6].map(|radius| {
            let mut engine =
                Engine::prepared(state, Default::default(), cache.start(&state, &plates));
            engine.strike(RIDE, radius, velocity);
            (0..4800)
                .map(|_| {
                    let [l, r] = engine.frame();
                    (l + r).powi(2)
                })
                .sum::<f32>()
        });
        let db = 10. * (bell / bow).log10();
        assert!((0. ..7.).contains(&db), "{velocity}: {db} dB");
    }
}

#[test]
fn kick_contact_port_and_cymbal_holes_reduce_sustain() {
    let kit = Kit::default();
    let mut kick = kit.pieces[KICK];
    kick.port = 0.;
    kick.buried = false;
    let ringing = kick.decay(KICK);
    kick.port = 5.;
    let vented = kick.decay(KICK);
    assert!(ringing > vented);
    let [open, light, firm] = [0., 0.3, 1.].map(|pressure| {
        kick.buried = pressure > 0.;
        kick.beater.pressure = pressure;
        let mut v = Voice::new(KICK, kick);
        v.hit(kick, 0.1, 0.8, 0.);
        energy(&mut v, kick, 9600);
        energy(&mut v, kick, 14400)
    });
    assert!(open > light && light > firm, "{open} {light} {firm}");
    let mut crash = kit.pieces[CRASH];
    let solid = crash.decay(CRASH);
    crash.holes = 4;
    assert!(crash.decay(CRASH) < solid * 0.5);
}

#[test]
fn beater_weight_and_contact_diameter_change_impact_without_touching_pitch() {
    let mut p = Kit::default().pieces[KICK];
    let pitch = p.pitch(KICK);
    let mut impulse = |mass, patch| {
        p.beater.grams = mass;
        p.beater.patch_mm = patch;
        assert_eq!(p.pitch(KICK), pitch);
        let mut v = Voice::new(KICK, p);
        v.hit(p, 0.15, 0.84, 0.3);
        let mut impulse = 0.;
        for _ in 0..500 {
            v.frame(p, 0.);
            impulse += v.force / RATE;
        }
        impulse
    };
    let light = impulse(50., 24.);
    let heavy = impulse(135., 24.);
    assert!(heavy > light, "{light} {heavy}");
    assert!((impulse(90., 8.) - impulse(90., 48.)).abs() > 1e-4);
}

#[test]
fn changing_mic_gain_does_not_change_sympathetic_motion() {
    let kit = Kit::default();
    let mut a = engine(kit);
    let mut b = engine(kit);
    b.state.kit.pieces[SNARE].level = 0.;
    b.state.kit.pieces[SNARE].bottom = 0.;
    b.route(&mut scene::Cache::new(&b.state).initial(&b.state));
    for e in [&mut a, &mut b] {
        e.strike(SNARE, 0.38, 0.9);
    }
    let mut diff = 0.;
    for _ in 0..4800 {
        diff += (a.frame()[0] - b.frame()[0]).abs();
        assert_eq!(
            a.mics.each_ref().map(|m| m.history.pressure(1)),
            b.mics.each_ref().map(|m| m.history.pressure(1))
        );
    }
    assert!(diff > 1.);
}

#[test]
fn rim_contact_builds_after_pedal_closure_then_fades() {
    let mut p = Kit::default().pieces[HAT];
    p.open = 0.;
    let mut voice = Voice::new(HAT, p);
    voice.foot(0.73);
    let mut windows = [0.; 13];
    for e in &mut windows {
        *e = (0..480).map(|_| voice.frame(p, 0.)[1].powi(2)).sum::<f32>();
    }
    let peak = windows.iter().copied().fold(0., f32::max);
    assert!(windows[1] > 1.3 * windows[0]);
    assert!(windows[12] < 0.008 * peak);
}

#[test]
fn opening_from_rest_has_less_energy_than_an_immediate_rebound() {
    let mut p = Kit::default().pieces[HAT];
    p.open = 0.;
    let resting = Voice::new(HAT, p);
    let mut rebound = resting.clone();
    rebound.pedal(1., 0., 1.);
    let mut held = rebound.clone();
    energy(&mut rebound, p, 800);
    energy(&mut held, p, 19200);
    p.open = 1.;
    let [lift, splash, delayed] = [resting, rebound, held].each_mut().map(|voice| {
        voice.pedal(0., 1., 1.);
        voice.configure(p);
        energy(voice, p, 4800)
    });
    assert!(lift > 0. && splash > lift * 2.);
    assert!(delayed < splash * 0.01, "{delayed} vs {splash}");
}

#[test]
fn sympathetic_wire_rattle_stays_well_below_direct_hits() {
    // Subtract matched renders so the beater, the ringing heads and the
    // microphone paths cancel. Include a kick after the snare has decayed.
    let mut kit = Kit::default();
    let mut on = engine(kit);
    kit.pieces[SNARE].wires = 0;
    let mut off = engine(kit);
    for id in [KICK, SNARE, KICK, 2, 3, 4] {
        for e in [&mut on, &mut off] {
            e.strike(id, if id == KICK { 0.12 } else { 0.3 }, 0.76);
        }
        let mut signal = 0.;
        let mut difference = 0.;
        for _ in 0..RATE as usize {
            for (a, b) in on.frame().into_iter().zip(off.frame()) {
                signal += a * a;
                difference += (a - b).powi(2);
            }
        }
        let db = 10. * (difference / signal).log10();
        if id == SNARE {
            assert!(db > -30., "direct wires {db} dB");
        } else {
            assert!(db.is_finite() && db < -40., "{} wires {db} dB", NAMES[id]);
        }
    }
}

#[test]
fn circular_modes_have_fixed_rims_and_rotate_with_the_strike() {
    use super::super::surface::{PARTS, basis, dot};
    let p = Kit::default().pieces[2];
    let sample = |angle: f32| {
        let mut v = Voice::new(2, p);
        v.hit(p, 0.58, 0.76, angle);
        for _ in 0..82 {
            v.frame(p, 0.);
        }
        let field = v.field();
        let at = |radius, azimuth| {
            (0..PARTS)
                .map(|k| dot(field[k], basis(2, k, radius, azimuth)))
                .sum::<f32>()
        };
        assert_eq!(at(1., angle), 0.);
        [at(0.58, 0.), at(0.58, std::f32::consts::FRAC_PI_2)]
    };
    let a = sample(0.);
    let b = sample(std::f32::consts::FRAC_PI_2);
    assert!(
        (a[0] - b[1]).abs() < 1e-4 && (a[1] - b[0]).abs() < 1e-4,
        "{a:?} {b:?}"
    );
    assert!((a[0] - a[1]).abs() > 0.01);
}

#[test]
fn beater_material_changes_the_force_history() {
    let mut p = Kit::default().pieces[KICK];
    p.buried = false;
    let forces = [4, 2].map(|variant| {
        p.variant = variant;
        let mut v = Voice::new(KICK, p);
        v.hit(p, 0.14, 0.82, 0.);
        let mut peak = 0f32;
        let mut last = 0;
        for frame in 0..1440 {
            v.frame(p, 0.);
            peak = peak.max(v.force);
            if v.force > 0. {
                last = frame;
            }
        }
        assert_eq!(v.force, 0.);
        (peak, last)
    });
    let [(fleece, soft_end), (wood, hard_end)] = forces;
    assert!(fleece > 0. && wood > fleece, "{forces:?}");
    assert!(hard_end < soft_end && soft_end > 480, "{forces:?}");
}

#[test]
fn moving_a_mic_changes_the_signal_but_never_the_vibration() {
    let mut p = Kit::default().pieces[3];
    let mut a = Voice::new(3, p);
    let mut b = a.clone();
    a.hit(p, 0.52, 0.7, 0.3);
    b.hit(p, 0.52, 0.7, 0.3);
    p.azimuth = 165.;
    b.configure(p);
    let mut delta = 0.;
    for _ in 0..960 {
        let x = a.frame(p, 0.);
        let y = b.frame(p, 0.);
        assert_eq!(x, y);
        delta += (a.local[0] - b.local[0]).abs();
    }
    assert!(delta > 1.);
    assert_eq!(a.field(), b.field());
}

#[test]
fn open_head_uses_its_fundamental_and_rings_longer_at_lower_pitch() {
    let mut p = Kit::default().pieces[ROTO];
    p.transpose(ROTO, 221.);
    let low = p.decay(ROTO);
    let load = p.tension(ROTO, 0);
    assert!((load / p.tension(SNARE, 0) - 2.54).abs() < 0.01);
    p.transpose(ROTO, 442.);
    assert!((p.tension(ROTO, 0) - 4. * load).abs() < 0.001);
    assert!((p.decay(ROTO) * 2. - low).abs() < 0.001);
}

#[test]
fn a_hard_kettle_stroke_brightens_then_loses_energy_faster() {
    let mut p = Kit::default().pieces[TIMP];
    p.transpose(TIMP, 142.);
    let [soft, loud] = [0.4, 1.].map(|speed| {
        let mut voice = Voice::new(TIMP, p);
        voice.hit(p, 0.66, speed, 0.);
        let mut previous = 0.;
        let mut attack = 0.;
        let mut change = 0.;
        for _ in 0..4800 {
            let x = voice.frame(p, 0.)[0];
            attack += x * x;
            change += (x - previous).powi(2);
            previous = x;
        }
        energy(&mut voice, p, 19200);
        (change / attack, energy(&mut voice, p, 4800) / attack)
    });
    assert!(loud.0 > soft.0 && loud.1 < soft.1, "{soft:?} {loud:?}");
}

#[test]
fn cross_stick_drives_the_head_without_a_tip_collision_and_rings_near_one_khz() {
    let p = Kit::default().pieces[SNARE];
    let mut voice = Voice::new(SNARE, p);
    voice.rim(p, true, 0.73, 0.);
    let mut motion = 0.;
    let mut bins = [[0.; 2]; 3];
    for tick in 0..5760 {
        let [head, detail] = voice.frame(p, 0.);
        assert_eq!(voice.force, 0.);
        motion += head * head;
        if tick >= 1440 {
            for (bin, hz) in bins.iter_mut().zip([1085., 1210., 1660.]) {
                let (s, c) = (std::f32::consts::TAU * hz * tick as f32 / RATE).sin_cos();
                bin[0] += detail * c;
                bin[1] += detail * s;
            }
        }
    }
    let [body, sibling, high] = bins.map(|[a, b]| a.hypot(b));
    assert!(motion > 0.1, "{motion}");
    assert!(body > high && sibling > high, "{bins:?}");
}

#[test]
fn cross_stick_ring_does_not_repeat_as_a_single_metallic_note() {
    let mut e = engine(Kit::preset(0));
    e.articulate(
        Action::Rim {
            side: true,
            velocity: 0.67,
        },
        0.,
        false,
    );
    let samples: Vec<_> = (0..80 * 48)
        .map(|_| {
            e.frame();
            e.mics[SNARE].pair[0]
        })
        .skip(18 * 48)
        .collect();
    // Compare the ringing close signal with delayed copies over the
    // 0.42–6 ms range. A pure sinusoid would approach unity.
    for lag in 20..290 {
        let (mut aa, mut ab, mut bb) = (0., 0., 0.);
        for (&a, &b) in samples.iter().zip(&samples[lag..]) {
            aa += a * a;
            ab += a * b;
            bb += b * b;
        }
        assert!(ab.abs() < 0.57 * (aa * bb).sqrt(), "lag {lag}");
    }
}

#[test]
fn hard_kick_strokes_fade_faster_relative_to_the_attack_with_either_foot_technique() {
    for buried in [false, true] {
        let p = Piece {
            buried,
            ..Kit::default().pieces[KICK]
        };
        let [soft, medium, hard] = [0.4, 0.73, 1.].map(|v| {
            let mut voice = Voice::new(KICK, p);
            voice.hit(p, 0.10, v, 0.);
            let initial = energy(&mut voice, p, 2400);
            energy(&mut voice, p, 9600);
            energy(&mut voice, p, 2400) / initial
        });
        assert!(
            soft > medium && medium > hard * 1.5,
            "{buried} {soft} {medium} {hard}"
        );
    }
}

#[test]
fn felt_beater_has_a_softer_click_relative_to_the_note_at_low_velocity() {
    let [soft, hard, plastic] = [(0.4, 0), (1., 0), (1., 1)].map(|(speed, variant)| {
        let p = Piece {
            variant,
            ..Kit::default().pieces[KICK]
        };
        let mut voice = Voice::new(KICK, p);
        voice.hit(p, 0.1, speed, 0.);
        let mut note = 0.;
        let mut click = 0.;
        for _ in 0..1440 {
            let [head, attack] = voice.frame(p, 0.);
            note += head * head;
            click += attack * attack;
        }
        click / note
    });
    assert!(hard > 10. * soft, "{hard} {soft}");
    assert!(plastic > hard * 1.5, "{plastic} {hard}");
}

#[test]
fn small_cup_strokes_peak_earlier_than_the_edge_wash() {
    for (id, rim) in [(SPLASH, 0.84), (CHINA, 0.84), (RIDE, 0.94)] {
        let [cup, edge] = [0.12, rim].map(|radius| {
            let kit = comparison_kit(id, radius, "edge");
            let mut kit = Engine::new(
                Setup {
                    kit,
                    play: Play {
                        solo: 3,
                        ..Default::default()
                    },
                },
                Default::default(),
            );
            kit.strike(id, radius, 0.73);
            let mut peak = (0, 0.);
            for block in 0..20 {
                let energy = (0..480)
                    .map(|_| {
                        let [a, b] = kit.frame();
                        (a + b).powi(2)
                    })
                    .sum::<f32>();
                if energy > peak.1 {
                    peak = (block, energy);
                }
            }
            peak.0
        });
        assert!(cup <= 1 && edge >= 2, "{id} cup {cup}, edge {edge}");
    }
}

#[test]
fn plate_wash_rises_after_the_attack_and_chokes_while_rising() {
    for id in [CHINA, SPLASH, CRASH] {
        let p = Kit::default().pieces[id];
        let mut v = Voice::new(id, p);
        v.hit(p, 0.9, 0.8, 0.);
        let detail = |v: &mut Voice| (0..480).map(|_| v.frame(p, 0.)[1].powi(2)).sum::<f32>();
        let attack = detail(&mut v);
        let mut stopped = v.clone();
        stopped.choke();
        for _ in 0..4 {
            detail(&mut v);
            detail(&mut stopped);
        }
        let wash = detail(&mut v);
        // A hand grab is audible during the bloom. It should not act
        // like Stop all or silence the wash in the first few frames.
        let fraction = detail(&mut stopped) / wash;
        assert!(
            wash > attack && (0.001..0.65).contains(&fraction),
            "{id} {fraction}"
        );
    }
}

#[test]
fn held_grip_damps_a_new_strike_and_release_preserves_the_tail() {
    let p = Kit::default().pieces[CRASH];
    let ring = |pressure| {
        let mut v = Voice::new(CRASH, p);
        v.grip.set(pressure);
        v.hit(p, 0.9, 0.8, 0.);
        energy(&mut v, p, 9600);
        energy(&mut v, p, 960)
    };
    let [open, light, grabbed] = [0, 60, 127].map(ring);
    assert!(open > light && light > grabbed);
    let attenuation = 10. * (open / grabbed).log10();
    assert!((12.0..23.0).contains(&attenuation), "{attenuation}");

    let mut v = Voice::new(CRASH, p);
    v.hit(p, 0.9, 0.8, 0.);
    energy(&mut v, p, 9600);
    v.grip.set(127);
    energy(&mut v, p, 4800);
    let mut held = v.clone();
    v.grip.set(0);
    assert_eq!(held.field(), v.field());
    energy(&mut v, p, 9600);
    energy(&mut held, p, 9600);
    assert!(energy(&mut v, p, 960) > 4. * energy(&mut held, p, 960));
}

#[test]
fn a_partial_pedal_press_far_from_contact_does_not_trigger_a_chick() {
    let p = Kit::default().pieces[HAT];
    let [air, contact] = [1., 0.2].map(|gap| {
        let mut v = Voice::new(HAT, p);
        v.pedal(gap, gap - 0.2, 0.9);
        energy(&mut v, p, 2048)
    });
    assert!(air < contact * 0.01);
}

#[test]
fn all_cymbal_designs_ring_across_the_playable_dynamic_range() {
    for id in HAT..=CHINA {
        let mut kit = Kit::default();
        for design in super::super::profiles::designs(id) {
            design.apply(&mut kit.pieces[id]);
            assert!(kit.valid(), "{}", design.label);
            let p = kit.pieces[id];
            let mut response = Vec::new();
            for radius in [0.12, 0.58, 0.92] {
                let [soft, hard] = [0.22, 0.95].map(|velocity| {
                    let mut voice = Voice::new(id, p);
                    voice.hit(p, radius, velocity, 0.3);
                    energy(&mut voice, p, 4800)
                });
                assert!(
                    soft > 0. && hard > soft && hard.is_finite(),
                    "{} {radius} {soft} {hard}",
                    design.label
                );
                response.push(hard);
            }
            assert!((response[0] - response[2]).abs() > 0.01);
        }
    }
}

#[test]
fn close_mic_spill_is_a_delayed_receiver_path_independent_of_source_fader() {
    let mut kit = Kit {
        coupling: 0.,
        bleed: 1.,
        ..Default::default()
    };
    let capture = |kit| {
        let mut e = Engine::new(
            Setup {
                kit,
                play: Play {
                    solos: 1 << SNARE,
                    ..Default::default()
                },
            },
            Default::default(),
        );
        e.strike(HAT, 0.79, 0.91);
        (0..1920).map(|_| e.frame()[0]).collect::<Vec<_>>()
    };
    let original = capture(kit);
    assert!(original[..20].iter().all(|&x| x == 0.));
    assert!(original.iter().any(|x| x.abs() > 0.0001));
    kit.channels[HAT].mute = true;
    assert_eq!(capture(kit), original);
    kit.channels[SNARE].spill[HAT] = 0.;
    assert!(capture(kit).iter().all(|&x| x == 0.));
    kit.channels[SNARE].spill[HAT] = 1.;
    kit.channels[SNARE].mute = true;
    assert!(capture(kit).iter().all(|&x| x == 0.));
}

#[test]
fn floor_spill_follows_the_receiving_mic_even_when_the_room_pair_is_muted() {
    let mut kit = Kit {
        room: 0.,
        ..Kit::default()
    };
    let v = Voice::new(HAT, kit.pieces[HAT]);
    let impulse = |kit: &Kit| {
        let mut m = Mics::new();
        m.set(HAT, kit, 1);
        (0..720)
            .map(|n| {
                let mut buses = Levels::default();
                m.capture(HAT, [0., f32::from(n == 0)], &v, &mut buses);
                buses[SNARE][0]
            })
            .collect::<Vec<_>>()
    };
    kit.space.treatment.walls[Wall::Floor as usize] = acoustics::Material::Tile;
    let hard = impulse(&kit);
    // Retain sample indices, including zeros. Subtract the common
    // direct path before comparing the reflected impulses.
    kit.space.treatment.walls[Wall::Floor as usize] = acoustics::Material::Padded;
    let soft = impulse(&kit);
    kit.space.treatment.quality = acoustics::Quality::Direct;
    let direct = impulse(&kit);
    let index = hard.iter().zip(&direct).position(|(a, b)| a != b).unwrap();
    let first = direct.iter().position(|&v| v != 0.).unwrap();
    assert!(index > first + 100);
    assert_eq!(hard[..index], soft[..index]);
    assert!((soft[index] - direct[index]).abs() < (hard[index] - direct[index]).abs());
    // The signed plate bands can cancel on an individual tap after
    // the head filters the bounce. Compare the entire reflected energy.
    let energy = |response: &[f32]| {
        response
            .iter()
            .zip(&direct)
            .map(|(y, x)| (y - x).powi(2))
            .sum::<f32>()
    };
    assert!(energy(&soft) > 0. && energy(&soft) < energy(&hard));
    kit.bleed = 0.;
    assert!(impulse(&kit).iter().all(|&v| v == 0.));
}

#[test]
fn close_mute_does_not_remove_the_drum_from_overheads() {
    let mut kit = Kit {
        coupling: 0.,
        bleed: 0.,
        ..Default::default()
    };
    kit.channels[KICK].mute = true;
    kit.channels[ROOM].mute = true;
    let mut e = engine(kit);
    e.strike(KICK, 0.15, 0.8);
    for _ in 0..4800 {
        e.frame();
    }
    assert_eq!(e.console.peaks[KICK], [0.; 2]);
    assert!(e.console.peaks[OVERHEAD][0] > 0.);
    assert_eq!(e.console.peaks[MASTER], e.console.peaks[OVERHEAD]);
}

#[test]
fn old_kit_documents_load_with_flat_channel_strips() {
    let mut document = serde_json::to_value(Kit::default()).unwrap();
    document.as_object_mut().unwrap().remove("channels");
    document.as_object_mut().unwrap().remove("pads");
    for p in document["pieces"].as_array_mut().unwrap() {
        for field in ["plate", "stick", "tip", "azimuth", "under"] {
            p.as_object_mut().unwrap().remove(field);
        }
    }
    let kit: Kit = serde_json::from_value(document).unwrap();
    assert!(kit.valid());
    assert_eq!(kit.channels[SNARE].trim, 0.);
    assert_eq!(kit.pieces[SNARE].under.distance, 6.);
}

#[test]
fn restoring_studio_balance_preserves_other_mix_decisions() {
    let mut kit = Kit::default();
    let channels = &mut kit.channels;
    channels[SNARE].pan = 0.4;
    channels[KICK].spill[SNARE] = 0.;
    channels[MASTER].trim = -10.;
    channels[TAIKO].low_cut = 40.;
    channels[ROOM].mute = true;
    let saved = kit.channels;
    kit.channels[SNARE].trim = 0.;
    kit.channels[OVERHEAD].low_cut = 0.;
    kit.studio_balance();
    assert!(kit.channels == saved);
}

#[test]
fn master_width_folds_after_balance_and_restores_the_previous_image() {
    let mut kit = Kit::default();
    kit.channels[MASTER].pan = -1.;
    kit.channels[ROOM].low_cut = 0.;
    let mut desk = Console::default();
    let mut input = Levels::default();
    input[ROOM] = [0.8, 0.4];
    desk.set(&kit, 0);
    desk.settle(&Play::default());
    let sample = |desk: &mut Console| desk.mix(input, 0., &Play::default());
    let wide = sample(&mut desk);
    assert!(wide[0] > 0.);
    assert_eq!(wide[1], 0.);
    kit.stereo_width = 50.;
    desk.set(&kit, 0);
    let first = sample(&mut desk);
    assert!(first[1] > 0. && first[1] < 0.01 * wide[0]);
    for _ in 0..128 {
        sample(&mut desk);
    }
    let half = sample(&mut desk);
    assert!((half[0] - 3. * half[1]).abs() < 1e-6);
    kit.mono = true;
    desk.set(&kit, 0);
    for _ in 0..128 {
        sample(&mut desk);
    }
    let mono = sample(&mut desk);
    assert_eq!(mono[0], mono[1]);
    assert!((2. * mono[0] - wide[0]).abs() < 1e-6);
    kit.mono = false;
    desk.set(&kit, 0);
    for _ in 0..128 {
        sample(&mut desk);
    }
    assert_eq!(sample(&mut desk), half);
}

#[test]
fn output_protection_and_metering_are_shared_by_linear_mix_and_raw_monitor() {
    let mut desk = Console::default();
    let kit = Kit {
        channels: channels(),
        ..Kit::default()
    };
    desk.set(&kit, 0);
    for bypass_mics in [false, true] {
        for protect_output in [true, false] {
            let play = Play {
                bypass_mics,
                protect_output,
                ..Play::default()
            };
            desk.settle(&play);
            for amplitude in [0.5, 0.85, 1.25, -3.] {
                let mut buses = Levels::default();
                buses[OVERHEAD] = [amplitude / console::INPUT_GAIN; 2];
                desk.pre_peak = 0.;
                desk.peaks[MASTER] = [0.; 2];
                let out = desk.mix(buses, amplitude / console::SOURCE_GAIN, &play);
                assert!((desk.pre_peak - amplitude.abs()).abs() < 1e-6);
                assert_eq!(desk.peaks[MASTER], out.map(f32::abs));
                assert_eq!(out[0], out[1]);
                if !protect_output || amplitude.abs() <= 0.85 {
                    assert!((out[0] - amplitude).abs() < 1e-6);
                } else {
                    assert!(out[0].abs() < 1. && out[0].abs() > 0.85);
                    assert_eq!(out[0].signum(), amplitude.signum());
                }
            }
        }
    }
}

#[test]
fn switching_protection_ramps_then_preserves_float_headroom_through_the_stop_fade() {
    let mut play = Play {
        bypass_mics: true,
        ..Play::default()
    };
    let mut desk = Console::default();
    desk.set(&Kit::default(), 0);
    desk.settle(&play);
    let input = 2. / console::SOURCE_GAIN;
    let mut previous = desk.mix(Levels::default(), input, &play)[0];
    assert!(previous < 1.);
    play.protect_output = false;
    for _ in 0..256 {
        let next = desk.mix(Levels::default(), input, &play)[0];
        assert!((0.0..0.005).contains(&(next - previous)));
        previous = next;
    }
    assert_eq!(previous, 2.);
    desk.peaks[MASTER] = [0.; 2];
    desk.transport_gain = 0.25;
    assert_eq!(desk.mix(Levels::default(), input, &play), [0.5; 2]);
    assert_eq!(desk.peaks[MASTER], [0.5; 2]);
    assert_eq!(desk.pre_peak, 2.);
}

#[test]
fn legacy_kits_keep_the_original_stereo_image() {
    let mut saved = serde_json::to_value(Kit::default()).unwrap();
    saved.as_object_mut().unwrap().remove("stereo_width");
    let mut kit: Kit = serde_json::from_value(saved).unwrap();
    assert_eq!(kit.stereo_width, 100.);
    assert!(kit.valid());
    kit.stereo_width = 101.;
    assert!(!kit.valid());
}

#[test]
fn polarity_and_mono_apply_after_close_channel_pan() {
    let mut kit = Kit::default();
    kit.channels[KICK].pan = -1.;
    let mut input = Levels::default();
    input[KICK] = [1.; 2];
    let sample = |kit: &Kit| {
        let mut desk = Console::default();
        desk.set(kit, 0);
        desk.settle(&Play::default());
        desk.mix(input, 0., &Play::default())
    };
    let left = sample(&kit);
    assert!(left[0] > 0.);
    assert_eq!(left[1], 0.);
    kit.channels[KICK].invert = true;
    assert_eq!(sample(&kit), [-left[0], 0.]);
    kit.mono = true;
    let mono = sample(&kit);
    assert_eq!(mono[0], mono[1]);
    assert!(mono[0] < 0.);
}

#[test]
fn direct_capture_tracks_capsule_position_but_ignores_solo_and_mix_processing() {
    let capture = |kit: Kit, solo| {
        let mut s = Engine::new(
            Setup {
                kit,
                play: Play {
                    solo,
                    ..Default::default()
                },
            },
            Default::default(),
        );
        s.strike(SNARE, 0.47, 0.8);
        (0..HIT_SAMPLES)
            .map(|_| {
                s.frame();
                s.mics[SNARE].direct
            })
            .collect::<Vec<_>>()
    };
    let mut kit = Kit::default();
    let original = capture(kit, 0);
    kit.channels[SNARE].mute = true;
    kit.channels[SNARE].bass = 8.;
    assert_eq!(original, capture(kit, 3));
    kit.pieces[SNARE].close += 30.;
    assert_ne!(original, capture(kit, 3));
}

#[test]
fn under_mic_hears_local_wire_texture_without_moving_the_head() {
    let mut p = Kit::default().pieces[SNARE];
    p.under.radial = 0.8;
    p.under.distance = 3.;
    let mut pair = [90., 0.].map(|azimuth| {
        let mut piece = p;
        piece.under.azimuth = Some(azimuth);
        let mut v = Voice::new(SNARE, piece);
        v.hit(piece, 0.3, 0.73, 0.);
        (piece, v)
    });
    let mut mics = pair.each_ref().map(|(piece, _)| {
        let mut kit = Kit::default();
        kit.pieces[SNARE] = *piece;
        let mut mic = Mics::new();
        mic.set(SNARE, &kit, 0);
        mic
    });
    let mut power = [0.; 2];
    let mut top = 0.;
    let mut cross = 0.;
    for tick in 0..4800 {
        let [a, b] = pair.each_mut().map(|(piece, v)| v.frame(*piece, 0.));
        assert_eq!(a, b);
        let mut buses = [Levels::default(); 2];
        for i in 0..2 {
            mics[i].capture(SNARE, a, &pair[i].1, &mut buses[i]);
        }
        assert_eq!(buses[0][OVERHEAD], buses[1][OVERHEAD]);
        assert_eq!(buses[0][ROOM], buses[1][ROOM]);
        if tick >= 480 {
            let [near, far] = mics.each_ref().map(|m| m.pair[1]);
            power[0] += near * near;
            power[1] += far * far;
            top += a[1].powi(2);
            cross += a[1] * near;
        }
    }
    assert_eq!(pair[0].1.field(), pair[1].1.field());
    assert!(power[0] > 3. * power[1], "{power:?}");
    assert!(cross.abs() < 0.3 * (top * power[0]).sqrt());
}

#[test]
fn neighbouring_heads_wait_for_the_acoustic_wavefront() {
    let mut e = engine(Kit::default());
    let path = link(&e, SNARE, KICK);
    let delay = path.delay;
    let reverse = link(&e, KICK, SNARE);
    assert_eq!((reverse.delay, reverse.gain), (path.delay, path.gain));
    let g = Geometry::new(&e.state.kit);
    let expected = (g.instruments[SNARE].center - g.instruments[KICK].center).norm();
    assert_eq!(delay, travel(expected) as usize);
    assert!(delay > 98); // Different stand heights add to the 2D path.
    e.strike(KICK, 0.14, 0.8);
    for _ in 0..delay {
        e.frame();
        assert_eq!(e.mics[SNARE].history.pressure(1), 0.);
    }
    assert!((0..100).any(|_| {
        e.frame();
        e.mics[SNARE].history.pressure(1).abs() > 1e-7
    }));
}

#[test]
fn tight_wires_remain_stable_on_small_and_large_shells() {
    for size in [6., 14., 30.] {
        for variant in 0..WIRES.len() {
            let p = Piece {
                size,
                variant,
                wire_tension: 1.,
                wires: 42,
                edge: [520., 580.],
                heads: [4, 4],
                ..Kit::default().pieces[SNARE]
            };
            let mut v = Voice::new(SNARE, p);
            for r in [0.2, 0.77, 0.91] {
                v.hit(p, r, 1., 0.9);
                let e = energy(&mut v, p, 2400);
                assert!(e.is_finite() && e < 1e6, "{size} {variant} {e}");
            }
            assert!(energy(&mut v, p, 24000) < 1e6);
        }
    }
}

#[test]
fn snare_strainer_loads_the_head_and_releases_when_switched_off() {
    let p = Kit::default().pieces[SNARE];
    let mut live = Voice::new(SNARE, p);
    let mut dry = live.clone();
    let off = Piece { wires: 0, ..p };
    dry.configure(off);
    live.hit(p, 0.28, 0.76, 0.);
    dry.hit(off, 0.28, 0.76, 0.);
    let level = |voice: &mut Voice, p| {
        (0..4800)
            .map(|_| voice.frame(p, 0.)[0].powi(2))
            .sum::<f32>()
    };
    assert!(level(&mut live, p) < level(&mut dry, off));
    live.configure(off);
    energy(&mut live, off, 480);
    live.configure(p);
    assert!(energy(&mut live, p, 4800).is_finite());
}

#[test]
fn releasing_the_strainer_keeps_the_selected_wires_and_head_motion() {
    let mut kit = Kit::default();
    let p = &mut kit.pieces[SNARE];
    p.wires = 30;
    p.wire_gap = 14.;
    p.wire_tension = 0.68;
    let mut v = Voice::new(SNARE, *p);
    v.hit(*p, 0.32, 0.85, 0.);
    energy(&mut v, *p, 480);
    let moving = v.field();
    assert!(
        v.wire_positions()
            .unwrap()
            .iter()
            .flatten()
            .any(|&x| x.abs() > 1e-7)
    );
    p.released = true;
    v.configure(*p);
    assert!(
        v.wire_positions()
            .unwrap()
            .iter()
            .flatten()
            .all(|&x| x == 0.)
    );
    assert_eq!(moving, v.field());
    let saved = serde_json::to_string(&kit).unwrap();
    let mut kit: Kit = serde_json::from_str(&saved).unwrap();
    let p = &mut kit.pieces[SNARE];
    assert!(!p.wires_engaged());
    p.released = false;
    assert!(p.wires_engaged());
    assert_eq!((p.wires, p.wire_tension, p.wire_gap), (30, 0.68, 14.));
}

#[test]
fn duplicate_pad_assignment_swaps_and_persists_across_a_kit_round_trip() {
    let mut kit = Kit::default();
    kit.pads.assign(0, 38);
    assert!(kit.valid());
    assert_eq!(kit.pads.notes[2], 36);
    let saved = serde_json::to_string(&kit).unwrap();
    assert_eq!(
        serde_json::from_str::<Kit>(&saved).unwrap().pads.notes[0],
        38
    );
    kit.pads.notes[0] = 36;
    assert!(!kit.valid());
}

#[test]
fn only_a_substantial_cc4_closure_replaces_a_foot_note() {
    for (from, delay, duplicate) in [(1., 1, true), (0.6, 192, true), (0.05, 192, false)] {
        let mut kit = Kit::default();
        kit.pieces[HAT].open = from;
        let mut e = engine(kit);
        let mut setup = e.state;
        setup.kit.pieces[HAT].open = 0.;
        e.change(Message {
            setup,
            action: Some(Action::Pedal { from }),
        });
        for _ in 0..delay {
            assert!(e.frame()[0].is_finite());
        }
        let baseline = e.voices[HAT].field();
        let serial = e.voices[HAT].serial;
        e.change(Message {
            setup,
            action: Some(Action::Foot(0.83)),
        });
        if duplicate {
            assert_eq!(e.voices[HAT].field(), baseline);
            assert_eq!(e.voices[HAT].serial, 1);
        } else {
            assert_eq!(e.voices[HAT].serial, serial + 1);
        }
    }
}

#[test]
fn foot_note_produces_a_chick_without_a_stick_or_controller() {
    let mut setup = Setup::default();
    setup.kit.pieces[HAT].open = 0.;
    let mut standalone = engine(setup.kit);
    standalone.change(Message {
        setup,
        action: Some(Action::Foot(0.75)),
    });
    assert_eq!(standalone.voices[HAT].serial, 1);
    assert!((0..4800).any(|_| standalone.frame()[0].abs() > 0.0001));
}

#[test]
fn grip_changes_rebound_spacing_without_retriggering_the_snare() {
    for (kind, gap, last) in [
        (Buzz::Short, 26., 65.),
        (Buzz::Medium, 42., 170.),
        (Buzz::Long, 55., 285.),
    ] {
        let mut e = engine(Kit::default());
        let play = Play {
            stroke: Stroke::Buzz(kind),
            ..Play::default()
        };
        e.articulate(play.repeat(), 0., false);
        let mut peaks = Vec::new();
        for tick in 0..(RATE * 0.36) as usize {
            let audio = e.frame();
            assert!(audio.into_iter().all(f32::is_finite));
            let force = e.voices[SNARE].force;
            let ms = 1000. * tick as f32 / RATE;
            if force > 3. && peaks.last().is_none_or(|t| ms - t > 10.) {
                peaks.push(ms);
            }
        }
        assert_eq!(e.voices[SNARE].serial, 1);
        assert!(peaks.len() >= 4, "{kind:?}: {peaks:?}");
        assert!((peaks[1] - gap).abs() < 6., "{kind:?}: {peaks:?}");
        assert!(
            (peaks.last().unwrap() - last).abs() < 35.,
            "{kind:?}: {peaks:?}"
        );
    }
}

#[test]
fn damping_cancels_a_press_before_the_next_rebound() {
    let p = Kit::default().pieces[SNARE];
    let mut voice = Voice::new(SNARE, p);
    voice.buzz(p, 0.3, 0.8, 0., Buzz::Long);
    energy(&mut voice, p, 650);
    voice.choke();
    for _ in 0..16000 {
        voice.frame(p, 0.);
        assert_eq!(voice.force, 0.);
    }
}

#[test]
fn side_stick_resting_on_the_head_has_no_tip_force() {
    let mut e = engine(Kit::default());
    let setup = e.state;
    for side in [true, false] {
        e.change(Message {
            setup,
            action: Some(Action::Rim {
                side,
                velocity: 0.75,
            }),
        });
        let mut peak = 0f32;
        let mut force = 0f32;
        for _ in 0..1200 {
            peak = peak.max(e.frame()[0].abs());
            force = force.max(e.voices[SNARE].force);
        }
        assert!(peak > 0.001);
        assert_eq!(force == 0., side);
    }
}

#[test]
fn room_only_output_tracks_the_spaced_pair_and_excludes_other_buses() {
    let kit = Kit {
        coupling: 0.,
        ..Default::default()
    };
    let render = |k: Kit| {
        let mut engine = Engine::new(
            Setup {
                kit: k,
                play: Play {
                    solo: 4,
                    ..Default::default()
                },
            },
            Default::default(),
        );
        engine.strike(HAT, 0.73, 0.75);
        (0..6000).map(|_| engine.frame()).collect::<Vec<_>>()
    };
    let room = render(kit);
    let [l, r] = [0, 1].map(|i| room.iter().position(|s| s[i].abs() > 1e-7).unwrap());
    assert!(l < r);
    let mut moved = kit;
    moved.height = 240.;
    moved.spread = 170.;
    moved.pieces[HAT].close = 31.;
    assert_eq!(room, render(moved));
    moved.channels[HAT].room = 0.;
    assert!(render(moved).iter().all(|v| *v == [0.; 2]));
}

#[test]
fn under_mic_receives_delayed_spill_and_reverses_its_polarity() {
    let mut kit = Kit {
        bleed: 1.,
        coupling: 0.,
        ..Default::default()
    };
    kit.pieces[SNARE].level = 0.;
    kit.pieces[SNARE].bottom = 0.8;
    kit.pieces[SNARE].under.polar = Polar::Omni;
    let record = |kit: Kit, solo| {
        let play = Play {
            solo,
            solos: 1 << SNARE,
            ..Play::default()
        };
        let mut e = Engine::new(Setup { kit, play }, Default::default());
        e.strike(HAT, 0.52, 0.85);
        (0..1920).map(|_| e.frame()[0]).collect::<Vec<_>>()
    };
    let under = record(kit, 2);
    assert!(under[..30].iter().all(|&x| x == 0.) && under.iter().any(|x| x.abs() > 1e-5));
    assert!(record(kit, 1).iter().all(|&x| x == 0.));
    kit.pieces[SNARE].invert = !kit.pieces[SNARE].invert;
    assert!(
        record(kit, 2)
            .iter()
            .zip(&under)
            .all(|(a, b)| (a + b).abs() < 1e-6)
    );
    kit.pieces[SNARE].under.azimuth = Some(140.);
    let other = record(kit, 2);
    assert!(other.iter().zip(&under).any(|(a, b)| (a + b).abs() > 1e-5));
}
#[test]
fn pressure_gradient_changes_proximity_and_rear_polarity() {
    let mut p = Kit::default().pieces[SNARE];
    p.proximity = true;
    p.angle = 0.;
    p.radial = 0.;
    let close = placement::Footprint::from(p).lift;
    assert!(close > 0.);
    p.close = 80.;
    assert!(placement::Footprint::from(p).lift < close);
    p.polar = Polar::Omni;
    assert_eq!(placement::Footprint::from(p).lift, 0.);
    assert_eq!(p.polar.response(-1.), 1.);
    assert_eq!(Polar::Cardioid.response(-1.), 0.);
    assert!(Polar::Hyper.response(-1.) < 0.);
    assert_eq!(Polar::Eight.response(-1.), -1.);
    assert_eq!(Polar::Eight.response(0.), 0.);
}

#[test]
fn inside_kick_mic_stays_between_heads_without_changing_the_external_distance() {
    let mut kit = Kit::default();
    let p = &mut kit.pieces[KICK];
    let old = p.close;
    p.inside = Some(0.5);
    let current = p.close_mic();
    p.position_mic(current, false);
    assert_eq!(p.inside, Some(0.5));
    let mut moved = current;
    moved.close *= 1.5;
    p.position_mic(moved, false);
    p.depth *= 0.5;
    assert!((p.close_mic().close / p.shell_cm() - 0.75).abs() < 1e-5);
    assert_eq!(p.close, old);
    assert!(p.underside().inside.is_none());
    assert!(kit.valid());
    assert!(serde_json::from_slice::<Kit>(&serde_json::to_vec(&kit).unwrap()).unwrap() == kit);
    kit.pieces[KICK].inside = Some(1.1);
    assert!(!kit.valid());
    kit.pieces[KICK].inside = None;
    kit.pieces[SNARE].inside = Some(0.5);
    assert!(!kit.valid());
}

#[test]
fn kick_mic_pair_has_separate_paths_and_shared_mechanical_motion() {
    let mut kit = Kit::default();
    let p = kit.pieces[KICK];
    let mut outside = Voice::new(KICK, p);
    let mut mics = Mics::new();
    kit.pieces[KICK].bottom = 0.45;
    mics.set(KICK, &kit, 0);
    let [old, far, ..] = mics.current.taps;
    kit.pieces[KICK].inside = Some(0.5);
    kit.pieces[KICK].invert = false;
    mics.set(KICK, &kit, 0);
    let [near, rear, ..] = mics.current.taps;
    assert!(old.delay < near.delay);
    let g = Geometry::new(&kit);
    for (n, t) in [near, rear].into_iter().enumerate() {
        let distance = (g.instruments[KICK].faces[n] - g.close[KICK][n].position).norm();
        assert!((t.delay as f32 + t.fraction - travel(distance)).abs() < 1e-4);
    }
    assert_eq!(far.delay, rear.delay);
    assert!(near.level[0] < 0. && rear.level[0] < 0.);
    let q = kit.pieces[KICK];
    let mut inside = Voice::new(KICK, q);
    inside.hit(q, 0.12, 0.8, 0.);
    outside.hit(p, 0.12, 0.8, 0.);
    let mut diff = 0.;
    for _ in 0..4800 {
        let a = inside.frame(q, 0.);
        assert_eq!(a, outside.frame(p, 0.));
        diff += (inside.under_detail - a[1]).powi(2);
    }
    assert!(diff > 0.01);
    assert_eq!(outside.field(), inside.field());
}

#[test]
fn legacy_mic_pair_separates_on_first_move_and_round_trips() {
    let mut kit = Kit::default();
    let p = &mut kit.pieces[SNARE];
    let mut bottom = p.underside();
    let mut top = *p;
    top.azimuth = 140.;
    p.position_mic(top, false);
    assert_eq!(p.underside().azimuth, bottom.azimuth);
    bottom.azimuth = 90.;
    bottom.polar = Polar::Hyper;
    p.position_mic(bottom, true);
    assert_eq!(p.azimuth, 140.);
    assert_eq!(p.under.azimuth, Some(90.));
    assert!(serde_json::from_slice::<Kit>(&serde_json::to_vec(&kit).unwrap()).unwrap() == kit);
    kit.pieces[SNARE].under.azimuth = Some(f32::NAN);
    assert!(!kit.valid());
}

#[test]
fn successive_strikes_change_contact_force_on_a_moving_surface() {
    for id in [SNARE, KICK, CRASH] {
        let p = Kit::default().pieces[id];
        let mut moving = Voice::new(id, p);
        let mut fresh = moving.clone();
        moving.hit(p, 0.42, 0.83, 0.15);
        for _ in 0..1003 {
            moving.frame(p, 0.);
        }
        let initial = moving.field();
        moving.hit(p, 0.42, 0.75, 0.15);
        fresh.hit(p, 0.42, 0.75, 0.15);
        assert_eq!(initial, moving.field());
        let mut diff = 0f32;
        for _ in 0..256 {
            moving.frame(p, 0.);
            fresh.frame(p, 0.);
            diff = diff.max((moving.force - fresh.force).abs());
        }
        assert!(diff > 0.0001, "{} unchanged impact {diff}", NAMES[id]);
    }
}
#[test]
fn snare_choke_tracks_resonant_support_and_disengages_with_wires() {
    let mut p = Kit::default().pieces[SNARE];
    let knee = p.wire_knee();
    assert_eq!(p.wire_choke(), 0.);
    let open = p.decay(SNARE);
    p.wires = 42;
    assert!(p.wire_knee() < knee);
    p.wire_tension = 1.;
    assert!(p.decay(SNARE) < open);
    p.wires = 0;
    assert_eq!(p.decay(SNARE), open);
}

#[test]
fn drum_compressor_links_the_detector_after_eq_and_before_the_fader() {
    let mut k = Kit::default();
    let mut console = Console::default();
    let mut buses = Levels::default();
    // This detector fixture holds a constant level. The factory low cut
    // would remove that DC input before it reaches the compressor.
    k.channels[ROOM].low_cut = 0.;
    buses[ROOM] = [1., 0.01];
    let sample = |console: &mut Console| console.mix(buses, 0., &Play::default());
    console.set(&k, 0);
    console.settle(&Play::default());
    let dry = sample(&mut console);
    let c = &mut k.channels[ROOM].dynamics;
    c.enabled = true;
    c.high_pass = false;
    c.auto = false;
    c.blend = 100.;
    c.amount = 1.;
    let k: Kit = serde_json::from_str(&serde_json::to_string(&k).unwrap()).unwrap();
    assert!(k.valid());
    console.set(&k, 0);
    for _ in 0..9600 {
        sample(&mut console);
    }
    let wet = sample(&mut console);
    assert!(console.reductions()[ROOM] > 10.);
    assert_eq!(console.reductions()[MASTER], 0.);
    for i in 0..2 {
        assert!(wet[i] < dry[i] * 0.5);
    }
    let mut bypass = k;
    bypass.channels[ROOM].dynamics.enabled = false;
    console.set(&bypass, 0);
    assert_eq!(sample(&mut console), dry);
    assert_eq!(console.reductions()[ROOM], 0.);
    bypass.channels[ROOM].dynamics.blend = f32::NAN;
    assert!(!bypass.valid());
}

#[test]
fn a_brush_sweep_continues_one_motion_then_releases_without_pointer_up() {
    let mut kit = Kit::default();
    kit.pieces[SNARE].stick = BRUSH;
    let mut e = engine(kit);
    let action = Action::Sweep { speed: 0.65 };
    e.articulate(action, 0., false);
    let hit = e.voices[SNARE].serial;
    let mut output = 0.;
    for n in 0..8 {
        e.articulate(action, n as f32 * 0.25, false);
        for _ in 0..800 {
            output += e.frame()[0].abs();
        }
    }
    let v = &e.voices[SNARE];
    assert!(output > 0.01 && v.brushing());
    assert_eq!(v.serial, hit);
    assert_eq!(v.strike[1], 1.75);
    assert!(v.field().iter().flatten().any(|x| x.abs() > 1e-6));
    for _ in 0..6000 {
        e.frame();
    }
    assert!(!e.voices[SNARE].brushing());
    assert_eq!(e.voices[SNARE].force, 0.);
}

#[test]
fn an_even_brush_sweep_stays_softer_than_the_tap_without_latching() {
    let mut p = Kit::default().pieces[SNARE];
    p.stick = BRUSH;
    let mut tap = Voice::new(SNARE, p);
    tap.hit(p, 0.41, 0.78, 0.);
    let attack = energy(&mut tap, p, 480);
    let mut drag = Voice::new(SNARE, p);
    for _ in 0..4 {
        drag.sweep(p, 0.41, 0., 0.78, 0.65);
        energy(&mut drag, p, 800);
    }
    // Compare the same 10 ms at the source. Allow for the balance
    // between head and friction changing at the microphones.
    let ratio = energy(&mut drag, p, 480) / attack;
    assert!((0.0005..0.03).contains(&ratio));
    drag.sweep(p, 0.41, 0., 1., 2.);
    energy(&mut drag, p, 6000);
    assert!(!drag.brushing());
}

#[test]
fn fan_width_changes_the_head_and_a_louder_sweep_adds_more_energy() {
    let mut p = Kit::default().pieces[SNARE];
    let [narrow, wide] = [BRUSH, BRUSH + 1].map(|stick| {
        p.stick = stick;
        let mut v = Voice::new(SNARE, p);
        v.hit(p, 0.22, 0.7, 0.);
        energy(&mut v, p, 400);
        assert!(v.brushing());
        v.field()
    });
    assert_ne!(narrow, wide);
    let [slow, fast] = [0.06, 0.84].map(|speed| {
        let mut v = Voice::new(SNARE, p);
        v.sweep(p, 0.43, 1., 0.75, speed);
        energy(&mut v, p, 1400)
    });
    assert!(fast > slow * 3.);
}

#[test]
fn quiet_microphones_keep_delayed_local_motion_and_reawaken_in_time() {
    let k = Kit::default();
    let mut v = Voice::new(SNARE, k.pieces[SNARE]);
    let mut mic = Mics::new();
    mic.set(SNARE, &k, 0);
    let mut impulses = Vec::new();
    for tick in 0..2 * (HISTORY + 64) {
        // A mode can cancel in the far field yet still reach a close mic.
        v.local[0] = f32::from(tick == 0 || tick == HISTORY + 64);
        let mut buses = Levels::default();
        mic.capture(SNARE, [0.; 2], &v, &mut buses);
        if mic.direct.abs() > 0.1 {
            impulses.push(tick);
        }
    }
    let delay = mic.current.taps[0].delay;
    let (first, second) = impulses.split_at(impulses.len() / 2);
    assert!(!first.is_empty());
    assert!(first.iter().all(|n| n.abs_diff(delay) <= 2));
    assert!(
        first
            .iter()
            .zip(second)
            .all(|(x, y)| *y == *x + HISTORY + 64)
    );
    assert_eq!(mic.direct, 0.);
    assert!(mic.history.line.iter().all(|f| *f == [0.; 6]));
}

#[test]
fn direct_play_builds_reserve_before_a_gap_and_releases_it_when_idle() {
    use std::time::Duration;
    let normal = Duration::from_micros(600);
    let mut h = Headroom::new(true, 2);
    h.observe(normal, normal, 2, 128);
    assert_eq!(h.extra(false), 0);
    assert_eq!(h.extra(true), 3 * CHUNK);
    assert!(Headroom::new(false, 0).extra(false) > h.extra(true));
    h.observe(normal, Duration::from_millis(6), 2, 256);
    assert!(h.extra(false) >= 2 * CHUNK);
    h.observe(Duration::from_millis(3), normal, 2, 384);
    assert!(h.extra(false) >= 2 * CHUNK);
    h.observe(Duration::from_secs(2), normal, 2, 512);
    let peak = h.extra(false);
    assert!(peak > 2 * CHUNK && peak < MAX_RESERVE);
    h.observe(normal, normal, 3, 512);
    assert!(h.extra(false) > peak);
    for gaps in 4..14 {
        h.observe(normal, normal, gaps, 640);
    }
    assert_eq!(h.extra(true), MAX_RESERVE);
    for i in 1..=8 * MAX_RESERVE {
        h.observe(normal, normal, 13, (i * CHUNK) as u64);
    }
    assert_eq!(h.extra(false), 0);
    assert!(h.extra(true) < peak);
}

#[test]
fn a_quarter_open_tip_hit_rings_beyond_the_closed_tick_but_less_than_half_open() {
    let windows = [0., 0.15, 0.25, 0.5, 0.75, 1.].map(|open| {
        let mut p = Kit::default().pieces[HAT];
        p.open = open;
        let mut v = Voice::new(HAT, p);
        v.hit(p, 0.64, 0.73, 0.);
        let mut peak = 0_f32;
        let mut last = 0;
        for j in 0..180 {
            let power = (0..480)
                .map(|_| {
                    let [body, detail] = v.frame(p, 0.);
                    (body + detail).powi(2)
                })
                .sum::<f32>();
            peak = peak.max(power);
            if power > peak * 0.01 {
                last = j * 10;
            }
        }
        last
    });

    assert!(windows.windows(2).all(|w| w[1] > w[0]), "{windows:?}");
    let [closed, _, quarter, half, _, open] = windows;
    assert!(
        quarter > closed + 100 && half > quarter + 100 && open > half + 100,
        "{windows:?}"
    );
    assert!((360..=600).contains(&quarter), "{windows:?}");
}

#[test]
fn repeated_kicks_move_the_snare_side_then_release_without_a_direct_hit() {
    let mut e = engine(Kit {
        coupling: 0.9,
        bleed: 0.,
        ..Default::default()
    });
    let mut early = 0f32;
    for _ in 0..5 {
        e.strike(KICK, 0.1, 0.9);
        for _ in 0..7200 {
            e.frame();
            early = early.max(e.mics[SNARE].direct.abs());
        }
    }
    assert!(early > 1e-6 && early < 0.5, "{early}");
    assert_eq!(e.voices[SNARE].serial, 0);
    for _ in 0..144000 {
        e.frame();
    }
    assert!(e.mics[SNARE].direct.abs() < early * 0.01);
}

#[test]
fn close_pair_preview_reconstructs_the_signed_signal_and_keeps_the_muted_capsule() {
    let mut kit = Kit::default();
    for id in [KICK, SNARE, RIDE] {
        let mut mic = Mics::new();
        let mut v = Voice::new(id, kit.pieces[id]);
        for (front, rear, flip) in [(0.8, 0., false), (0.8, 0.26, true), (0.4, 1., false)] {
            kit.pieces[id].level = front;
            kit.pieces[id].bottom = rear;
            kit.pieces[id].invert = flip;
            mic.set(id, &kit, 0);
            v.hit(kit.pieces[id], 0.43, 0.84, 0.2);
            let mut peak = 0f32;
            for _ in 0..2400 {
                let input = v.frame(kit.pieces[id], 0.);
                let mut buses = Levels::default();
                mic.capture(id, input, &v, &mut buses);
                let [a, b] = mic.pair;
                let sum = a * front + b * if flip { -rear } else { rear };
                peak = peak.max(b.abs());
                assert!((sum - mic.direct).abs() < 1e-5);
                assert!((sum - buses[id][0]).abs() < 1e-5);
            }
            assert!(peak > 1e-6);
        }
    }
}

#[test]
fn snare_top_pressure_builds_after_first_contact() {
    // Close center strokes generally have more power at 1–3 ms
    // than in the first millisecond. Compare equal-time averages.
    for velocity in [0.38, 0.76] {
        let mut energy = [0.; 3];
        let mut signed = [0.; 3];
        for radius in [0.16, 0.32, 0.46] {
            let mut e = engine(Kit::preset(0));
            e.strike(SNARE, radius, velocity);
            for _ in 0..e.mics[SNARE].current.taps[0].delay {
                e.frame();
            }
            for (power, sum) in energy.iter_mut().zip(&mut signed) {
                for _ in 0..48 {
                    e.frame();
                    *power += e.mics[SNARE].pair[0].powi(2);
                    *sum += e.mics[SNARE].pair[0];
                }
            }
        }
        assert!(2. * energy[0] < energy[1] + energy[2], "{energy:?}");
        // The mean pressure changes sign within the next two ms.
        assert!(signed[0] * signed[2] < 0., "{signed:?}");
    }
}

#[test]
fn a_snare_accent_opens_up_the_initial_crack_relative_to_the_head() {
    // First differences emphasize short waves. Normalize the first 5 ms
    // to the first 30 ms at the same capsule. A constant bright click
    // used to make ghost notes at least as sharp as full strokes.
    for radius in [0.3, 0.7] {
        let [soft, hard] = [0.4, 1.].map(|velocity| {
            let mut e = engine(comparison_kit(SNARE, radius, "snare"));
            e.strike(SNARE, radius, velocity);
            for _ in 0..e.mics[SNARE].current.taps[0].delay {
                e.frame();
            }
            let mut total = 0.;
            let mut attack = 0.;
            let mut previous = 0.;
            for i in 0..1440 {
                e.frame();
                let x = e.mics[SNARE].pair[0];
                if i < 240 {
                    attack += (x - previous).powi(2);
                }
                previous = x;
                total += x * x;
            }
            6. * attack / total
        });
        assert!(
            soft > 0. && hard > 1.5 * soft && hard < 0.065,
            "{radius}: {soft}, {hard}"
        );
    }
}

#[test]
fn snare_underside_keeps_the_upper_wire_band_after_the_initial_impact() {
    // The 10–40 ms bottom-mic spectrum on three kits had at least
    // as much energy from 4 to 9 kHz as from 1.5 to 4 kHz.
    let balance = |variant| {
        let mut kit = Kit::default();
        kit.pieces[SNARE].variant = variant;
        let mut e = engine(kit);
        e.strike(SNARE, 0.22, 0.8);
        for _ in 0..480 {
            e.frame();
        }
        let signal: Vec<_> = (480..1920)
            .map(|_| {
                e.frame();
                e.mics[SNARE].pair[1]
            })
            .collect();
        let band = |bins: std::ops::Range<usize>| {
            bins.map(|bin| {
                let w = std::f32::consts::TAU * bin as f32 / signal.len() as f32;
                let (mut real, mut imag) = (0., 0.);
                for (i, value) in signal.iter().enumerate() {
                    let (sin, cos) = (w * i as f32).sin_cos();
                    real += value * cos;
                    imag += value * sin;
                }
                real * real + imag * imag
            })
            .sum::<f32>()
        };
        [band(45..120), band(120..270)]
    };
    let [mid, upper] = balance(0);
    let ratio = 10. * (upper / mid).log10();
    assert!((-2.0..5.0).contains(&ratio), "wire balance {ratio} dB");
    let brass = 10. * (balance(1)[1] / upper).log10();
    assert!(brass.abs() < 3., "brass vs steel upper band {brass} dB");
}

#[test]
fn crossed_mics_localize_by_level_and_spaced_pairs_add_arrival_time() {
    let mut kit = Kit::default();
    kit.positions.0[HAT] = [0.12, 0.36];
    kit.height = 80.;
    for (label, pattern, spacing, angle) in StereoBar::SETUPS {
        kit.bar = StereoBar {
            pattern,
            angle,
            offset: 0.,
        };
        kit.spread = spacing;
        let [l, r] = overheads(HAT, &kit);
        assert_eq!(l.distance == r.distance, spacing == 0., "{label}");
        assert_eq!(l.response == r.response, pattern == Polar::Omni, "{label}");
        let mic = &engine(kit).mics[HAT];
        let [left, right] = [mic.current.taps[2].level[0], mic.current.taps[3].level[1]];
        assert!(left > right.abs(), "{label}");
        assert_eq!(right < 0., pattern == Polar::Eight, "{label}");
        kit.bar.offset = (kit.positions.0[HAT][0] - 0.5) * 180.;
        let [l, r] = overheads(HAT, &kit);
        assert_eq!(l.distance, r.distance);
        assert_eq!(l.response, r.response);
        let json = serde_json::to_string(&kit).unwrap();
        let restored: Kit = serde_json::from_str(&json).unwrap();
        assert!(kit == restored && restored.valid());
    }
}

#[test]
fn old_kits_have_an_omni_pair_and_invalid_geometry_is_rejected() {
    let mut data = serde_json::to_value(Kit::default()).unwrap();
    data.as_object_mut().unwrap().remove("bar");
    let mut k: Kit = serde_json::from_value(data).unwrap();
    assert!(k == Kit::default());
    for i in 0..N {
        assert_eq!(overheads(i, &k).map(|p| p.response), [1.; 2]);
    }
    k.bar.angle = f32::NAN;
    assert!(!k.valid());
    k.bar.angle = 90.;
    k.bar.offset = 91.;
    assert!(!k.valid());
}

#[test]
fn kick_spill_reduces_side_bass_without_dulling_the_impact() {
    let mut k = Kit {
        bleed: 1.,
        ..Kit::default()
    };
    let v = Voice::new(KICK, k.pieces[KICK]);
    k.positions.0[KICK] = [0.5, 0.3];
    // Equal distance to the front and the side, with identical omni capsules.
    k.positions.0[SNARE] = [0.5, 0.55];
    k.positions.0[2] = [0.75, 0.3];
    k.pieces[SNARE].polar = Polar::Omni;
    k.pieces[SNARE].radial = 0.;
    k.pieces[2] = k.pieces[SNARE];
    k.placement.stands[2] = placement::Stand {
        height: Some(0.715),
        ..k.placement.stands[SNARE]
    };
    let mut m = Mics::new();
    m.set(KICK, &k, 1);
    let mut peak = 0.0_f32;
    let mut bass = [0.; 2];
    for n in 0..4800 {
        let mut buses = Levels::default();
        let low = if n < 256 {
            0.
        } else {
            (std::f32::consts::TAU * 55. * n as f32 / RATE).cos()
        };
        m.capture(KICK, [low, f32::from(n == 0)], &v, &mut buses);
        let [front, side] = [buses[SNARE][0], buses[2][0]];
        if n < 256 {
            assert!((front - side).abs() < 1e-6);
            peak = peak.max(front.abs());
        } else if n >= 2400 {
            bass[0] += front * front;
            bass[1] += side * side;
        }
    }
    assert!(peak > 0.1);
    // Both direct and mirrored rays now see exactly the same axial
    // null at the side. Neither path should leak translation there.
    assert!(bass[0] > 1. && bass[1] < 1e-8, "{bass:?}");
}

#[test]
fn bypass_hears_the_source_even_with_every_microphone_silent() {
    for id in [KICK, SNARE, 2, RIDE, TIMP] {
        let mut state = Setup::default();
        state.play.bypass_mics = true;
        state.play.solo = 4;
        state.play.solos = 1 << ROOM;
        state.kit.coupling = 0.;
        state.kit.channels[MASTER].low_cut = 300.;
        state.kit.channels[MASTER].dynamics.enabled = true;
        state.kit.channels[MASTER].pan = 1.;
        state.kit.channels[MASTER].air = -9.;
        state.kit.channels[MASTER].trim = -6.;
        for c in &mut state.kit.channels[..MASTER] {
            c.mute = true;
        }
        let p = state.kit.pieces[id];
        let mut e = Engine::new(state, Default::default());
        let mut v = Voice::new(id, p);
        v.hit(p, 0.3, 0.8, 0.);
        e.strike(id, 0.3, 0.8);
        let mut peak = 0.0_f32;
        for _ in 0..3600 {
            let [body, detail] = v.frame(p, 0.);
            let expected = (body + detail) * 0.09 * 10f32.powf(-6. / 20.);
            let pair = e.frame();
            assert_eq!(e.mics[id].monitor(true), (body + detail) * 0.09);
            assert_eq!(pair[0], pair[1]);
            assert!(
                (pair[0] - expected).abs() < 1e-6,
                "{id} {pair:?} {expected}"
            );
            peak = peak.max(pair[0].abs());
        }
        assert!(peak > 0.001);
        state.kit.channels[MASTER].mute = true;
        e.apply(state, false);
        for _ in 0..1800 {
            e.frame();
        }
        assert!(e.frame()[0].abs() < 1e-7);
    }
}

#[test]
fn switching_during_a_hit_restores_the_original_mix_and_room_tail() {
    let mut wet = engine(Kit::default());
    let mut toggle = engine(Kit::default());
    let mut state = toggle.state;
    state.play.bypass_mics = true;
    let mut dry = Engine::new(state, Default::default());
    for e in [&mut wet, &mut toggle, &mut dry] {
        e.strike(2, 0.4, 0.75);
        e.strike(SNARE, 0.28, 0.82);
    }
    let mut difference = 0.;
    for n in 0..13000 {
        if n == 300 || n == 8000 {
            state.play.bypass_mics = n == 300;
            toggle.apply(state, false);
        }
        let a = wet.frame();
        let b = dry.frame();
        let out = toggle.frame();
        let mix =
            ((n as f32 - 299.) / 256.).clamp(0., 1.) - ((n as f32 - 7999.) / 256.).clamp(0., 1.);
        for ch in 0..2 {
            assert!((out[ch] - (a[ch] * (1. - mix) + b[ch] * mix)).abs() < 1e-6);
            difference += (a[ch] - b[ch]).abs();
        }
    }
    assert!(difference > 0.01);
}

#[test]
fn kick_translation_cancels_across_the_shell_but_its_rings_remain_audible() {
    // Isolate the direct path. Reflections arrive on other axes.
    let mut kit = Kit {
        reflections: 0.,
        ..Default::default()
    };
    kit.positions.0[KICK] = [0.25, 0.36];
    let mut voice = Voice::new(KICK, kit.pieces[KICK]);
    let mut m = Mics::new();
    m.set(KICK, &kit, 3);
    let mut energy = [0.; 2];
    for n in 0..9600 {
        let phase = std::f32::consts::TAU * n as f32 / RATE;
        let translation = (55. * phase).sin();
        let ring = if n < 4800 { 0. } else { (160. * phase).sin() };
        voice.kick_overtones = ring;
        let mut buses = Levels::default();
        m.capture(KICK, [translation + ring, 0.], &voice, &mut buses);
        energy[n / 4800] += (buses[OVERHEAD][0] / m.current.taps[2].level[0]).powi(2);
    }
    assert_eq!(energy[0], 0.);
    assert!(energy[1] > 1000.);
    kit.spread = 0.;
    m.set(KICK, &kit, 3);
    let mut buses = Levels::default();
    m.capture(KICK, [0.; 2], &voice, &mut buses);
    assert_eq!(buses[OVERHEAD][0], buses[OVERHEAD][1]);
}

#[test]
fn independent_kicks_and_missing_mics_follow_the_kit() {
    let mut e = engine(Kit::preset(8));
    e.state.play.groove = Pattern::TwinKicks;
    e.beat();
    assert_eq!(e.voices[KICK].serial, 1);
    assert_eq!(e.voices[LEFT_KICK].serial, 0);
    for _ in 0..2500 {
        e.frame();
    }
    e.beat();
    assert_eq!(e.voices[LEFT_KICK].serial, 1);
    assert!(e.voices[KICK].age() >= 2500);
    assert_ne!(
        e.state.kit.pieces[KICK].edge,
        e.state.kit.pieces[LEFT_KICK].edge
    );
    assert!((0..1200).any(|_| {
        e.frame();
        e.mics[LEFT_KICK].direct.abs() > 0.00001
    }));
    e.edit(
        Setup {
            kit: Kit::preset(6),
            ..Default::default()
        },
        false,
    );
    e.strike(LEFT_KICK, 0.3, 1.);
    for _ in 0..5000 {
        e.frame();
    }
    assert_eq!(e.voices[LEFT_KICK].serial, 1);
    assert_eq!(e.mics[LEFT_KICK].raw, 0.);
    assert_eq!(e.mics[LEFT_KICK].direct, 0.);
    assert!(
        e.transfer
            .rows
            .iter()
            .flatten()
            .flat_map(|g| &g.paths)
            .all(|p| p.from != LEFT_KICK)
    );
    assert!(e.transfer.rows[LEFT_KICK].is_empty());
}

#[test]
fn legacy_kit_keeps_bus_levels_and_mic_spill() {
    let mut kit = Kit::default();
    kit.channels[ROOM].trim = -7.;
    kit.channels[MASTER].trim = -3.;
    kit.channels[KICK].spill[ROTO] = 0.123;
    let mut v = serde_json::to_value(kit).unwrap();
    v.as_object_mut().unwrap().remove("present");
    for field in ["positions", "pieces"] {
        v[field].as_array_mut().unwrap().truncate(LEFT_KICK);
    }
    let channels = v["channels"].as_array_mut().unwrap();
    channels.drain(LEFT_KICK..N);
    for channel in channels {
        channel["spill"].as_array_mut().unwrap().truncate(LEFT_KICK);
    }
    let loaded: Kit = serde_json::from_value(v.clone()).unwrap();
    assert_eq!(loaded.channels[ROOM].trim, -7.);
    assert_eq!(loaded.channels[MASTER].trim, -3.);
    assert_eq!(loaded.channels[KICK].spill[ROTO], 0.123);
    assert!(!loaded.has(LEFT_KICK) && loaded.valid());
    v["pieces"].as_array_mut().unwrap().pop();
    assert!(serde_json::from_value::<Kit>(v).is_err());
}

#[test]
fn single_head_run_plays_all_six_toms_in_descending_order() {
    let kit = Kit::preset(9);
    let mut e = engine(kit);
    e.state.play.groove = Pattern::TomRun;
    let mut last = 500.;
    for i in kit.bank(false).filter(|&i| tom(i)) {
        let p = kit.pieces[i];
        assert!(!p.two_heads(i));
        assert!(p.pitch(i) < last);
        last = p.pitch(i);
        for _ in 0..4 {
            e.beat();
        }
        assert_eq!(e.voices[i].serial, 4);
        assert!((0..1400).any(|_| {
            e.frame();
            e.mics[i].direct.abs() > 0.001
        }));
    }
    assert_eq!(e.voices[SNARE].serial, 0);
    e.beat();
    assert_eq!(e.voices[SNARE].serial, 1);
}

#[test]
fn concert_tom_air_loading_lowers_the_note_with_depth_and_lighter_film() {
    let mut p = Kit::preset(9).pieces[RACK_3];
    let tap = p.head_pitch(0);
    let original = p.pitch(RACK_3);
    p.depth += 4.;
    let deep = p.pitch(RACK_3);
    assert!(deep < original);
    p.heads[0] = 3;
    assert!(p.pitch(RACK_3) < deep);
    assert_eq!(p.head_pitch(0), tap);
    p.tune(RACK_3, original, 0);
    assert!((p.pitch(RACK_3) - original).abs() < 0.01);
}

#[test]
fn pedal_alone_leaves_routing_untouched_but_simultaneous_kit_edits_take_effect() {
    let mut e = engine(Kit::default());
    let mut next = e.state;
    let before = link(&e, HAT, SNARE);
    let original = e.transfer.rows.as_ptr();
    next.kit.pieces[HAT].open = 0.237;
    e.apply(next, true);
    assert_eq!(e.transfer.rows.as_ptr(), original);
    next.kit.pieces[HAT].open = 0.;
    next.kit.pieces[HAT].size = 16.;
    e.edit(next, true);
    assert_ne!(e.transfer.rows.as_ptr(), original);
    assert_ne!(link(&e, HAT, SNARE), before);
    let reference = Voice::new(HAT, next.kit.pieces[HAT]);
    assert!(e.voices[HAT].modes().eq(reference.modes()));
}

#[test]
fn an_isolated_trial_matches_the_live_excitation_sample_for_sample() {
    use super::super::surface::{Buzz, construction::Request};
    use metalwork::{Design, Template};
    let mut kit = Kit {
        coupling: 0.,
        ..Kit::default()
    };
    kit.pieces[SNARE].stick = 2;
    kit.pieces[HAT].open = 0.32;
    let mut plates = Plates::default();
    let p = kit.pieces[HAT];
    let mut d = Design::from_piece(p);
    d.bottom = Some(Template::Vent.face());
    plates.set(
        HAT,
        Some(Arc::new(Request::new(HAT, p, d).solve(&|| false).unwrap())),
    );
    let kit = plates.voiced(kit);
    for (id, stroke) in [
        (KICK, Stroke::Surface),
        (SNARE, Stroke::CrossStick),
        (SNARE, Stroke::Rimshot),
        (SNARE, Stroke::Buzz(Buzz::Long)),
        (HAT, Stroke::Shoulder),
        (HAT, Stroke::Pedal),
    ] {
        let mut play = Play {
            selected: id,
            stroke,
            ..Play::default()
        };
        play.angle[id] = 0.637;
        play.radius[id] = 0.68;
        play.grips[HAT] = 47;
        play.strength = 0.73;
        let trial = trial_strike(&kit, play, plates.get(id));
        let mut live = Engine::new(Setup { kit, play }, Default::default());
        live.install(plates.clone());
        live.change(Message {
            setup: live.state,
            action: Some(play.repeat()),
        });
        assert!(trial.iter().any(|v| v.abs() > 1e-6), "{id} {stroke:?}");
        for (i, expected) in trial.into_iter().enumerate() {
            live.frame();
            assert_eq!(
                live.mics[id].monitor(false),
                expected,
                "{id} {stroke:?} at {i}"
            );
        }
    }
}

#[test]
fn solved_and_analytic_cymbals_share_the_signed_far_field_at_tilted_capsules() {
    use super::super::surface::construction::Request;
    let mut k = Kit {
        align: false,
        ..Kit::default()
    };
    let p = k.pieces[CRASH];
    let mut d = metalwork::Design::from_piece(p);
    d.top = metalwork::Template::Uneven.face();
    let sol = Arc::new(Request::new(CRASH, p, d).solve(&|| false).unwrap());
    for (tilt, plate) in [(0., None), (39., Some(sol))] {
        k.placement.stands[CRASH].tilt = tilt;
        let mut g = Geometry::new(&k);
        let b = g.instruments[CRASH];
        let v = Voice::built(CRASH, p, plate);
        let energy = [b.axes.normal, -b.axes.normal, b.axes.right].map(|dir| {
            for mic in &mut g.overhead {
                mic.position = b.anchor + dir;
                mic.pattern = Polar::Omni;
            }
            k.space.treatment.quality = acoustics::Quality::Direct;
            let mut m = Mics::new();
            m.current = Pickup::prepare(CRASH, &k, &g);
            let mut dc = 0.;
            let mut peak = 0f32;
            for i in 0..1024 {
                let mut buses = Levels::default();
                m.capture(CRASH, [f32::from(i == 0), 0.], &v, &mut buses);
                let y = buses[OVERHEAD];
                dc += y[0];
                peak = peak.max(y[0].abs());
            }
            (dc, peak)
        });
        let [(above, _), (below, _), (edge, high)] = energy;
        assert!(above > 0.7 && (above + below).abs() < 1e-4);
        assert!(edge.abs() < 1e-4 && high > 0.1);
        assert_eq!(v.construction.is_some(), tilt != 0.);
    }
}

#[test]
fn gated_room_preset_processes_the_room_and_leaves_the_raw_instrument_alone() {
    let mut kit = Kit::preset(9);
    kit.channels[ROOM].inserts = super::super::fx::Chain::gated();
    kit.room = 0.75;
    assert!(kit.valid());
    let saved = serde_json::to_string(&kit).unwrap();
    assert!(serde_json::from_str::<Kit>(&saved).unwrap() == kit);
    let render = |kit, raw| {
        let mut e = Engine::new(
            Setup {
                kit,
                play: Play {
                    solo: 4,
                    bypass_mics: raw,
                    ..Default::default()
                },
            },
            Default::default(),
        );
        e.strike(3, 0.35, 0.82);
        (0..33600).map(|_| e.frame()).collect::<Vec<_>>()
    };
    let wet = render(kit, false);
    let raw = render(kit, true);
    let energy = |part: &[[f32; 2]]| part.iter().flatten().map(|x| x * x).sum::<f32>();
    let windows = wet.chunks(2400).map(energy).collect::<Vec<_>>();
    eprintln!("Gated return, 50 ms windows {windows:?}");
    assert!(windows[2] > 0.001 && windows[13] < windows[2] * 0.0001);
    kit.channels[ROOM].inserts = Default::default();
    assert_eq!(render(kit, true), raw);
    assert_ne!(render(kit, false), wet);
}

#[test]
fn incremental_piece_replacement_uses_the_new_bank_and_mixer_channel() {
    let mut k = Kit::default();
    let mut e = engine(k);
    for family in FAMILIES {
        let mut p = k.pieces[ROTO];
        p.set_build(Build::new(family));
        k.pieces[FIXED] = p;
        k.present |= 1 << FIXED;
        e.edit(
            Setup {
                kit: k,
                ..Default::default()
            },
            false,
        );
        let (r, a) = p.build.unwrap().point(0);
        e.articulate(Action::Region(FIXED, r, a, 0.75), 0., false);
        let mut power = 0.;
        for _ in 0..2600 {
            let [l, r] = e.frame();
            power += l * l + r * r;
        }
        assert!(power.is_finite() && power > 1e-5, "failed {family:?}");
        k.present &= !(1 << FIXED);
        e.edit(
            Setup {
                kit: k,
                ..Default::default()
            },
            false,
        );
    }
}

#[test]
fn the_full_roster_drives_the_last_strip_and_uses_a_second_kick_in_a_custom_slot() {
    let mut k = Kit::default();
    for family in FAMILIES {
        let mut p = k.pieces[ROTO];
        p.set_build(Build::new(family));
        k.install(k.spare().unwrap(), p, ROTO);
    }
    for role in [KICK, CRASH, SNARE] {
        k.install(k.spare().unwrap(), k.pieces[role], role);
    }
    assert_eq!(k.present, (1 << N) - 1);
    assert!(k.spare().is_none() && k.valid());
    let second = k.second_kick().unwrap();
    assert_ne!(second, LEFT_KICK);
    let mut e = engine(k);
    e.state.play.groove = Pattern::TwinKicks;
    e.step = 1;
    e.beat();
    assert_ne!(e.lights.load(Relaxed) & (1 << second), 0);
    for id in 0..N {
        e.strike(id, 0.32, 0.37);
    }
    let mut peak = 0f32;
    for _ in 0..4096 {
        let [l, r] = e.frame();
        assert!(l.is_finite() && r.is_finite());
        peak = peak.max(e.mics[N - 1].raw.abs());
    }
    assert!(peak > 0.001);
}
