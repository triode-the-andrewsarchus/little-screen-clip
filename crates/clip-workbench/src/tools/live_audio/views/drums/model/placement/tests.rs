use super::*;

fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 2e-5, "{a} vs {b}");
}

#[test]
fn old_kits_retain_stage_layout_and_adopt_floor_referenced_stands() {
    let mut k = Kit::preset(8);
    k.positions.0[SNARE] = [0.19, 0.65];
    let mut json = serde_json::to_value(k).unwrap();
    json.as_object_mut().unwrap().remove("placement");
    let read: Kit = serde_json::from_value(json).unwrap();
    assert!(read == k);
    let g = Geometry::new(&read);
    near(g.overhead[0].position.z, 2.05);
    for (id, body) in g.instruments.iter().enumerate() {
        let [x, y] = g.bounds.stage(body.anchor);
        near(x, k.positions.0[id][0]);
        near(y, k.positions.0[id][1]);
    }
    k.placement.stands[3].height = Some(0.73);
    k.placement.stands[HAT].yaw = 38.;
    k.placement.bar_tilt = -18.;
    assert!(serde_json::from_slice::<Kit>(&serde_json::to_vec(&k).unwrap()).unwrap() == k);
    k.placement.kit_y = f32::NAN;
    assert!(!k.valid());
}

#[test]
fn attached_capsules_and_strike_points_rotate_with_the_heads() {
    let mut k = Kit::default();
    k.pieces[SNARE].radial = 0.66;
    k.pieces[SNARE].azimuth = 72.;
    k.pieces[SNARE].under.azimuth = Some(-34.);
    let mut reference = None;
    for (tilt, yaw) in [(0., 0.), (27., 35.), (-49., -108.), (90., 63.)] {
        k.placement.stands[SNARE] = Stand {
            height: Some(1.1),
            tilt,
            yaw,
        };
        let g = Geometry::new(&k);
        let body = g.instruments[SNARE];
        let positions = g.close[SNARE].map(|mic| {
            assert!(!mic.internal && mic.limit.is_none() && !body.contains(mic.position));
            near(mic.axis.norm(), 1.);
            (
                body.axes.local(mic.position - body.center),
                body.axes.local(mic.axis),
            )
        });
        for ((a, u), (b, v)) in positions
            .into_iter()
            .zip(*reference.get_or_insert(positions))
        {
            near((a - b).norm(), 0.);
            near((u - v).norm(), 0.);
        }
        let strike = body.axes.local(body.strike(0.87, 0.) - body.faces[0]);
        near(strike.x, 0.87 * body.radius);
        near(strike.z, 0.);
    }
}

#[test]
fn kick_stands_follow_radius_and_an_inside_capsule_stays_inside() {
    let mut k = Kit::default();
    for size in [16., 22., 26.] {
        k.pieces[KICK].size = size;
        k.pieces[KICK].inside = Some(0.1);
        k.pieces[KICK].radial = 1.;
        let g = Geometry::new(&k);
        let body = g.instruments[KICK];
        near(body.center.z, size * 0.0127 + 0.035);
        assert!(body.faces[0].y < body.faces[1].y);
        assert!(body.contains(g.close[KICK][0].position));
        assert!(!body.contains(g.close[KICK][1].position));
        near(
            (body.faces[0] - body.faces[1]).norm(),
            k.pieces[KICK].depth * 0.0254,
        );
    }
}

#[test]
fn low_tilted_drums_and_long_mic_stands_respect_all_six_boundaries() {
    let mut k = Kit::default();
    k.space.ceiling = 2.3;
    k.height = 250.;
    k.placement.kit_x = -6.;
    k.placement.kit_y = -2.;
    for (id, p) in k.pieces.iter_mut().enumerate() {
        k.placement.stands[id].height = Some(if metal(id) { 4. } else { 0. });
        k.placement.stands[id].tilt = if kind(id) == KICK { 89. } else { 35. };
        p.under.distance = 100.;
        p.close = 95.;
    }
    let g = Geometry::new(&k);
    let inside = |p: Point| (0..3).all(|n| p[n] > 0. && p[n] < g.bounds.size[n]);
    assert!(
        g.overhead
            .into_iter()
            .all(|m| m.limit.is_some() && inside(m.position))
    );
    for (id, ins) in g.instruments.iter().enumerate() {
        assert!(ins.limit.is_some());
        for face in ins.faces {
            for i in 0..128 {
                assert!(inside(face + ins.radius * ins.axes.radial(i as f32 * 0.05)));
            }
        }
        for m in g.close[id] {
            assert!(inside(m.position));
            assert!(m.internal || !ins.contains(m.position), "{id} {m:?}");
        }
    }
}

#[test]
fn floor_paths_reproduce_the_analytic_comb_and_an_oblique_capsule_response() {
    let bounds = Bounds::new(&Kit::default());
    let a = Point::new(2., 2., 0.8);
    let b = Point::new(2., 2., 2.);
    let direct = Ray::direct(a, b);
    let floor = Ray::reflected(&bounds, a, b, Wall::Floor, None).unwrap();
    near(direct.distance, 1.2);
    near(floor.distance, 2.8);
    let lag = floor.distance - direct.distance;
    near(milliseconds(lag), 4.664723);
    near(SOUND_SPEED / (2. * lag), 107.1875);
    let rotated = Capsule::new(&bounds, b, unit(Point::new(0.5, 0., -0.5)), Polar::Eight);
    near(floor.response(rotated), std::f32::consts::FRAC_1_SQRT_2);
    near(floor.departure.z, -1.);
    near(direct.departure.z, 1.);
    near(milliseconds(3.43), 10.);
}

#[test]
fn specular_paths_have_reciprocal_length_and_physical_bounce_order() {
    let g = Geometry::new(&Kit::default());
    let source = g.instruments[RIDE].anchor;
    let receiver = g.room[0].position;
    let mut count = 0;
    for a in Wall::ALL {
        for b in Wall::ALL {
            let Some(ray) = Ray::reflected(&g.bounds, source, receiver, a, Some(b)) else {
                continue;
            };
            count += 1;
            let reverse = Ray::reflected(&g.bounds, receiver, source, b, Some(a)).unwrap();
            near(reverse.distance, ray.distance);
            near((ray.departure - reverse.arrival).norm(), 0.);
            assert_eq!(ray.bounces.map(|b| b.unwrap().wall), [a, b]);
            let [p, q] = ray.bounces.map(|b| b.unwrap().point);
            near(
                (source - p).norm() + (q - p).norm() + (receiver - q).norm(),
                ray.distance,
            );
            assert!(ray.distance > Ray::direct(source, receiver).distance);
        }
    }
    assert_eq!(count, 18);
}

#[test]
fn equal_distance_placement_works_for_a_rotated_overhead_pair() {
    let mut kit = Kit::default();
    for angle in [0., 30., -76., 90., 150.] {
        kit.placement.bar_yaw = angle;
        for id in [KICK, SNARE] {
            kit.balance_overheads(id);
            let world = Geometry::new(&kit);
            let [l, r] = world
                .overhead
                .map(|mic| (mic.position - world.instruments[id].anchor).norm());
            near(l, r);
            assert!(!kit.align);
        }
    }
}

#[test]
fn a_source_at_the_room_centre_has_one_image_per_corner() {
    let room = Bounds::new(&Kit::default());
    let p = room.size * 0.5;
    let mut count = 0;
    for a in Wall::ALL {
        for b in Wall::ALL {
            if let Some(ray) = Ray::reflected(&room, p, p, a, Some(b)) {
                count += 1;
                near((ray.image_vector(ray.departure) + ray.arrival).norm(), 0.);
            }
        }
    }
    assert_eq!(count, 18);
}

#[test]
fn independent_stands_transfer_the_actual_bar_and_stay_put_when_kit_moves() {
    let mut k = Kit::preset(0);
    k.space = Room::PRESETS[0].room;
    k.set_overhead_height(3.2);
    k.placement.bar_tilt = 35.;
    k.placement.bar_yaw = -62.;
    k.placement.room_yaw = 172.;
    k.placement.room_angle = 106.;
    let g = Geometry::new(&k);
    assert_eq!(g.overhead[0].limit, Some(Limit::Surface(Wall::Ceiling)));
    Pair::Overheads.unlink(&mut k, &g);
    Pair::Room.unlink(&mut k, &g);
    k.placement.kit_x += 0.25;
    k.placement.kit_y += 0.15;
    assert!(k.valid());
    let read: Kit = serde_json::from_value(serde_json::to_value(k).unwrap()).unwrap();
    let moved = Geometry::new(&read);
    for (old, new) in g
        .overhead
        .into_iter()
        .chain(g.room)
        .zip(moved.overhead.into_iter().chain(moved.room))
    {
        near((old.axis - new.axis).norm(), 0.);
        assert_eq!(old.position, new.position);
        assert!(new.limit.is_none());
    }
    let target = Destination::Overhead(1);
    let position = Point::new(1., 1., 1.);
    target.move_to(&mut k, &moved, position);
    let g = Geometry::new(&k);
    assert_eq!(g.overhead[0], moved.overhead[0]);
    assert_eq!(g.overhead[1].position, position);
    k.balance_overheads(SNARE);
    let g = Geometry::new(&k);
    let [l, r] = g
        .overhead
        .map(|c| (g.instruments[SNARE].anchor - c.position).norm());
    near(l, r);
    assert!(k.valid());
}

#[test]
fn dragged_spots_round_trip_in_their_own_rotated_head_frames() {
    for (id, bottom, inside) in [
        (SNARE, true, false),
        (KICK, true, false),
        (KICK, false, true),
        (2, false, false),
    ] {
        let mut k = Kit::preset(0);
        k.placement.stands[id].yaw = -58.;
        if inside {
            k.pieces[id].inside = Some(0.4);
        }
        let g = Geometry::new(&k);
        let b = g.instruments[id];
        let wanted = b.faces[usize::from(bottom)]
            + b.axes.radial(1.6) * b.radius * 0.45
            + b.axes.normal * if bottom || inside { -0.126 } else { 0.126 };
        let d = Destination::Close(id, bottom);
        d.move_to(&mut k, &g, wanted);
        assert!(k.valid());
        let new = Geometry::new(&k);
        near((d.mic(&new).position - wanted).norm(), 0.);
        assert_eq!(
            new.close[id][usize::from(!bottom)],
            g.close[id][usize::from(!bottom)]
        );
        assert_eq!(d.mic(&new).internal, inside);
    }
}

#[test]
fn dragging_a_linked_capsule_moves_the_pair_without_changing_spread() {
    let mut k = Kit::preset(0);
    let g = Geometry::new(&k);
    let delta = Point::new(0.18, -0.12, 0.07);
    for d in [Destination::Overhead(1), Destination::Room(0)] {
        d.move_to(&mut k, &g, d.mic(&g).position + delta);
    }
    assert!(k.valid());
    let moved = Geometry::new(&k);
    for (old, new) in g
        .overhead
        .iter()
        .chain(&g.room)
        .zip(moved.overhead.iter().chain(&moved.room))
    {
        near((old.position + delta - new.position).norm(), 0.);
    }
}

#[test]
fn head_shadow_tracks_both_faces_under_rotation_and_disappears_outside_the_rim() {
    let mut k = Kit::default();
    for tilt in [0., 37., 90.] {
        k.placement.stands[SNARE].tilt = tilt;
        k.placement.stands[SNARE].yaw = 28.;
        let drum = Geometry::new(&k).instruments[SNARE];
        for bottom in [false, true] {
            let centre = drum.faces[usize::from(bottom)];
            let outward = if bottom {
                -drum.axes.normal
            } else {
                drum.axes.normal
            };
            let leg = |fraction| {
                let on_head = centre + drum.axes.right * (drum.radius * fraction);
                drum.head_detour(bottom, on_head - outward, on_head + outward * 0.08)
            };
            near(
                leg(0.),
                drum.radius.hypot(1.) + drum.radius.hypot(0.08) - 1.08,
            );
            assert!(leg(0.) > leg(0.7) && leg(0.7) > leg(0.99));
            near(leg(1.), 0.);
            near(leg(1.2), 0.);
            near(
                drum.head_detour(bottom, centre + outward, centre + outward * 0.08),
                0.,
            );
        }
    }
}
