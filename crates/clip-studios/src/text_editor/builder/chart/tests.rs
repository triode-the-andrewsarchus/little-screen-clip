use super::super::tests::render;
use super::*;
use serde_json::{Value, json};

pub(super) const VEGA: &str =
    include_str!("../../../../../../docs/examples/diagrams/native-vega.vega.json");
pub(super) const LITE: &str =
    include_str!("../../../../../../docs/examples/diagrams/native-vega-lite.vl.json");

pub(super) fn sheet(c: &Chart) -> Sheet<'_> {
    Sheet::new(&c.root, c.lite, &c.layers[0])
}

pub(super) fn json(s: &str) -> Value {
    serde_json::from_str(s).unwrap()
}

#[test]
fn removing_edge_rows_keeps_valid_json() {
    let s = r#"{"mark":"bar","data":{"values":[{"x":1}, {"x":2}, {"x":3}]}}"#;
    let chart = Chart::parse(Format::VegaLite, s).unwrap();
    for i in 0..3 {
        let edited = sheet(&chart).remove_row(s, i).unwrap();
        let next = Chart::parse(Format::VegaLite, &edited).unwrap();
        let rows = sheet(&next)
            .rows()
            .iter()
            .map(|n| n.get("x").unwrap().raw(&edited))
            .collect::<Vec<_>>();
        assert_eq!(rows.len(), 2);
        assert!(!rows.contains(&(i + 1).to_string().as_str()));
    }
}

#[test]
fn edit_one_value_preserves_expressions_encoding_and_number_spelling() {
    for (f, s) in [(Format::Vega, VEGA), (Format::VegaLite, LITE)] {
        let chart = Chart::parse(f, s).unwrap();
        let spec = sheet(&chart);
        let col = &spec.layer.fields[spec.layer.numeric[0]];
        let range = spec.rows()[0].get(&col.name).unwrap().span.clone();
        let edited = replace(s, range.clone(), "33.5");
        assert_eq!(replace(&edited, range.start..range.start + 4, &s[range]), s);
        render(f, &edited);
    }
}

#[test]
fn every_mark_thumbnail_has_a_renderable_action() {
    for (f, s) in [(Format::Vega, VEGA), (Format::VegaLite, LITE)] {
        let chart = Chart::parse(f, s).unwrap();
        let spec = sheet(&chart);
        for &mark in spec.gallery() {
            let next = spec.mark_edit(s, mark).unwrap();
            let after = Chart::parse(f, &next).unwrap();
            assert_eq!(sheet(&after).mark(), mark);
            render(f, &next);
        }
    }
}

#[test]
fn offset_and_axis_properties_are_swapped_together() {
    let c = Chart::parse(Format::VegaLite, LITE).unwrap();
    let next = sheet(&c).transpose(LITE).unwrap();
    let after = Chart::parse(Format::VegaLite, &next).unwrap();
    assert_eq!(json(&next)["encoding"]["x"]["aggregate"], "mean");
    assert!(next.contains("\"yOffset\""));
    assert_eq!(sheet(&after).transpose(&next).unwrap(), LITE);
    render(Format::VegaLite, &next);
}

#[test]
fn drag_creates_a_missing_channel_and_changes_only_the_bound_layer() {
    let s = r#"{"data":{"name":"series"},"datasets":{"series":[{"k":"sample","v":4.500e0,"series":"A"}]},"encoding":{"x":{"field":"k","type":"nominal"},"y":{"field":"v","type":"quantitative"}},"layer":[{"mark":"bar"},{"mark":"point"}]}"#;
    let chart = Chart::parse(Format::VegaLite, s).unwrap();
    let second = Sheet::new(&chart.root, true, &chart.layers[1]);
    assert!(second.own("x").is_none());
    assert_eq!(second.binding("x").unwrap().text("field"), Some("k"));
    let next = second.assign(s, "color", 2).unwrap();
    assert!(next.contains("4.500e0"));
    let doc = json(&next);
    assert_eq!(
        doc["layer"][1]["encoding"]["color"],
        json!({"field":"series","type":"nominal"})
    );
    assert_eq!(doc["layer"][0], json(s)["layer"][0]);
    render(Format::VegaLite, &next);
    let new = Chart::parse(Format::VegaLite, &next).unwrap();
    let second = Sheet::new(&new.root, true, &new.layers[1]);
    let mapped = second.assign(&next, "x", 2).unwrap();
    assert_eq!(json(&mapped)["encoding"], json(s)["encoding"]);
    assert_eq!(
        json(&mapped)["layer"][1]["encoding"]["x"]["field"],
        "series"
    );
    render(Format::VegaLite, &mapped);
}

#[test]
fn rebinding_text_drops_numeric_summary_and_preserves_title() {
    let c = Chart::parse(Format::VegaLite, LITE).unwrap();
    let next = sheet(&c).assign(LITE, "y", 2).unwrap();
    let enc = &json(&next)["encoding"]["y"];
    assert_eq!(enc["type"], "nominal");
    assert_eq!(enc["field"], "phase");
    assert_eq!(enc["title"], "Mean latency (ms)");
    assert!(enc.get("aggregate").is_none());
    render(Format::VegaLite, &next);
}

#[test]
fn raw_vega_updates_the_private_scale_and_keeps_calculations() {
    let c = Chart::parse(Format::Vega, VEGA).unwrap();
    let spec = sheet(&c);
    assert_eq!(spec.layer.fields[2].name, "budget");
    let direct = spec.assign(VEGA, "y", 1).unwrap();
    assert_eq!(
        direct,
        VEGA.replace(r#""field": "budget""#, r#""field": "ms""#)
    );
    assert!(spec.assign(VEGA, "y", 0).is_none());
    let color = spec.assign(VEGA, "fill", 0).unwrap();
    let v = json(&color);
    assert_eq!(
        v["scales"][2]["domain"],
        json!({"field":"stage","data":"table"})
    );
    assert_eq!(
        v["marks"][0]["encode"]["enter"]["fill"]["scale"],
        v["scales"][2]["name"]
    );
    let mapped = Chart::parse(Format::Vega, &color).unwrap();
    let fixed = sheet(&mapped).clear(&color, "fill").unwrap();
    assert_eq!(json(&fixed)["scales"], v["scales"]);
    assert_eq!(json(&fixed)["marks"], json(VEGA)["marks"]);
    assert!(sheet(&mapped).clear(&color, "x").is_none());
    for edited in [direct, color, fixed] {
        render(Format::Vega, &edited);
    }
}

#[test]
fn a_shared_domain_and_signal_encodings_survive_a_layer_edit() {
    let mut obj = json(VEGA);
    let extra = obj["marks"][0].clone();
    obj["marks"].as_array_mut().unwrap().push(extra);
    obj["marks"][0]["encode"]["update"] = json!({"fill":{"signal":"datum.ink"}});
    let s = obj.to_string();
    let c = Chart::parse(Format::Vega, &s).unwrap();
    assert!(sheet(&c).assign(&s, "fill", 1).is_none());
    assert!(sheet(&c).clear(&s, "fill").is_none());
    let next = sheet(&c).assign(&s, "y", 1).unwrap();
    obj["marks"][0]["encode"]["enter"]["y"]["field"] = json!("ms");
    assert_eq!(json(&next), obj);
}

#[test]
fn add_column_is_atomic_and_preserves_cells() {
    let c = Chart::parse(Format::VegaLite, LITE).unwrap();
    let spec = sheet(&c);
    let next = spec.add_column(LITE, "total", false).unwrap();
    assert_eq!(next.matches("\"total\": 0").count(), 5);
    assert_eq!(next.replace(", \"total\": 0", ""), LITE);
    assert!(spec.add_column(LITE, "phase", true).is_none());
    assert!(spec.add_column(LITE, "a.b", true).is_none());
}

#[test]
fn changing_literal_styles_preserves_other_options_and_expressions() {
    let c = Chart::parse(Format::Vega, VEGA).unwrap();
    let edited = sheet(&c)
        .set_appearance(VEGA, "opacity", "0.62".into())
        .unwrap();
    let mut expected = json(VEGA);
    expected["marks"][0]["encode"]["enter"]["opacity"] = json!({"value":0.62});
    assert_eq!(json(&edited), expected);
    assert!(edited.contains("datum.ms * 2"));
    render(Format::Vega, &edited);

    let lite = r#"{"mark":"point", "title":"A", "usermeta":{"count":1.0e0}}"#;
    let c = Chart::parse(Format::VegaLite, lite).unwrap();
    let after = sheet(&c)
        .set_appearance(lite, "size", "144".into())
        .unwrap();
    assert_eq!(
        after,
        lite.replace(r#""point""#, r#"{"type": "point", "size": 144}"#)
    );
    let c = Chart::parse(Format::VegaLite, &after).unwrap();
    let next = sheet(&c)
        .set_appearance(&after, "size", "72".into())
        .unwrap();
    assert_eq!(next, after.replace("144", "72"));
    render(Format::VegaLite, &next);
}

#[test]
fn computed_and_conditional_mark_styles_cannot_be_overwritten() {
    let raw = VEGA.replace(
        r##""fill": {"value": "#295f98"}"##,
        r#""fill":{"signal":"datum.paint"}, "opacity":{"signal":"datum.level"}"#,
    );
    let c = Chart::parse(Format::Vega, &raw).unwrap();
    let spec = sheet(&c);
    assert!(spec.set_appearance(&raw, "fill", quote("green")).is_none());
    assert!(spec.set_appearance(&raw, "opacity", "1".into()).is_none());
    let lite = r#"{"mark":{"type":"bar","opacity":{"expr":"datum.power"}},"encoding":{"size":{"field":"power"},"color":{"condition":{},"value":"gray"}}}"#;
    let c = Chart::parse(Format::VegaLite, lite).unwrap();
    let spec = sheet(&c);
    assert!(!spec.can_assign("color"));
    assert!(spec.set_appearance(lite, "size", "4".into()).is_none());
    assert!(spec.set_appearance(lite, "opacity", "0.2".into()).is_none());
}

#[test]
fn assigning_a_field_to_a_fixed_channel_replaces_only_a_plain_literal() {
    let base = LITE.replace(r#""xOffset":"#, r#""opacity": {"value":0.5},"xOffset":"#);
    let chart = Chart::parse(Format::VegaLite, &base).unwrap();
    let after = sheet(&chart).assign(&base, "opacity", 1).unwrap();
    assert_eq!(
        json(&after)["encoding"]["opacity"],
        json!({"field":"latency","type":"quantitative"})
    );
    render(Format::VegaLite, &after);
    let custom = base.replace(
        r#""value":0.5"#,
        r#""value":0.5,"condition":{"param":"hover"}"#,
    );
    let c = Chart::parse(Format::VegaLite, &custom).unwrap();
    assert!(sheet(&c).assign(&custom, "opacity", 1).is_none());
}

#[test]
fn over_limit_layers_are_never_silently_dropped() {
    let spec = json!({"layer":vec![json!({"mark":"bar"});MAX_LAYERS+1]}).to_string();
    assert!(Chart::parse(Format::VegaLite, &spec).is_err());
    assert!(Chart::parse(Format::VegaLite, r#"{"mark":"bar","layer":[]}"#).is_err());
}

#[test]
fn linked_encodings_are_reusable_without_inventing_rows_or_editing_urls() {
    let s = r#"{"data":{"url":"data/cars.json"},"encoding":{"x":{"field":"Year","type":"temporal"}},"layer":[{"mark":"point","encoding":{"y":{"field":"Horsepower","type":"quantitative"},"tooltip":[{"field":"Horsepower"},{"field":"Origin","type":"ordinal"}]}},{"mark":"point","data":{"values":[{"local":2}]}}]}"#;
    let chart = Chart::parse(Format::VegaLite, s).unwrap();
    let linked = sheet(&chart);
    assert!(linked.layer.linked && linked.layer.numeric.is_empty());
    assert!(linked.rows().is_empty() && linked.layer.plot.is_none());
    assert_eq!(linked.layer.fields.len(), 3);
    for (index, kind) in ["quantitative", "ordinal", "temporal"]
        .into_iter()
        .enumerate()
    {
        let next = linked.assign(s, "color", index).unwrap();
        let output = json(&next);
        let channel = &output["layer"][0]["encoding"]["color"];
        assert_eq!(channel["type"], kind);
        assert_eq!(output["data"], json(s)["data"]);
        assert_eq!(output["layer"][1], json(s)["layer"][1]);
        assert_eq!(linked.assign(s, "size", index).is_some(), index == 0);
    }
    let local = &chart.layers[1];
    assert!(!local.linked);
    assert_eq!(local.fields.len(), 1);
    assert_eq!(local.fields[0].name, "local");
}

#[test]
fn linked_vega_uses_declared_parser_types_and_keeps_calculated_columns() {
    let mut spec = json(VEGA);
    let table = &mut spec["data"][0];
    table.as_object_mut().unwrap().remove("values");
    table["url"] = json!("https://example.invalid/not-fetched.csv");
    table["format"] =
        json!({"type":"csv","parse":{"ms":"number","stage":"string","when":"date:%Y"}});
    let source = spec.to_string();
    let chart = Chart::parse(Format::Vega, &source).unwrap();
    let selected = sheet(&chart);
    assert!(selected.layer.linked && selected.rows().is_empty());
    let fields = &selected.layer.fields;
    assert_eq!(fields.len(), 4);
    assert!(fields[2].kind == Kind::Temporal);
    assert!(fields[3].kind == Kind::Computed);
    let next = selected.assign(&source, "y", 0).unwrap();
    assert_eq!(json(&next)["data"], spec["data"]);
    assert_eq!(json(&next)["scales"][1]["domain"]["field"], "ms");
}
