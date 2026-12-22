use super::*;

#[test]
fn pedal_mixer_lugs_and_gain_have_distinct_invalidation_scopes() {
    let mut s = Setup::default();
    let plates = Plates::default();
    s.kit.bleed = 0.;
    let mut cache = Cache::new(&s);
    let mut next = s;
    next.kit.pieces[HAT].foot_pressure = 0.2;
    assert!(cache.update(&next, &plates, &plates).is_none());
    next.kit.pieces[HAT].open = 0.72;
    next.kit.channels[KICK].trim += 2.;
    next.kit.pieces[SNARE].stick = 2;
    assert!(cache.update(&next, &plates, &plates).is_none());
    s = next;
    next.kit.pieces[SNARE].level = 0.;
    let banks = cache.update(&next, &plates, &plates).unwrap();
    assert!(banks.projections.iter().all(Option::is_none));
    let edit = banks.scene.unwrap();
    assert!(edit.transfer.is_none());
    for (i, p) in edit.pickups.iter().enumerate() {
        assert_eq!(p.is_some(), i == SNARE);
    }
    assert!(s.kit.pieces[SNARE].same_construction(&next.kit.pieces[SNARE]));
    s = next;
    next.kit.pieces[2].offsets[0][2] = 36;
    assert!(!s.kit.pieces[2].same_construction(&next.kit.pieces[2]));
    let update = cache.update(&next, &plates, &plates).unwrap();
    assert_eq!(update.retunes, 1 << 2);
    assert!(update.projections.iter().all(Option::is_none));
    assert_eq!(update.voices.iter().filter(|v| v.is_some()).count(), 1);
    let retune = update.scene.unwrap();
    assert!(retune.room.is_none());
    assert!(retune.transfer.is_some());
    assert!(retune.pickups.iter().all(Option::is_none));
    next.kit.pieces[SNARE].move_top(42.);
    let banks = cache.update(&next, &plates, &plates).unwrap();
    assert!(banks.projections[SNARE].is_some());
    let edit = banks.scene.unwrap();
    assert!(edit.transfer.is_none());
    assert!(edit.pickups[SNARE].is_some());
    assert!(edit.pickups[KICK].is_none());
    next.kit.placement.stands[2].height = Some(1.27);
    let edit = cache.edit(&next).unwrap();
    assert!(edit.transfer.is_some());
    assert!(edit.pickups[2].is_some());
    assert!(edit.pickups[KICK].is_none());
}

#[test]
fn rapid_mic_drag_keeps_the_wave_and_converges_to_the_last_endpoint() {
    let mut state = Setup::default();
    state.kit.coupling = 0.;
    let mut a = Engine::new(state, Default::default());
    let mut fixed = Engine::new(state, Default::default());
    let plates = Plates::default();
    let mut cache = Cache::new(&state);
    for engine in [&mut a, &mut fixed] {
        engine.strike(2, 0.65, 0.78);
        for _ in 0..4800 {
            engine.frame();
        }
    }
    let mut changed = 0.;
    let mut expected = state;
    expected.kit.pieces[2].close = 36.;
    expected.kit.pieces[2].move_top(74.);
    let mut final_mic = Engine::new(expected, Default::default());
    final_mic.strike(2, 0.65, 0.78);
    for _ in 0..4800 {
        final_mic.frame();
    }
    for n in 0..4200 {
        if n < 300 && n % 30 == 0 {
            state.kit.pieces[2].close = 9. + n as f32 * 0.1;
            state.kit.pieces[2].move_top(20. + n as f32 * 0.2);
            let mut banks = cache.update(&state, &plates, &plates).unwrap();
            a.mount(&mut banks, &state.kit);
            a.apply(state, false);
        }
        let out = a.frame();
        let before = fixed.frame();
        final_mic.frame();
        assert_eq!(a.voices[2].field(), fixed.voices[2].field());
        assert_eq!(a.mics[2].raw, fixed.mics[2].raw);
        if n == 0 {
            assert_eq!(out, before);
        }
        changed += (a.mics[2].direct - fixed.mics[2].direct).abs();
        if n > 3500 {
            assert!(!a.mics[2].motion.moving());
            assert!((a.mics[2].direct - final_mic.mics[2].direct).abs() < 2e-6);
        }
    }
    assert!(changed > 0.1);
}

#[test]
fn incremental_scene_matches_a_new_engine_after_swaps_removals_and_moves() {
    let start = Setup::default();
    let mut cache = Cache::new(&start);
    let mut engine = Engine::new(start, Default::default());
    let plates = Plates::default();
    for preset in [8, 6, 1, 0] {
        let mut state = Setup {
            kit: Kit::preset(preset),
            ..start
        };
        state.kit.space.ceiling = 3.5;
        state.kit.placement.stands[2].yaw = 38.;
        state.kit.bleed = 0.92;
        state.kit.pieces[HAT].move_top(30.);
        state.kit.pieces[SNARE].bottom = 0.47;
        let mut update = cache.update(&state, &plates, &plates).unwrap();
        engine.mount(&mut update, &state.kit);
        engine.apply(state, false);
    }
    // Compare the final route independently of changes to pedal motion.
    let state = engine.state;
    let mut comparison = Engine::new(state, Default::default());
    let mut fresh = Engine::new(state, Default::default());
    std::mem::swap(&mut engine.mics, &mut comparison.mics);
    comparison.transfer = engine.transfer;
    for e in [&mut fresh, &mut comparison] {
        e.strike(SNARE, 0.28, 0.65);
        e.strike(HAT, 0.87, 0.41);
        e.strike(2, 0.58, 0.62);
    }
    for n in 0..4800 {
        assert_eq!(comparison.frame(), fresh.frame(), "sample {n}");
    }
}

#[test]
fn removing_a_ringing_drum_returns_its_history_and_readding_it_starts_silent() {
    let mut state = Setup::default();
    state.kit.coupling = 0.;
    let mut cache = Cache::new(&state);
    let mut engine = Engine::new(state, Default::default());
    engine.strike(RIDE, 0.74, 0.82);
    for _ in 0..1400 {
        engine.frame();
    }
    let line = engine.mics[RIDE].history.line.as_ptr();
    let mut without = state;
    without.kit.present &= !(1 << RIDE);
    let mut remove = cache.edit(&without).unwrap();
    assert_eq!(remove.cleared.len(), 1);
    remove.install(&mut engine);
    engine.apply(without, false);
    assert_eq!(remove.cleared[0].1.line.as_ptr(), line);
    assert_eq!(remove.cleared[0].1.quiet, 0);
    let mut add = cache.edit(&state).unwrap();
    assert!(add.cleared.is_empty());
    add.install(&mut engine);
    engine.apply(state, false);
    let mic = &engine.mics[RIDE];
    assert!(mic.history.line.iter().all(|s| *s == [0.; 6]));
    assert!((1..=HISTORY).all(|d| mic.history.wave(d) == [0.; 4]));
    for _ in 0..512 {
        engine.frame();
        assert_eq!(engine.mics[RIDE].pair, [0.; 2]);
    }
}

#[test]
fn mechanical_returns_and_modal_listening_invalidate_only_their_own_stage() {
    let mut s = Setup::default();
    let mut cache = Cache::new(&s);
    s.kit.space.treatment.reflected_coupling = true;
    let edit = cache.edit(&s).unwrap();
    assert!(edit.transfer.is_some() && edit.room.is_none());
    assert!(edit.pickups.iter().all(Option::is_none));
    s.kit.space.treatment.modes = false;
    let edit = cache.edit(&s).unwrap();
    assert!(edit.transfer.is_none() && edit.room.is_some());
    assert!(edit.pickups.iter().all(Option::is_none));
    s.kit.space.spacing *= 0.7;
    assert!(cache.edit(&s).unwrap().transfer.is_none());
    s.kit.pieces[HAT].open = 0.77;
    assert!(cache.edit(&s).is_none());
    s.kit.space.treatment.rug.enabled = true;
    let edit = cache.edit(&s).unwrap();
    assert!(edit.transfer.is_some() && edit.room.is_some());
    s.kit.space.treatment.reflected_coupling = false;
    assert!(cache.edit(&s).unwrap().transfer.is_some());
    s.kit.space.treatment.rug.enabled = false;
    assert!(cache.edit(&s).unwrap().transfer.is_none());
}

#[test]
fn floor_and_ceiling_stops_change_the_voice_projection_without_retuning() {
    let mut start = Setup::default();
    start.kit.coupling = 0.;
    start.kit.space.ceiling = 2.5;
    for id in [SNARE, RIDE] {
        start.kit.placement.stands[id].tilt = 0.;
        start.kit.placement.stands[id].height = Some(1.25);
    }
    start.kit.pieces[SNARE].bottom = 0.9;
    start.kit.pieces[SNARE].under.distance = 70.;
    start.kit.pieces[RIDE].close = 70.;
    let mut constrained = start;
    constrained.kit.placement.stands[SNARE].height = Some(0.34);
    constrained.kit.placement.stands[RIDE].height = Some(2.38);
    let plates = Plates::default();
    let mut cache = Cache::new(&start);
    let mut live = Engine::new(start, Default::default());
    for state in [constrained, start] {
        let mut edit = cache.update(&state, &plates, &plates).unwrap();
        assert_eq!(edit.retunes, 0);
        for id in 0..N {
            assert_eq!(
                edit.projections[id].is_some(),
                matches!(id, SNARE | RIDE),
                "{id}"
            );
        }
        live.mount(&mut edit, &state.kit);
        live.apply(state, false);
    }
    let mut control = Engine::new(start, Default::default());
    for engine in [&mut live, &mut control] {
        engine.strike(RIDE, 0.67, 0.74);
        engine.strike(SNARE, 0.28, 0.51);
    }
    for _ in 0..2400 {
        assert_eq!(live.frame(), control.frame());
    }
}

#[test]
fn different_requests_at_the_same_physical_stop_have_identical_close_audio() {
    let mut k = Kit::default();
    k.space.ceiling = 2.5;
    k.pieces[KICK].inside = Some(0.24);
    k.pieces[KICK].radial = 1.;
    k.placement.stands[RIDE].tilt = 0.;
    k.placement.stands[RIDE].height = Some(2.35);
    k.pieces[RIDE].close = 70.;
    k.placement.stands[SNARE].tilt = 0.;
    k.placement.stands[SNARE].height = Some(0.31);
    k.pieces[SNARE].under.distance = 70.;
    k.pieces[SNARE].bottom = 0.82;
    let mut other = k;
    other.pieces[KICK].radial = 0.98;
    other.pieces[SNARE].under.distance = 100.;
    other.pieces[RIDE].close = 100.;
    let a = Geometry::new(&k);
    let b = Geometry::new(&other);
    for (id, side) in [(KICK, 0), (RIDE, 0), (SNARE, 1)] {
        assert!(a.close[id][side].limit.is_some());
        assert_eq!(a.close[id], b.close[id]);
        assert_eq!(a.footprints[id], b.footprints[id]);
        let play = Play {
            selected: id,
            solo: side + 1,
            ..Play::default()
        };
        let trial = trial_strike(&k, play, None);
        assert!(trial.iter().any(|v| v.abs() > 1e-6));
        assert_eq!(trial, trial_strike(&other, play, None), "slot {id}");
    }
}

#[test]
fn starting_with_a_solved_hat_and_a_pedal_motion_matches_a_mounted_kit() {
    use super::super::super::surface::construction::Request;
    let mut s = Setup::default();
    let mut plates = Plates::default();
    let hat = &mut s.kit.pieces[HAT];
    hat.open = 0.8;
    let mut design = metalwork::Design::from_piece(*hat);
    design.bottom = Some(metalwork::Template::Vent.face());
    let solution = Request::new(HAT, *hat, design).solve(&|| false).unwrap();
    plates.set(HAT, Some(Arc::new(solution)));
    s.kit = plates.voiced(s.kit);
    s.kit.space.treatment.reflected_coupling = true;
    s.play.grips[HAT] = 23;
    let mut cache = Cache::default();
    let start = cache.start(&s, &plates);
    let mut cold = Engine::prepared(s, Default::default(), start);
    let mut warm = Engine::new(s, Default::default());
    warm.install(plates.clone());
    let from = s.kit.pieces[HAT].open;
    s.kit.pieces[HAT].open = 0.;
    assert!(cache.update(&s, &plates, &plates).is_none());
    for e in [&mut cold, &mut warm] {
        e.change(Message {
            setup: s,
            action: Some(Action::Pedal { from }),
        });
    }
    let mut peak = 0f32;
    for i in 0..6500 {
        if i == 1200 {
            for e in [&mut cold, &mut warm] {
                e.strike(HAT, 0.58, 0.76);
                e.strike(SNARE, 0.36, 0.6);
            }
        }
        let out = cold.frame();
        assert_eq!(out, warm.frame(), "frame {i}");
        if i < 1200 {
            peak = peak.max(out[0].abs());
        }
    }
    assert!(peak > 1e-5);
}

#[test]
fn changing_mallets_from_rest_matches_a_fresh_kettle_without_rebuilding_it() {
    let mut state = Setup::default();
    state.kit.present = 1 << TIMP;
    let plates = Plates::default();
    for mallet in 0..MALLETS.len() {
        state.kit.pieces[TIMP].mallet = (mallet + 1) % MALLETS.len();
        let mut cache = Cache::new(&state);
        let mut live = Engine::new(state, Default::default());
        state.kit.pieces[TIMP].mallet = mallet;
        assert!(cache.update(&state, &plates, &plates).is_none());
        live.apply(state, false);
        let mut fresh = Engine::new(state, Default::default());
        for e in [&mut live, &mut fresh] {
            e.strike(TIMP, 0.66, 0.81);
        }
        let mut peak = 0f32;
        for _ in 0..12000 {
            assert_eq!(live.frame(), fresh.frame(), "mallet {mallet}");
            peak = peak.max(live.mics[TIMP].raw.abs());
        }
        assert!(peak > 1e-5);
    }
}

#[test]
fn removing_a_resonant_head_refreshes_spill_even_with_stationary_capsules() {
    let mut state = Setup::default();
    state.kit.bleed = 1.;
    state.kit.channels[2].spill[SNARE] = 1.;
    state.kit.pieces[2].variant = 0;
    let mut cache = Cache::new(&state);
    let plates = Plates::default();
    for variant in [3, 0] {
        state.kit.pieces[2].variant = variant;
        let update = cache.update(&state, &plates, &plates).unwrap();
        let edit = update.scene.unwrap();
        assert!(edit.pickups[SNARE].is_some());
        let cached = &cache.0.as_ref().unwrap().sources[SNARE];
        let fresh = Source::new(SNARE, &state.kit, &Geometry::new(&state.kit));
        assert_eq!(cached.spill.len(), fresh.spill.len());
        for ((a, side, path), (b, other, expected)) in cached.spill.iter().zip(&fresh.spill) {
            assert_eq!((a, side), (b, other));
            assert!(path.same_path(expected));
        }
    }
}
