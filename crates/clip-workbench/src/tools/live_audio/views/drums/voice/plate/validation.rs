use super::*;
use metalwork::{Design, Template};
use surface::construction::Request;

fn on_blank(id: usize, template: Template) -> (Piece, Voice) {
    let p = Kit::default().pieces[id];
    let mut d = Design::from_piece(p);
    *d.face_mut(id == HAT) = template.face();
    let s = Request::new(id, p, d).solve(&|| false).unwrap();
    let p = s.voicing(p);
    let mut v = Voice::new(id, p);
    v.install(Some(Arc::new(s)), p);
    (p, v)
}

#[test]
fn foot_pressure_shortens_the_closed_tail_without_changing_a_free_plate() {
    let (p, solved) = on_blank(HAT, Template::Vintage);
    for original in [Voice::new(HAT, p), solved] {
        for open in [0., 0.1, 1.] {
            let [light, firm] = [0., 1.].map(|foot_pressure| {
                let piece = Piece {
                    open,
                    foot_pressure,
                    ..p
                };
                let mut v = original.clone();
                v.aperture(piece);
                v.hit(piece, 0.7, 0.72, 0.);
                let mut tail = 0.;
                for frame in 0..7200 {
                    let [plate, detail] = v.frame(piece, 0.);
                    if frame >= 4320 {
                        tail += plate * plate + detail * detail;
                    }
                }
                tail
            });
            if open == 0. {
                assert!(light > 1.5 * firm && firm > 0., "{light} vs {firm}");
            } else {
                assert_eq!(light, firm);
            }
        }
    }
}

#[test]
fn squeezing_the_rims_damps_existing_waves_but_accentuates_only_new_contacts() {
    let mut p = Kit::default().pieces[HAT];
    p.open = 0.;
    let mut v = Voice::new(HAT, p);
    let tip = Blow {
        excitation: [1., 0., 1.],
        ..Blow::default()
    };
    v.plate_contact(p, 1., tip);
    let mut seated = v.wash.clone();
    seated.hat(1., 0., 1., &p, 0., 0.);
    p.foot_pressure = 1.;
    let mut pressed = v.wash.clone();
    pressed.hat(1., 0., 1., &p, 0., 0.);
    assert!(pressed.hat_ring < seated.hat_ring);
    assert_eq!(pressed.tight_tip, 0.);
    // With one unit of old tip present, only half a unit fits.
    v.plate_contact(p, 1., tip);
    assert_eq!(v.wash.tight_tip, 0.5);
    v.plate_contact(p, 1., tip);
    assert_eq!(v.wash.tight_tip, 0.5);
    v.wash.rest();
    assert_eq!(v.wash.tight_tip, 0.);
}

#[test]
fn contact_motion_and_microphone_share_the_solved_axes_even_after_a_second_hit() {
    let (mut p, mut v) = on_blank(CRASH, Template::Vintage);
    let s = v.construction.clone().unwrap();
    let target = s.top.sheet.cuts[4].bore.center;
    v.hit(p, target.norm(), 0.83, target.y.atan2(target.x));
    let [r, a, ..] = v.strike;
    let point = r * metalwork::unit(a);
    assert!(s.top.sheet.metal(point));
    assert!((target - point).norm() > 0.02);
    let shapes = s.sample(r, a);
    for (k, q) in shapes.into_iter().enumerate() {
        assert_eq!(v.modes[k].asymmetry, [s.families[k].split, 0.]);
        let tip = v.hands.points[0].tip.pair(k);
        assert!((tip[0] * q[1] - tip[1] * q[0]).abs() < 2e-5);
    }
    let mut energy = 0.;
    for _ in 0..970 {
        let body = v.frame(p, 0.);
        energy += dot(body, body);
    }
    assert!(energy > 0. && energy.is_finite());
    let before = v.field();
    assert!(before.iter().any(|q| dot(*q, *q) > 1e-13));
    let mic = v.bank.mic.first;
    p.azimuth += 47.;
    v.configure(p);
    assert_eq!(before, v.field());
    assert_ne!(mic, v.bank.mic.first);
    for (k, shape) in s.pickup(p.close_mic().into()).into_iter().enumerate() {
        assert_eq!(shape.map(|x| x * v.bank.radiation[k]), v.bank.mic.pair(k));
    }
    v.hit(p, 0.95, 0.8, 0.32);
    assert_eq!(v.field(), before);
    v.install(None, p);
    assert_eq!(v.field(), [[0.; 2]; PARTS]);
    let baseline = Voice::new(CRASH, p);
    assert_eq!(
        v.modes().collect::<Vec<_>>(),
        baseline.modes().collect::<Vec<_>>()
    );
    assert_eq!(v.bank.observer.first, baseline.bank.observer.first);
}

#[test]
fn solved_hat_repeats_move_across_the_bow_without_changing_velocity() {
    let (mut p, mut v) = on_blank(HAT, Template::Plain);
    let mut replay = v.clone();
    let mut previous = None;
    for stroke in 0..8 {
        if stroke == 5 {
            p.open = 0.;
            v.configure(p);
            replay.configure(p);
        }
        for voice in [&mut v, &mut replay] {
            voice.hit(p, 0.64, 0.73, 0.);
            for _ in 0..720 {
                voice.frame(p, 0.);
            }
        }
        let [r, a, velocity] = v.strike;
        assert_eq!(velocity, 0.73);
        assert!(r * a.abs() * p.size * 0.0127 <= 0.00401);
        assert_ne!(previous, Some(a));
        assert_eq!(v.strike, replay.strike);
        assert_eq!(v.field(), replay.field());
        // Closed rims should still redirect waves between strikes.
        let bend = v.wash.scatter.as_ref().unwrap().bend;
        assert_ne!(bend, 0.);
        assert_eq!(bend, replay.wash.scatter.as_ref().unwrap().bend);
        assert_eq!(v.wash.bow_filter, replay.wash.bow_filter);
        previous = Some(a);
    }
    v.wash.rest();
    assert_eq!(v.wash.bow_filter, [0.; 2]);
    assert_eq!(v.wash.scatter.as_ref().unwrap().bend, 0.);
}

#[test]
fn waves_at_the_sector_count_seat_at_troughs_with_an_open_air_path() {
    let p = Kit::default().pieces[HAT];
    let mut d = Design::from_piece(p);
    let lower = d.face_mut(true);
    *lower = Template::Wave.face();
    lower.outline.waves = 16;
    let s = Request::new(HAT, p, d).solve(&|| false).unwrap();
    let c = s.contacts(0.);
    assert!((c.air_gap_mm - 0.85).abs() < 0.01);
    for j in c.points {
        assert!((s.rim[j].height_mm - c.seat_mm).abs() < 0.001);
    }
    let tilt = s.contacts(1.8);
    assert!(tilt.seat_mm > c.seat_mm && tilt.seat_mm < c.seat_mm + 0.3);
    assert_eq!(tilt.air_gap_mm, c.air_gap_mm);
}

#[test]
fn stick_loads_the_top_before_the_bottom_and_rocks_the_pair_into_contact() {
    let p = Kit::default().pieces[HAT];
    for (mut p, mut v) in [(p, Voice::new(HAT, p)), on_blank(HAT, Template::Vent)] {
        let lower = |v: &Voice| {
            (1..PARTS)
                .step_by(2)
                .map(|k| v.bank.motion_squared(k))
                .sum::<f32>()
        };
        for open in [1., 0.5] {
            v.retire();
            p.open = open;
            v.configure(p);
            v.hit(p, 0.8, 0.86, 0.);
            v.impact(p);
            assert_eq!(lower(&v), 0.);
            let mut transmitted = 0_f32;
            let mut swing = 0_f32;
            for _ in 0..2400 {
                v.frame(p, 0.);
                swing = swing.max(v.hands.pivot.x[0].abs());
                transmitted = transmitted.max(lower(&v));
            }
            assert!(swing > 0.);
            assert_eq!(v.wash.rim_radiation > 0., open < 1.);
            assert_eq!(transmitted > 0., open < 1., "{open} {transmitted}");
        }
    }
}

#[test]
fn rim_work_matches_the_energy_removed_from_the_two_plates_and_clutch() {
    let (_, mut v) = on_blank(HAT, Template::Wave);
    let energy = |v: &Voice| {
        let bending: f32 = (0..6)
            .map(|k| v.bank.y.norm_squared(k) / v.bank.inverse_mass[k])
            .sum();
        0.5 * (bending + dot(v.hands.pivot.y, v.hands.pivot.y))
    };
    for sector in &v.rim_contact.sectors {
        v.hands.pivot.x = sector.arm.map(|x| x * 0.05);
        v.hands.pivot.y = sector.arm.map(|x| x * 0.1);
        v.bank.y.clear(6);
        let initial = energy(&v);
        let loss = sector.collide(&v.modes, &mut v.bank, &mut v.hands.pivot, 0., 0.);
        assert!(loss > 0.);
        assert!((energy(&v) + loss - initial).abs() < 2e-6 * initial);
        // Nonzero unresolved displacement cannot supply a closing speed.
        v.bank.y.clear(6);
        v.hands.pivot.y = [0.; 2];
        assert_eq!(
            sector.collide(&v.modes, &mut v.bank, &mut v.hands.pivot, 0., 1.),
            0.
        );
        assert_eq!(energy(&v), 0.);
    }
}

#[test]
fn unpowered_collisions_with_a_flat_vented_lower_plate_transfer_but_cannot_add_energy() {
    let (mut p, mut v) = on_blank(HAT, Template::Vent);
    p.open = 0.;
    v.configure(p);
    let s = v.construction.as_ref().unwrap();
    assert!(s.bottom.as_ref().unwrap().profile.bell == 0.);
    assert_ne!(v.bank.inverse_mass[0], v.bank.inverse_mass[1]);
    let energy = |v: &Voice| {
        let pivot = &v.hands.pivot;
        dot(pivot.x, pivot.x)
            + dot(pivot.y, pivot.y)
            + (0..6)
                .map(|k| v.bank.y.norm_squared(k) / v.bank.inverse_mass[k])
                .sum::<f32>()
    };
    for j in 0..SECTORS {
        v.noise = j as u32;
        for i in 0..3 {
            let q = v.rim_contact.sectors[j].basis[i];
            v.bank
                .x
                .set(i * 2, q.map(|x| x * 0.001 * TAU * v.modes[i * 2].hz));
            v.bank.y.set(i * 2, q);
            v.bank.y.set(i * 2 + 1, [0.; 2]);
        }
        let e0 = energy(&v);
        v.hat_contact(p);
        assert!(energy(&v) < e0);
        assert!((0..3).any(|i| v.bank.y.norm_squared(2 * i + 1) > 1e-15));
    }
    for gap in [1., 0.85, 0.5, 0.05, 0., 0.9] {
        v.pedal(p.open, gap, 0.8);
        p.open = gap;
        v.configure(p);
        v.hit(p, 0.88, 0.91, gap);
        for _ in 0..2304 {
            let y = v.frame(p, 0.);
            assert!(dot(y, y) < 100.);
        }
    }
}

#[test]
fn vented_wash_uses_one_decaying_return_network_and_leaves_no_sound_after_reset() {
    let (p, mut v) = on_blank(SPLASH, Template::Six);
    let scatter = v.wash.scatter.as_mut().unwrap();
    assert!(scatter.opening > 0.5 && scatter.path.iter().all(|&d| d > 0));
    let mut energy = 0.;
    for i in 0..(PATH_BUFFER * 12) {
        let a = if i == 0 { 1. } else { 0. };
        let y = scatter.diffuse(0, [a; 4], 0., 0., 1., 0.);
        assert!(y.iter().all(|x| x.is_finite()));
        energy += y.iter().map(|x| x * x).sum::<f32>();
    }
    assert!(energy > 0.);
    assert!(scatter.memory.iter().flatten().all(|x| x.abs() < 1e-4));
    v.hit(p, 0.74, 0.8, 0.1);
    for _ in 0..500 {
        v.frame(p, 0.);
    }
    v.wash.rest();
    for _ in 0..PATH_BUFFER * 2 {
        assert_eq!(v.wash.frame(0., 0.5, 1., 1., 5234, 0.), 0.);
    }
    // The analytical drilled plate has no resolved transit paths.
    let mut drilled = p;
    drilled.holes = 1;
    v.install(None, drilled);
    assert_eq!(v.wash.scatter.as_ref().unwrap().path, [0; 4]);
}

#[test]
fn worked_ride_spreads_the_bow_attack_without_retuning_the_bell() {
    let (p, blank) = on_blank(RIDE, Template::Plain);
    for r in [0.1, 0.61] {
        let mut v = blank.clone();
        let mut dry = blank.clone();
        dry.wash.bow_spread = 0.;
        dry.wash.scatter.as_mut().unwrap().pulse_loss = 0.9975;
        for voice in [&mut v, &mut dry] {
            voice.hit(p, r, 0.76, 0.28);
        }
        let mut power = [[0.; 2]; 2];
        let mut distant = [0.; 2];
        for i in 0..4800 {
            let [a, b] = [v.frame(p, 0.), dry.frame(p, 0.)];
            assert_eq!(a[0], b[0]);
            if r < p.plate.bell {
                assert_eq!(a, b);
            }
            let t = usize::from(i >= 144);
            // A spot mic hears the local pressure. The far field sees
            // less of that short-wave energy, even on the same strike.
            power[0][t] += (v.local[0] + a[1]).powi(2);
            power[1][t] += (dry.local[0] + b[1]).powi(2);
            distant[0] += a[1].powi(2);
            distant[1] += b[1].powi(2);
        }
        if r > p.plate.bell {
            let [wet, hard] = power.map(|[click, wave]| click / wave);
            assert!(wet < 0.8 * hard, "{power:?}");
            assert!(distant[0] < distant[1]);
        }
    }
}

#[test]
fn pedal_retains_motion_and_converges_to_the_mounted_response() {
    let p = Kit::default().pieces[HAT];
    for (mut p, mut v) in [(p, Voice::new(HAT, p)), on_blank(HAT, Template::Vent)] {
        v.hit(p, 0.88, 0.87, 0.32);
        for _ in 0..128 {
            v.frame(p, 0.);
        }
        for (gap, frames) in [(1., 13), (0.04, 48), (0.8, 52), (0., 62)] {
            p.open = gap;
            check_pedal_step(&mut v, p, frames);
        }
    }
}

fn check_pedal_step(v: &mut Voice, p: Piece, frames: usize) {
    let before = v.field();
    let previous = v.bank.radiation;
    let mut reference = v.clone();
    reference.configure(p);
    v.aperture(p);
    assert_eq!(v.wash.grazing, reference.wash.grazing);
    assert_eq!(before, v.field());
    assert_eq!(previous, v.bank.radiation);
    for (a, b) in v.modes.iter().zip(reference.modes) {
        assert_eq!(a.loss, b.loss);
        assert_eq!(a.weight, b.weight);
    }
    for j in 0..frames {
        v.frame(p, 0.);
        if j == 0 {
            for (k, &old) in previous.iter().enumerate() {
                let final_gain = reference.bank.radiation[k];
                assert!((v.bank.radiation[k] - old).abs() <= (final_gain - old).abs() / 47. + 1e-6);
            }
        }
    }
    if frames >= 48 {
        assert_eq!(v.bank.radiation, reference.bank.radiation);
        for k in 0..PARTS {
            assert_eq!(v.bank.mic.pair(k), reference.bank.mic.pair(k));
            assert_eq!(v.bank.under.pair(k), reference.bank.under.pair(k));
        }
    }
}

#[test]
fn moving_plate_redirects_returns_without_adding_energy() {
    let energy = |v: [f32; 4]| v.iter().map(|x| x * x).sum::<f32>();
    let waves = [0.31, -0.8, 0.12, 0.55];
    for motion in [-2., -0.16, 0., 0.07, 0.19, 1.] {
        let split = PlateScatter::redirect(waves, motion);
        assert!((energy(split) - energy(waves)).abs() < 3e-7);
        for (input, output) in waves
            .into_iter()
            .zip(PlateScatter::redirect(split, -motion))
        {
            assert!((input - output).abs() < 2e-7);
        }
    }
}

#[test]
fn free_hat_bow_waves_follow_the_tip_and_damp_on_closure() {
    let (mut p, mut open) = on_blank(HAT, Template::Plain);
    p.open = 1.;
    open.aperture(p);
    let waves = |v: &Voice| {
        v.wash
            .scatter
            .as_ref()
            .unwrap()
            .treble
            .map(|m| [m.x[0], m.y[0]])
    };
    let energy = |v: &Voice| waves(v).into_iter().flatten().map(|x| x * x).sum::<f32>();
    let mut inner = open.clone();
    for (v, r) in [(&mut open, 0.79), (&mut inner, 0.34)] {
        v.hit(p, r, 0.73, 0.);
        for _ in 0..1920 {
            v.frame(p, 0.);
        }
        assert!(energy(v) > 0.);
    }
    assert_ne!(waves(&open), waves(&inner));
    let mut closed = open.clone();
    let clamped = Piece { open: 0., ..p };
    closed.aperture(clamped);
    assert_eq!(waves(&closed), waves(&open));
    for _ in 0..4800 {
        open.frame(p, 0.);
        closed.frame(clamped, 0.);
    }
    assert!(energy(&closed) < 0.1 * energy(&open));
    open.wash.rest();
    assert_eq!(energy(&open), 0.);
}

#[test]
fn ride_contact_scattering_preserves_energy_and_skips_missing_neighbours() {
    let (_, mut v) = on_blank(RIDE, Template::Plain);
    let path = v.wash.scatter.as_mut().unwrap();
    let mut patch = [0.; CONTACT_WAVES];
    patch[CONTACT_BANDS] = 1.;
    path.excite_treble(0.1, patch);
    // A negative projection alone must start and retain the wave.
    assert!(path.ringing && path.treble[CONTACT_BANDS].y[0] < 0.);
    let energy = |s: &PlateScatter| s.treble.iter().map(|m| m.y[0].powi(2)).sum::<f32>();
    let initial = energy(path);
    path.scatter_contact(0.2);
    assert!(path.treble[0].y[0] > 0.);
    assert!((energy(path) / initial - 1.).abs() < 1e-6);
    path.scatter_contact(-0.2);
    assert!(path.treble[0].y[0].abs() < 1e-6);
    path.treble[CONTACT_BANDS + 1] = Resonator::default();
    path.treble[1].y[0] = 0.25;
    path.scatter_contact(0.2);
    assert_eq!(path.treble[1].y[0], 0.25);
    assert_eq!(path.treble[CONTACT_BANDS + 1].y[0], 0.);
}

#[test]
fn solved_cup_launches_waves_without_bow_noise_and_clears_them_at_rest() {
    let (p, mut v) = on_blank(RIDE, Template::Plain);
    v.hit(p, 0.1, 0.73, 0.);
    for _ in 0..1920 {
        v.frame(p, 0.);
    }
    let path = v.wash.scatter.as_ref().unwrap();
    assert!(path.memory.iter().flatten().any(|x| x.abs() > 1e-5));
    assert_ne!(path.bend, 0.);
    assert!(path.ringing && path.cup_ringing);
    assert!(
        path.treble
            .iter()
            .all(|m| m.x[0].abs() + m.y[0].abs() > 1e-8)
    );
    v.wash.rest();
    let path = v.wash.scatter.as_ref().unwrap();
    assert!(!path.ringing && !path.cup_ringing);
    assert!(path.treble.iter().all(|m| m.x == [0.; 2] && m.y == [0.; 2]));
    assert_eq!(path.packet, [0.; 2]);
    assert_eq!([path.drive, path.bend], [0.; 2]);
    assert!(path.memory.iter().flatten().all(|x| *x == 0.));
}

#[test]
fn solved_ride_keeps_the_short_wave_load_on_each_tip_and_off_the_edge() {
    let (p, mut v) = on_blank(RIDE, Template::Plain);
    for (r, ringing) in [(0.62, true), (0.99, false)] {
        let mut bow = v.clone();
        bow.hit(p, r, 0.8, 0.);
        for _ in 0..256 {
            bow.frame(p, 0.);
        }
        let path = bow.wash.scatter.as_ref().unwrap();
        assert_eq!(path.ringing, ringing);
        assert!(!path.cup_ringing);
    }
    v.hit(p, 0.10, 0.6, 0.);
    let first = v.hands.points[0].plate.treble;
    let cup = v.hands.points[0].plate.cup;
    v.hit(p, 0.18, 0.6, 0.);
    let second = v.hands.points[0].plate.treble;
    assert!(v.hands.points[0].plate.cup < cup);
    assert!(
        v.hands.points[1..]
            .iter()
            .any(|h| h.plate.treble == first && h.plate.cup == cup)
    );
    assert_ne!(first[0] / first[1], second[0] / second[1]);
    for _ in 0..256 {
        v.frame(p, 0.);
    }
    let state = v.wash.scatter.as_ref().unwrap().treble.map(|m| m.y);
    let mut revised = v.clone();
    revised.wash.rest();
    v.retune(&mut revised, p);
    assert_eq!(v.wash.scatter.as_ref().unwrap().treble.map(|m| m.y), state);
}

#[test]
fn bell_texture_tracks_only_the_admitted_part_of_each_contact() {
    let (p, mut v) = on_blank(RIDE, Template::Plain);
    v.hit(p, 0.12, 0.85, 0.);
    let bell = v.hands.points[0].plate;
    assert!(bell.cup > 0.);
    v.hit(p, 0.64, 0.82, 1.);
    let bow = v.hands.points[0].plate;
    assert_eq!(bow.cup, 0.);
    v.plate_contact(p, 0.25, bow);
    let prior = v.attack;
    assert!(prior > 0. && prior < 2.);
    v.plate_contact(p, 10., bell);
    assert_eq!(v.attack, 2.);
    let share = (2. - prior) * bell.cup;
    assert_eq!(v.wash.cup_tip, share);
    v.plate_contact(p, 1., bell);
    v.low = 1.;
    let texture = v.strike_texture(0.);
    assert_eq!(v.wash.cup_tip, share * v.attack_decay);
    assert_eq!(texture, (v.attack - v.wash.cup_tip) * 0.45);
    v.plate_contact(p, 1., bow);
    assert_eq!(v.wash.cup_tip, share * v.attack_decay);
    v.wash.rest();
    assert_eq!(v.wash.cup_tip, 0.);
}

#[test]
fn a_bow_hit_leaves_the_ringing_cup_in_motion_without_loading_it_again() {
    let (p, mut struck) = on_blank(RIDE, Template::Plain);
    struck.hit(p, 0.12, 0.85, 0.);
    for _ in 0..4800 {
        struck.frame(p, 0.);
    }
    let mut free = struck.clone();
    struck.hit(p, 0.64, 0.82, 1.);
    assert_eq!(
        struck.hands.points[0].plate.treble[CUP_START..],
        [0.; CONTACT_BANDS]
    );
    for _ in 0..512 {
        struck.frame(p, 0.);
        free.frame(p, 0.);
    }
    let cup = |v: &Voice| {
        let path = v.wash.scatter.as_ref().unwrap();
        assert!(path.cup_ringing);
        std::array::from_fn::<_, CONTACT_BANDS, _>(|i| path.treble[CUP_START + i].y[0])
    };
    assert_ne!(cup(&free), [0.; CONTACT_BANDS]);
    assert_eq!(cup(&struck), cup(&free));
}

#[test]
fn flat_ride_treble_follows_the_bow_without_a_bell_radius() {
    let p = Kit::default().pieces[RIDE];
    let mut d = Design::from_piece(p);
    d.top.flat = true;
    let s = Request::new(RIDE, p, d).solve(&|| false).unwrap();
    let p = s.voicing(p);
    assert_eq!(p.plate.bell, 0.);
    let mut v = Voice::new(RIDE, p);
    v.install(Some(Arc::new(s)), p);
    let [inner, outer] = [0.36, 0.65].map(|r| {
        v.hit(p, r, 0.7, 0.);
        let patch = v.hands.points[0].plate.treble;
        assert!(patch[..CUP_START].iter().all(|x| x.is_finite() && *x > 0.));
        assert_eq!(patch[CUP_START..], [0.; CONTACT_BANDS]);
        assert_eq!(v.hands.points[0].plate.cup, 0.);
        for _ in 0..512 {
            assert!(v.frame(p, 0.).into_iter().all(f32::is_finite));
        }
        patch
    });
    assert_ne!(inner, outer);
}

#[test]
fn clamping_a_ringing_hat_retires_the_moving_reflections_in_both_banks() {
    let p = Kit::default().pieces[HAT];
    for (mut p, mut v) in [(p, Voice::new(HAT, p)), on_blank(HAT, Template::Plain)] {
        p.open = 1.;
        v.aperture(p);
        v.hit(p, 0.77, 0.73, 0.);
        for _ in 0..1920 {
            v.frame(p, 0.);
        }
        let path = v.wash.scatter.as_ref().unwrap();
        let motion = path.bend;
        assert!(motion.abs() > 1e-6);
        p.open = 0.;
        v.aperture(p);
        v.frame(p, 0.);
        let path = v.wash.scatter.as_ref().unwrap();
        assert!(path.bend.abs() < motion.abs() && path.bend != 0.);
        assert!(path.memory.iter().flatten().any(|x| x.abs() > 1e-6));
        for _ in 0..4096 {
            v.frame(p, 0.);
        }
        assert_eq!(v.wash.scatter.as_ref().unwrap().bend, 0.);
    }
}

#[test]
fn solid_edge_returns_follow_plate_motion_and_release_the_short_waves() {
    for id in [CRASH, SPLASH, CHINA] {
        let (p, mut voice) = on_blank(id, Template::Plain);
        voice.hit(p, 0.83, 0.8, 0.1);
        for _ in 0..4096 {
            voice.frame(p, 0.);
        }
        let path = voice.wash.scatter.as_ref().unwrap();
        assert!(path.path.iter().all(|&n| n > 0));
        assert_ne!(path.bend, 0.);
        assert!(path.memory.iter().flatten().any(|v| v.abs() > 1e-4));
        let mut straight = path.clone();
        let mut rocking = path.clone();
        straight.bend = 0.;
        let gains = [1., 1., 0., 0.];
        let a = straight.diffuse(123, gains, 0., 0., 1., 0.);
        let b = rocking.diffuse(123, gains, 0., 0., 1., 0.1);
        assert_ne!(a[..2], b[..2]);
        // Even if slow waves are still circulating, they cannot
        // replenish an exhausted fast band through the mixer.
        assert_eq!(b[2..], [0., 0.]);
        voice.wash.rest();
        let path = voice.wash.scatter.as_ref().unwrap();
        assert_eq!(path.bend, 0.);
        assert!(path.memory.iter().flatten().all(|v| *v == 0.));
    }
}

#[test]
fn grazing_hat_settles_faster_as_it_quiets_and_releases_on_a_second_hit() {
    let p = Piece {
        open: 0.5,
        ..Kit::default().pieces[HAT]
    };
    let mut v = Voice::new(HAT, p);
    v.hit(p, 0.64, 0.73, 0.);
    let mut envelope = [0.; 8];
    for level in &mut envelope {
        for _ in 0..3840 {
            v.frame(p, 0.);
        }
        *level = v.wash.hat_ring;
    }
    let early = envelope[1] / envelope[0];
    let late = envelope[7] / envelope[6];
    assert!(
        early < 1. && late > 0. && late < 0.85 * early,
        "{envelope:?}"
    );
    let settled = v.damping(p, 0.);
    v.hit(p, 0.64, 0.73, 0.);
    for _ in 0..480 {
        v.frame(p, 0.);
    }
    assert!(v.damping(p, 0.) > settled);
}

#[test]
fn edge_scattering_opens_with_strike_energy_without_rescaling_the_tail() {
    for id in [CRASH, SPLASH, CHINA] {
        let p = Kit::default().pieces[id];
        let mut v = Voice::new(id, p);
        let mut balance = |velocity, residual| {
            v.rasp = residual;
            v.plate_excitation(p, 0.9, velocity, 1.);
            assert_eq!(v.rasp, residual);
            let [_, slow, bright] = v.hands.points[0].plate.excitation;
            bright / slow
        };
        let light = balance(0.4, 0.);
        let repeated = balance(0.4, 1.);
        let hard = balance(0.9, 0.);
        assert!(light > 0. && repeated > light);
        assert!(hard > 2. * light, "{id}: {light} vs {hard}");
    }
}

#[test]
fn china_flange_loses_more_wash_per_cycle_at_high_motion() {
    let (p, solved) = on_blank(CHINA, Template::Plain);
    for mut voice in [Voice::new(CHINA, p), solved] {
        let mut retention = |level| {
            voice.wash.rest();
            voice.rasp = level;
            for _ in 0..4800 {
                voice.metal_detail(p, 0., 0., 0., 1.);
            }
            voice.rasp / level
        };
        let quiet = retention(0.02);
        let loud = retention(1.);
        assert!(quiet < 1. && loud > 0. && quiet > 1.02 * loud);
    }
    let flat = Piece {
        plate: Plate { lip: 0., ..p.plate },
        ..p
    };
    assert_eq!(Voice::new(CHINA, flat).wash.edge_loss, 0.);
}

#[test]
fn splash_scatter_rotates_free_disc_pairs_but_never_the_axisymmetric_modes() {
    let p = Kit::default().pieces[SPLASH];
    let mut v = Voice::new(SPLASH, p);
    assert!(v.wash.dispersion > 1.5);
    // Start at zero displacement to isolate angular exchange from the
    // separate displacement-driven transfer to higher frequencies.
    v.moving = PARTS;
    v.noise = 947;
    for k in 0..PARTS {
        v.bank.y.set(k, [0.2, 0.]);
    }
    v.scatter(p);
    let mut rotated = 0;
    for k in 0..PARTS {
        let single = surface::radial(SPLASH, k, 1.).0 == 0;
        if single || v.modes[k].weight == 0. {
            assert_eq!(v.bank.y.pair(k), [0.2, 0.]);
        } else {
            assert!((v.bank.y.norm_squared(k) - 0.04).abs() < 2e-8);
            rotated += usize::from(v.bank.y.second[k].abs() > 0.001);
        }
    }
    assert!(rotated > 1);
    v.configure(Piece { holes: 1, ..p });
    let prior = v.bank.y.second;
    v.scatter(Piece { holes: 1, ..p });
    assert_eq!(v.bank.y.second, prior);
}

#[test]
fn angular_exchange_depends_on_motion_and_preserves_each_solved_pairs_energy() {
    let (_, mut v) = on_blank(SPLASH, Template::Plain);
    let s = v.construction.as_ref().unwrap();
    let paths = v.wash.scatter.as_ref().unwrap();
    let pair = s.families.iter().position(|f| f.order > 0).unwrap();
    let single = s
        .families
        .iter()
        .position(|f| f.order == 0 && f.hz > 0.)
        .unwrap();
    let mut deflect = |level: f32, freedom: f32| {
        v.bank.y.set(pair, [level, 0.]);
        v.bank.y.set(single, [level, 0.]);
        v.bank.x.set(pair, [level, -level]);
        paths.turn_pairs(&mut v.bank, PARTS, 947, freedom);
        assert_eq!(v.bank.x.pair(pair), [level, -level]);
        assert_eq!(v.bank.y.pair(single), [level, 0.]);
        assert!((v.bank.y.norm_squared(pair) / level.powi(2) - 1.).abs() < 3e-7);
        v.bank.y.second[pair].abs() / level
    };
    assert_eq!(deflect(0.2, 0.), 0.);
    let active = deflect(0.2, 1.);
    assert!(active > 0.01 && deflect(1e-5, 1.) < active * 0.001);
    assert_eq!(active, deflect(0.2, 1.));
}

#[test]
fn free_hat_loses_short_waves_before_the_body_and_refreshes_them_on_a_new_hit() {
    let (mut p, mut v) = on_blank(HAT, Template::Plain);
    p.open = 1.;
    v.aperture(p);
    let window = |v: &mut Voice, frames: usize| {
        let mut energy = 0.;
        let mut treble = 0.;
        let mut last = v.frame(p, 0.)[1];
        for _ in 1..frames {
            let y = v.frame(p, 0.)[1];
            energy += y * y;
            treble += (y - last).powi(2);
            last = y;
        }
        (energy, treble / energy)
    };
    let [soft, hard] = [0.4, 1.].map(|velocity| {
        let mut hit = v.clone();
        hit.hit(p, 0.64, velocity, 0.);
        window(&mut hit, 1440).1
    });
    assert!(hard > soft, "soft {soft}, hard {hard}");
    v.hit(p, 0.64, 0.73, 0.);
    let (first, attack) = window(&mut v, 4800);
    window(&mut v, 33600);
    let (tail, late) = window(&mut v, 4800);
    v.hit(p, 0.64, 0.73, 0.);
    let (_, next) = window(&mut v, 4800);
    assert!(tail > first * 0.001 && tail < first * 0.3, "{tail} {first}");
    assert!(late < 0.8 * attack.min(next), "{attack} {late} {next}");
}

#[test]
fn overlapping_hat_tips_only_scatter_their_own_admitted_impulses() {
    let mut p = Kit::default().pieces[HAT];
    p.open = 0.;
    let mut v = Voice::new(HAT, p);
    v.hat_excitation(p, 0.6, 0.25, 0.);
    let mut soft = v.hands.points[0].plate;
    soft.excitation = [0., 0., 1.];
    v.hat_excitation(p, 0.6, 1., 0.);
    let mut hard = v.hands.points[0].plate;
    hard.excitation = soft.excitation;
    // The softer stick rebounds after the other hand has arrived.
    v.plate_contact(p, 1., hard);
    assert_eq!(v.wash.hat_edge, 0.);
    v.plate_contact(p, 1., soft);
    assert_eq!(v.wash.hat_ring, 1.5);
    assert_eq!(v.wash.hat_edge, 0.5 * 0.75_f32.powi(2));
    v.plate_contact(p, 1., soft);
    assert_eq!(v.wash.hat_edge, 0.5 * 0.75_f32.powi(2));
    v.wash.rest();
    assert_eq!(v.wash.hat_edge, 0.);
}

#[test]
fn closed_hat_steers_new_spray_away_from_long_waves_without_muting_the_tip() {
    let mut p = Kit::default().pieces[HAT];
    p.open = 0.;
    let mut v = Voice::new(HAT, p);
    v.plate_excitation(p, 0.6, 0.7, p.hardness());
    v.plate_contact(p, 0.5, v.hands.points[0].plate);
    // Compare launches before the first wave gets back to the stick.
    // Only the contact load differs. Keep the same rim pressure loss.
    let launch = |loaded: bool, second: f32| {
        let mut wash = v.wash.clone();
        if !loaded {
            wash.rim_drive = 0.;
        }
        let scatter = wash.scatter.as_ref().unwrap();
        assert!(scatter.path.iter().all(|&delay| delay > 1));
        [1., second].map(|x| {
            let pos = wash.scatter.as_ref().unwrap().head;
            wash.hat(x, 0., 1., &p, 0., 0.);
            wash.scatter.as_ref().unwrap().memory[pos][0]
        })
    };
    let free = launch(false, 1.);
    let slow = launch(true, 1.);
    let fast = launch(true, -1.);
    assert!(free[0] > 0.);
    assert_eq!(slow[0], free[0]);
    assert!(slow[1] > 0. && slow[1] < free[1]);
    assert!(fast[1].abs() > free[1]);
}

#[test]
fn releasing_then_reclosing_the_hat_cannot_recharge_old_scatter() {
    let mut p = Kit::default().pieces[HAT];
    p.open = 0.;
    let mut v = Voice::new(HAT, p);
    let soft = Blow {
        excitation: [0., 0., 1.],
        edge_scatter: 0.5,
        ..Blow::default()
    };
    v.plate_contact(p, 0.5, soft);
    assert!(v.wash.hat_edge > 0.);
    p.open = 1.;
    v.wash.configure(HAT, p);
    v.wash.hat(0., 0., 1., &p, 0., 0.);
    v.plate_contact(p, 0.5, soft);
    p.open = 0.;
    v.wash.configure(HAT, p);
    v.hat_excitation(p, 0.6, 0.1, 0.);
    v.wash.hat(1., 0., 1., &p, 0., 0.);
    assert!(v.wash.hat_ring > 0.);
    assert_eq!(v.wash.hat_edge, 0.);
}
