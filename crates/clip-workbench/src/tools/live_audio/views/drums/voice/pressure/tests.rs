use super::*;
use metalwork::{Design, Template};
use placement::Geometry;
use surface::construction::Request;

fn uniform(faces: usize) -> Footprint {
    Footprint(
        (0..faces)
            .map(|to| Patch {
                from: 0,
                to,
                samples: vec![[0., 1.]; SAMPLES],
            })
            .collect(),
    )
}

#[test]
fn uniform_pressure_obeys_the_bessel_disc_mean_and_cancels_opposed_lobes() {
    let p = Kit::default().pieces[ROTO];
    let receiver = Receiver::new(&Voice::new(ROTO, p), p);
    let field = uniform(1);
    let mut nulls = 0;
    for zone in &receiver.zones {
        let [x, y, v, w] = zone.integral(&field).load[0];
        assert_eq!([x, y], [0., 0.]);
        assert!(w.abs() < 1e-6);
        if zone.k == 0 {
            assert!((v - 0.43175).abs() < 0.004, "{v}");
        } else if surface::radial(ROTO, zone.k, 0.5).0 != 0 {
            assert!(v.abs() < 1e-6, "{} -> {v}", zone.k);
            nulls += 1;
        }
    }
    assert!(nulls >= 5);
}

#[test]
fn a_uniform_field_squeezes_matched_heads_without_translating_them() {
    let mut p = Kit::default().pieces[3];
    p.heads[1] = p.heads[0];
    p.edge[1] = p.edge[0];
    let voice = Voice::new(3, p);
    let listener = Receiver::new(&voice, p);
    let field = uniform(2);
    let normal = |k| {
        listener
            .zones
            .iter()
            .find(|z| z.k == k)
            .unwrap()
            .integral(&field)
            .load[0][2]
    };
    assert!(normal(0).abs() < 1e-5, "{}", normal(0));
    assert!(normal(14) > 0.56);
    assert!(
        listener
            .zones
            .iter()
            .all(|zone| voice.modes[zone.k].film > 0.)
    );
}

#[test]
fn oblique_pressure_rotates_the_diametric_pair_and_normal_incidence_cancels_it() {
    let kit = Kit::default();
    let g = Geometry::new(&kit);
    let p = kit.pieces[ROTO];
    let listener = Receiver::new(&Voice::new(ROTO, p), p);
    let z = listener.zones.iter().find(|z| z.k == 1).unwrap();
    let dst = &g.instruments[ROTO];
    let amplitudes = |offset| {
        let ray = Ray::direct(dst.center + offset, dst.center);
        let map = Footprint::new(dst, dst, ray, false, false);
        let [a, b, c, d] = z.integral(&map).load[0];
        [a.hypot(c), b.hypot(d)]
    };
    let up = dst.axes.normal * 0.4;
    let [x, y] = amplitudes(up + dst.axes.right * 0.4);
    let [yy, xx] = amplitudes(up + dst.axes.toward * 0.4);
    assert!(x > 0.01 && (x - xx).abs() < 1e-5);
    assert!(y < 1e-6 && yy < 1e-6);
    assert!(amplitudes(up).into_iter().all(|a| a < 1e-6));
}

#[test]
fn formed_asymmetric_metal_keeps_signed_mesh_overlap_and_two_distinct_axes() {
    let kit = Kit::default();
    let p = kit.pieces[CRASH];
    let g = Geometry::new(&kit);
    let mut design = Design::from_piece(p);
    design.top = Template::Uneven.face();
    let solution = Arc::new(Request::new(CRASH, p, design).solve(&|| false).unwrap());
    let p = solution.voicing(p);
    let voice = Voice::built(CRASH, p, Some(solution.clone()));
    let receiver = Receiver::new(&voice, p);
    let mut strongest = 0_f32;
    let mut split = false;
    let field = uniform(1);
    for z in &receiver.zones {
        let load = z.integral(&field).load[0];
        split |= z.wave_number[0] != z.wave_number[1];
        let mut mean = [0.; 2];
        for (i, q) in solution.grid.iter().enumerate().skip(SPOKES) {
            let r = (i / SPOKES) as f32 / RINGS as f32;
            let a = TAU * (i % SPOKES) as f32 / SPOKES as f32;
            if solution.top.sheet.metal(metalwork::unit(a) * r) {
                let weight = if r == 1. { 0.5 } else { r };
                for j in 0..2 {
                    mean[j] += weight * q[z.k][j];
                }
            }
        }
        for i in 0..2 {
            let exact = mean[i] * 2. / (SPOKES * RINGS) as f32;
            strongest = strongest.max(exact.abs());
            assert!((exact - load[i + 2]).abs() < 1e-5);
        }
    }
    assert!(strongest > 0.01 && split);
    let target = &g.instruments[CRASH];
    let align = |angle| {
        let offset = target.axes.normal * 0.2 + target.axes.radial(angle) * 0.35;
        let ray = Ray::direct(target.center + offset, target.center);
        receiver.project(&g.instruments[SNARE], target, ray, true, [1.; 3])
    };
    let mut changed = voice.clone();
    align(0.).excite(&mut changed, [1., 0.], [0.; 2]);
    assert!(
        changed.bank.motion_squared(0) > 0.
            || (1..PARTS).any(|k| changed.bank.motion_squared(k) > 0.)
    );
    assert_ne!(align(0.), align(0.7));
}

#[test]
fn paired_pressure_matches_ordered_scalar_for_toms_and_plates() {
    use fearless_simd::{Level, dispatch};
    let terms = std::array::from_fn(|j| Force {
        k: (j + 1) as u8,
        attack: 0.012 * j as f32,
        load: [1., -0.7]
            .map(|gain| std::array::from_fn(|i| gain * ((i + 4 * j) as f32 - 6.75) / 17.)),
    });
    let (modes, path) = Coupling { terms }.pack();
    for attack in [true, false] {
        let mut expected = [[0f32; 4]; RETAIN];
        let mut native = Incident::default();
        let mut baseline = Incident::default();
        for n in 0..37 {
            let p = (1.32 * n as f32).sin_cos().into();
            let t = (0.79 * n as f32).sin_cos().into();
            for (field, level) in [
                (&mut native, Level::new()),
                (&mut baseline, Level::baseline()),
            ] {
                if attack {
                    dispatch!(level, s => field.add::<true>(s, &modes, &path, p, t));
                } else {
                    dispatch!(level, s => field.add::<false>(s, &modes, &path, p, t));
                }
            }
            for (term, out) in terms.iter().zip(&mut expected) {
                let [a, b] = if attack {
                    [0, 1].map(|i| p[i] + t[i] * term.attack)
                } else {
                    p
                };
                for (lane, value) in out.iter_mut().enumerate() {
                    *value += term.load[0][lane] * a + term.load[1][lane] * b;
                }
            }
            for field in [&native, &baseline] {
                assert_eq!(field.0.as_flattened(), expected.as_flattened());
            }
        }
    }
}

#[test]
fn trimming_keeps_weak_radiators_that_receive_strong_forces() {
    let mut c = Coupling::default();
    let mut scores = [0.; RETAIN];
    scores[0] = 1.;
    c.terms[0].load[0][0] = 0.1;
    c.terms[6].load[0][0] = 1.;
    c.terms[12].load[0][0] = 0.0001;
    c.trim(scores);
    assert_eq!(c.terms[6].load[0][0], 1.);
    assert_eq!(c.terms[12].load, [[0.; 4]; 2]);
    assert_eq!(c.pack().0.pairs, 4);
}

#[test]
fn uniform_incidence_cannot_alias_a_crash_lobe_to_an_axisymmetric_force() {
    let p = Kit::default().pieces[CRASH];
    let receiver = Receiver::new(&Voice::new(CRASH, p), p);
    let field = uniform(1);
    let mut checked = 0;
    for z in receiver.zones {
        if surface::radial(CRASH, z.k, 0.5).0 > 0 {
            checked += 1;
            for force in z.integral(&field).load[0] {
                assert!(force.abs() < 2e-6, "{} {force}", z.k);
            }
        }
    }
    assert!(checked > 10);
}
