//! Fit generated artwork to the retained scene budget. Work only on
//! already parsed, resource-filtered trees inside the worker.
use base64::{Engine, engine::general_purpose::STANDARD};
use resvg::usvg::{Node, NonZeroRect, Tree};

pub(super) const NOTICE: &str = "Using a raster preview because this drawing exceeds the vector budget. Fine detail may soften when zooming.";

/// usvg serializes a translucent path as a group around that one path.
/// On a surface plot this can consume thousands of nodes. Restore the
/// single opacity on the path (never split it between fill and stroke).
/// Keep groups with identifiers, transforms, clips or multiple children.
pub(super) fn fit(svg: String, budget: usize) -> Option<String> {
    if svg.len() <= budget && super::svg_document(&svg).is_ok() {
        return Some(svg);
    }
    if !svg.contains("<g opacity=") {
        return None;
    }
    let document = super::engine_document(&svg).ok()?;
    let mut result = String::with_capacity(svg.len());
    let mut cursor = 0;
    for group in document.descendants().filter(|node| node.has_tag_name("g")) {
        let (Some(opacity), Some(path)) = (group.attribute_node("opacity"), group.first_child())
        else {
            continue;
        };
        if group.attributes().len() != 1
            || path.next_sibling().is_some()
            || !path.has_tag_name("path")
            || path.has_children()
            || path.has_attribute("opacity")
        {
            continue;
        }
        result.push_str(&svg[cursor..group.range().start]);
        result.push_str("<path ");
        result.push_str(&svg[opacity.range()]);
        result.push_str(&svg[path.range().start + "<path".len()..path.range().end]);
        cursor = group.range().end;
    }
    result.push_str(&svg[cursor..]);
    (result.len() <= budget && super::svg_document(&result).is_ok()).then_some(result)
}

/// Limit path rounding to subpixel error in the document's native coordinates.
/// Leave transformation matrices at full precision, including very small scales.
pub(super) fn path_precision(tree: &Tree) -> Option<u8> {
    let mut groups = vec![tree.root()];
    groups.extend(tree.clip_paths().iter().map(|clip| clip.root()));
    groups.extend(tree.masks().iter().map(|mask| mask.root()));
    groups.extend(tree.patterns().iter().map(|pattern| pattern.root()));
    let mut scale = 1.0_f32;
    while let Some(group) = groups.pop() {
        for node in group.children() {
            let transform = node.abs_transform();
            scale = scale.max(
                (transform.sx.abs() + transform.kx.abs())
                    .max(transform.sy.abs() + transform.ky.abs()),
            );
            match node {
                Node::Group(group) => groups.push(group),
                Node::Text(text) => groups.push(text.flattened()),
                _ => {}
            }
        }
    }
    match scale {
        ..=4.0 => Some(2),
        ..=32.0 => Some(3),
        ..=256.0 => Some(4),
        _ => None,
    }
}

pub(super) fn plane(tree: &Tree, viewport: NonZeroRect, budget: usize) -> Result<String, String> {
    // Both dimensions and the encoded payload must fit the same policy as
    // any other embedded raster. Keep headroom for wrappers and attribution.
    let budget = budget.saturating_sub(64 * 1024);
    let (x, y, w, h) = (
        viewport.x(),
        viewport.y(),
        viewport.width(),
        viewport.height(),
    );
    for side in [2048.0_f32, 1536.0, 1024.0, 768.0, 512.0] {
        let scale = (side / w.max(h)).min(2.0);
        let width = (w * scale).ceil().clamp(1.0, side) as u32;
        let height = (h * scale).ceil().clamp(1.0, side) as u32;
        let mut map =
            tiny_skia::Pixmap::new(width, height).ok_or("Diagram raster allocation failed")?;
        let transform =
            tiny_skia::Transform::from_row(scale, 0.0, 0.0, scale, -x * scale, -y * scale);
        resvg::render(tree, transform, &mut map.as_mut());
        let png = map.encode_png().map_err(|error| error.to_string())?;
        if png.len().div_ceil(3) * 4 <= budget {
            let data = STANDARD.encode(png);
            return Ok(format!(
                r#"<svg><image x="{x}" y="{y}" width="{w}" height="{h}" preserveAspectRatio="none" xlink:href="data:image/png;base64,{data}"/></svg>"#
            ));
        }
    }
    Err("Combined diagram planes exceed the preview budget".into())
}

#[cfg(test)]
mod tests {
    use super::super::*;

    #[test]
    fn fitting_translucent_paths_keeps_joint_opacity_and_group_identity() {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="32">
            <g opacity="0.6"><path id="facet" fill="blue" stroke="red" stroke-width="4" d="M4 5H30V20Z"/></g>
            <g opacity="0.6" id="picked"><path d="M4 5H7V10Z"/></g>
            <g opacity="0.7"><path d="M30 5H40V20Z"/><path d="M35 5H42V20Z"/></g>
        </svg>"#;
        let compact = super::fit(svg.into(), svg.len() - 1).unwrap();
        let doc = svg_document(&compact).unwrap();
        assert_eq!(doc.descendants().filter(|n| n.has_tag_name("g")).count(), 2);
        assert!(compact.contains(r#"opacity="0.6" id="picked""#));
        let paint = |s| rasterize_svg(s, true, ImagePolicy::Block).unwrap().png;
        assert_eq!(paint(svg.into()), paint(compact));
        assert!(super::fit(svg.into(), 20).is_none());
    }

    #[test]
    fn worker_raster_survives_the_graphviz_family_handoff() {
        // A compact source can produce too many paths for the retained scene.
        // Discard the untrusted resource before painting the fallback.
        let raw = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="24">
            <image href="file:///unavailable.png" width="40" height="24"/>{}</svg>"#,
            r##"<rect x="2" y="2" width="20" height="10" fill="#0040e0"/>"##
                .repeat(MAX_RETAINED_NODES as usize)
        );
        assert!(svg_document(&raw).is_err());
        let (svg, warnings) = compose_svg(
            [raw],
            default_fonts(),
            "Arimo",
            ImagePolicy::Block,
            ViewportPolicy::Preserve,
        )
        .unwrap();
        assert!(warnings.iter().any(|w| w == super::NOTICE));
        assert!(!svg.contains("file:"));
        assert!(svg.len() <= MAX_SVG);
        let preview = retained::prepare_preview(&svg).unwrap();
        assert_eq!(preview.images.len(), 1);
        for format in [Format::Erd, Format::Dbml, Format::Wireviz, Format::Graphviz] {
            let rendered = rasterize_svg(svg.clone(), true, final_image_policy(format)).unwrap();
            let image = image::load_from_memory(&rendered.png).unwrap().to_rgb8();
            assert_eq!(image.get_pixel(10, 10).0, [0, 64, 224], "{format:?}");
            assert_eq!(image.get_pixel(55, 10).0, [255; 3]);
        }
        assert!(final_image_policy(Format::Svgbob) == ImagePolicy::Block);
    }
}
