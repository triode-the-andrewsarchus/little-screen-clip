use super::*;

fn tap(pool: &mut Pool, bank: &mut Motion, shape: Pair, speed: f32) {
    pool.enter(bank, 1, None);
    let h = &mut pool.points[0];
    h.tip.set(0, shape);
    h.stick = Stick::new(0.78, speed, 0.016);
}

#[test]
fn collisions_share_the_surface_velocity_in_each_substep() {
    let p = Kit::default().pieces[SNARE];
    let mut bank = Motion::default();
    bank.inverse_mass[0] = 180.;
    let mut pair = Pool::default();
    tap(&mut pair, &mut bank, [1., 0.], 0.81);
    let mut one = pair.clone();
    let mut lone = bank.clone();
    tap(&mut pair, &mut bank, [1., 0.], 0.81);
    let mut single_momentum = 0.;
    let mut pair_momentum = 0.;
    for _ in 0..480 {
        single_momentum += one.step(&mut lone, 1, p, 0.)[0];
        let j = pair.step(&mut bank, 1, p, 0.);
        assert_eq!(j[0], j[1]);
        pair_momentum += j[0] + j[1];
    }
    // Two coincident impacts behave like a heavier stick, not like
    // twice the speed or two copies of one hit mixed together.
    assert!(pair_momentum > single_momentum);
    assert!(pair_momentum < 1.5 * single_momentum);
    let v = bank.y.first[0];
    let incoming = 7. * 0.81;
    let outgoing = pair.points[0].stick.speed;
    let before = 0.016 * incoming * incoming;
    let after = 0.016 * outgoing * outgoing + 0.5 * v * v / bank.inverse_mass[0];
    assert!((after / before - 1.).abs() < 0.001, "{before} -> {after}");
    assert!((v / 180. + 0.032 * (outgoing - incoming)).abs() < 2e-6);
}

#[test]
fn opposite_contacts_share_clutch_motion_and_cancel_their_torque() {
    let p = Kit::default().pieces[HAT];
    let mut bank = Motion::default();
    let mut pair = Pool::default();
    for arm in [1., -1.] {
        tap(&mut pair, &mut bank, [0.; 2], 0.7);
        pair.points[0].arm = [arm, 0.];
    }
    let coupling = Mobility::new(&bank, 1, &pair.points[..2], [0.5, 0.]);
    assert_eq!(coupling.speed[..2], [-0.5, 0.5]);
    assert_eq!(coupling.cross[0][1], -1.);
    for _ in 0..60 {
        let impulses = pair.step(&mut bank, 1, p, 0.);
        assert_eq!(impulses[0], impulses[1]);
        assert_eq!(pair.pivot.y, [0.; 2]);
    }
}

#[test]
fn off_axis_hits_are_reciprocal_and_do_not_depend_on_dispatch_order() {
    let p = Kit::default().pieces[SNARE];
    let mut bank = Motion::default();
    bank.inverse_mass[0] = 65.;
    let mut points = Pool::default();
    tap(&mut points, &mut bank, [0.5, -0.85], 0.66);
    tap(&mut points, &mut bank, [0.3, 0.64], 0.92);
    let mut reversed = points.clone();
    reversed.points.swap(0, 1);
    let mut other = bank.clone();
    let g = Mobility::new(&bank, 1, &points.points[..2], points.pivot.y);
    assert!(g.cross[0][1] < 0.);
    assert_eq!(g.cross[1][0], g.cross[0][1]);
    for _ in 0..480 {
        points.step(&mut bank, 1, p, 0.);
        reversed.step(&mut other, 1, p, 0.);
        for (a, b) in bank.y.pair(0).into_iter().zip(other.y.pair(0)) {
            assert!((a - b).abs() < 1e-5, "{a} {b}");
        }
    }
}

#[test]
fn another_hand_can_strike_while_a_buzz_is_still_pressed() {
    let p = Kit::default().pieces[SNARE];
    let mut v = Voice::new(SNARE, p);
    v.buzz(p, 0.13, 0.82, 0., surface::Buzz::Long);
    for _ in 0..1440 {
        v.frame(p, 0.);
    }
    let before = v.hands.points[0].stick.speed;
    let old = v.hands.points[0].tip.pair(1);
    v.hit(p, 0.73, 0.87, 1.4);
    assert_eq!(v.hands.used, 2);
    assert_eq!(v.hands.points[1].stick.speed, before);
    assert_eq!(v.hands.points[1].tip.pair(1), old);
    assert_ne!(v.hands.points[0].tip.pair(1), old);
    assert!(!v.pressed());
    let mut contacts = 0;
    for i in 0..8400 {
        let frame = v.frame(p, 0.);
        assert!(frame.iter().all(|s| s.is_finite()));
        if i > 480 && v.force > 0. {
            contacts += 1;
        }
    }
    assert!(contacts > 0);
    v.choke();
    assert!(v.hands.idle());
}

#[test]
fn two_feet_damp_distinct_patches_until_their_own_pedal_is_lifted() {
    let mut p = Kit::default().pieces[KICK];
    p.buried = true;
    let mut v = Voice::new(KICK, p);
    for angle in [0., PI] {
        v.hit(p, 0.2, 0.73, angle);
        for _ in 0..3000 {
            v.frame(p, 0.);
        }
    }
    assert_eq!(v.hands.used, 2);
    for h in &v.hands.points[..2] {
        assert!(h.foot.is_some());
        assert!(!h.stick.active());
        assert_ne!(h.deflection, 0.);
    }
    let held = v.hands.points[0].deflection;
    v.hit(p, 0.2, 0.83, 0.);
    assert_eq!(v.hands.used, 2);
    assert_eq!(v.hands.points[0].deflection, 0.);
    assert_eq!(v.hands.points[1].deflection, held);
    p.buried = false;
    v.frame(p, 0.);
    assert_eq!(v.hands.used, 1);
    assert!(v.hands.points[0].foot.is_none());
}

#[test]
fn overflow_preserves_incoming_momentum_without_synthesizing_another_voice() {
    let mut bank = Motion::default();
    bank.inverse_mass[0] = 65.;
    let mut points = Pool::default();
    for _ in 0..LIMIT {
        tap(&mut points, &mut bank, [1., 0.], 0.8);
    }
    assert_eq!(bank.y.first[0], 0.);
    tap(&mut points, &mut bank, [1., 0.], 0.8);
    assert_eq!(points.used, LIMIT);
    let expected = 0.8 * 7. / (65. + 1. / 0.016);
    assert!((bank.y.first[0] - 65. * expected).abs() < 1e-5);
}
