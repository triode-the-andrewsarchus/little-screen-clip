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
    let mut s = Room::default();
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
