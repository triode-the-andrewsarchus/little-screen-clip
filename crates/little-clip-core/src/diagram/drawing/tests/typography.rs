use super::*;

#[test]
fn soft_breaks_round_trip_separately_from_the_editable_text() {
    let mut original = fixture();
    let label = &mut original["elements"][3];
    label["text"] = json!("Pack\norder");
    label["originalText"] = json!("Pack order");
    let model = Scene::parse(&original.to_string()).unwrap();
    let info = model.text_info("capture").unwrap().unwrap();
    assert!(info.wrapped);
    assert_eq!(info.text, "Pack order");

    let mut content = text_content("Ship  order\nnow", 88., 56.);
    content.display = "Ship\norder\nnow".into();
    let changed = apply(
        &original,
        Change::Text {
            id: info.id,
            content,
        },
    );
    let result = item(&changed, "capture-label");
    assert_eq!(result["originalText"], "Ship  order\nnow");
    assert_eq!(result["text"], "Ship\norder\nnow");
    assert_eq!(item(&changed, "capture"), item(&original, "capture"));
    assert_eq!(changed["files"], original["files"]);
    let unwrapped = apply(
        &original,
        Change::Text {
            id: "capture-label".into(),
            content: text_content("Pack order", 112., 30.),
        },
    );
    assert_eq!(item(&unwrapped, "capture-label")["text"], "Pack order");
}

#[test]
fn text_reflow_cannot_drop_words_or_hide_a_different_label() {
    let mut data = fixture();
    data["elements"][3]["originalText"] = json!("Another word");
    let scene = Scene::parse(&data.to_string()).unwrap();
    assert!(scene.text_info("capture").is_err());
    let scene = Scene::parse(&fixture().to_string()).unwrap();
    for display in ["Packorder", "Ship\norder", "Pack\n", "Pack\0order"] {
        let mut content = text_content("Pack\norder", 80., 60.);
        content.display = display.into();
        assert!(
            scene
                .apply(Change::Text {
                    id: "capture-label".into(),
                    content
                })
                .is_err()
        );
    }
}

#[test]
fn wrapping_respects_authored_lines_and_measures_words_in_one_batch() {
    let scene = Scene::parse(&fixture().to_string()).unwrap();
    let measured = |runs: &[&str]| {
        Ok(runs
            .iter()
            .map(|s| s.chars().count() as f64 * 20.)
            .collect())
    };
    let font = TextStyle {
        size: 10.,
        ..Default::default()
    };
    let source = "Review  this\r\n\r\nship";
    assert_eq!(
        scene
            .wrap_label("capture-label", source, &font, measured)
            .unwrap(),
        "Review\nthis\r\n\r\nship"
    );
    let source = "ship\u{a0}it";
    assert_eq!(
        scene
            .wrap_label("capture", source, &font, measured)
            .unwrap(),
        source
    );
    assert!(
        scene
            .wrap_label("capture", "hello", &font, |_| Ok(Vec::new()))
            .is_err()
    );
    assert!(
        scene
            .wrap_label("capture", &"A".repeat(4097), &font, |_| panic!())
            .is_err()
    );
}

#[test]
fn applying_a_font_with_same_text_updates_once_and_uses_the_new_alignment() {
    let original = fixture();
    let mut font = TextStyle {
        family: 6,
        line_height: 1.35,
        size: 20.,
        ..Default::default()
    };
    font.centered();
    let edit = Change::Typeset {
        id: "capture-label".into(),
        content: text_content("Capture", 72., 27.),
        font: font.clone(),
        center: false,
    };
    let next = apply(&original, edit.clone());
    let label = item(&next, "capture-label");
    assert_eq!(label["x"].as_f64(), Some(54.));
    assert_eq!(label["y"].as_f64(), Some(81.5));
    assert_eq!(label["textAlign"], "center");
    assert_eq!(label["verticalAlign"], "middle");
    assert_eq!(label["version"], 2);
    assert_eq!(item(&next, "capture"), item(&original, "capture"));
    let scene = Scene::parse(&next.to_string()).unwrap();
    assert_eq!(scene.text_info("capture").unwrap().unwrap().font, font);
    assert!(scene.apply(edit).unwrap().is_none());
}

#[test]
fn fit_and_corner_alignment_follow_the_shape_outline() {
    for kind in ["rectangle", "ellipse", "diamond"] {
        let mut original = fixture();
        original["elements"][0]["type"] = json!(kind);
        let model = Scene::parse(&original.to_string()).unwrap();
        let mut font = TextStyle::default();
        model
            .fit_label("capture-label", [280., 30.], &mut font)
            .unwrap();
        assert!(font.size < 24. && font.size >= 1.);
        assert_eq!(font.align, TextAlign::Center);
        let size = [280., 30.].map(|x| x * font.size / 24.);
        let position = model.label_position("capture", size, &font).unwrap();
        assert!((position[0] + size[0] / 2. - 90.).abs() < 0.001);
        let item = &model.items[0];
        font.align = TextAlign::Right;
        font.vertical = VerticalAlign::Bottom;
        let pos = model.label_position("capture", [42., 24.], &font).unwrap();
        assert!(pos[0] > 69. && pos[1] > 83.);
        item.check_label(item.bounds, pos, [42., 24.]).unwrap();
        assert!(model.label_position("capture", [240., 24.], &font).is_err());
    }
}

#[test]
fn removing_a_label_keeps_the_parent_and_all_other_connections() {
    let original = fixture();
    let next = apply(
        &original,
        Change::RemoveLabel {
            id: "capture-label".into(),
        },
    );
    assert_eq!(item(&next, "capture-label")["isDeleted"], true);
    let owner = item(&next, "capture");
    assert_ne!(owner["isDeleted"], true);
    assert_eq!(
        owner["boundElements"],
        json!([item(&original, "capture")["boundElements"][0]])
    );
    for name in ["explore", "explore-label", "connection"] {
        assert_eq!(item(&next, name), item(&original, name));
    }
    let scene = Scene::parse(&next.to_string()).unwrap();
    assert!(scene.text_info("capture").unwrap().is_none());
    assert!(
        scene
            .apply(Change::RemoveLabel {
                id: "caption".into()
            })
            .is_err()
    );
}

#[test]
fn an_arrow_label_tracks_the_middle_bend_when_endpoints_stretch() {
    let mut source = fixture();
    source["elements"][2]["startBinding"]["fixedPoint"] = json!([1., 0.5]);
    let model = Scene::parse(&source.to_string()).unwrap();
    let mut font = TextStyle::default();
    font.centered();
    let position = model
        .label_position("connection", [48., 30.], &font)
        .unwrap();
    assert_eq!(position, [216., 80.]);
    let labelled = apply(
        &source,
        Change::CreateText(TextCreation {
            id: "flow".into(),
            position,
            font,
            style: Style::default(),
            content: text_content("Sync", 48., 30.),
            container: Some("connection".into()),
        }),
    );
    let model = Scene::parse(&labelled.to_string()).unwrap();
    assert_eq!(model.text_info("connection").unwrap().unwrap().id, "flow");
    let mut route = model.route("connection").unwrap();
    route.points.insert(1, [225., 160.]);
    let bent = apply(
        &labelled,
        Change::Reroute {
            id: "connection".into(),
            route,
        },
    );
    assert_eq!(item(&bent, "flow")["x"].as_f64(), Some(201.));
    assert_eq!(item(&bent, "flow")["y"].as_f64(), Some(145.));
    assert_eq!(
        item(&bent, "connection")["startBinding"],
        item(&source, "connection")["startBinding"]
    );
    let stretched = apply(
        &bent,
        Change::Move {
            ids: vec!["capture".into()],
            by: [-40., 11.],
        },
    );
    assert_eq!(item(&bent, "flow"), item(&stretched, "flow"));
    let resized = apply(
        &stretched,
        Change::Text {
            id: "flow".into(),
            content: text_content("Update", 65., 30.),
        },
    );
    assert_eq!(item(&resized, "flow")["x"].as_f64(), Some(192.5));
    assert_eq!(item(&resized, "connection"), item(&stretched, "connection"));
}
