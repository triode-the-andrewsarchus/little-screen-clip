use super::*;

#[test]
fn all_templates_fit_and_match_their_advertised_counts() {
    for (_, items) in Template::GROUPS {
        for &(template, _) in items {
            let face = template.face();
            assert!(face.valid());
            for radius in [76.2, 203.2, 381.] {
                let sheet = face.resolve(radius);
                assert_eq!(sheet.rejected, 0, "{template:?} at {radius}");
                let n = sheet.cuts.len();
                match template {
                    Template::China51 => assert_eq!(n, 51),
                    Template::China64 => assert_eq!(n, 64),
                    Template::Uneven => assert_eq!(n, 18),
                    Template::Rays => assert_eq!(n, 24),
                    Template::Vintage => assert_eq!((n, sheet.symmetry), (8, 4)),
                    Template::Alternating => assert_eq!((n, sheet.symmetry), (10, 5)),
                    Template::Vent => assert!(n == 4 && face.flat),
                    Template::Practice => assert!(n > 2000 && sheet.open() > 0.22),
                    _ => {}
                }
            }
        }
    }
}

#[test]
fn silhouettes_agree_with_grid_intersections_and_tip_collisions() {
    for shape in [Shape::Circle, Shape::Ellipse, Shape::Capsule, Shape::Slot] {
        let bore = Cut {
            center: [0.52, 0.1],
            tool: Cutter {
                shape,
                width: 0.074,
                length: 0.24,
                angle: 0.72,
            },
        }
        .bore();
        let contour: Vec<_> = bore.vertices(512).collect();
        let length = contour
            .iter()
            .zip(contour.iter().cycle().skip(1))
            .map(|(a, b)| (a - b).norm())
            .sum::<f32>();
        assert!((length / bore.perimeter() - 1.).abs() < 0.0001);
        for y in -20..=20 {
            let a = bore.center + Pt::new(-0.5, y as f32 * 0.011);
            let line = Pt::new(1., 0.036);
            let interval = bore.interval(a, line);
            for k in 0..=201 {
                let t = k as f32 / 201.;
                let p = a + line * t;
                let hit = bore.contains(p);
                assert_eq!(interval.is_some_and(|(lo, hi)| t > lo && t < hi), hit);
                if hit {
                    assert!(!bore.contains(bore.lip(p)));
                }
            }
        }
        assert!(!bore.contains(bore.lip(bore.center)));
    }
}

#[test]
fn moving_a_generated_opening_only_detaches_that_opening() {
    let mut face = Template::Uneven.face();
    let initial = face.resolve(225.);
    let previous = initial.cuts[4].origin;
    let mut moved = initial.cuts[4].cut;
    moved.center = [0., 0.24];
    initial.clearance(&moved.bore(), Some(4)).unwrap();
    let id = face.replace(Some(previous), moved).unwrap();
    let next = face.resolve(225.);
    assert_eq!(next.cuts.len(), initial.cuts.len());
    assert_eq!(
        next.cuts[next.cut_at(Pt::from(moved.center)).unwrap()].origin,
        id
    );
    for entry in &initial.cuts {
        if entry.origin != previous {
            let index = next.cut_at(entry.bore.center).unwrap();
            assert_eq!(entry.cut, next.cuts[index].cut);
        }
    }
    face.remove(id);
    let text = serde_json::to_string(&face).unwrap();
    assert_eq!(serde_json::from_str::<Face>(&text).unwrap(), face);
    assert_eq!(face.resolve(225.).cuts.len(), 17);
}

#[test]
fn rejected_cuts_cannot_pierce_the_hub_edge_or_another_void() {
    let mut face = Template::Octagon.face();
    for x in [0., 0.97, 0.5, 0.56] {
        face.hand.push(Cut {
            center: [x, 0.],
            tool: Cutter::round(0.05),
        });
    }
    let sheet = face.resolve(205.);
    assert_eq!((sheet.cuts.len(), sheet.rejected), (1, 3));
    assert_eq!(sheet.nearest(1., 0.).0, (PI / 8.).cos());
    let (r, a) = sheet.nearest(0.5, 0.);
    assert!(sheet.metal(r * unit(a)));
}

#[test]
fn hammer_draw_is_repeatable_and_confined_to_solid_material() {
    let mut face = Template::Clusters.face();
    face.patterns = Template::Eight.face().patterns;
    let a = face.resolve(205.);
    let b = face.resolve(205.);
    assert_eq!(a.marks, b.marks);
    assert!(a.marks.len() > 100);
    assert!(a.marks.iter().all(|m| a.metal(Pt::from(m.center))));
    face.hammer.seed += 1;
    assert_ne!(a.marks, face.resolve(205.).marks);
}

#[test]
fn only_exact_patterns_get_cyclic_reduction() {
    let mut face = Template::Staggered.face();
    assert_eq!(face.resolve(180.).symmetry, 6);
    face.patterns[0].wander = 0.01;
    assert_eq!(face.resolve(180.).symmetry, 1);
    face.patterns[0].wander = 0.;
    face.patterns[0].omitted.insert(3);
    assert_eq!(face.resolve(180.).symmetry, 1);
    assert_eq!(Template::Plain.face().resolve(180.).symmetry, 0);
}

#[test]
fn a_seeded_tiny_bore_can_be_detached_and_the_tip_reaches_solid_metal() {
    let mut f = Face::default();
    let mut pattern = Pattern::ring(177, 0.91, 0.001);
    pattern.variation = 0.75;
    f.patterns.push(pattern);
    let sheet = f.resolve(180.);
    assert_eq!(sheet.rejected, 0);
    for punch in &sheet.cuts {
        let p = punch.bore.center;
        let (r, a) = sheet.nearest(p.norm(), p.y.atan2(p.x));
        assert!(sheet.metal(r * unit(a)));
        assert!(punch.cut.valid());
    }
    let c = &sheet.cuts[0];
    assert!(f.replace(Some(c.origin), c.cut).is_some());
}
