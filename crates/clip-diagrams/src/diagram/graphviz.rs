//! Native DOT layout, with file loading disabled before any layout begins.
pub(super) fn svg(source: &str) -> Result<(String, Vec<String>), String> {
    let source = source.trim_start_matches('\u{feff}');
    // This library switch rejects image/shapefile/HTML IMG paths before lookup.
    // Set it directly in the disposable worker, without mutating environment
    // variables or trusting a diagram's own imagepath. It survives run resets.
    graphviz_pure_core::usershape::set_server_name(Some("native diagram preview"));
    let mut warnings = Vec::new();
    let (engine, defaults) = preflight(source, &mut warnings)?;
    let result = graphviz_pure::render_dot_all(source, engine, "svg_inline", &defaults)
        .map_err(|error| error.to_string())?;
    let (diagrams, diagnostics) = result.into_parts();
    if let Some(error) = diagnostics.iter().find(|item| {
        matches!(
            item.level(),
            graphviz_pure::DiagnosticLevel::Error | graphviz_pure::DiagnosticLevel::CountedAsError
        )
    }) {
        return Err(error.message().trim().to_owned());
    }
    if diagrams.is_empty() || diagrams.len() > 16 {
        return Err("DOT previews require between one and sixteen graphs".into());
    }
    for item in diagnostics {
        let text = item.message().trim().trim_start_matches("Warning: ");
        let message = if text.contains("file loading is disabled because") {
            "Linked image and shape files are disabled in diagram previews"
        } else if text.starts_with("no value for width of non-ASCII character ") {
            // The native layout reports the first UTF-8 byte. The actual
            // glyph is drawn later with the bundled font.
            "Graphviz estimated the width of some characters. Check the spacing of labels."
        } else {
            text
        };
        warnings.push(message.to_owned());
    }
    let diagrams = diagrams.into_iter().map(|svg| {
        // The inline writer expects an SVG host and omits its namespaces.
        let namespaced = svg.replacen("<svg ", "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" ", 1);
        fit_graph(namespaced)
    }).collect::<Result<Vec<_>, String>>()?;
    let (svg, limitations) = super::compose_svg(
        diagrams,
        super::fonts::metric_fonts(),
        "Tinos",
        super::ImagePolicy::Block,
        super::ViewportPolicy::FitContent,
    )?;
    warnings.extend(limitations);
    Ok((svg, warnings))
}

// DOT emits dimensions in points, which usvg converts at 96 dpi. For
// very wide graphs, put the complete drawing in a smaller outer SVG before
// normalization. No individual bitmap or retained viewport gets larger.
fn fit_graph(svg: String) -> Result<String, String> {
    let document = super::engine_document(&svg)?;
    let root = document.root_element();
    let points = |name| {
        root.attribute(name)?
            .strip_suffix("pt")?
            .parse::<f32>()
            .ok()
    };
    let (Some(w), Some(h)) = (points("width"), points("height")) else {
        return Ok(svg);
    };
    if w.max(h) <= 12_000.0 {
        return Ok(svg);
    }
    if !w.is_finite() || !h.is_finite() || w.min(h) <= 0.0 || w.max(h) > 49_152.0 {
        return Err("DOT page exceeds the graph layout budget".into());
    }
    let scale = 12_000.0 / w.max(h);
    Ok(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{}pt" height="{}pt"><g transform="scale({scale})">{svg}</g></svg>"#,
        w * scale,
        h * scale
    ))
}

fn preflight(
    source: &str,
    warnings: &mut Vec<String>,
) -> Result<(&'static str, graphviz_pure::GlobalAttrs), String> {
    // Use the same native parser and character codec as the facade. Inspect
    // count/resources before paying for layout, then drop this temporary model.
    // The facade's second parse supplies its complete normal diagnostics.
    let (graphs, _) = graphviz_pure_core::diag::capture(|| {
        graphviz_pure_parser::parse_dot_all(
            &graphviz_pure_core::charset::from_text(source),
            &graphviz_pure::GlobalAttrs::default(),
        )
    });
    let graphs = graphs
        .map_err(|error| graphviz_pure_core::charset::to_text(&error.to_string()).into_owned())?;
    if graphs.is_empty() || graphs.len() > 16 {
        return Err("DOT previews require between one and sixteen graphs".into());
    }
    if graphs.iter().any(|graph| {
        graph
            .graph_attrs
            .get("stylesheet")
            .is_some_and(|value| !value.is_empty())
    }) {
        warnings.push("External diagram stylesheets are not loaded".into());
    }
    // A layout exported as DOT carries a page box and positions in points.
    // Preserve them with neato -n2, including any supplied edge splines.
    // Partial positions, engine-specific inputs and mixed documents still
    // use normal layout, where user-authored pos values may be in inches.
    let positioned = graphs.iter().all(|graph| {
        !graph.graph_attrs.contains_key("layout")
            && graph.graph_attrs.get("bb").is_some_and(|bb| !bb.is_empty())
            && !graph.nodes.is_empty()
            && graph
                .nodes
                .iter()
                .all(|node| node.attrs.get("pos").is_some_and(|pos| valid_position(pos)))
    });
    Ok((
        if positioned { "nop2" } else { "dot" },
        layout_defaults(&graphs),
    ))
}

// Frontend overrides apply to every graph and take precedence over DOT
// declarations. Never replace an explicit setting in a mixed document.
fn layout_defaults(graphs: &[graphviz_pure_core::Graph]) -> graphviz_pure::GlobalAttrs {
    let mut defaults = graphviz_pure::GlobalAttrs::default();
    if graphs
        .iter()
        .all(|graph| !graph.graph_attrs.contains_key("outputorder"))
    {
        defaults
            .graph
            .insert("outputorder".into(), "edgesfirst".into());
    }
    // A crowded initial embedding makes Prism rebuild the triangulation
    // many times. Start large force-directed layouts farther apart, then
    // let the ordinary overlap removal and shrinking passes finish.
    if let [graph] = graphs
        && graph.nodes.len() >= 512
        && graph.graph_attrs.get("layout").is_some_and(|s| s == "sfdp")
        && graph
            .graph_attrs
            .get("overlap")
            .is_some_and(|s| matches!(s.as_str(), "prism" | "false"))
        && !graph.graph_attrs.contains_key("overlap_scaling")
        && !graph.graph_attrs.contains_key("overlap_shrink")
    {
        defaults
            .graph
            .insert("overlap_scaling".into(), "-16".into());
    }
    defaults
}

fn valid_position(value: &str) -> bool {
    let Some((x, y)) = value.trim_end_matches('!').split_once(',') else {
        return false;
    };
    [x, y]
        .into_iter()
        .all(|v| v.trim().parse::<f64>().is_ok_and(f64::is_finite))
}

pub(super) fn rgb([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

pub(super) fn foreground([r, g, b]: [u8; 3]) -> &'static str {
    if little_clip_core::palette::contrast_ratio((r, g, b), (0, 0, 0))
        >= little_clip_core::palette::contrast_ratio((r, g, b), (255, 255, 255))
    {
        "#000000"
    } else {
        "#ffffff"
    }
}

/// Escapes authored text for generated DOT HTML labels; identities stay ordinal.
pub(super) fn label(text: &str) -> String {
    quick_xml::escape::escape(text)
        .replace('\r', "")
        .replace('\n', "<BR ALIGN=\"LEFT\"/>")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dense_prism_layout_gets_a_head_start_only_when_spacing_is_unspecified() {
        let nodes = (0..512).map(|n| format!("n{n};")).collect::<String>();
        let source = format!("graph {{ layout=sfdp; overlap=prism; {nodes} }}");
        let spacing = |s: &str| {
            let (_, defaults) = preflight(s, &mut Vec::new()).unwrap();
            defaults.graph.get("overlap_scaling").cloned()
        };
        assert_eq!(spacing(&source).as_deref(), Some("-16"));
        for option in [
            "overlap_scaling=2",
            "overlap_shrink=false",
            "overlap=prism0",
            "layout=neato",
        ] {
            let custom = source.replace("n0;", &format!("{option}; n0;"));
            assert_eq!(spacing(&custom), None);
        }
        assert_eq!(spacing(&format!("{source}\ngraph {{ x }}")), None);
        assert_eq!(spacing(&source.replace(&nodes, "x -- y")), None);
    }

    #[test]
    fn exported_dot_keeps_point_coordinates_and_explicit_paint_order_wins() {
        let graph =
            r#"digraph { graph [bb="0,0,800,100"]; a [pos="40,50"]; b [pos="760,50"]; a -> b }"#;
        let (drawing, _) = svg(graph).unwrap();
        let page = super::super::retained::prepare_preview(&drawing).unwrap();
        assert!(page.tree.size().width() > 8. * page.tree.size().height());
        assert!(drawing.find("-edge1").unwrap() < drawing.find("-node1").unwrap());
        let explicit = graph.replace("graph [", "graph [outputorder=nodesfirst, ");
        let (drawing, _) = svg(&explicit).unwrap();
        assert!(drawing.find("-node1").unwrap() < drawing.find("-edge1").unwrap());
        for modified in [
            graph.replace("760,50", ""),
            graph.replace("760,50", "NaN,50"),
            graph.replace("graph [", "graph [layout=dot, "),
        ] {
            assert_eq!(preflight(&modified, &mut Vec::new()).unwrap().0, "dot");
        }
    }

    #[test]
    fn wide_point_viewports_scale_the_entire_graph_with_both_ends_visible() {
        use super::super::{
            ImagePolicy, ViewportPolicy, compose_svg, default_fonts, rasterize_svg,
        };
        let source = r#"<svg xmlns="http://www.w3.org/2000/svg" width="24000pt" height="1200pt" viewBox="0 0 24000 1200"><rect width="600" height="1200" fill="red"/><rect x="23400" width="600" height="1200" fill="blue"/></svg>"#;
        let graph = fit_graph(source.into()).unwrap();
        let (svg, _) = compose_svg(
            [graph],
            default_fonts(),
            "Tinos",
            ImagePolicy::Block,
            ViewportPolicy::FitContent,
        )
        .unwrap();
        let rendered = rasterize_svg(svg, true, ImagePolicy::Block).unwrap();
        let bitmap = image::load_from_memory(&rendered.png).unwrap().to_rgb8();
        let mid = bitmap.height() / 2;
        assert_eq!(bitmap.get_pixel(8, mid).0, [255, 0, 0]);
        assert_eq!(bitmap.get_pixel(bitmap.width() / 2, mid).0, [255; 3]);
        assert_eq!(bitmap.get_pixel(bitmap.width() - 8, mid).0, [0, 0, 255]);
        assert!(fit_graph(source.replace("24000pt", "49153pt")).is_err());
    }

    #[test]
    fn unicode_width_advice_describes_spacing_without_reporting_utf8_bytes() {
        let (_, warnings) = svg(r#"digraph { a [label="0.25 mm² (≈ 23 AWG)"]; }"#).unwrap();
        assert!(
            warnings
                .iter()
                .any(|text| text.contains("spacing of labels")),
            "{warnings:?}"
        );
        assert!(
            warnings
                .iter()
                .all(|text| !text.contains("non-ASCII character"))
        );
    }

    #[test]
    fn native_graphviz_renders_all_layout_engines_with_outlined_labels() {
        for engine in [
            "dot",
            "neato",
            "fdp",
            "sfdp",
            "circo",
            "twopi",
            "osage",
            "patchwork",
        ] {
            let source = format!(
                "digraph {{ layout={engine}; a [label=\"Source\"]; b [label=\"Preview\"]; a -> b; b -> c }}"
            );
            let (svg, _) = svg(&source).unwrap_or_else(|error| panic!("{engine}: {error}"));
            assert!(svg.contains("<path"));
            assert!(!svg.contains("<text"));
            super::super::rasterize_svg(svg, true, super::super::ImagePolicy::Block).unwrap();
        }
        assert!(svg("\u{feff}digraph { a -> b }").is_ok());
    }

    #[test]
    fn multiple_graphs_keep_all_diagrams_and_isolate_gradient_references() {
        let source = "digraph A { node [style=filled fillcolor=\"red:yellow\"]; a -> b }\ndigraph B { node [style=filled fillcolor=\"blue:green\"]; c -> d }";
        let (svg, _) = svg(source).unwrap();
        let document = roxmltree::Document::parse(&svg).unwrap();
        assert_eq!(
            document
                .root_element()
                .children()
                .filter(|node| node.has_tag_name("g"))
                .count(),
            2
        );
        let ids = super::super::tests::unique_svg_ids(&document);
        assert!(ids.iter().any(|id| id.starts_with("graph-0-")));
        assert!(ids.iter().any(|id| id.starts_with("graph-1-")));
        super::super::rasterize_svg(svg, true, super::super::ImagePolicy::Block).unwrap();
        assert!(
            self::svg("digraph { a -> b }\ndigraph { c -> }").is_err(),
            "errors after the first graph must not disappear"
        );
    }

    #[test]
    fn file_assets_are_denied_and_reported_without_opening_their_paths() {
        let directory = tempfile::tempdir().unwrap();
        let png_path = directory.path().join("image.png");
        let eps_path = directory.path().join("shape.eps");
        image::RgbaImage::from_pixel(40, 20, image::Rgba([255, 0, 0, 255]))
            .save(&png_path)
            .unwrap();
        std::fs::write(
            &eps_path,
            "%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: 0 0 40 20\n",
        )
        .unwrap();
        let png = serde_json::to_string(&png_path.to_string_lossy()).unwrap();
        let eps = serde_json::to_string(&eps_path.to_string_lossy()).unwrap();
        for source in [
            format!("digraph {{ a [image={png}] }}"),
            format!("digraph {{ a [shape=epsf shapefile={eps}] }}"),
            format!("digraph {{ a [label=<<TABLE><TR><TD><IMG SRC={png}/></TD></TR></TABLE>>] }}"),
        ] {
            match svg(&source) {
                Ok((_, warnings)) => assert!(
                    warnings
                        .iter()
                        .any(|warning| warning.contains("disabled") || warning.contains("unsafe")),
                    "{warnings:?}"
                ),
                Err(error) => assert!(
                    error.contains("image") || error.contains("label"),
                    "{error}"
                ),
            }
        }
        let (_, warnings) = svg("digraph { stylesheet=\"file:///etc/shadow\"; a -> b }").unwrap();
        assert!(
            warnings
                .iter()
                .any(|warning| warning.contains("stylesheets are not loaded"))
        );
        assert!(
            svg(&"digraph {}\n".repeat(17))
                .unwrap_err()
                .contains("sixteen")
        );
    }
}
