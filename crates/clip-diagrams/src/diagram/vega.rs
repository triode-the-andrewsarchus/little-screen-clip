//! Canonical Vega and Vega-Lite grammars in the shared bounded interpreter.
mod cache;
mod canvas;
mod datasets;
use super::{Format, Rendered};
use clip_diagram_protocol::ChartFrame;
use rquickjs::{Array, Ctx, Function, TypedArray, Value};
use serde::Deserialize;

const ENGINE: &str = include_str!("../../../../vendor/vega-js/build/vega.js");
const LITE: &str = include_str!("../../../../vendor/vega-lite-js/build/vega-lite.min.js");

#[derive(Deserialize)]
struct Chart {
    svg: String,
    warnings: Vec<String>,
    frame: Option<ChartFrame>,
}

pub(super) fn render(
    source: &str,
    format: Format,
    frame: Option<ChartFrame>,
) -> Result<Rendered, String> {
    let chart = chart(source, format == Format::VegaLite, frame)?;
    let mut image = super::rasterize_svg(chart.svg, true, super::final_image_policy(format))?;
    image.chart_frame = chart.frame;
    image.warnings.extend(chart.warnings);
    image.warnings = super::bounded_warnings(image.warnings);
    image.validate(format)?;
    Ok(image)
}

fn chart(source: &str, lite: bool, frame: Option<ChartFrame>) -> Result<Chart, String> {
    let name = if lite { "Vega-Lite" } else { "Vega" };
    let spec: serde_json::Value = serde_json::from_str(source.trim_start_matches('\u{feff}'))
        .map_err(|error| format!("{name} JSON: {error}"))?;
    if !spec.is_object() {
        return Err(format!("{name} requires a JSON specification object"));
    }
    if let Some(schema) = spec.get("$schema").and_then(serde_json::Value::as_str) {
        let expected = if lite { "/vega-lite/" } else { "/vega/" };
        if !schema.contains(expected) {
            return Err(format!("The declared schema does not match {name}"));
        }
    }
    if !lite
        && [
            "mark", "encoding", "layer", "facet", "repeat", "hconcat", "vconcat", "concat",
        ]
        .iter()
        .any(|key| spec.get(key).is_some())
    {
        return Err("This specification uses Vega-Lite fields; choose the Vega-Lite format".into());
    }
    let samples = cache::samples(&spec);
    let input =
        serde_json::json!({"lite":lite,"spec":spec,"samples":samples,"frame":frame}).to_string();
    let result = super::script::Program {
        name,
        stack_bytes: 2 * 1024 * 1024,
        scripts: &[
            include_str!("vega/prelude.js"),
            include_str!("vega/canvas.js"),
            include_str!("vega/clock.js"),
            ENGINE,
            if lite { LITE } else { "" },
        ],
        bridge: include_str!("vega/bridge.js"),
        entry: "__renderVega",
    }
    .call_configured(&input, install)?;
    let mut chart: Chart = serde_json::from_str(&result)
        .map_err(|error| format!("{name} generated an invalid chart response: {error}"))?;
    let (svg, limitations) = super::compose_svg(
        [chart.svg],
        super::fonts::metric_fonts(),
        "Arimo",
        super::ImagePolicy::Block,
        super::ViewportPolicy::Preserve,
    )?;
    chart.svg = svg;
    chart.warnings.extend(limitations);
    chart.warnings.push(if chart.frame.is_some() {
        "Playback runs timer updates. Pointer events, tooltips and input bindings stay inactive."
            .into()
    } else {
        "Static chart previews ignore pointer events, tooltips and input bindings.".into()
    });
    Ok(chart)
}

fn install(
    context: &Ctx<'_>,
    deadline: std::rc::Rc<super::script::Deadline>,
) -> rquickjs::Result<()> {
    canvas::install(context)?;
    datasets::install(context, deadline)?;
    context.globals().set(
        "__clipNumericOrder",
        Function::new(context.clone(), numeric_order)?,
    )
}

// CrossFilter constructs one sorted index per dimension. Comparing the
// same numbers through millions of JS callbacks dominates large charts.
// Preserve equal-key order (including signed zero) and leave mixed types,
// missing values and non-finite comparisons to Vega's original comparator.
fn numeric_order<'js>(
    ctx: Ctx<'js>,
    values: Array<'js>,
) -> rquickjs::Result<Option<TypedArray<'js, u32>>> {
    let n = values.len();
    if !(4096..=262_144).contains(&n) {
        return Ok(None);
    }
    let mut keys = Vec::with_capacity(n);
    for item in values.iter::<Value>() {
        let Some(value) = item?.as_number().filter(|v| v.is_finite()) else {
            return Ok(None);
        };
        keys.push(value);
    }
    let mut order = (0..n as u32).collect::<Vec<_>>();
    order.sort_by(|&a, &b| {
        keys[a as usize]
            .partial_cmp(&keys[b as usize])
            .expect("finite numeric keys")
    });
    TypedArray::new(ctx, order).map(Some)
}

#[cfg(test)]
fn svg(source: &str, lite: bool) -> Result<(String, Vec<String>), String> {
    let result = chart(source, lite, None)?;
    Ok((result.svg, result.warnings))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crossfilter_index_matches_stable_order_and_declines_non_numeric_keys() {
        let result = super::super::script::Program {
            name: "Vega order",
            stack_bytes: 2 * 1024 * 1024,
            scripts: &[ENGINE],
            bridge: r#"globalThis.checkOrder = () => {
                const keys = Array.from({length: 8192}, (_, i) => [0, -0, -1.5, 2, 2, 0.25][i % 6]);
                const expected = keys.map((_, i) => i).sort((a, b) => keys[a] - keys[b]);
                const order = __clipNumericOrder(keys);
                if (order.length !== expected.length || order.some((x,i) => x !== expected[i]))
                    throw Error('unstable or incorrect ordering');
                if (__clipNumericOrder([2,1]) || __clipNumericOrder(new Array(262145)))
                    throw Error('array outside the bounded range');
                for (const key of [NaN, Infinity, null, undefined, "5", {}]) {
                    keys[128] = key;
                    if (__clipNumericOrder(keys)) throw Error('expected Vega fallback');
                }
                return 'ok';
            };"#,
            entry: "checkOrder",
        }
        .call_configured("", install)
        .unwrap();
        assert_eq!(result, "ok");
    }

    #[test]
    fn canonical_vega_renders_data_transforms_scales_axes_and_marks() {
        let source = include_str!("../../../../docs/examples/diagrams/native-vega.vega.json");
        let (svg, warnings) = svg(source, false).unwrap();
        assert!(
            warnings
                .iter()
                .any(|warning| warning.contains("Static chart"))
        );
        assert!(svg.contains("#295f98"));
        assert!(svg.contains("<path"));
        assert!(!svg.contains("<text"));
        super::super::rasterize_svg(svg, true, super::super::ImagePolicy::Block).unwrap();
    }

    #[test]
    fn canonical_lite_compiles_layers_aggregation_and_facets() {
        for source in [
            include_str!("../../../../docs/examples/diagrams/native-vega-lite.vl.json"),
            r#"{"data":{"values":[{"g":"a","x":1},{"g":"a","x":3},{"g":"b","x":2}]},"facet":{"field":"g","type":"nominal"},"spec":{"mark":"bar","encoding":{"y":{"aggregate":"mean","field":"x","type":"quantitative"}}}}"#,
            r#"{"data":{"values":[{"x":1,"y":2},{"x":3,"y":4}]},"layer":[{"mark":"line"},{"mark":"point"}],"encoding":{"x":{"field":"x","type":"quantitative"},"y":{"field":"y","type":"quantitative"}}}"#,
        ] {
            let (svg, _) = svg(source, true).unwrap();
            assert!(svg.contains("<path"));
            super::super::rasterize_svg(svg, true, super::super::ImagePolicy::Block).unwrap();
        }
    }

    #[test]
    fn clone_prelude_preserves_compiler_value_types_and_shared_references() {
        let output = super::super::script::Program {
            name: "Vega clone",
            stack_bytes: 512 * 1024,
            scripts: &[include_str!("vega/prelude.js")],
            bridge: r#"globalThis.checkClone = () => {
                const buffer = new ArrayBuffer(4);
                const source = {date: new Date(1234), missing: undefined, number: NaN,
                    map: new Map([['x', new Set([2])]]), bytes: new Uint8Array(buffer),
                    other: new Uint16Array(buffer), holes: new Array(3)};
                source.self = source;
                const result = structuredClone(source);
                if (result === source || result.self !== result || result.date.getTime() !== 1234 ||
                    !Object.hasOwn(result, 'missing') || !Number.isNaN(result.number) ||
                    !result.map.get('x').has(2) || result.bytes.buffer !== result.other.buffer ||
                    result.bytes.buffer === buffer || result.holes.length !== 3 || 0 in result.holes)
                    throw Error('clone lost compiler value semantics');
                return 'ok';
            };"#,
            entry: "checkClone",
        }.call("").unwrap();
        assert_eq!(output, "ok");
    }

    #[test]
    fn timer_signals_keep_the_initial_frame_until_requested() {
        let spec = r##"{
            "signals":[{"name":"tick","value":4,"on":[{"events":"timer{1000}","update":"tick+1"}]}],
            "marks":[{"type":"rect","encode":{"enter":{"width":{"signal":"tick"},
                "height":{"value":8},"fill":{"value":"#307462"}}}}]
        }"##;
        let (image, notes) = svg(spec, false).unwrap();
        assert!(image.contains("#307462"));
        assert!(notes.iter().any(|note| note.contains("timer")), "{notes:?}");
        assert!(
            !notes.iter().any(|note| note.contains("Blocked timer")),
            "{notes:?}"
        );
    }

    #[test]
    fn authored_timer_replays_steps_with_one_epoch_and_without_advancing_passive_views() {
        let timed = r#"{
            "signals":[{"name":"tick","init":"seconds(now())","on":[{"events":"timer{1000}","update":"seconds(now())"}]}],
            "marks":[{"type":"rect","encode":{"update":{"width":{"signal":"tick+1"},"height":{"value":8}}}}]
        }"#;
        let initial = chart(timed, false, None).unwrap();
        let first = initial.frame.unwrap();
        assert_eq!((first.index, first.interval_ms), (0, 1000));
        let second = ChartFrame { index: 1, ..first };
        let next = chart(timed, false, Some(second)).unwrap();
        assert_eq!(next.frame, Some(second));
        assert_ne!(next.svg, initial.svg);
        assert_eq!(initial.svg, chart(timed, false, Some(first)).unwrap().svg);
        let mismatched = ChartFrame {
            interval_ms: 200,
            ..first
        };
        assert!(chart(timed, false, Some(mismatched)).is_err());
        let fast = timed.replace("timer{1000}", "timer{10}");
        assert!(chart(&fast, false, None).unwrap().frame.is_none());
    }

    #[test]
    fn fast_timers_settle_and_force_simulations_keep_their_static_shapes() {
        let timed = r##"{
            "signals":[{"name":"tick","value":4,"on":[{"events":"timer{0}","update":"min(20,tick+1)"}]}],
            "marks":[{"type":"rect","encode":{"update":{"width":{"signal":"tick"},
                "height":{"value":8},"fill":{"value":"#307462"}}}}]
        }"##;
        let (_, notes) = svg(timed, false).unwrap();
        assert!(
            notes
                .iter()
                .any(|note| note.contains("bounded static frame"))
        );
        let force = r##"{
            "width":200,"height":200,
            "data":[{"name":"nodes","values":[{"id":1},{"id":2},{"id":3}]}],
            "marks":[{"type":"symbol","from":{"data":"nodes"},
                "encode":{"enter":{"size":{"value":400},"fill":{"value":"#307462"}}},
                "transform":[{"type":"force","iterations":20,"forces":[
                    {"force":"center","x":100,"y":100},{"force":"collide","radius":18}
                ]}]}]
        }"##;
        let (svg, notes) = svg(force, false).unwrap();
        assert_eq!(svg.matches("#307462").count(), 3);
        assert!(notes.iter().any(|note| note.contains("Force layout")));
    }

    #[test]
    fn lite_geoshapes_use_the_feature_geometry_and_keep_their_color_encoding() {
        let chart = r##"{
            "width":300,"height":120,
            "data":{"values":[
                {"type":"Feature","geometry":{"type":"Point","coordinates":[-70,42]},"color":"#1b6548"},
                {"type":"Feature","geometry":{"type":"Point","coordinates":[-87,41]},"color":"#7f4831"}
            ]},
            "projection":{"type":"mercator"},
            "mark":"geoshape",
            "encoding":{"color":{"field":"color","type":"nominal","scale":null}}
        }"##;
        let (drawing, _) = svg(chart, true).unwrap();
        let scene = super::super::retained::prepare_preview(&drawing).unwrap();
        assert!(scene.tree.root().abs_bounding_box().unwrap().width() > 220.);
        assert!(drawing.contains("#1b6548"));
        assert!(drawing.contains("#7f4831"));
    }

    #[test]
    fn wordcloud_uses_bundled_font_glyphs_instead_of_blank_labels() {
        let source = r##"{
            "width":300,"height":180,
            "data":[{"name":"words","values":[{"name":"Map"},{"name":"Chart"},{"name":"Plot"}]}],
            "marks":[{"type":"text","from":{"data":"words"},
                "encode":{"enter":{"text":{"field":"name"},"fill":{"value":"#307462"}}},
                "transform":[{"type":"wordcloud","size":[300,180],"padding":1,"fontSize":25,
                    "text":{"field":"name"}}]}]
        }"##;
        let (svg, _) = svg(source, false).unwrap();
        assert_eq!(svg.matches("#307462").count(), 3);
    }

    #[test]
    fn linked_resources_are_errors_instead_of_plausible_empty_charts() {
        for uri in [
            "file:///etc/passwd",
            "https://example.invalid/data.json",
            "data:application/json,[1,2]",
        ] {
            let source = serde_json::json!({
                "data": {"url": uri}, "mark": "point",
                "encoding": {"x": {"field": "x", "type": "quantitative"}}
            })
            .to_string();
            assert!(svg(&source, true).unwrap_err().contains("inline data"));
            let source = serde_json::json!({"marks": [{"type":"image", "encode":{"enter":{"url":{"value":uri}}}}]}).to_string();
            assert!(svg(&source, false).unwrap_err().contains("inline data"));
        }
    }

    #[test]
    fn schemas_invalid_expressions_and_runtime_failures_are_reported() {
        for (source, lite) in [
            ("[]", true),
            ("{", false),
            (r#"{"mark":"bar","encoding":{}}"#, false),
            (
                r#"{"$schema":"https://vega.github.io/schema/vega-lite/v6.json"}"#,
                false,
            ),
            (r#"{"mark":"definitely-not-a-mark"}"#, true),
            (
                r#"{"signals":[{"name":"x","update":"require('fs')"}]}"#,
                false,
            ),
            (
                r#"{"signals":[{"name":"x","update":"datum.missing.field"}]}"#,
                false,
            ),
        ] {
            assert!(svg(source, lite).is_err(), "{source}");
        }
    }
}
