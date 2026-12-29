use super::*;

const BOARD: &str = include_str!("../../../../../docs/examples/diagrams/publishing.excalidraw");
const VIEW: Frame = [[-500., 1500.]; 2];

fn grab(scene: &Scene, start: Point, ids: &[&str]) -> Snapping {
    let gesture = Gesture::Move {
        start,
        current: start,
        ids: ids.iter().map(|s| s.to_string()).collect(),
    };
    Snapping {
        around: Around::capture(&gesture, scene, VIEW),
        ..Default::default()
    }
}

#[test]
fn move_snaps_the_whole_card_and_ignores_self_labels_and_clicks() {
    let scene = Scene::parse(BOARD).unwrap();
    let start = [400., 205.];
    let mut snap = grab(&scene, start, &["review"]);
    assert_eq!(snap.around.as_ref().unwrap().references.len(), 4);
    assert_eq!(snap.align([401., 205.], 1., false), [401., 205.]);
    assert!(snap.guides.iter().all(Option::is_none));
    let pt = [452., 41.];
    assert_eq!(snap.align(pt, 1., false), [447., 35.]);
    assert_eq!(snap.frame, [[410., 554.], [0., 86.]]);
    assert!(matches!(
        snap.guides[0].as_ref().unwrap().guide,
        Guide::Spaced { .. }
    ));
    assert!(matches!(
        snap.guides[1].as_ref().unwrap().guide,
        Guide::Aligned { .. }
    ));
    let Guide::Aligned { reference, .. } = snap.guides[1].as_ref().unwrap().guide else {
        unreachable!()
    };
    assert_eq!(reference, [0., 759.]);
    assert_eq!(snap.align(pt, 1., true), pt);
    assert!(snap.guides.iter().all(Option::is_none));
    assert_eq!(snap.align(pt, 2., false), pt);
}

#[test]
fn equal_gaps_use_both_ends_or_the_middle_only_in_the_same_row() {
    let gap = Gap {
        first: [0., 100.],
        second: [300., 400.],
        overlap: [0., 70.],
    };
    let around = Around {
        start: [0.; 2],
        offsets: [[0.; 2]; 2],
        references: vec![],
        gaps: [vec![gap], vec![]],
    };
    for (raw, goal) in [(-295., -300.), (146., 150.), (601., 600.)] {
        let mut frame = [[raw, raw + 100.], [20., 80.]];
        let nearest = around.nearest(0, frame, 8.).unwrap();
        assert_eq!(raw + nearest.delta, goal);
        let Guide::Spaced {
            segments: [a, b], ..
        } = nearest.guide
        else {
            panic!()
        };
        assert_eq!(a[1] - a[0], b[1] - b[0]);
        frame[1] = [75., 135.];
        assert!(around.nearest(0, frame, 8.).is_none());
    }
}

#[test]
fn moving_groups_use_one_outline_and_ignore_offscreen_targets() {
    let mut scene = Scene::parse(BOARD).unwrap();
    for item in &mut scene.items {
        if matches!(item.id.as_str(), "draft" | "pitch") {
            item.group = Some("cards".into());
        }
        if item.id == "title" {
            item.bounds.y = -2000.;
        }
    }
    let one = grab(&scene, [388., 190.], &["review"]).around.unwrap();
    assert_eq!(
        one.references,
        vec![[[0., 349.], [0., 86.]], [[615., 759.], [0., 86.]]]
    );
    let both = grab(&scene, [90., 40.], &["pitch", "draft"])
        .around
        .unwrap();
    assert_eq!(both.offsets, [[-90., 259.], [-40., 46.]]);
    assert_eq!(both.references.len(), 2);
}

#[test]
fn corner_respects_grab_offset_and_does_not_distort_an_image_or_a_pen_stroke() {
    let scene = Scene::parse(BOARD).unwrap();
    let b = scene
        .items
        .iter()
        .find(|i| i.id == "review")
        .unwrap()
        .bounds;
    let resizing = |proportional| Gesture::Resize {
        id: "review".into(),
        original: b,
        current: b,
        grip: resize::Grip::Corner {
            index: 1,
            proportional,
        },
        grab: [2., -3.],
    };
    let mut snap = Snapping {
        around: Around::capture(&resizing(false), &scene, VIEW),
        ..Default::default()
    };
    assert_eq!(snap.align([608., 87.], 1., false), [613., 89.]);
    assert!(Around::capture(&resizing(true), &scene, VIEW).is_none());
    let ink = Gesture::Draw {
        start: [0.; 2],
        current: [0.; 2],
        kind: Kind::Freedraw,
        points: vec![],
    };
    assert!(Around::capture(&ink, &scene, VIEW).is_none());
}

#[test]
fn rotated_outlines_meet_the_actual_tangent() {
    let mut item = Scene::parse(BOARD).unwrap().items.swap_remove(1);
    item.bounds.width = 100.;
    item.bounds.height = 100.;
    item.bounds.angle = std::f64::consts::FRAC_PI_4;
    for (kind, radius) in [
        (Kind::Rectangle, 50. * 2f64.sqrt()),
        (Kind::Ellipse, 50.),
        (Kind::Diamond, 50. / 2f64.sqrt()),
    ] {
        item.kind = kind;
        let frame = outline(&item).unwrap();
        for s in frame {
            assert!((s[1] - s[0] - 2. * radius).abs() < 1e-8);
        }
    }
}

#[test]
fn a_dense_board_does_not_form_a_quadratic_set_of_gaps() {
    let mut scene = Scene::parse(BOARD).unwrap();
    let card = scene.items[1].clone();
    scene.items = (0..2048)
        .map(|i| {
            let mut item = card.clone();
            item.id = i.to_string();
            item.bounds.x = (i % 64) as f64 * 200.;
            item.bounds.y = (i / 64) as f64 * 100.;
            item
        })
        .collect();
    let gesture = Gesture::Move {
        start: [0., 0.],
        current: [0., 0.],
        ids: vec!["0".into()],
    };
    let start = std::time::Instant::now();
    let around = Around::capture(&gesture, &scene, [[0., 15000.]; 2]).unwrap();
    let prep = start.elapsed();
    assert_eq!(around.references.len(), 2047);
    assert!(!around.gaps[0].is_empty());
    assert!(
        around
            .gaps
            .iter()
            .all(|g| g.len() < around.references.len())
    );
    let mut snap = Snapping {
        around: Some(around),
        ..Default::default()
    };
    let start = std::time::Instant::now();
    for i in 0..100 {
        std::hint::black_box(snap.align([100. + i as f64, 201.], 1., false));
    }
    eprintln!(
        "2,048 cards: prepare {prep:?}, mean pointer update {:?}",
        start.elapsed() / 100
    );
}
