//! Opt-in image admission. No path or recursive SVG resolver is installed.
use image::{ImageFormat, ImageReader};
use resvg::usvg::{ImageHrefResolver, ImageKind};
use std::{
    collections::HashMap,
    io::Cursor,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Policy {
    Block,
    EmbeddedRaster,
    /// Flatten static geometry into bounded PNGs before retaining the SVG.
    Drawing,
    /// The editor prepares many independent cells on one indexing job.
    DrawingTile,
}
pub(super) struct Budget {
    pixels: AtomicU64,
    max_pixels: u64,
    pub rejected: AtomicBool,
}
const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_PIXELS: u64 = 8 * 1024 * 1024;
const TILE_PIXELS: u64 = 512 * 512;
type DecodedRasters = Arc<Mutex<HashMap<usize, Arc<image::RgbaImage>>>>;

impl Default for Budget {
    fn default() -> Self {
        Self {
            pixels: AtomicU64::default(),
            max_pixels: MAX_PIXELS,
            rejected: AtomicBool::default(),
        }
    }
}

pub(super) fn resolver(policy: Policy) -> (ImageHrefResolver<'static>, Arc<Budget>) {
    resolver_with_rasters(policy, None)
}

fn resolver_with_rasters(
    policy: Policy,
    rasters: Option<DecodedRasters>,
) -> (ImageHrefResolver<'static>, Arc<Budget>) {
    let tile = policy == Policy::DrawingTile;
    let budget = Arc::new(Budget {
        max_pixels: if tile { TILE_PIXELS } else { MAX_PIXELS },
        ..Budget::default()
    });
    let data_budget = budget.clone();
    let path_budget = budget.clone();
    (
        ImageHrefResolver {
            resolve_data: Box::new(move |mime, data, _| {
                let image = match policy {
                    Policy::Block => None,
                    Policy::Drawing | Policy::DrawingTile if mime == "image/svg+xml" => {
                        let side = if tile { 256.0 } else { 2048.0 };
                        drawing_image(&data, &data_budget, side).map(ImageKind::PNG)
                    }
                    _ => decode(mime, &data, &data_budget).map(|image| {
                        if let Some(rasters) = &rasters {
                            let key = Arc::as_ptr(&image.png) as usize;
                            rasters
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .insert(key, image.pixels);
                        }
                        ImageKind::PNG(image.png)
                    }),
                };
                if image.is_none() {
                    data_budget.rejected.store(true, Ordering::Relaxed);
                }
                image
            }),
            resolve_string: Box::new(move |_, _| {
                path_budget.rejected.store(true, Ordering::Relaxed);
                None
            }),
        },
        budget,
    )
}
// Adapt the same admission policy to the thread-safe retained tree, keeping
// its already-decoded pixels so the UI never decodes a raster during painting.
pub(super) struct RetainedImages {
    pub resolver: ImageHrefResolver<'static>,
    pub budget: Arc<Budget>,
    pub rasters: DecodedRasters,
}

pub(super) fn retained_resolver() -> RetainedImages {
    let rasters = Arc::new(Mutex::new(HashMap::new()));
    let (resolver, budget) =
        resolver_with_rasters(Policy::EmbeddedRaster, Some(Arc::clone(&rasters)));
    RetainedImages {
        resolver,
        budget,
        rasters,
    }
}

// usvg may reject a malformed data URL before calling either resolver.
// Retain that omission in our diagnostics instead of silently dropping it.
pub(super) fn invalid_declarations(document: &roxmltree::Document<'_>) -> bool {
    document
        .descendants()
        .filter(|node| node.has_tag_name("image"))
        .any(|node| {
            let href = node
                .attribute("href")
                .or_else(|| node.attribute(("http://www.w3.org/1999/xlink", "href")));
            !href.is_some_and(|href| {
                data_url::DataUrl::process(href).is_ok_and(|url| url.decode_to_vec().is_ok())
            })
        })
}

pub(super) struct DecodedImage {
    pub png: Arc<Vec<u8>>,
    pub pixels: Arc<image::RgbaImage>,
}

impl Budget {
    // Reserve before decode. Rejected or failed inputs cannot reclaim a budget
    // and repeatedly ask the parser for fresh expensive allocations.
    fn reserve(&self, width: u32, height: u32) -> Option<()> {
        if !(1..=2048).contains(&width) || !(1..=2048).contains(&height) {
            return None;
        }
        let pixels = u64::from(width) * u64::from(height);
        self.pixels
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |used| {
                used.checked_add(pixels)
                    .filter(|total| *total <= self.max_pixels)
            })
            .ok()?;
        Some(())
    }
}

fn is_static_artwork(root: roxmltree::Node<'_, '_>) -> bool {
    let mut filters = root.descendants().filter(|n| n.has_tag_name("filter"));
    let mut masks = root.descendants().filter(|n| n.has_tag_name("mask"));
    let (filter, mask) = (filters.next(), masks.next());
    let Some(gradients) = static_gradients(root) else {
        return false;
    };
    let mut effects = LocalEffects {
        mask: mask.and_then(|node| node.attribute("id")),
        filter: filter.and_then(|node| node.attribute("id")),
    };
    root.has_tag_name("svg")
        && filters.next().is_none()
        && masks.next().is_none()
        && filter.is_none_or(|node| static_filter(node) && mask.is_some())
        && mask.is_none_or(|node| bounded_effect(node, "maskUnits"))
        && root.descendants().filter(|n| n.is_element()).all(|node| {
            static_element(node, root, &gradients) && effects.admit_attributes(node, &gradients)
        })
}

fn static_element(
    node: roxmltree::Node<'_, '_>,
    root: roxmltree::Node<'_, '_>,
    gradients: &Gradients<'_>,
) -> bool {
    match node.tag_name().name() {
        "svg" => node == root,
        "g" | "path" | "rect" | "polygon" | "polyline" | "line" | "circle" | "ellipse" => true,
        "defs" => node.parent_element() == Some(root),
        "title" => node.first_element_child().is_none(),
        "style" => static_paint_rules(node, gradients),
        "stop" => node.parent_element().is_some_and(is_gradient),
        "feFlood" | "feBlend" => node
            .parent_element()
            .is_some_and(|p| p.has_tag_name("filter")),
        // Their position, structure and reference graphs were checked above.
        "mask" | "filter" | "linearGradient" | "radialGradient" => true,
        _ => false,
    }
}

struct LocalEffects<'a> {
    mask: Option<&'a str>,
    filter: Option<&'a str>,
}

impl LocalEffects<'_> {
    fn admit_attributes(
        &mut self,
        node: roxmltree::Node<'_, '_>,
        gradients: &Gradients<'_>,
    ) -> bool {
        node.attributes().all(|attr| match attr.name() {
            "mask" | "filter" => {
                let filtering = attr.name() == "filter";
                let id = if filtering {
                    &mut self.filter
                } else {
                    &mut self.mask
                };
                // Consuming the local ID makes the reference single-use.
                reference_id(attr.value()).is_some_and(|reference| id.take() == Some(reference))
                    && node
                        .ancestors()
                        .any(|ancestor| ancestor.has_tag_name("mask"))
                        == filtering
            }
            "href" => is_gradient(node),
            "style" => false,
            "fill" | "stroke" if attr.value().starts_with("url(") => {
                gradient_reference(attr.value(), gradients)
            }
            name => !name.starts_with("on") && !attr.value().contains("url("),
        })
    }
}

type Gradients<'a> = HashMap<&'a str, Option<&'a str>>;

fn is_gradient(node: roxmltree::Node<'_, '_>) -> bool {
    matches!(node.tag_name().name(), "linearGradient" | "radialGradient")
}

// A gradient lives directly inside the root defs and may inherit from
// at most one other gradient. Check href and xlink:href together.
fn local_gradient<'a>(
    root: roxmltree::Node<'a, '_>,
    gradient: roxmltree::Node<'a, '_>,
) -> Option<(&'a str, Option<&'a str>)> {
    let parent = gradient.parent_element()?;
    let id = gradient.attribute("id").filter(|id| valid_id(id))?;
    let mut href = gradient.attributes().filter(|attr| attr.name() == "href");
    let target = match href.next() {
        Some(attr) => Some(attr.value().strip_prefix('#')?),
        None => None,
    };
    (parent.has_tag_name("defs")
        && parent.parent_element() == Some(root)
        && href.next().is_none()
        && gradient
            .children()
            .filter(roxmltree::Node::is_element)
            .all(|child| child.has_tag_name("stop")))
    .then_some((id, target))
}

fn static_gradients<'a>(root: roxmltree::Node<'a, '_>) -> Option<Gradients<'a>> {
    let mut gradients = HashMap::new();
    for gradient in root.descendants().filter(|node| is_gradient(*node)) {
        let (id, target) = local_gradient(root, gradient)?;
        if gradients.len() == 16 || gradients.insert(id, target).is_some() {
            return None;
        }
    }
    acyclic_gradients(&gradients).then_some(gradients)
}

fn acyclic_gradients(links: &Gradients<'_>) -> bool {
    // Every edge must be local. A chain longer than the table necessarily cycles.
    links.values().flatten().all(|id| links.contains_key(id))
        && links.keys().all(|&first| {
            std::iter::successors(Some(first), |id| links[id].as_ref().copied())
                .nth(links.len())
                .is_none()
        })
}

// Some static icons use a flood and a normal blend to draw the background of
// a local, single-use mask. No references between effects or other primitives
// are admitted. Their regions are bounded before usvg interprets the SVG.
fn bounded_effect(node: roxmltree::Node<'_, '_>, units: &str) -> bool {
    node.parent_element()
        .is_some_and(|parent| parent.has_tag_name("defs"))
        && node.attribute(units) == Some("userSpaceOnUse")
        && ["x", "y", "width", "height"].into_iter().all(|key| {
            node.attribute(key)
                .and_then(|value| value.parse::<f32>().ok())
                .is_some_and(|value| value.abs() <= 512.0)
        })
}

fn static_filter(node: roxmltree::Node<'_, '_>) -> bool {
    if !bounded_effect(node, "filterUnits") {
        return false;
    }
    let mut stages = node.children().filter(|child| child.is_element());
    stages.next().is_some_and(|flood| {
        flood.has_tag_name("feFlood")
            && flood.attributes().all(|attr| attr.name() == "flood-color")
            && !flood.children().any(|child| child.is_element())
    }) && stages.next().is_some_and(|blend| {
        blend.has_tag_name("feBlend")
            && blend.attribute("in") == Some("SourceGraphic")
            && blend.attributes().len() == 1
            && !blend.children().any(|child| child.is_element())
    }) && stages.next().is_none()
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn reference_id(value: &str) -> Option<&str> {
    value
        .strip_prefix("url(#")?
        .strip_suffix(')')
        .filter(|id| valid_id(id))
}

fn gradient_reference(value: &str, gradients: &Gradients<'_>) -> bool {
    reference_id(value).is_some_and(|id| gradients.contains_key(id))
}

// Embedded icon exporters commonly use local class names for colors. Check the
// entire rule text, including any XML-decoded references, before usvg sees it.
fn static_paint_rules(node: roxmltree::Node<'_, '_>, gradients: &Gradients<'_>) -> bool {
    if node.first_element_child().is_some() {
        return false;
    }
    let text: String = node.children().filter_map(|child| child.text()).collect();
    let mut rules = text.trim().split_inclusive('}');
    text.len() <= 4096
        && rules.all(|rule| {
            let Some((selectors, declarations)) =
                rule.strip_suffix('}').and_then(|rule| rule.split_once('{'))
            else {
                return false;
            };
            selectors
                .split(',')
                .all(|selector| selector.trim().strip_prefix('.').is_some_and(valid_id))
                && declarations
                    .split(';')
                    .filter(|rule| !rule.trim().is_empty())
                    .all(|rule| static_paint_declaration(rule, gradients))
        })
}

fn static_paint_declaration(rule: &str, gradients: &Gradients<'_>) -> bool {
    let Some((property, value)) = rule.split_once(':') else {
        return false;
    };
    let value = value.trim();
    match property.trim() {
        "fill" | "stroke" | "color" => {
            matches!(value, "none" | "currentColor")
                || gradient_reference(value, gradients)
                || (value
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'#')
                    && value.parse::<svgtypes::Color>().is_ok())
        }
        "fill-rule" => matches!(value, "nonzero" | "evenodd"),
        "opacity" | "fill-opacity" | "stroke-opacity" => value
            .parse::<f32>()
            .is_ok_and(|number| (0.0..=1.0).contains(&number)),
        _ => false,
    }
}

// Accept only bounded static geometry. Paint rules and the single local
// mask above cannot refer to outside resources or to additional images.
fn drawing_image(bytes: &[u8], budget: &Budget, max_side: f32) -> Option<Arc<Vec<u8>>> {
    if bytes.len() > MAX_BYTES {
        return None;
    }
    let source = std::str::from_utf8(bytes).ok()?;
    let document = super::svg_document(source).ok()?;
    let root = document.root_element();
    if !is_static_artwork(root) {
        return None;
    }
    let tree = resvg::usvg::Tree::from_xmltree(
        &document,
        &resvg::usvg::Options {
            image_href_resolver: resolver(Policy::Block).0,
            max_depth: 64,
            ..Default::default()
        },
    )
    .ok()?;
    if tree.root().children().is_empty() {
        return None;
    }
    let size = tree.size();
    let original = size.to_int_size();
    if original.width() > 2048 || original.height() > 2048 {
        return None;
    }
    let scale = (max_side / size.width().max(size.height())).min(1.0);
    let width = (size.width() * scale).round().max(1.0) as u32;
    let height = (size.height() * scale).round().max(1.0) as u32;
    budget.reserve(width, height)?;
    let mut pixmap = tiny_skia::Pixmap::new(width, height)?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let png = pixmap.encode_png().ok()?;
    (png.len() <= MAX_BYTES).then(|| Arc::new(png))
}

pub(super) fn decode(mime: &str, bytes: &[u8], budget: &Budget) -> Option<DecodedImage> {
    let format = match mime {
        "image/png" => ImageFormat::Png,
        "image/jpeg" | "image/jpg" => ImageFormat::Jpeg,
        "image/webp" => ImageFormat::WebP,
        _ => return None,
    };
    if bytes.len() > MAX_BYTES {
        return None;
    }
    let (width, height) = ImageReader::with_format(Cursor::new(bytes), format)
        .into_dimensions()
        .ok()?;
    budget.reserve(width, height)?;
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().ok()?.to_rgba8();
    let mut output = Cursor::new(Vec::new());
    image.write_to(&mut output, ImageFormat::Png).ok()?;
    let output = output.into_inner();
    if output.len() > MAX_BYTES {
        return None;
    }
    Some(DecodedImage {
        png: Arc::new(output),
        pixels: Arc::new(image),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;
    fn paper(href: &str) -> String {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="12" height="12"><image xlink:href="{href}" width="12" height="12"/></svg>"#
        )
    }
    fn red() -> Vec<u8> {
        let mut image = tiny_skia::Pixmap::new(12, 12).unwrap();
        image.fill(tiny_skia::Color::from_rgba8(255, 0, 0, 255));
        image.encode_png().unwrap()
    }
    #[test]
    fn drawing_vectors_flatten_to_png_without_a_recursive_resolver() {
        let vector = r#"<svg xmlns="http://www.w3.org/2000/svg" width="12" height="12"><g><circle fill="red" cx="6" cy="6" r="5"/></g></svg>"#;
        let data = base64::engine::general_purpose::STANDARD.encode(vector);
        let source = paper(&format!("data:image/svg+xml;base64,{data}"));
        let (svg, warnings) = super::super::compose_svg(
            [source],
            super::super::default_fonts(),
            "Helvetica",
            Policy::Drawing,
            super::super::ViewportPolicy::Preserve,
        )
        .unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(svg.contains("data:image/png") && !svg.contains("data:image/svg"));
        let result = super::super::rasterize_svg(svg, true, Policy::EmbeddedRaster).unwrap();
        let pixels = image::load_from_memory(&result.png).unwrap().to_rgba8();
        assert_eq!(pixels.get_pixel(12, 12).0, [255, 0, 0, 255]);

        let budget = Budget::default();
        for invalid in [
            "<image href='file:///missing'/>",
            "<script/>",
            "<use href='#node'/>",
            "<svg/>",
            "<path onclick='ignored'/>",
            "<g style='filter:none'/>",
        ] {
            let nested = vector.replace("<g>", &format!("<g>{invalid}"));
            assert!(drawing_image(nested.as_bytes(), &budget, 2048.0).is_none());
        }
        let oversized = vector.replace("12", "2049");
        assert!(drawing_image(oversized.as_bytes(), &budget, 2048.0).is_none());
        assert!(budget.reserve(2048, 2048).is_some());
        assert!(budget.reserve(2048, 2048).is_some());
        assert!(drawing_image(vector.as_bytes(), &budget, 2048.0).is_none());
    }

    #[test]
    fn artwork_tiles_scale_vectors_and_reserve_fewer_pixels() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="2048" height="1024">
          <rect width="2048" height="1024" fill="blue"/>
        </svg>"#;
        let budget = Budget {
            max_pixels: TILE_PIXELS,
            ..Budget::default()
        };
        let png = drawing_image(svg, &budget, 256.0).unwrap();
        let image = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!(image.dimensions(), (256, 128));
        assert_eq!(image.get_pixel(128, 64).0, [0, 0, 255, 255]);
        assert!(budget.reserve(512, 512).is_none());
    }

    #[test]
    fn drawing_assets_allow_one_bounded_local_mask_and_reject_external_references() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="12" height="12">
          <defs><filter id="light" filterUnits="userSpaceOnUse" x="0" y="0" width="12" height="12">
            <feFlood flood-color="#fff"/><feBlend in="SourceGraphic"/></filter>
            <mask id="cut" maskUnits="userSpaceOnUse" x="0" y="0" width="12" height="12">
              <circle cx="6" cy="6" r="4" filter="url(#light)"/>
            </mask></defs>
          <g mask="url(#cut)"><rect width="12" height="12" fill="#f00"/></g></svg>"##;
        assert!(drawing_image(svg.as_bytes(), &Budget::default(), 2048.0).is_some());
        for invalid in [
            svg.replace("url(#cut)", "url(https://example.invalid/mask)"),
            svg.replace("x=\"0\"", "x=\"80000\""),
            svg.replace(
                "<feFlood flood-color=\"#fff\"/>",
                "<feImage href=\"file:///etc/passwd\"/>",
            ),
            svg.replace("<circle", "<circle mask=\"url(#cut)\""),
            svg.replace("<g mask", "<g onclick=\"alert(1)\" mask"),
        ] {
            assert!(drawing_image(invalid.as_bytes(), &Budget::default(), 2048.0).is_none());
        }
    }

    #[test]
    fn drawing_assets_keep_local_gradients_and_refuse_cycles() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="12" height="12">
        <defs><linearGradient id="base"><stop offset="0" stop-color="#f00"/><stop offset="1" stop-color="#0f0"/></linearGradient>
        <linearGradient id="paint" href="#base"/></defs><style>.sample{fill:url(#paint)}</style>
        <rect class="sample" width="12" height="12"/></svg>"##;
        let image = drawing_image(svg.as_bytes(), &Budget::default(), 2048.0).unwrap();
        let pixels = image::load_from_memory(&image).unwrap().to_rgba8();
        assert!(pixels.get_pixel(1, 6).0[0] > pixels.get_pixel(10, 6).0[0]);
        for invalid in [
            svg.replace("href=\"#base\"", "href=\"#paint\""),
            svg.replace(
                "href=\"#base\"",
                r##"xmlns:xlink="http://www.w3.org/1999/xlink" xlink:href="#base" href="#base""##,
            ),
            svg.replace("<defs>", "<defs><linearGradient id=\"paint\"/>"),
            svg.replace(
                "href=\"#base\"",
                "href=\"https://example.invalid/paint.svg#base\"",
            ),
            svg.replace(
                "url(#paint)",
                "url(https://example.invalid/paint.svg#paint)",
            ),
        ] {
            assert!(drawing_image(invalid.as_bytes(), &Budget::default(), 2048.0).is_none());
        }
    }

    #[test]
    fn opt_in_rasters_survive_outline_composition_and_final_rasterization() {
        let bytes = base64::engine::general_purpose::STANDARD.encode(red());
        let source = paper(&format!("data:image/png;base64,{bytes}"));
        let (svg, warnings) = super::super::compose_svg(
            [source.clone()],
            super::super::default_fonts(),
            "Noto Sans CJK JP",
            Policy::EmbeddedRaster,
            super::super::ViewportPolicy::FitContent,
        )
        .unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        let rendered = super::super::rasterize_svg(svg, true, Policy::EmbeddedRaster).unwrap();
        let image = image::load_from_memory(&rendered.png).unwrap().to_rgba8();
        assert!(
            image
                .pixels()
                .any(|pixel| pixel.0[0] > 240 && pixel.0[1] < 10)
        );
        let blocked = super::super::rasterize_svg(source, true, Policy::Block).unwrap();
        assert_eq!(blocked.warnings.len(), 1);
        assert!(
            image::load_from_memory(&blocked.png)
                .unwrap()
                .to_rgba8()
                .pixels()
                .all(|pixel| pixel.0[..3] == [255, 255, 255])
        );
    }
    #[test]
    fn paths_network_nested_svg_and_expansion_requests_stay_unavailable() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("red.png");
        std::fs::write(&path, red()).unwrap();
        for href in [
            path.to_str().unwrap(),
            "https://example.invalid/picture.png",
            "data:image/png;base64,!",
            "data:image/svg+xml,%3Csvg%20xmlns='http://www.w3.org/2000/svg'%3E%3C/svg%3E",
        ] {
            let rendered =
                super::super::rasterize_svg(paper(href), true, Policy::EmbeddedRaster).unwrap();
            assert_eq!(rendered.warnings.len(), 1, "{href}");
            assert!(
                image::load_from_memory(&rendered.png)
                    .unwrap()
                    .to_rgba8()
                    .pixels()
                    .all(|pixel| pixel.0[..3] == [255, 255, 255])
            );
        }
        let budget = Budget {
            pixels: AtomicU64::new(MAX_PIXELS),
            ..Default::default()
        };
        assert!(decode("image/png", &red(), &budget).is_none());
        assert!(decode("image/png", &vec![0; MAX_BYTES + 1], &Budget::default()).is_none());
    }
}
