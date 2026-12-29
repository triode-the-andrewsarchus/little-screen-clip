use super::*;
use LayerAction::*;

fn command(ids: &[&str], action: LayerAction) -> Change {
    Change::Layers {
        ids: ids.iter().map(|s| s.to_string()).collect(),
        action,
    }
}
fn stack(value: &Value, ids: &[&str], action: LayerAction) -> Value {
    apply(value, command(ids, action))
}
fn records(value: &Value) -> &[Value] {
    value["elements"].as_array().unwrap()
}

#[test]
fn one_copy_keeps_its_caption_and_drops_external_bindings() {
    let mut original = fixture();
    original["elements"][0]["customData"] = json!({"host":12});
    let copy = stack(&original, &["capture"], Duplicate([16., -8.]));
    let count = records(&original).len();
    assert_eq!(&records(&copy)[..count], records(&original));
    let [owner, label] = &records(&copy)[count..] else {
        panic!()
    };
    assert_ne!(owner["id"], "capture");
    assert_ne!(label["id"], "capture-label");
    assert_eq!(
        owner["boundElements"],
        json!([{"id":label["id"],"type":"text"}])
    );
    assert_eq!(label["containerId"], owner["id"]);
    assert_eq!(owner["x"].as_f64(), Some(16.));
    assert_eq!(label["x"].as_f64(), Some(51.));
    assert_eq!(owner["y"].as_f64(), Some(32.));
    assert_eq!(owner["customData"], json!({"host":12}));
    let copy = stack(&original, &["connection"], Duplicate([10., 10.]));
    let arrow = records(&copy).last().unwrap();
    assert_eq!(arrow["startBinding"], Value::Null);
    assert_eq!(arrow["endBinding"], Value::Null);
}

#[test]
fn copied_group_owns_its_connectors_and_shares_image_data() {
    let original = fixture();
    let join = stack(
        &original,
        &["capture", "explore", "connection", "embedded-image"],
        Group,
    );
    let copy = stack(&join, &["capture"], Duplicate([24., -24.]));
    let count = records(&join).len();
    assert_eq!(copy["files"], original["files"]);
    let [left, right, arrow, label, _, image] = &records(&copy)[count..] else {
        panic!()
    };
    assert_eq!(image["fileId"], "gradient");
    assert_eq!(left["groupIds"], image["groupIds"]);
    assert_ne!(left["groupIds"], item(&join, "capture")["groupIds"]);
    assert_eq!(arrow["startBinding"]["elementId"], left["id"]);
    assert_eq!(arrow["endBinding"]["elementId"], right["id"]);
    assert_eq!(arrow["points"], item(&join, "connection")["points"]);
    assert_eq!(left["boundElements"][0]["id"], arrow["id"]);
    assert_eq!(label["containerId"], left["id"]);
    let moved = apply(
        &copy,
        Change::Move {
            ids: vec![image["id"].as_str().unwrap().into()],
            by: [12., 3.],
        },
    );
    assert_eq!(&records(&moved)[..count], records(&join));
    assert_eq!(records(&moved)[count]["x"].as_f64(), Some(36.));
    assert_eq!(records(&moved)[count + 1]["x"].as_f64(), Some(336.));
}

#[test]
fn nested_group_ungroups_one_level_at_a_time() {
    let original = fixture();
    let inner = stack(&original, &["capture", "explore"], Group);
    let outer = stack(&inner, &["explore", "caption"], Group);
    let ids = &item(&outer, "explore")["groupIds"];
    assert_eq!(ids.as_array().unwrap().len(), 2);
    assert_eq!(item(&outer, "capture-label")["groupIds"], *ids);
    let restored = stack(&outer, &["caption"], Ungroup);
    for id in ["caption", "capture", "explore", "explore-label"] {
        assert_eq!(
            item(&inner, id)["groupIds"],
            item(&restored, id)["groupIds"]
        );
    }
    let split = stack(&restored, &["explore"], Ungroup);
    assert_eq!(item(&split, "capture-label")["groupIds"], json!([]));
}

#[test]
fn reorder_respects_opaque_records_locked_slots_and_fractional_indices() {
    let mut original = fixture();
    let values = original["elements"].as_array_mut().unwrap();
    values[6]["locked"] = json!(true);
    let dead = json!({"type":"text","id":"gone","isDeleted":true,"x":0,"y":0,"width":1,"height":1});
    values.insert(2, dead);
    values.insert(3, json!(null));
    for (n, v) in values.iter_mut().enumerate().filter(|(_, v)| v.is_object()) {
        v["index"] = json!(format!("b{n:02}"));
    }
    let front = stack(&original, &["capture"], Front);
    let ids = |v: &Value| {
        records(v)
            .iter()
            .map(|r| r["id"].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ids(&front),
        json!([
            "explore",
            "connection",
            "gone",
            null,
            "explore-label",
            "caption",
            "embedded-image",
            "capture",
            "stroke",
            "capture-label",
            null
        ])
        .as_array()
        .unwrap()
        .clone()
    );
    for (before, after) in records(&original).iter().zip(records(&front)) {
        assert_eq!(before["index"], after["index"]);
        if before["id"] == after["id"] {
            assert_eq!(before, after);
        }
    }
    let behind = stack(
        &front,
        &["caption"],
        Beside {
            target: "explore".into(),
            above: false,
        },
    );
    assert_eq!(records(&behind)[0]["id"], "caption");
    let back = stack(&behind, &["capture"], Back);
    assert_eq!(records(&back)[0]["id"], "capture");
    assert_eq!(records(&back)[1]["id"], "capture-label");
    let copied = stack(&back, &["capture"], Duplicate([1., 1.]));
    let keys: Vec<_> = records(&copied)
        .iter()
        .filter_map(|v| v["index"].as_str())
        .collect();
    assert!(keys.windows(2).all(|w| w[0] < w[1]));
}

#[test]
fn layer_validation_is_atomic_and_reordering_supports_no_ops() {
    let mut source = fixture();
    source["elements"][3]["locked"] = json!(true);
    let scene = Scene::parse(&source.to_string()).unwrap();
    for action in [Front, Group, Duplicate([2., 4.])] {
        assert!(
            scene
                .apply(command(&["capture", "explore"], action))
                .is_err()
        );
    }
    assert!(
        scene
            .apply(command(&["embedded-image"], Front))
            .unwrap()
            .is_none()
    );
    assert!(
        scene
            .apply(command(&["explore"], Duplicate([f64::INFINITY, 0.])))
            .is_err()
    );
    assert_eq!(scene.source(), source.to_string());
}

#[test]
fn marquee_alignment_including_connector_moves_each_endpoint_once() {
    let original = fixture();
    let aligned = apply(
        &original,
        Change::Arrange {
            ids: vec!["capture".into(), "explore".into(), "connection".into()],
            vertical: false,
            operation: Arrangement::Start,
        },
    );
    assert_eq!(item(&aligned, "explore")["x"].as_f64(), Some(0.));
    let arrow = item(&aligned, "connection");
    assert_eq!(arrow["x"].as_f64(), Some(182.));
    assert_eq!(arrow["points"][1][0].as_f64(), Some(-184.));
}

#[test]
fn mixed_selection_paints_only_visible_properties() {
    let original = fixture();
    let painted = apply(
        &original,
        Change::Paint {
            ids: ["capture", "caption", "embedded-image", "connection"]
                .map(str::to_owned)
                .into(),
            paint: Paint::Fill("#ffc9c9".into()),
        },
    );
    assert_eq!(item(&painted, "capture")["backgroundColor"], "#ffc9c9");
    for id in ["caption", "embedded-image", "connection", "capture-label"] {
        assert_eq!(item(&original, id), item(&painted, id));
    }
}
