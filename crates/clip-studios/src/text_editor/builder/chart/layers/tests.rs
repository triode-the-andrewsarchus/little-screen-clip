use super::super::tests::{LITE, VEGA, json, sheet};
use super::*;
use crate::text_editor::builder::tests::render;
use Format::{Vega, VegaLite};

const ORDERS: &str = include_str!("../../../../../../../docs/examples/diagrams/orders.vl.json");
const LOADS: &str = include_str!("../../../../../../../docs/examples/diagrams/loads.vega.json");

#[test]
fn layer_promotion_keeps_the_original_unit_and_data_tokens() {
    let source = LITE.replace("12,", "1.20e1,").replace('\n', "\r\n");
    let chart = Chart::parse(VegaLite, &source).unwrap();
    let spec = sheet(&chart);
    let original = json(&source);
    for shape in [Overlay::Line, Overlay::Points, Overlay::Labels] {
        let (next, index) = spec
            .change(&source, Change::Add(shape, "latency", "#504fa8"))
            .unwrap();
        assert_eq!(index, 1);
        let after = json(&next);
        let old = &after["layer"][0];
        assert_eq!(old["mark"], original["mark"]);
        assert_eq!(old["encoding"], original["encoding"]);
        assert!(after.get("encoding").is_none());
        assert!(next.contains(spec.values.unwrap().raw(&source)));
        assert!(next.contains(spec.view.get("encoding").unwrap().raw(&source)));
        let new = &after["layer"][1]["encoding"];
        assert_eq!(new["xOffset"], old["encoding"]["xOffset"]);
        assert_eq!(new["y"]["aggregate"], "mean");
        if shape == Overlay::Line {
            assert_eq!(new["detail"], json!({"field":"phase","type":"nominal"}));
        }
        if shape == Overlay::Labels {
            assert_eq!(new["text"]["aggregate"], "mean");
        }
        render(VegaLite, &next);
    }
}

#[test]
fn unit_with_encoding_before_mark_preserves_shared_transforms_and_unknown_options() {
    let source = r#"{"encoding":{"x":{"field":"k"}},"mark":"point","transform":[{"calculate":"datum.k + 2","as":"v"}],"custom":2.0e-1}"#;
    let chart = Chart::parse(VegaLite, source).unwrap();
    let (next, _) = sheet(&chart).change(source, Change::Duplicate).unwrap();
    let after = json(&next);
    assert_eq!(after["layer"][0], after["layer"][1]);
    assert_eq!(after["transform"], json(source)["transform"]);
    assert!(next.ends_with(r#""custom":2.0e-1}"#));
}

#[test]
fn marks_use_centered_bands_and_overlays_expand_only_matching_domains() {
    let chart = Chart::parse(Vega, VEGA).unwrap();
    let spec = sheet(&chart);
    let symbol = spec.mark_edit(VEGA, "symbol").unwrap();
    assert_eq!(
        json(&symbol)["marks"][0]["encode"]["enter"]["x"]["band"],
        0.5
    );
    let reverted = Chart::parse(Vega, &symbol).unwrap();
    assert_eq!(sheet(&reverted).mark_edit(&symbol, "rect").unwrap(), VEGA);
    for shape in [Overlay::Line, Overlay::Points, Overlay::Labels] {
        let (next, _) = spec
            .change(VEGA, Change::Add(shape, "ms", "#0e7662"))
            .unwrap();
        let after = json(&next);
        assert_eq!(after["marks"][0], json(VEGA)["marks"][0]);
        assert_eq!(
            after["scales"][1]["domain"],
            json!({"data":"table","fields":["budget","ms"]})
        );
        let enter = &after["marks"][1]["encode"]["enter"];
        assert_eq!(enter["x"]["band"], 0.5);
        assert_eq!(enter["y"]["field"], "ms");
        assert_eq!(after["data"], json(VEGA)["data"]);
        render(Vega, &next);
    }
}

#[test]
fn moving_layers_and_removing_an_added_copy_restore_the_exact_source() {
    for (f, source) in [(Vega, LOADS), (VegaLite, ORDERS)] {
        let chart = Chart::parse(f, source).unwrap();
        let spec = sheet(&chart);
        let (moved, index) = spec.change(source, Change::Move(1)).unwrap();
        assert_eq!(index, 1);
        let after = Chart::parse(f, &moved).unwrap();
        assert_eq!(
            sheet(&after).change(&moved, Change::Move(1)).unwrap().0,
            source
        );
        let (copied, index) = spec.change(source, Change::Duplicate).unwrap();
        let after = Chart::parse(f, &copied).unwrap();
        let copy = Sheet::new(&after.root, after.lite, &after.layers[index]);
        assert!(copy.view.get("name").is_none());
        assert_eq!(copy.change(&copied, Change::Remove).unwrap().0, source);
        render(f, &copied);
    }
}

#[test]
fn a_vega_overlay_preserves_explicit_domains_and_exact_number_spelling() {
    let fixed = LOADS.replace(
        r#"{"data": "parcels", "fields": ["packed", "sent"]}"#,
        "[0,1.2e2]",
    );
    for source in [&fixed[..], LOADS] {
        let chart = Chart::parse(Vega, source).unwrap();
        let (next, _) = sheet(&chart)
            .change(source, Change::Add(Overlay::Line, "sent", "#4488aa"))
            .unwrap();
        assert!(next.contains(chart.root.get("scales").unwrap().raw(source)));
        render(Vega, &next);
    }
}

#[test]
fn structural_edits_refuse_groups_parameterized_layers_and_last_removal() {
    for (format, source) in [
        (Vega, r#"{"marks":[{"type":"rect"},{"type":"group"}]}"#),
        (
            VegaLite,
            r#"{"layer":[{"mark":"line","params":[{}]},{"mark":"bar"}]}"#,
        ),
    ] {
        let chart = Chart::parse(format, source).unwrap();
        let spec = sheet(&chart);
        for action in [Change::Move(1), Change::Duplicate, Change::Remove] {
            assert!(spec.change(source, action).is_none());
        }
    }
    let chart = Chart::parse(VegaLite, LITE).unwrap();
    assert!(sheet(&chart).change(LITE, Change::Remove).is_none());
    assert!(
        sheet(&chart)
            .change(LITE, Change::Add(Overlay::Line, "missing", "#4488aa"))
            .is_none()
    );
}

#[test]
fn horizontal_overlays_keep_the_category_in_place_and_attach_to_the_value_axis() {
    let vega = include_str!("../../../../../../../docs/examples/diagrams/workshop.vega.json");
    let chart = Chart::parse(Vega, vega).unwrap();
    let spec = sheet(&chart);
    let (labeled, _) = spec
        .change(vega, Change::Add(Overlay::Labels, "used", "#174856"))
        .unwrap();
    let next = json(&labeled);
    let label = &next["marks"][2]["encode"]["enter"];
    assert_eq!(label["text"]["field"], "used");
    assert_eq!(label["x"]["field"], "used");
    assert_eq!(
        label["y"],
        json!({"field":"stage","scale":"tasks","band":0.5})
    );
    assert_eq!(label["dx"]["value"], 8);
    assert_eq!(next["scales"], json(vega)["scales"]);
    render(Vega, &labeled);

    let rotated = sheet(&Chart::parse(VegaLite, LITE).unwrap())
        .transpose(LITE)
        .unwrap();
    let chart = Chart::parse(VegaLite, &rotated).unwrap();
    let (labeled, _) = sheet(&chart)
        .change(&rotated, Change::Add(Overlay::Labels, "latency", "#174856"))
        .unwrap();
    let after = json(&labeled);
    let new = &after["layer"][1];
    assert_eq!(new["encoding"]["x"]["aggregate"], "mean");
    assert_eq!(new["encoding"]["y"]["field"], "renderer");
    assert_eq!(new["encoding"]["text"]["aggregate"], "mean");
    assert_eq!(new["mark"]["dx"], 8);
    render(VegaLite, &labeled);
}

#[test]
fn inherited_axis_and_secondary_interval_end_are_independently_editable() {
    let source = include_str!("../../../../../../../docs/examples/diagrams/weather-band.vl.json");
    let chart = Chart::parse(VegaLite, source).unwrap();
    let spec = sheet(&chart);
    assert_eq!(spec.binding("x").unwrap().text("field"), Some("hour"));
    assert!(spec.own("x").is_none());
    let low = spec.assign(source, "y2", 3).unwrap();
    assert_eq!(
        low,
        source.replace(r#""field": "low""#, r#""field": "measured""#)
    );
    assert_eq!(json(&low)["layer"][1], json(source)["layer"][1]);
    render(VegaLite, &low);
    let other = Sheet::new(&chart.root, true, &chart.layers[1]);
    let (copy, _) = other
        .change(source, Change::Add(Overlay::Labels, "measured", "#156e8b"))
        .unwrap();
    assert_eq!(
        json(&copy)["layer"][2]["encoding"]["x"],
        json(source)["encoding"]["x"]
    );
    render(VegaLite, &copy);
}
