use super::super::{
    Kit,
    placement::{Bounds, SOUND_SPEED},
};
use super::*;

#[test]
fn reflection_uses_pressure_and_preserves_energy_accounting() {
    for material in Material::ALL {
        let alpha = material.absorption();
        let r = material.reflection();
        for b in 0..3 {
            let total = alpha[b] + r[b] * r[b];
            assert!(r[b] >= 0. && total <= 1.000001);
            if material != Material::Diffuser {
                assert!((total - 1.).abs() < 1e-6);
            }
        }
    }
    let mut t = Treatment::default();
    t.walls.fill(Material::Carpet);
    let b = Bounds::new(&Kit::default());
    let a = Point::new(1., 1., 1.);
    let ray = Ray::reflected(&b, a, a, Wall::Left, Some(Wall::Right)).unwrap();
    let pressure = t.pressure(ray);
    let air = t.pressure(Ray::direct(a, a + ray.departure * ray.distance));
    for i in 0..3 {
        assert!((pressure[i] / air[i] - (1. - Material::Carpet.absorption()[i])).abs() < 1e-6);
    }
    assert!(air[2] < air[1] && air[1] < air[0]);
}

#[test]
fn floor_bounce_produces_the_first_analytical_comb_null() {
    let b = Bounds::new(&Kit::default());
    let a = Point::new(2., 2., 0.8);
    let m = Point::new(2., 2., 2.);
    let direct = Ray::direct(a, m);
    let floor = Ray::reflected(&b, a, m, Wall::Floor, None).unwrap();
    let dt = (floor.distance - direct.distance) / SOUND_SPEED;
    assert!((dt - 0.00466472).abs() < 1e-7);
    assert!((0.5 / dt - 107.1875).abs() < 1e-3);
    assert!((1. / dt - 214.375).abs() < 1e-3);
}

#[test]
fn the_rug_uses_the_actual_bounce_including_a_two_wall_path() {
    let mut t = Treatment::default();
    let b = Bounds::new(&Kit::default());
    let a = Point::new(1., 1., 1.);
    let m = Point::new(4., 1., 2.);
    let floor = Ray::reflected(&b, a, m, Wall::Floor, None).unwrap();
    let other = Ray::reflected(&b, a, m, Wall::Ceiling, None).unwrap();
    let twice = Ray::reflected(&b, a, m, Wall::Floor, Some(Wall::Right)).unwrap();
    let bare = [floor, other, twice].map(|r| t.pressure(r));
    let p = floor.bounces[0].unwrap().point;
    assert!((p - Point::new(2., 1., 0.)).norm() < 0.00001);
    t.rug = Rug {
        enabled: true,
        centre: [2., 1.],
        size: [0.2; 2],
        ..Default::default()
    };
    assert!(t.pressure(floor)[2] < 0.72 * bare[0][2]);
    assert_eq!(t.pressure(other), bare[1]);
    assert_eq!(t.pressure(twice), bare[2]);
    let q = twice.bounces[0].unwrap().point;
    t.rug.centre = [q.x, q.y];
    assert!(t.pressure(twice)[2] < 0.72 * bare[2][2]);
    assert_eq!(t.pressure(floor), bare[0]);
}

#[test]
fn decay_uses_only_the_rug_area_inside_the_room_and_keeps_explicit_overrides() {
    let mut s = Room::studio();
    let a = s.decay();
    assert!((a.volume - 104.).abs() < 0.0001);
    assert!((a.free_path - 416. / 138.6).abs() < 0.0001);
    s.treatment.rug = Rug {
        enabled: true,
        size: [2.; 2],
        centre: [0.; 2],
        ..Default::default()
    };
    let corner = s.decay();
    s.treatment.rug.centre = [2.; 2];
    let center = s.decay();
    assert!(a.seconds[2] > corner.seconds[2] && corner.seconds[2] > center.seconds[2]);
    let floor = |d: Decay| d.faces[Wall::Floor as usize][2];
    assert!(((floor(center) - floor(a)) / (floor(corner) - floor(a)) - 4.).abs() < 1e-4);
    s.treatment.walls.fill(Material::Tile);
    let hard = s.decay();
    s.treatment.walls.fill(Material::Panel);
    assert!(hard.seconds[1] > 3. * s.decay().seconds[1]);
    s.rt60 = 1.2;
    let mut json = serde_json::to_value(s).unwrap();
    json.as_object_mut().unwrap().remove("treatment");
    let old: Room = serde_json::from_value(json).unwrap();
    assert!(!old.treatment.physical);
    assert_eq!(old.decay().seconds[1], s.rt60);
}

#[test]
fn studio_modes_have_the_expected_axial_frequencies_and_orthogonal_pickup() {
    use super::super::{Polar, placement::Geometry};
    let k = Kit {
        space: Room::studio(),
        ..Kit::default()
    };
    let g = Geometry::new(&k);
    let spectrum = k.space.spectrum();
    assert!((spectrum.schroeder - 112.57).abs() < 0.1);
    for (axis, expected) in [34.3, 26.3846, 53.59375].into_iter().enumerate() {
        let mut order = [0; 3];
        order[axis] = 1;
        let mode = spectrum.modes.iter().find(|m| m.order == order).unwrap();
        assert!((mode.frequency - expected).abs() < 0.001);
        let mut mic = g.room[0];
        mic.position = g.bounds.size * 0.5;
        mic.axis = Point::zeros();
        mic.axis[axis] = 1.;
        mic.pattern = Polar::Omni;
        assert!(mode.pickup(mic)[0].abs() < 1e-6);
        mic.pattern = Polar::Eight;
        assert!((mode.pickup(mic)[1] - 2_f32.sqrt()).abs() < 1e-5);
        mic.position[axis] = 0.;
        assert!(mode.pickup(mic)[1].abs() < 1e-6);
        assert!((mode.pressure(mic.position) - 2_f32.sqrt()).abs() < 1e-6);
        mic.position[axis] = g.bounds.size[axis];
        assert!((mode.pressure(mic.position) + 2_f32.sqrt()).abs() < 1e-6);
    }
}

#[test]
fn modal_lifetime_uses_the_walls_on_each_axis_and_local_rug_pressure() {
    let mut r = Room::default();
    let seconds = |room: &Room, order| {
        room.spectrum()
            .modes
            .iter()
            .find(|m| m.order == order)
            .unwrap()
            .seconds
    };
    let original = [seconds(&r, [1, 0, 0]), seconds(&r, [0, 0, 1])];
    r.treatment.walls[Wall::Floor as usize] = Material::Tile;
    assert_eq!(seconds(&r, [1, 0, 0]), original[0]);
    assert!(seconds(&r, [0, 0, 1]) > original[1]);
    r.treatment.rug.enabled = true;
    r.treatment.rug.size = [1., 3.];
    r.treatment.rug.centre = [2.5, 2.];
    let node = seconds(&r, [1, 0, 1]);
    let axial = seconds(&r, [0, 0, 1]);
    r.treatment.rug.centre[0] = 0.5;
    assert!(seconds(&r, [1, 0, 1]) < node);
    assert_eq!(seconds(&r, [0, 0, 1]), axial);
    r.treatment.physical = false;
    assert!(r.spectrum().modes.iter().all(|m| m.seconds == r.rt60));
}

#[test]
fn modal_budget_preserves_degenerate_families_and_excludes_dc() {
    let mut room = Room {
        width: 6.,
        depth: 6.,
        ceiling: 6.,
        ..Default::default()
    };
    room.treatment.walls = [Material::Tile; 6];
    for (quality, limit) in [
        (Quality::Live, 24),
        (Quality::Studio, 64),
        (Quality::Detailed, 128),
    ] {
        room.treatment.quality = quality;
        let s = room.spectrum();
        assert!(!s.modes.is_empty() && s.modes.len() <= limit);
        assert!(s.crossover > 0. && s.crossover <= s.schroeder);
        for m in &s.modes {
            let [x, y, z] = m.order;
            assert!(m.frequency > 0. && m.seconds.is_finite());
            assert!(s.modes.iter().any(|p| p.order == [z, x, y]));
        }
    }
}

#[test]
fn new_kits_use_the_loft_and_older_kits_keep_their_ceiling() {
    let kit = Kit::default();
    let studio = Room::studio();
    assert_eq!(kit.space.preset().unwrap().name, "Studio loft");
    assert_eq!(
        kit.space,
        Room {
            ceiling: 6.,
            ..studio
        }
    );
    assert!(kit.space.decay().seconds[2] > studio.decay().seconds[2]);
    let mut data = serde_json::to_value(kit).unwrap();
    data["space"].as_object_mut().unwrap().remove("ceiling");
    assert_eq!(
        serde_json::from_value::<Kit>(data.clone()).unwrap().space,
        studio
    );
    data.as_object_mut().unwrap().remove("space");
    assert_eq!(serde_json::from_value::<Kit>(data).unwrap().space, studio);
}

#[test]
fn rooms_fit_the_default_rig_and_remain_editable_after_round_trip() {
    use super::super::placement::Geometry;
    let kit = Kit::default();
    for p in Room::PRESETS {
        let mut k = Kit {
            space: p.room,
            ..kit
        };
        assert!(k.valid(), "{}", p.name);
        let g = Geometry::new(&k);
        let label = k.space.preset().unwrap().name;
        for mic in g.room {
            assert!(mic.limit.is_none(), "{label} · {:?}", mic.position);
        }
        let encoded = serde_json::to_string(&k).unwrap();
        let changed: Kit = serde_json::from_str(&encoded).unwrap();
        assert_eq!(changed.space, k.space);
        assert_eq!(changed.placement, kit.placement);
        k.space.width += 0.05;
        assert!(k.valid() && k.space.preset().is_none());
        assert_eq!(label, p.name);
    }
}

#[test]
fn treatment_and_dimensions_distinguish_the_room_choices() {
    let get = |name| {
        Room::PRESETS
            .into_iter()
            .find(|p| p.name == name)
            .unwrap()
            .room
    };
    let t = |name| get(name).decay().seconds[1];
    assert_eq!(t("Anechoic"), 0.);
    assert!(get("Anechoic").spectrum().modes.is_empty());
    assert!(get("Basement").treatment.rug.enabled);
    assert!(t("Booth") < t("Bedroom") && t("Bedroom") < t("Live room"));
    assert!(t("Vintage rock") > t("Studio"));
    let depth = |name| {
        get(name)
            .spectrum()
            .modes
            .into_iter()
            .find(|m| m.order == [0, 1, 0])
            .unwrap()
            .seconds
    };
    assert!((depth("Studio") - 1.257).abs() < 0.01);
    assert!((depth("Brick studio") - 5.017).abs() < 0.01);
    let s = get("Stairwell");
    assert!(s.height > 4. && s.ceiling > 2. * s.width);
    let first = s.spectrum().modes[0];
    assert_eq!(first.order, [0, 0, 1]);
}
