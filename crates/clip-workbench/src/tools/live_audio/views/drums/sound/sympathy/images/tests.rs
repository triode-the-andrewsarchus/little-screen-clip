use super::*;
use acoustics::Material;

fn pair() -> Kit {
    let mut k = Kit {
        present: (1 << KICK) | (1 << SNARE),
        coupling: 0.4,
        ..Kit::default()
    };
    k.space.treatment.quality = Quality::Live;
    k.space.treatment.reflected_coupling = true;
    k.space.treatment.walls = [Material::Concrete; 6];
    k.space.treatment.rug.enabled = false;
    k
}

#[test]
fn floor_image_is_reciprocal_and_a_rug_only_changes_a_path_it_intercepts() {
    let mut k = pair();
    let g = Geometry::new(&k);
    let mut net = Network::new(&k, &g, &Plates::default(), None);
    assert_eq!(net.returns.len(), 1);
    let image = net.returns[0].image;
    let [there, back] = net.returns[0].links;
    assert!(there.gain < net.paths[SNARE][KICK].gain);
    assert_eq!(
        (there.delay, there.fraction, there.gain),
        (back.delay, back.fraction, back.gain)
    );
    assert_eq!(image.direction(0).departure, image.direction(1).arrival);
    let hit = image.ray.bounces[0].unwrap();
    assert_eq!(hit.wall, Wall::Floor);
    let floor = g.instruments[KICK].center.z + g.instruments[SNARE].center.z;
    let planar = (g.instruments[KICK].center - g.instruments[SNARE].center)
        .xy()
        .norm();
    assert!((there.delay as f32 + there.fraction - travel(planar.hypot(floor))).abs() < 1e-4);

    k.space.treatment.rug = acoustics::Rug {
        centre: [0., 0.],
        size: [0.6, 0.6],
        material: Material::Padded,
        enabled: true,
    };
    net.update(&k, &g, &Plates::default(), |_| None, 0, 0);
    assert_eq!(net.returns[0].links, [there, back]);
    k.space.treatment.rug.centre = [hit.point.x, hit.point.y];
    net.update(&k, &g, &Plates::default(), |_| None, 0, 0);
    assert!(net.returns[0].links[0].gain < there.gain);
    assert_ne!(net.returns[0].links[0].projection, there.projection);
    k.space.treatment.rug.enabled = false;
    k.space.treatment.walls[Wall::Floor as usize] = Material::Open;
    net.update(&k, &g, &Plates::default(), |_| None, 0, 0);
    assert!(net.returns.is_empty());
}

#[test]
fn reflected_kick_reaches_the_snare_after_flight_even_with_every_mic_bypassed() {
    let k = pair();
    let g = Geometry::new(&k);
    let path = selected(&k, &g)[0].ray;
    let delay = travel(path.distance).floor() as usize;
    let make = |kit| {
        Engine::new(
            Setup {
                kit,
                ..Default::default()
            },
            Default::default(),
        )
    };
    let mut a = make(k);
    let mut dry = k;
    dry.room = 0.;
    dry.overhead = 0.;
    dry.bleed = 0.;
    dry.ambience = Ambience::Balcony;
    for p in &mut dry.pieces {
        p.level = 0.;
        p.bottom = 0.;
    }
    let mut b = make(dry);
    b.state.play.bypass_mics = true;
    b.state.play.solo = 3;
    b.route(&mut scene::Cache::new(&b.state).initial(&b.state));
    dry.space.treatment.reflected_coupling = false;
    let mut direct = make(dry);
    for e in [&mut a, &mut b, &mut direct] {
        e.strike(KICK, 0.3, 0.91);
    }
    let mut first = None;
    let mut change = 0.;
    for n in 0..4800 {
        a.frame();
        b.frame();
        direct.frame();
        let sample = |e: &Engine| e.mics[SNARE].history.pressure(1);
        assert_eq!(sample(&a), sample(&b));
        let delta = sample(&b) - sample(&direct);
        if delta != 0. {
            first.get_or_insert(n);
        }
        change += delta.abs();
    }
    let arrival = first.unwrap();
    assert!(
        (delay..delay + 8).contains(&arrival),
        "{arrival} vs {delay}"
    );
    assert!(change > 1e-4, "integrated change {change}");
}

#[test]
fn ceiling_height_changes_the_path_to_a_cymbal_and_live_omits_it() {
    let mut k = pair();
    k.present = (1 << RIDE) | (1 << SNARE);
    k.space.treatment.walls = [Material::Open; 6];
    k.space.treatment.walls[Wall::Ceiling as usize] = Material::Tile;
    let paths = |k: &Kit| selected(k, &Geometry::new(k));
    assert!(paths(&k).is_empty());
    k.space.treatment.quality = Quality::Studio;
    let original = paths(&k)[0];
    k.space.ceiling -= 0.55;
    let low = paths(&k)[0];
    assert!(low.ray.distance < original.ray.distance && low.score > original.score);
    k.space.treatment.quality = Quality::Direct;
    assert!(paths(&k).is_empty());
}
