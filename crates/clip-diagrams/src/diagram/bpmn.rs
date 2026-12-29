//! BPMN semantic models and authored DI, without scripts or resource resolution.
use bpmnkit_bpmn::{
    Attrs, BpmnBounds, BpmnDataObjectReference, BpmnDefinitions, BpmnDiPlane, BpmnFlowElement,
    BpmnFlowNodeBase, BpmnProcess,
};
use bpmnkit_render::{ColorMode, FontOptions, RenderOptions, RenderWarning};
use std::collections::{BTreeSet, HashMap, HashSet};

const MODEL: &str = "http://www.omg.org/spec/BPMN/20100524/MODEL";
const BPMNDI: &str = "http://www.omg.org/spec/BPMN/20100524/DI";
const DC: &str = "http://www.omg.org/spec/DD/20100524/DC";
const DI: &str = "http://www.omg.org/spec/DD/20100524/DI";

pub(super) fn svg(source: &str) -> Result<(String, Vec<String>), String> {
    let document = preflight(source)?;
    let mut definitions = parse_model(source, &document)?;
    normalize_colors(&document, &mut definitions);
    let data_ports = add_authored_data_ports(&document, &mut definitions);
    place_external_captions(&document, &mut definitions, &data_ports);
    let mut warnings = Vec::new();
    if definitions
        .diagrams
        .iter()
        .all(|diagram| diagram.plane.shapes.is_empty())
    {
        definitions = bpmnkit_layout::apply_auto_layout_owned(
            definitions,
            bpmnkit_layout::LayoutEngine::Semantic,
            None,
        );
        warnings.push("No authored layout; the preview uses automatic layout".into());
        if definitions.collaborations.len() > 1 {
            warnings.push("Automatic layout uses the first collaboration; other collaborations may be incomplete".into());
        }
    }
    let diagrams = std::mem::take(&mut definitions.diagrams);
    if diagrams.is_empty() || diagrams.len() > 16 {
        return Err("BPMN previews require between one and sixteen diagram planes".into());
    }
    let options = RenderOptions::default()
        .background(false)
        .element_ids(!data_ports.is_empty())
        .colors(ColorMode::Di)
        .font(FontOptions {
            family: "Noto Sans CJK JP".into(),
            ..Default::default()
        });
    let mut rendered_ids = HashSet::new();
    let mut missing_ids = BTreeSet::new();
    let mut svgs = Vec::new();
    for diagram in diagrams {
        // DI IDs are optional. Isolate the chosen plane rather than inventing IDs
        // or selecting another plane when two optional IDs are both empty.
        definitions.diagrams.clear();
        definitions.diagrams.push(diagram);
        let rendered = bpmnkit_render::bpmn_to_svg(&definitions, &options)
            .map_err(|error| error.to_string())?;
        rendered_ids.extend(rendered.elements.into_iter().map(|element| element.id));
        missing_ids.extend(
            rendered
                .warnings
                .into_iter()
                .filter_map(|warning| match warning {
                    RenderWarning::ElementWithoutDi { id } => Some(id),
                    _ => None,
                }),
        );
        let plane = &definitions.diagrams[0].plane;
        svgs.push(draw_data_port_markers(rendered.markup, plane, &data_ports)?);
    }
    if rendered_ids.is_empty() {
        return Err("BPMN contains no drawable elements".into());
    }
    warnings.extend(unshown_geometry(&document, &rendered_ids, missing_ids));
    let (svg, limitations) = super::compose_svg(
        svgs,
        super::default_fonts(),
        "Noto Sans CJK JP",
        super::ImagePolicy::Block,
        super::ViewportPolicy::FitContent,
    )?;
    warnings.extend(limitations);
    Ok((svg, warnings))
}

fn unshown_geometry(
    document: &roxmltree::Document<'_>,
    rendered: &HashSet<String>,
    mut missing: BTreeSet<String>,
) -> Option<String> {
    // A visible reference represents the data definition without a second shape.
    let visible_objects: HashSet<_> = document
        .descendants()
        .filter(|node| node.has_tag_name((MODEL, "dataObjectReference")))
        .filter(|node| node.attribute("id").is_some_and(|id| rendered.contains(id)))
        .filter_map(|node| node.attribute("dataObjectRef"))
        .collect();
    missing.retain(|id| !rendered.contains(id) && !visible_objects.contains(id.as_str()));
    (!missing.is_empty()).then(|| {
        format!(
            "{} BPMN elements have no displayed geometry: {}",
            missing.len(),
            missing
                .iter()
                .take(12)
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        )
    })
}

struct DataPort {
    name: Option<String>,
    output: bool,
}

/// The render library stores process inputs and outputs as opaque XML. Reuse
/// its data-object shape, DI colors, captions and composition for visible ports.
fn add_authored_data_ports(
    document: &roxmltree::Document<'_>,
    definitions: &mut BpmnDefinitions,
) -> HashMap<String, DataPort> {
    let visible: HashSet<&str> = definitions
        .diagrams
        .iter()
        .flat_map(|diagram| &diagram.plane.shapes)
        .map(|shape| shape.bpmn_element.as_str())
        .collect();
    let mut data = BpmnProcess::default();
    let mut markers = HashMap::new();
    for node in document.descendants().filter(|node| {
        node.has_tag_name((MODEL, "dataInput")) || node.has_tag_name((MODEL, "dataOutput"))
    }) {
        let Some(id) = node.attribute("id").filter(|id| visible.contains(id)) else {
            continue;
        };
        if node
            .ancestors()
            .any(|ancestor| ancestor.has_tag_name((MODEL, "extensionElements")))
        {
            continue;
        }
        let name = node.attribute("name").map(str::to_owned);
        data.contents
            .flow_elements
            .push(BpmnFlowElement::DataObjectReference(
                BpmnDataObjectReference {
                    base: BpmnFlowNodeBase {
                        id: id.into(),
                        name: name.clone(),
                        ..Default::default()
                    },
                    is_collection: node.attribute("isCollection").map(|value| value == "true"),
                    ..Default::default()
                },
            ));
        markers.insert(
            id.into(),
            DataPort {
                name,
                output: node.has_tag_name((MODEL, "dataOutput")),
            },
        );
    }
    if !markers.is_empty() {
        definitions.processes.push(data);
    }
    markers
}

fn draw_data_port_markers(
    mut svg: String,
    plane: &BpmnDiPlane,
    outputs: &HashMap<String, DataPort>,
) -> Result<String, String> {
    if outputs.is_empty() {
        return Ok(svg);
    }
    let shapes: HashMap<_, _> = plane
        .shapes
        .iter()
        .filter_map(|shape| {
            let id = shape.bpmn_element.as_str();
            outputs.get(id).map(|port| (id, (shape, port.output)))
        })
        .collect();
    let document = super::engine_document(&svg)?;
    let mut additions = Vec::new();
    for group in document
        .root_element()
        .children()
        .filter(|node| node.has_tag_name("g"))
    {
        let Some((shape, output)) = group
            .attribute("data-element-id")
            .and_then(|id| shapes.get(id))
        else {
            continue;
        };
        let Some(child) = group.children().rfind(roxmltree::Node::is_element) else {
            continue;
        };
        let size = 12.0_f64
            .min(shape.bounds.width / 2.0)
            .min(shape.bounds.height / 2.0);
        if size == 0.0 {
            continue;
        }
        let color = shape
            .unknown_attributes
            .get("bioc:stroke")
            .and_then(|stroke| stroke.parse::<svgtypes::Color>().ok())
            .unwrap_or(svgtypes::Color::black());
        let stroke = format!("#{:02x}{:02x}{:02x}", color.red, color.green, color.blue);
        let fill = if *output { stroke.as_str() } else { "none" };
        additions.push((
            child.range().end,
            format!(
                r#"<path d="M0 3H5V0L10 5L5 10V7H0Z" transform="translate(3 4) scale({})" fill="{fill}" stroke="{stroke}" stroke-width="1.2"/>"#,
                size / 10.0
            ),
        ));
    }
    for (position, marker) in additions.into_iter().rev() {
        svg.insert_str(position, &marker);
    }
    Ok(svg)
}

// Adapt the parser's root-attribute requirement, separately from rendering and
// geometry. This model is transient; editor saves always retain the source text.
fn parse_model(
    source: &str,
    document: &roxmltree::Document<'_>,
) -> Result<BpmnDefinitions, String> {
    // BPMN makes the root ID optional, while the parser requires the attribute.
    // Supply an empty ID only to its private input; never serialize this copy or
    // change offsets/source used by the editor. No drawable object uses this ID.
    let parse_source = if document.root_element().attribute("id").is_none() {
        let start = document.root_element().range().start + 1;
        let end = start
            + source[start..]
                .find([' ', '\n', '\r', '\t', '/', '>'])
                .ok_or("Invalid BPMN root tag")?;
        std::borrow::Cow::Owned(format!("{} id=\"\"{}", &source[..end], &source[end..]))
    } else {
        std::borrow::Cow::Borrowed(source)
    };
    bpmnkit_bpmn::parse_bpmn(&parse_source).map_err(|error| error.to_string())
}

fn preflight(source: &str) -> Result<roxmltree::Document<'_>, String> {
    let document = roxmltree::Document::parse_with_options(
        source,
        roxmltree::ParsingOptions {
            nodes_limit: 16_384,
            ..Default::default()
        },
    )
    .map_err(|error| format!("Invalid BPMN XML: {error}"))?;
    if !document.root_element().has_tag_name((MODEL, "definitions")) {
        return Err("BPMN requires a definitions root in the BPMN 2.0 model namespace".into());
    }
    let mut ids = HashSet::new();
    for node in document.descendants().filter(roxmltree::Node::is_element) {
        if node.ancestors().take(66).count() > 64 {
            return Err("BPMN XML exceeds the nesting budget".into());
        }
        // Vendor extension trees are inert data, not BPMN merely because a
        // local name happens to match. The library skips this container.
        if node
            .ancestors()
            .skip(1)
            .any(|parent| parent.has_tag_name((MODEL, "extensionElements")))
        {
            continue;
        }
        let tag = node.tag_name();
        let required = match tag.name() {
            "BPMNDiagram" | "BPMNPlane" | "BPMNShape" | "BPMNEdge" | "BPMNLabel"
            | "BPMNLabelStyle" => Some(BPMNDI),
            "Bounds" | "Font" => Some(DC),
            "waypoint" => Some(DI),
            name if bpmnkit_spec::elements::bpmn_element(name).is_some() => Some(MODEL),
            _ => None,
        };
        if required.is_some_and(|namespace| tag.namespace() != Some(namespace)) {
            return Err(format!(
                "Incorrect XML namespace for BPMN element {}",
                tag.name()
            ));
        }
        if let Some(id) = node.attribute("id")
            && (id.is_empty() || !ids.insert(id))
        {
            return Err(format!("Empty or duplicate BPMN ID: {id}"));
        }
        if matches!(tag.namespace(), Some(DC | DI)) {
            validate_geometry(node)?;
        }
    }
    Ok(document)
}

// Keep geometry validation independent of semantic parsing: the native model
// otherwise defaults missing coordinates and accepts NaN as an ordinary float.
fn validate_geometry(node: roxmltree::Node<'_, '_>) -> Result<(), String> {
    let required: &[&str] = match node.tag_name().name() {
        "Bounds" => &["x", "y", "width", "height"],
        "waypoint" => &["x", "y"],
        _ => &[],
    };
    if required.iter().any(|name| node.attribute(*name).is_none()) {
        return Err("BPMN geometry is missing a required coordinate or dimension".into());
    }
    for attribute in node.attributes().filter(|attribute| {
        attribute.namespace().is_none()
            && matches!(attribute.name(), "x" | "y" | "width" | "height" | "size")
    }) {
        let value = attribute
            .value()
            .parse::<f64>()
            .map_err(|_| "Invalid BPMN geometry")?;
        let dimension = matches!(attribute.name(), "width" | "height" | "size");
        if !value.is_finite() || value.abs() > 16_384.0 || (dimension && value < 0.0) {
            return Err("BPMN geometry exceeds the finite viewport budget".into());
        }
    }
    Ok(())
}

fn normalize_colors(document: &roxmltree::Document<'_>, definitions: &mut BpmnDefinitions) {
    let planes = document
        .root_element()
        .children()
        .filter(|node| node.has_tag_name((BPMNDI, "BPMNDiagram")))
        .map(|node| {
            node.children()
                .find(|child| child.has_tag_name((BPMNDI, "BPMNPlane")))
        });
    for (diagram, plane) in definitions.diagrams.iter_mut().zip(planes) {
        let Some(plane) = plane else { continue };
        let records = |tag| {
            plane
                .children()
                .filter(move |node| node.has_tag_name((BPMNDI, tag)))
        };
        for (shape, node) in diagram.plane.shapes.iter_mut().zip(records("BPMNShape")) {
            if node.attribute("bpmnElement") == Some(shape.bpmn_element.as_str()) {
                copy_colors(node, &mut shape.unknown_attributes);
            }
        }
        for (edge, node) in diagram.plane.edges.iter_mut().zip(records("BPMNEdge")) {
            if node.attribute("bpmnElement") == Some(edge.bpmn_element.as_str()) {
                copy_colors(node, &mut edge.unknown_attributes);
            }
        }
    }
}

enum CaptionNeighbor {
    AttachedActivity(f64),
    StackedPort { body_bottom: f64, next_top: f64 },
}

struct CaptionMetrics {
    size: f64,
    advance: f64,
    line_height: f64,
}

fn caption_styles<'a>(
    document: &'a roxmltree::Document<'_>,
) -> (CaptionMetrics, HashMap<&'a str, CaptionMetrics>) {
    let default = FontOptions::default();
    let metrics = |size, bold| {
        // Match bpmnkit's documented 6.5 px average glyph advance at 11 px.
        let scale = size / default.size;
        CaptionMetrics {
            size,
            advance: 6.5 * scale * if bold { 1.1 } else { 1.0 },
            line_height: default.line_height * scale,
        }
    };
    let styles = document
        .descendants()
        .filter(|node| node.has_tag_name((BPMNDI, "BPMNDiagram")))
        .flat_map(|diagram| diagram.children())
        .filter(|node| node.has_tag_name((BPMNDI, "BPMNLabelStyle")))
        .filter_map(|node| {
            let id = node.attribute("id")?;
            let font = node
                .children()
                .find(|child| child.has_tag_name((DC, "Font")))?;
            let size = font
                .attribute("size")
                .and_then(|size| size.parse().ok())
                .unwrap_or(default.size);
            Some((id, metrics(size, font.attribute("isBold") == Some("true"))))
        })
        .collect();
    (metrics(default.size, false), styles)
}

fn place_external_captions(
    document: &roxmltree::Document<'_>,
    definitions: &mut BpmnDefinitions,
    data_ports: &HashMap<String, DataPort>,
) {
    let boundary: HashMap<_, _> = document
        .descendants()
        .filter(|node| node.has_tag_name((MODEL, "boundaryEvent")))
        .filter(|node| {
            !node
                .ancestors()
                .any(|ancestor| ancestor.has_tag_name((MODEL, "extensionElements")))
        })
        .filter_map(|node| {
            Some((
                node.attribute("id")?,
                (node.attribute("name")?, node.attribute("attachedToRef")?),
            ))
        })
        .collect();
    let (default, fonts) = caption_styles(document);
    for diagram in &mut definitions.diagrams {
        let ports = stacked_data_ports(&diagram.plane, data_ports);
        let bodies: HashMap<_, _> = diagram
            .plane
            .shapes
            .iter()
            .map(|shape| (shape.bpmn_element.clone(), shape.bounds.y))
            .collect();
        for shape in &mut diagram.plane.shapes {
            let id = shape.bpmn_element.as_str();
            let Some((text, neighbor)) = boundary
                .get(id)
                .map(|(text, activity)| {
                    let top = bodies.get(*activity).copied();
                    (*text, top.map(CaptionNeighbor::AttachedActivity))
                })
                .or_else(|| {
                    let (name, top) = ports.get(id)?;
                    let port = top.map(|next_top| CaptionNeighbor::StackedPort {
                        body_bottom: shape.bounds.y + shape.bounds.height,
                        next_top,
                    });
                    Some((*name, port))
                })
            else {
                continue;
            };
            let Some(label) = shape.label.as_mut() else {
                continue;
            };
            let Some(bounds) = label.bounds.as_mut() else {
                continue;
            };
            let font = label
                .unknown_attributes
                .as_ref()
                .and_then(|attrs| attrs.get("labelStyle"))
                .and_then(|id| fonts.get(id.rsplit(':').next().unwrap_or(id)))
                .unwrap_or(&default);
            let lines = bpmnkit_render::wrap_text(text, bounds.width, font.advance).len();
            position_caption(bounds, neighbor, lines, font.size, font.line_height);
        }
    }
}

/// A wrapped caption starts halfway down the supplied box in the native
/// renderer. Supply a baseline with zero box height when aligning its lines.
fn position_caption(
    bounds: &mut BpmnBounds,
    neighbor: Option<CaptionNeighbor>,
    lines: usize,
    size: f64,
    line_height: f64,
) {
    let wrapped = lines > 1;
    let text_height = size + lines.saturating_sub(1) as f64 * line_height;
    let adjusted = match neighbor {
        Some(CaptionNeighbor::StackedPort {
            body_bottom,
            next_top,
        }) if bounds.y >= body_bottom
            && next_top - body_bottom >= text_height
            && bounds.y + bounds.height.max(text_height) >= next_top =>
        {
            let center = if lines == 1 {
                (body_bottom + next_top) / 2.0
            } else {
                (body_bottom + next_top - text_height - line_height + size) / 2.0
            };
            Some(center)
        }
        Some(CaptionNeighbor::AttachedActivity(top))
            if wrapped && bounds.y + bounds.height <= top =>
        {
            Some(bounds.y - (lines as f64 * line_height - bounds.height).max(0.0))
        }
        _ => None,
    };
    bounds.y = adjusted.unwrap_or(bounds.y);
    if wrapped || adjusted.is_some() {
        bounds.height = 0.0;
    }
}

fn stacked_data_ports<'i>(
    plane: &BpmnDiPlane,
    data_ports: &'i HashMap<String, DataPort>,
) -> HashMap<String, (&'i str, Option<f64>)> {
    let mut positions: Vec<_> = plane
        .shapes
        .iter()
        .filter_map(|shape| {
            let port = data_ports.get(&shape.bpmn_element)?;
            Some((
                shape.bounds.x + shape.bounds.width / 2.0,
                shape.bounds.y,
                shape.bpmn_element.clone(),
                port.name.as_deref(),
            ))
        })
        .collect();
    positions.sort_by(|left, right| left.0.total_cmp(&right.0).then(left.1.total_cmp(&right.1)));
    let mut there = None;
    let mut labels = HashMap::new();
    for (x, top, id, name) in positions.into_iter().rev() {
        if let Some(name) = name {
            labels.insert(
                id,
                (
                    name,
                    there.filter(|(peer_x, _)| *peer_x == x).map(|(_, top)| top),
                ),
            );
        }
        there = Some((x, top));
    }
    labels
}

fn copy_colors(node: roxmltree::Node<'_, '_>, attrs: &mut Attrs) {
    // Remove literal prefix lookalikes before adding namespace-verified colors.
    for key in [
        "bioc:fill",
        "bioc:stroke",
        "color:background-color",
        "color:border-color",
    ] {
        attrs.shift_remove(key);
    }
    // The upstream renderer reads conventional prefixes literally. Populate its
    // private render model from resolved namespaces; the user's XML is untouched.
    for (namespace, fill, stroke) in [
        (
            "https://www.omg.org/spec/BPMN/non-normative/color/1.0",
            "background-color",
            "border-color",
        ),
        (
            "http://www.omg.org/spec/BPMN/non-normative/color/1.0",
            "background-color",
            "border-color",
        ),
        ("http://bpmn.io/schema/bpmn/biocolor/1.0", "fill", "stroke"),
    ] {
        for (name, key) in [(fill, "bioc:fill"), (stroke, "bioc:stroke")] {
            if let Some(value) = node.attribute((namespace, name))
                && (value == "none" || value.parse::<svgtypes::Color>().is_ok())
            {
                attrs.insert(key.into(), value.into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const AUTHORED: &str = include_str!("../../../../docs/examples/diagrams/order.bpmn");
    const MINIMAL: &str = r#"<definitions xmlns="http://www.omg.org/spec/BPMN/20100524/MODEL" id="definitions" targetNamespace="urn:test"><process id="p"><startEvent id="s"/><task id="t" name="Review"/><sequenceFlow id="f" sourceRef="s" targetRef="t"/></process></definitions>"#;

    #[test]
    fn authored_coordinates_colors_and_namespace_aliases_survive_rendering() {
        let (svg, warnings) = svg(AUTHORED).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(svg.contains("#cceeff"));
        assert!(svg.contains("#fff0b3"));
        let rendered =
            super::super::render_inline(little_clip_core::diagram::Format::Bpmn, AUTHORED, None)
                .unwrap();
        assert!(rendered.width > rendered.height * 2);
        assert!(
            rendered.height > 240,
            "External two-line labels must fit the viewport"
        );
        assert!(rendered.png.len() > 1000);
        let parsed = bpmnkit_bpmn::parse_bpmn(AUTHORED).unwrap();
        assert_eq!(parsed.diagrams[0].plane.shapes[1].bounds.x, 130.0);
    }

    #[test]
    fn omg_colors_apply_by_plane_to_di_records_without_an_id() {
        let source = r##"<definitions xmlns="http://www.omg.org/spec/BPMN/20100524/MODEL"
          xmlns:di="http://www.omg.org/spec/BPMN/20100524/DI" xmlns:dc="http://www.omg.org/spec/DD/20100524/DC"
          xmlns:paint="http://www.omg.org/spec/BPMN/non-normative/color/1.0" targetNamespace="urn:test">
          <process id="p"><startEvent id="s"/></process>
          <di:BPMNDiagram><di:BPMNPlane bpmnElement="p">
            <di:BPMNShape bpmnElement="s" paint:background-color="#008000">
              <dc:Bounds x="0" y="0" width="32" height="32"/>
            </di:BPMNShape>
          </di:BPMNPlane></di:BPMNDiagram>
          <di:BPMNDiagram><di:BPMNPlane bpmnElement="p">
            <di:BPMNShape bpmnElement="s" paint:background-color="#aabbcc">
              <dc:Bounds x="0" y="0" width="32" height="32"/>
            </di:BPMNShape>
          </di:BPMNPlane></di:BPMNDiagram>
        </definitions>"##;
        let (svg, warnings) = svg(source).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(svg.contains("#008000") && svg.contains("#aabbcc"));
    }

    #[test]
    fn authored_data_inputs_and_outputs_keep_distinct_glyphs() {
        let source = r##"<definitions xmlns="http://www.omg.org/spec/BPMN/20100524/MODEL"
          xmlns:di="http://www.omg.org/spec/BPMN/20100524/DI" xmlns:dc="http://www.omg.org/spec/DD/20100524/DC"
          xmlns:paint="http://www.omg.org/spec/BPMN/non-normative/color/1.0" targetNamespace="urn:test">
          <process id="p"><ioSpecification>
            <dataInput id="request" name="Request"/><dataOutput id="response" name="Response"/>
            <inputSet/><outputSet/>
          </ioSpecification></process>
          <di:BPMNDiagram><di:BPMNPlane bpmnElement="p">
            <di:BPMNShape bpmnElement="request" paint:background-color="#ffe500" paint:border-color="#123456">
              <dc:Bounds x="0" y="0" width="32" height="40"/>
            </di:BPMNShape>
            <di:BPMNShape bpmnElement="response" paint:background-color="#ffe500" paint:border-color="#123456">
              <dc:Bounds x="90" y="0" width="32" height="40"/>
            </di:BPMNShape>
          </di:BPMNPlane></di:BPMNDiagram>
        </definitions>"##;
        let (markup, warnings) = svg(source).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(markup.matches("#ffe500").count(), 2);
        assert!(markup.contains(r##"fill="none" stroke="#123456""##));
        assert!(markup.contains(r##"fill="#123456" stroke="#123456""##));
    }

    #[test]
    fn wrapped_boundary_caption_keeps_clear_of_the_activity() {
        let source = r#"<definitions xmlns="http://www.omg.org/spec/BPMN/20100524/MODEL"
          xmlns:di="http://www.omg.org/spec/BPMN/20100524/DI" xmlns:dc="http://www.omg.org/spec/DD/20100524/DC"
          targetNamespace="urn:test"><process id="p">
            <task id="t"/><boundaryEvent id="e" attachedToRef="t" name="A lengthy external event caption">
              <messageEventDefinition/>
            </boundaryEvent>
          </process><di:BPMNDiagram><di:BPMNPlane bpmnElement="p">
            <di:BPMNShape bpmnElement="t"><dc:Bounds x="40" y="120" width="100" height="80"/></di:BPMNShape>
            <di:BPMNShape bpmnElement="e"><dc:Bounds x="50" y="100" width="32" height="32"/>
              <di:BPMNLabel><dc:Bounds x="10" y="65" width="70" height="24"/></di:BPMNLabel>
            </di:BPMNShape>
          </di:BPMNPlane></di:BPMNDiagram></definitions>"#;
        let doc = preflight(source).unwrap();
        let mut model = parse_model(source, &doc).unwrap();
        place_external_captions(&doc, &mut model, &HashMap::new());
        let label = model.diagrams[0].plane.shapes[1]
            .label
            .as_ref()
            .unwrap()
            .bounds
            .as_ref()
            .unwrap();
        assert!(label.y < 65.0);
        assert_eq!(label.height, 0.0);
        assert_eq!(label.x, 10.0);
        assert_eq!(label.width, 70.0);
    }

    #[test]
    fn semantic_models_without_geometry_are_laid_out_with_diagnostics() {
        let without_id = MINIMAL.replace(" id=\"definitions\"", "");
        let (image, warnings) = svg(&without_id).unwrap();
        assert!(image.contains("<path"));
        assert!(
            warnings
                .iter()
                .any(|warning| warning.contains("automatic layout"))
        );
        let multiple = MINIMAL.replace(
            "</definitions>",
            "<process id=\"other\"><task id=\"second\"/></process></definitions>",
        );
        let (_, warnings) = svg(&multiple).unwrap();
        assert!(
            !warnings
                .iter()
                .any(|warning| warning.contains("no displayed geometry")),
            "{warnings:?}"
        );
    }

    #[test]
    fn multiple_optional_id_planes_are_all_rendered_without_marker_collisions() {
        let start = AUTHORED.find(" <layout:BPMNDiagram").unwrap();
        let end = AUTHORED.find("</definitions>").unwrap();
        let plane = AUTHORED[start..end]
            .replace(" id=\"diagram\"", "")
            .replace(" id=\"plane\"", "");
        let second = plane
            .replace("_shape\"", "_shape2\"")
            .replace("_edge\"", "_edge2\"");
        let source = format!("{}{plane}{second}</definitions>", &AUTHORED[..start]);
        let (svg, warnings) = svg(&source).unwrap();
        assert!(svg.contains("graph-0-"));
        assert!(svg.contains("graph-1-"));
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    #[test]
    fn malformed_geometry_namespace_confusion_entities_and_duplicate_ids_fail() {
        for source in [
            AUTHORED.replace("x=\"130\"", "x=\"NaN\""),
            AUTHORED.replace("width=\"120\"", "width=\"-5\""),
            AUTHORED.replace("20100524/MODEL", "foreign"),
            AUTHORED.replace("id=\"review\"", "id=\"received\""),
            AUTHORED.replace("20100524/DC", "foreign"),
            AUTHORED.replace("height=\"80\"", ""),
            MINIMAL.replace("<task", "<task xmlns=\"urn:foreign\""),
            format!("<!DOCTYPE definitions [<!ENTITY e 'payload'>]>{MINIMAL}"),
        ] {
            assert!(svg(&source).is_err(), "Accepted malformed BPMN: {source}");
        }
    }

    #[test]
    fn collaboration_pools_lanes_and_message_flows_are_drawn() {
        let source = MINIMAL.replace("<startEvent", "<laneSet id=\"lanes\"><lane id=\"lane\" name=\"Team\"><flowNodeRef>s</flowNodeRef><flowNodeRef>t</flowNodeRef></lane></laneSet><startEvent")
            .replace("</definitions>", "<collaboration id=\"collab\"><participant id=\"team\" name=\"Warehouse\" processRef=\"p\"/><participant id=\"customer\" name=\"Customer\"/><messageFlow id=\"message\" sourceRef=\"customer\" targetRef=\"t\"/></collaboration></definitions>");
        let (image, warnings) = svg(&source).unwrap();
        assert!(image.contains("<path"));
        assert!(
            !warnings
                .iter()
                .any(|warning| warning.contains("no displayed geometry")),
            "{warnings:?}"
        );
        let definitions = bpmnkit_layout::apply_auto_layout_owned(
            bpmnkit_bpmn::parse_bpmn(&source).unwrap(),
            bpmnkit_layout::LayoutEngine::Semantic,
            None,
        );
        let plane = &definitions.diagrams[0].plane;
        for id in ["team", "customer", "lane"] {
            assert!(
                plane.shapes.iter().any(|shape| shape.bpmn_element == id),
                "{id}"
            );
        }
        assert!(
            plane
                .edges
                .iter()
                .any(|edge| edge.bpmn_element == "message")
        );
    }

    #[test]
    fn foreign_color_prefix_lookalikes_do_not_override_the_theme() {
        let source = AUTHORED
            .replace("xmlns:paint=", "xmlns:bioc=\"urn:foreign\" xmlns:paint=")
            .replace("paint:fill=\"#cceeff\"", "bioc:fill=\"#aabbcc\"");
        let (image, _) = svg(&source).unwrap();
        assert!(!image.contains("#aabbcc"));
    }

    #[test]
    fn vendor_extensions_remain_inert_and_missing_geometry_is_reported() {
        let source = AUTHORED.replace("<userTask id=\"review\" name=\"Review order\"/>",
            "<userTask id=\"review\" name=\"Review order\"><extensionElements><task xmlns=\"urn:vendor\" path=\"/etc/passwd\"/></extensionElements></userTask><task id=\"missing\"/>");
        let (_, warnings) = svg(&source).unwrap();
        assert!(
            warnings.iter().any(|warning| warning.contains("missing")),
            "{warnings:?}"
        );
    }
}
