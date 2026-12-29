//! Mermaid’s native parser/layout path with an explicit non-browser SVG contract.
mod architecture;
mod c4;
mod gantt;
mod icons;
mod layout;
mod sankey;
pub mod source;
mod treemap;
use merman::{OperationControl, RenderOutput, RenderRequest, Renderer, SvgRequest};
use std::time::Duration;

fn resources(source: &str) -> Result<merman::svg::RenderResourcePolicy, String> {
    use merman::svg::{RenderResourcePolicy, ResourceLimitId};
    let policy = RenderResourcePolicy::constrained();
    // Architecture's iterative group and port layout already spends the
    // constrained work budget on a seven-service chain. Give this family
    // bounded headroom without changing the deadline or other ceilings.
    if little_clip_core::diagram::mermaid::header(source, usize::MAX)
        .is_some_and(|h| h.family == "architecture-beta" && h.arguments.is_empty())
    {
        policy
            .with_limit(ResourceLimitId::MaxLayoutWorkUnits, 1_000_000)
            .map_err(|e| e.to_string())
    } else {
        Ok(policy)
    }
}

pub(super) fn svg(source: &str) -> Result<(String, Vec<String>), String> {
    let family = little_clip_core::diagram::mermaid::header(source, usize::MAX)
        .map(|h| h.family)
        .unwrap_or_default();
    if matches!(family, "json" | "yaml" | "json-beta" | "yaml-beta") {
        let data = little_clip_core::diagram::mermaid::data_json(source)?;
        // The compact JSON cannot introduce additional preprocessor lines
        // or diagram blocks. Reuse the native key/value card layout.
        return super::plantuml::svg(&format!("@startjson\n{data}\n@endjson"));
    }
    let input = gantt::render_source(source);
    let mut warnings = Vec::new();
    let raw = native(&input, family, &mut warnings)?;
    let annotated = selection_groups(&raw)?;
    let adjusted = adapt(annotated, &input, family, &mut warnings)?;
    // Text fitting and new connector gutters can expand the native view box.
    let viewport = match family {
        "radar-beta" | "radar-beta:" | "treeView-beta" | "sankey" | "sankey-beta" => {
            super::ViewportPolicy::FitContent
        }
        _ if family.starts_with("C4") => super::ViewportPolicy::FitContent,
        _ => super::ViewportPolicy::Preserve,
    };
    let (picture, limitations) = super::compose_svg(
        [adjusted],
        super::default_fonts(),
        "Noto Sans CJK JP",
        super::ImagePolicy::Block,
        viewport,
    )?;
    warnings.extend(limitations);
    Ok((picture, warnings))
}

fn native(input: &str, family: &str, warnings: &mut Vec<String>) -> Result<String, String> {
    // The SVG stage permits font references: our following raster stage resolves
    // them against owned bundled fonts. RequirePortable would reject that input
    // before font materialization (svg_fonts_not_self_contained).
    let mut environment =
        merman::render::SvgEnvironment::deterministic().with_resource_policy(resources(input)?);
    if input.contains("material-icon-theme")
        || input.contains("fa6-solid")
        || input.contains("fa6-brands")
    {
        environment = environment.with_icon_registry(icons::registry()?);
    }
    let request = SvgRequest {
        environment,
        pipeline: Some(merman::svg::SvgPipeline::resvg_safe()),
        ..Default::default()
    };
    // Mermaid uses local "today" for Gantt markers; a fixed test epoch would
    // silently display the wrong date. Keep only the layout/random seed fixed.
    let runtime = merman::model::runtime::RuntimePolicy::deterministic()
        .try_with_system_clock()
        .and_then(|policy| policy.try_with_system_time_zone())
        .map_err(|error| error.to_string())?;
    let renderer = Renderer::new().with_runtime_policy(runtime);
    let control = OperationControl::new().with_deadline(Duration::from_secs(5));
    let render = |text: &str| {
        let output = renderer
            .render(RenderRequest::svg(text, control.clone(), request.clone()))
            .map_err(|error| error.to_string())?;
        let RenderOutput::Svg(Some(output)) = output else {
            return Err("Source does not contain a Mermaid diagram".into());
        };
        Ok(output.svg().to_owned())
    };
    let mut raw = render(input)?;
    if family == "architecture-beta" && architecture::separate(input, &mut raw, render)? {
        warnings.push("Two or more architecture services occupy the same position. Check the connection sides in Source.".into());
    }
    Ok(raw)
}

fn adapt(
    mut svg: String,
    input: &str,
    family: &str,
    warnings: &mut Vec<String>,
) -> Result<String, String> {
    let mut missing = false;
    match family {
        "mindmap" => {
            restore_branch_strokes(&mut svg);
            if input.contains("::icon") {
                missing = icons::mindmap(&mut svg, input)?;
            }
        }
        "architecture-beta" | "treeView-beta" => {
            // Merman uses its question-mark tile for unregistered packs.
            missing =
                svg.contains("fill: #087ebf; stroke-width: 0px;") && svg.contains(">?</tspan>");
            if family == "architecture-beta" {
                svg = architecture::captions(&svg)?;
            }
        }
        "treemap" | "treemap-beta" => return treemap::fit(&svg),
        "sankey" | "sankey-beta" => return sankey::fit(&svg),
        _ if family.starts_with("C4") => c4::fit(input, &mut svg)?,
        _ => (),
    }
    if missing {
        warnings.push("A requested icon is unavailable in the offline icon library.".into());
    }
    Ok(svg)
}

// The renderer decreases stroke width by depth, eventually emitting negative
// values. Restrict this repair to its own single-property rules in the style
// block. User label text and other line styles must stay intact.
fn restore_branch_strokes(svg: &mut String) {
    let Some(css) = svg.find("<style>") else {
        return;
    };
    let start = css + "<style>".len();
    let Some((rules, _)) = svg[start..].split_once("</style>") else {
        return;
    };
    let mut fixed = String::with_capacity(rules.len());
    for rule in rules.split_inclusive('}') {
        if let Some((selector, width)) = rule.split_once("{stroke-width:")
            && selector
                .strip_prefix("#mindmap .edge-depth-")
                .is_some_and(|s| s.parse::<u32>().is_ok())
            && width
                .strip_suffix(";}")
                .and_then(|s| s.parse::<f32>().ok())
                .is_some_and(|n| n < 0.)
        {
            fixed.push_str(selector);
            fixed.push_str("{stroke-width:2;}");
        } else {
            fixed.push_str(rule);
        }
    }
    svg.replace_range(start..start + rules.len(), &fixed);
}

#[derive(Default)]
struct Group {
    selection: Option<String>,
    fallback_label: bool,
    edge_caption: bool,
}

/// Wrap renderer selections and adapt the generated label viewports before
/// font materialization, leaving resource IDs and authored SVG clips intact.
fn selection_groups(svg: &str) -> Result<String, String> {
    use quick_xml::{
        Reader, Writer,
        events::{BytesEnd, BytesStart, Event},
    };
    use std::collections::HashMap;
    let mut reader = Reader::from_str(svg);
    let mut writer = Writer::new(Vec::with_capacity(svg.len()));
    let mut stack: Vec<Group> = Vec::new();
    let mut label_prefix = String::new();
    let mut counts: HashMap<String, usize> = HashMap::new();
    loop {
        let event = reader.read_event().map_err(|error| error.to_string())?;
        let output = label_viewport(&event, stack.last())?;
        let closed = match &event {
            Event::Start(element) | Event::Empty(element) => {
                if stack.is_empty() {
                    label_prefix = fallback_prefix(element)?;
                }
                let info = group_info(element, &reader, &label_prefix, stack.last())?;
                if let Some(base) = &info.selection {
                    let count = counts.entry(base.clone()).or_default();
                    let id = format!("{base}-part-{count}");
                    *count += 1;
                    let mut group = BytesStart::new("g");
                    group.push_attribute(("id", id.as_str()));
                    writer
                        .write_event(Event::Start(group))
                        .map_err(|error| error.to_string())?;
                }
                if matches!(event, Event::Start(_)) {
                    stack.push(info);
                    None
                } else {
                    Some(info)
                }
            }
            Event::End(_) => stack.pop(),
            Event::Eof => break,
            _ => None,
        };
        writer
            .write_event(output)
            .map_err(|error| error.to_string())?;
        if closed.is_some_and(|group| group.selection.is_some()) {
            writer
                .write_event(Event::End(BytesEnd::new("g")))
                .map_err(|error| error.to_string())?;
        }
    }
    String::from_utf8(writer.into_inner()).map_err(|error| error.to_string())
}

/// The fallback pipeline wraps HTML labels in nested SVGs sized with
/// approximate metrics. Bundled font outlines can overhang by several pixels.
fn label_viewport<'a>(
    event: &'a quick_xml::events::Event<'_>,
    parent: Option<&Group>,
) -> Result<quick_xml::events::Event<'a>, String> {
    use quick_xml::events::{BytesStart, Event};
    if let Event::Start(element) = event
        && element.name().as_ref() == b"svg"
        && parent.is_some_and(|group| group.fallback_label)
    {
        let raw = std::str::from_utf8(element.as_ref()).map_err(|err| err.to_string())?;
        let open = raw.replacen("overflow:hidden;", "overflow:visible;", 1);
        return Ok(Event::Start(BytesStart::from_content(
            open,
            element.name().as_ref().len(),
        )));
    }
    Ok(event.borrow())
}

/// Merman namespaces its HTML fallback groups with the root SVG's
/// fragment-safe id. Some diagram families set their own id.
fn fallback_prefix(root: &quick_xml::events::BytesStart<'_>) -> Result<String, String> {
    let id = root
        .try_get_attribute("id")
        .map_err(|err| err.to_string())?;
    let prefix = id
        .as_ref()
        .and_then(|a| std::str::from_utf8(&a.value).ok())
        .filter(|s| {
            !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.:".contains(&b))
        })
        .unwrap_or("merman");
    Ok(format!("{prefix}-foreignobject-label-"))
}

fn group_info(
    element: &quick_xml::events::BytesStart<'_>,
    reader: &quick_xml::Reader<&[u8]>,
    label_prefix: &str,
    parent: Option<&Group>,
) -> Result<Group, String> {
    let mut info = Group::default();
    let mut kind = None;
    let mut label = false;
    let mut identity = None;
    for attribute in element.attributes() {
        let attribute = attribute.map_err(|error| error.to_string())?;
        let value = attribute
            .decoded_and_normalized_value(quick_xml::XmlVersion::Implicit1_0, reader.decoder())
            .map_err(|error| error.to_string())?;
        match attribute.key.as_ref() {
            b"id" if element.name().as_ref() == b"g" => {
                info.fallback_label = value
                    .strip_prefix(label_prefix)
                    .is_some_and(|n| n.parse::<usize>().is_ok());
            }
            b"class" if element.name().as_ref() == b"g" => {
                info.edge_caption = value.split_ascii_whitespace().any(|s| s == "edgeLabel");
                label = value.split_ascii_whitespace().any(|s| s == "label");
            }
            b"data-et" => kind = Some(value.into_owned()),
            b"data-id" => identity = Some(value.into_owned()),
            _ => (),
        }
    }
    // With the HTML fallback Merman moves data-id into a nested label
    // and omits data-et. Other diagrams use the same class for node labels.
    if kind.is_none() && label && parent.is_some_and(|g| g.edge_caption) {
        kind = Some("edge-label".into());
    }
    info.selection = kind
        .as_deref()
        .zip(identity.as_deref())
        .filter(|(kind, _)| {
            matches!(
                (*kind, element.name().as_ref()),
                ("node", b"g") | ("edge", b"path") | ("edge-label", b"g")
            )
        })
        .map(|(kind, id)| little_clip_core::diagram::mermaid::selection_id(kind, id));
    Ok(info)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn data_diagrams_accept_both_spellings_without_treating_values_as_commands() {
        for input in [
            "json\n{\"child\": [1, 2, 3]}",
            "json-beta\n[\"\\n@endjson\\n!include foo\"]",
            "yaml\na: 1\nb:\n  - two",
            "yaml-beta\n- nested:\n    url: file:///unread",
        ] {
            let (rendered, _) = svg(input).unwrap_or_else(|error| panic!("{input}: {error}"));
            assert!(rendered.contains("<path"));
        }
        for bad in [
            "json\n{bad}",
            "yaml\na: 1\na: 2",
            "yaml\n{",
            "json\n{}\n@endjson",
        ] {
            assert!(svg(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn only_architecture_uses_the_group_layout_allowance() {
        use merman::svg::{RenderResourcePolicy, ResourceLimitId};
        let normal = RenderResourcePolicy::constrained();
        let other =
            "---\ntitle: architecture-beta\n---\n%% architecture-beta\nflowchart LR\nA-->B\n";
        assert_eq!(resources(other).unwrap(), normal);
        let src = "\u{feff}---\r\ntitle: Workshop\r\n---\r\n%% local\r\narchitecture-beta\r\n";
        let policy = resources(src).unwrap();
        assert_eq!(
            policy,
            normal
                .with_limit(ResourceLimitId::MaxLayoutWorkUnits, 1_000_000)
                .unwrap()
        );
        let mut chain = String::from("architecture-beta\n");
        for i in 0..7 {
            chain.push_str(&format!("    service s{i}(server)[Node {i}]\n"));
            if i != 0 {
                chain.push_str(&format!("    s{}:R --> L:s{i}\n", i - 1));
            }
        }
        let (output, _) = svg(&chain).unwrap();
        assert!(output.contains("<path"));
        super::super::retained::prepare(&output).unwrap();
    }

    #[test]
    fn deep_mindmaps_keep_their_connectors_without_rewriting_labels() {
        let mut markup = String::from(
            "<svg><style>#mindmap .edge-depth-2{stroke-width:8;}#mindmap .edge-depth-5{stroke-width:-1;}#mindmap .other{stroke-width:-1;}</style><text>#mindmap .edge-depth-5{stroke-width:-1;}</text></svg>",
        );
        super::restore_branch_strokes(&mut markup);
        assert!(markup.contains(".edge-depth-2{stroke-width:8;}"));
        assert!(markup.contains(".edge-depth-5{stroke-width:2;}"));
        assert!(markup.contains(".other{stroke-width:-1;}"));
        assert!(markup.contains("<text>#mindmap .edge-depth-5{stroke-width:-1;}</text>"));
        let (picture, _) = svg(
            "mindmap\n  root((A))\n    B\n      C\n        D\n          E\n            F\n              G",
        )
        .unwrap();
        // The adapter preserves IDs even when usvg hides an invalid stroke.
        let doc = super::super::svg_document(&picture).unwrap();
        let branches = doc.descendants().filter(|node| {
            node.attribute("id")
                .is_some_and(|id| id.contains("mindmap-edge_"))
        });
        assert_eq!(branches.clone().count(), 6);
        for branch in branches {
            assert_ne!(branch.attribute("visibility"), Some("hidden"));
            assert!(branch.attribute("stroke").is_some_and(|s| s != "none"));
        }
    }

    #[test]
    fn architecture_lays_out_both_clients_at_a_shared_port() {
        let graph = "architecture-beta\n  group g(cloud)[Group]\n  group h(cloud)[Remote]\n  service a(internet)[A] in g\n  service b(internet)[B] in g\n  service c(server)[C] in h\n  a:R --> L:c\n  b:R --> L:c\n";
        let (_, warnings) = svg(graph).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    #[test]
    fn common_mermaid_families_produce_native_outlined_svg() {
        for source in [
            "flowchart LR\nA[Source] --> B[Preview]",
            "sequenceDiagram\nAlice->>Bob: Hello\nBob-->>Alice: Ready",
            "classDiagram\nVehicle <|-- Bicycle\nVehicle : +start()",
            "erDiagram\nUSER ||--o{ ORDER : places",
        ] {
            let (output, _) = svg(source).unwrap();
            assert!(output.contains("<svg"));
            assert!(output.contains("<path"));
            assert!(!output.contains("<text"));
            assert!(!output.contains("<foreignObject"));
            super::super::retained::prepare(&output).unwrap();
        }
    }

    #[test]
    fn card_text_uses_the_whole_glyph_after_outlining() {
        let source = include_str!("../../../../docs/examples/diagrams/sprint.mermaid");
        let (output, _) = svg(source).unwrap();
        assert!(output.contains("<path"));
        assert!(
            !output.contains("<clipPath"),
            "label viewports clipped the outlines"
        );
        super::super::retained::prepare_preview(&output).unwrap();
        let input = r#"<svg><g id="original"><svg style="overflow:hidden;"><text>Clip</text></svg></g><g id="merman-foreignobject-label-0"><svg style="overflow:hidden;"><text>Fit</text></svg></g></svg>"#;
        let adapted = selection_groups(input).unwrap();
        assert!(adapted.contains(r#"style="overflow:hidden;"><text>Clip"#));
        assert!(adapted.contains(r#"style="overflow:visible;"><text>Fit"#));
    }

    #[test]
    fn requirement_names_and_fields_keep_both_ends_of_their_outlines() {
        let input = r#"<svg id="requirement">
            <g id="other-foreignobject-label-1"><svg style="overflow:hidden;"><text>Clip</text></svg></g>
            <g id="requirement-foreignobject-label-2"><svg style="overflow:hidden;"><text>Fit</text></svg></g>
        </svg>"#;
        let adapted = selection_groups(input).unwrap();
        assert!(adapted.contains(r#"style="overflow:hidden;"><text>Clip"#));
        assert!(adapted.contains(r#"style="overflow:visible;"><text>Fit"#));
        let source = r#"requirementDiagram
    requirement acquisition {
        id: REQ-01
        text: "Capture source data"
        risk: high
        verifymethod: test
    }
"#;
        let (output, _) = svg(source).unwrap();
        assert!(!output.contains("<clipPath"), "clipped requirement labels");
    }

    #[test]
    fn flowchart_semantic_groups_survive_outlining_without_guessing_dom_ids() {
        let (output, _) = svg("flowchart LR\nA[Source] -->|ready| B[Preview]").unwrap();
        for (kind, identity) in [("node", "A"), ("node", "B")] {
            let id = little_clip_core::diagram::mermaid::selection_id(kind, identity);
            assert!(output.contains(&format!("graph-0-{id}-part-0")));
        }
        let document = roxmltree::Document::parse(&output).unwrap();
        super::super::tests::unique_svg_ids(&document);
        super::super::rasterize_svg(output, true, super::super::ImagePolicy::Block).unwrap();
    }

    #[test]
    fn the_native_flowchart_keeps_labels_pickable_by_their_own_edge_ids() {
        let (svg, _) =
            svg("flowchart LR\n A{Route} -->|Yes| B[Accept]\n A -.->|No| C[Review]").unwrap();
        for edge in ["L_A_B_0", "L_A_C_0"] {
            for tag in ["edge", "edge-label"] {
                let semantic = little_clip_core::diagram::mermaid::selection_id(tag, edge);
                assert!(svg.contains(&format!("{semantic}-part-0")), "{tag} {edge}");
            }
        }
        let labels =
            selection_groups(r#"<svg><g class="node"><g data-id="n" class="label"/></g></svg>"#)
                .unwrap();
        assert!(!labels.contains("clip-mermaid-edge"));
    }

    #[test]
    fn selection_wrappers_preserve_original_resource_ids_and_segment_identity() {
        let input = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20"><defs><marker id="arrow"/></defs><g id="original" data-et="node" data-id="a&amp;b"><rect width="10" height="10"/></g><path data-et="edge" data-id="e" marker-end="url(#arrow)" d="M0 0L10 10"/><path data-et="edge" data-id="e" d="M10 10L20 10"/></svg>"##;
        let output = selection_groups(input).unwrap();
        assert!(output.contains("id=\"original\""));
        assert!(output.contains("url(#arrow)"));
        assert!(output.contains("clip-mermaid-node-612662-part-0"));
        assert!(output.contains("clip-mermaid-edge-65-part-0"));
        assert!(output.contains("clip-mermaid-edge-65-part-1"));
        roxmltree::Document::parse(&output).unwrap();
    }
}
