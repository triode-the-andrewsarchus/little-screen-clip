use super::*;
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};

fn close(a: [f64; 2], b: [f64; 2]) {
    assert!((a[0] - b[0]).hypot(a[1] - b[1]) < 1e-7, "{a:?} vs {b:?}");
}

fn turn(value: &Value, id: &str, angle: f64) -> Value {
    let mut bounds = Bounds::read(item(value, id)).unwrap();
    bounds.angle = angle;
    apply(
        value,
        Change::Resize {
            id: id.into(),
            bounds,
        },
    )
}

#[test]
fn quarter_turn_carries_an_off_center_label_and_reanchors_just_one_end() {
    let mut source = fixture();
    source["elements"][3]["x"] = json!(20.);
    let result = turn(&source, "capture", FRAC_PI_2);
    let shape = item(&result, "capture");
    let caption = item(&result, "capture-label");
    let path = item(&result, "connection");
    assert_eq!(shape["angle"], caption["angle"]);
    close(Bounds::read(caption).unwrap().center(), [90., 80.]);
    assert_eq!(
        shape["boundElements"],
        item(&source, "capture")["boundElements"]
    );
    for key in ["startBinding", "endBinding"] {
        assert_eq!(path[key], item(&source, "connection")[key]);
    }
    for record in [shape, caption, path] {
        assert_eq!(record["version"], 2);
    }
    let model = Scene::parse(&result.to_string()).unwrap();
    let route = model.route("connection").unwrap();
    close(route.points[0], [147., 95.]);
    close(route.points[1], [298., 95.]);
    assert_eq!(item(&result, "explore"), item(&source, "explore"));
    assert_eq!(result["future"], source["future"]);
    let restored = turn(&result, "capture", 0.);
    close(
        Bounds::read(item(&restored, "capture-label"))
            .unwrap()
            .center(),
        [75., 95.],
    );
    close(
        Scene::parse(&restored.to_string())
            .unwrap()
            .route("connection")
            .unwrap()
            .points[0],
        [182., 95.],
    );
}

#[test]
fn resizing_a_rotated_ellipse_preserves_its_gap_and_turns_the_label_anchor() {
    let source = turn(&fixture(), "explore", FRAC_PI_4);
    let old = Bounds::read(item(&source, "explore")).unwrap();
    let next = Bounds {
        width: 206.,
        height: 134.,
        ..old
    };
    let result = apply(
        &source,
        Change::Resize {
            id: "explore".into(),
            bounds: next,
        },
    );
    let model = Scene::parse(&result.to_string()).unwrap();
    let mut route = model.route("connection").unwrap();
    let contact = route.points[1];
    let [cx, cy] = next.center();
    let [dx, dy] = [cx - contact[0], cy - contact[1]];
    let distance = dx.hypot(dy);
    let inside = |gap: f64| {
        model.items[1].contains(
            [
                contact[0] + dx * gap / distance,
                contact[1] + dy * gap / distance,
            ],
            0.,
        )
    };
    assert!(contact[0] < cx && !inside(1.99) && inside(2.01));
    close(
        Bounds::read(item(&result, "explore-label"))
            .unwrap()
            .center(),
        next.to_world([93., 55.]),
    );
    let other = route.points[1];
    route.targets[0] = None;
    route.points[0] = next.to_world([103., -100.]);
    model.snap_route(&mut route, [false, true]);
    assert_ne!(other, route.points[1]);
    close(route.points[1], next.to_world([103., -4.]));
    assert_eq!(
        model.target_at(next.to_world([102., 32.]), 0.).unwrap().id,
        "explore"
    );
}

#[test]
fn text_creation_alignment_and_fit_use_the_owners_local_axes() {
    let mut source = fixture();
    source["elements"][0]["boundElements"]
        .as_array_mut()
        .unwrap()
        .pop();
    source["elements"].as_array_mut().unwrap().remove(3);
    let rotated = turn(&source, "capture", FRAC_PI_2);
    let model = Scene::parse(&rotated.to_string()).unwrap();
    let font = TextStyle::default();
    let position = model.label_position("capture", [84., 30.], &font).unwrap();
    let named = apply(
        &rotated,
        Change::CreateText(TextCreation {
            id: "title".into(),
            position,
            content: text_content("Title", 84., 30.),
            font,
            style: Style::default(),
            container: Some("capture".into()),
        }),
    );
    let label = Bounds::read(item(&named, "title")).unwrap();
    assert_eq!(label.angle, FRAC_PI_2);
    let owner = Bounds::read(item(&named, "capture")).unwrap();
    close(label.center(), owner.to_world([48., 21.]));
    let changed = apply(
        &named,
        Change::Text {
            id: "title".into(),
            content: text_content("Name", 52., 26.),
        },
    );
    let new = Bounds::read(item(&changed, "title")).unwrap();
    close(new.to_world([0., 0.]), label.to_world([0., 0.]));
    let mut font = TextStyle::default();
    let model = Scene::parse(&changed.to_string()).unwrap();
    model.fit_label("title", [250., 25.], &mut font).unwrap();
    assert!(font.size < 24.);
    let centered = apply(
        &changed,
        Change::Typeset {
            id: "title".into(),
            font,
            content: text_content("Title", 102., 20.),
            center: true,
        },
    );
    close(
        Bounds::read(item(&centered, "title")).unwrap().center(),
        owner.center(),
    );
}

#[test]
fn unsupported_or_locked_dependencies_cannot_be_partially_turned() {
    for (index, key, value) in [
        (0, "frameId", json!("frame")),
        (0, "groupIds", json!(["other"])),
        (3, "locked", json!(true)),
        (2, "elbowed", json!(true)),
        (
            2,
            "startBinding",
            json!({"elementId":"capture","fixedPoint":[1.,0.5]}),
        ),
        (2, "locked", json!(true)),
    ] {
        let mut source = fixture();
        source["elements"][index][key] = value;
        let model = Scene::parse(&source.to_string()).unwrap();
        let bounds = Bounds {
            angle: FRAC_PI_2,
            ..model.items[0].bounds
        };
        assert!(model.resize("capture", bounds).is_err(), "{key}");
        assert!(
            model
                .apply(Change::Resize {
                    id: "capture".into(),
                    bounds
                })
                .is_err(),
            "{key}"
        );
        assert_eq!(model.source(), source.to_string());
    }
}

#[test]
fn a_centered_binding_follows_the_nearest_bend_and_preserves_the_opposite_end() {
    let mut original = fixture();
    original["elements"][2]["points"] = json!([[0, 0], [8, -95], [116, 0]]);
    let next = turn(&original, "capture", std::f64::consts::PI);
    let scene = Scene::parse(&next.to_string()).unwrap();
    let route = scene.route("connection").unwrap();
    close(route.points[1], [190., 0.]);
    close(route.points[2], [298., 95.]);
    let [x, y] = route.points[0];
    assert!(x > 90. && y < 40. && x < 180.);
    assert!(((x - 90.) * 95. - (95. - y) * 100.).abs() < 1e-7);
    for key in ["x", "y", "width", "height"] {
        assert_eq!(
            item(&next, "capture")[key].to_string(),
            item(&original, "capture")[key].to_string()
        );
    }
}
