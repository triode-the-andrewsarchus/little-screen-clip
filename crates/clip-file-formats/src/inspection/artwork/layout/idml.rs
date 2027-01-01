use super::{Color, Drawing, Element, Package, Resources, Result};
use base64::Engine;
use glam::{DAffine2, DVec2};
use roxmltree::{Document, Node};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
struct Content {
    stories: BTreeMap<String, String>,
    colors: BTreeMap<String, Color>,
}

fn numbers<const N: usize>(text: &str) -> Option<[f64; N]> {
    let mut values = text.split_whitespace();
    let mut result = [0.; N];
    for value in &mut result {
        *value = values
            .next()?
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())?;
    }
    values.next().is_none().then_some(result)
}

fn color(space: &str, value: &str) -> Option<Color> {
    let rgb = match space {
        "RGB" => numbers::<3>(value)?,
        "CMYK" => {
            let [c, m, y, k] = numbers(value)?;
            [c, m, y].map(|v| 255. * (1. - v / 100.) * (1. - k / 100.))
        }
        _ => return None,
    };
    Some(rgb.map(|v| v.round_ties_even() as u8))
}

fn inventory(xml: Document<'_>, doc: &mut Drawing, content: &mut Content, res: &mut Resources) {
    for node in xml.descendants().filter(Node::is_element) {
        let tag = node.tag_name().name();
        let label = node
            .attribute("Name")
            .or_else(|| node.attribute("Self"))
            .unwrap_or(tag);
        match tag {
            "Font" => {
                res.fonts
                    .insert(node.attribute("FullName").unwrap_or(label).into());
            }
            "Color" => {
                let space = node.attribute("Space").unwrap_or_default();
                let value = node.attribute("ColorValue").unwrap_or_default();
                if let Some(rgb) = color(space, value) {
                    content
                        .colors
                        .insert(node.attribute("Self").unwrap_or(label).into(), rgb);
                    res.swatches.insert(label.into(), rgb);
                } else {
                    doc.row(label, "Color", format!("{space} {value}"), None);
                }
            }
            _ => {}
        }
    }
}

fn story(xml: Document<'_>, key: &str, limited: &mut bool) -> (String, String) {
    let name = xml
        .descendants()
        .filter(|n| n.tag_name().name() == "Story")
        .find_map(|n| n.attribute("Self"))
        .unwrap_or(key);
    let mut text = String::new();
    for n in xml.descendants() {
        match n.tag_name().name() {
            "Content" => text.push_str(n.text().unwrap_or_default()),
            "Br" => text.push('\n'),
            _ => continue,
        }
        if text.len() > 32768 {
            *limited = true;
            text.truncate(text.floor_char_boundary(32768));
            break;
        }
    }
    (name.into(), text)
}

fn resources(source: &mut Package, doc: &mut Drawing, res: &mut Resources) -> Result<Content> {
    let mut content = Content::default();
    let paths: Vec<_> = source
        .keys
        .iter()
        .filter(|path| path.starts_with("Stories/") && path.ends_with(".xml"))
        .cloned()
        .collect();
    for key in paths {
        let data = source.read(&key)?;
        let xml = crate::xml(&data)?;
        let (name, text) = story(xml, &key, &mut doc.report.limited);
        content.stories.insert(name, text);
    }
    for key in ["Resources/Fonts.xml", "Resources/Graphic.xml"] {
        if source.keys.contains(key) {
            inventory(crate::xml(&source.read(key)?)?, doc, &mut content, res);
        }
    }
    Ok(content)
}

fn bounds(node: Node<'_, '_>, transform: DAffine2) -> Result<Option<[f32; 4]>> {
    let mut min = DVec2::splat(f64::INFINITY);
    let mut max = DVec2::splat(f64::NEG_INFINITY);
    let mut point = |[x, y]: [f64; 2]| {
        let p = transform.transform_point2(DVec2::new(x, y));
        min = min.min(p);
        max = max.max(p);
    };
    if let Some(rect) = node.attribute("GeometricBounds") {
        let [top, left, bottom, right] = numbers(rect).ok_or("Invalid IDML frame")?;
        for xy in [[left, top], [left, bottom], [right, top], [right, bottom]] {
            point(xy);
        }
    } else {
        for anchor in node
            .descendants()
            .filter(|p| p.tag_name().name() == "PathPointType")
            .filter_map(|p| p.attribute("Anchor"))
        {
            point(numbers(anchor).ok_or("Invalid IDML anchor")?);
        }
    }
    let size = max - min;
    Ok(min
        .is_finite()
        .then(|| [min.x, min.y, size.x, size.y].map(|v| v as f32)))
}

fn frame(
    doc: &mut Drawing,
    sheet: usize,
    content: &Content,
    node: Node<'_, '_>,
    transform: DAffine2,
) -> Result<bool> {
    let role = node.tag_name().name();
    let title = node
        .attribute("Name")
        .or_else(|| node.attribute("Self"))
        .unwrap_or(role);
    let mut detail = node
        .attribute("ParentStory")
        .and_then(|key| content.stories.get(key))
        .cloned()
        .unwrap_or_default();
    let bounds = bounds(node, transform)?;
    if let Some([x, y, w, h]) = bounds {
        detail.push_str(&format!("\nBounds (pt) · {x:.2}  {y:.2}  {w:.2}  {h:.2}"));
    }
    let color = node
        .attribute("FillColor")
        .and_then(|key| content.colors.get(key))
        .copied();
    Ok(doc.element(
        title,
        role,
        detail,
        Element {
            sheet: Some(sheet),
            bounds,
            color,
        },
    ))
}

fn spread(doc: &mut Drawing, content: &Content, xml: Document<'_>, key: &str) -> Result<()> {
    let kind = if key.starts_with("MasterSpreads/") {
        "Master"
    } else {
        "Spread"
    };
    let name = xml
        .descendants()
        .filter(|n| matches!(n.tag_name().name(), "Spread" | "MasterSpread"))
        .find_map(|n| n.attribute("Name"))
        .map(String::from)
        .unwrap_or_else(|| (doc.art.sheets.len() + 1).to_string());
    let title = format!("{kind} {name}");
    let sheet = doc.page(&title)?;
    doc.row(title, kind, key, Some(sheet));
    let mut stack = vec![(xml.root_element(), DAffine2::IDENTITY)];
    while let Some((node, mut transform)) = stack.pop() {
        if let Some(value) = node.attribute("ItemTransform") {
            transform *=
                DAffine2::from_cols_array(&numbers(value).ok_or("Invalid IDML transform")?);
        }
        let accepted = match node.tag_name().name() {
            "Link" => {
                let uri = percent_encoding::percent_decode_str(
                    node.attribute("LinkResourceURI").unwrap_or_default(),
                )
                .decode_utf8_lossy();
                doc.row(
                    uri.strip_prefix("file:").unwrap_or(&uri),
                    "Linked asset",
                    uri.as_ref(),
                    Some(sheet),
                )
            }
            "Page" | "Rectangle" | "TextFrame" | "Oval" | "Polygon" | "GraphicLine" => {
                frame(doc, sheet, content, node, transform)?
            }
            _ => true,
        };
        if !accepted {
            break;
        }
        stack.extend(
            node.children()
                .rev()
                .filter(Node::is_element)
                .map(|child| (child, transform)),
        );
    }
    Ok(())
}

fn ordered_spreads(design: &Document<'_>, source: &Package) -> Vec<String> {
    let references = design
        .root_element()
        .children()
        .filter(|n| matches!(n.tag_name().name(), "Spread" | "MasterSpread"))
        .filter_map(|n| n.attribute("src"));
    let others = source
        .keys
        .iter()
        .filter(|key| {
            (key.starts_with("Spreads/") || key.starts_with("MasterSpreads/"))
                && key.ends_with(".xml")
        })
        .map(String::as_str);
    let mut seen = BTreeSet::new();
    let mut order: Vec<_> = references
        .chain(others)
        .filter(|key| seen.insert(*key))
        .map(String::from)
        .collect();
    order.sort_by_key(|key| key.starts_with("MasterSpreads/"));
    order
}

fn preview(doc: &mut Drawing, source: &mut Package) -> Result<()> {
    let key = "META-INF/metadata.xml";
    if source.keys.contains(key) {
        let data = source.read(key)?;
        let xml = crate::xml(&data)?;
        if let Some(image) = xml
            .descendants()
            .find(|n| n.tag_name().name() == "image")
            .and_then(|n| n.text())
        {
            let encoded: Vec<_> = image.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
            if let Ok(raw) = base64::engine::general_purpose::STANDARD.decode(encoded) {
                doc.preview(0, &raw);
            } else {
                doc.report.limited = true;
            }
        }
    }
    Ok(())
}

pub(super) fn read(source: &mut Package, res: &mut Resources) -> Result<Drawing> {
    let mut doc = Drawing::new("InDesign · IDML");
    let data = source.read("designmap.xml")?;
    let design = crate::xml(&data)?;
    let content = resources(source, &mut doc, res)?;
    for path in ordered_spreads(&design, source) {
        spread(&mut doc, &content, crate::xml(&source.read(&path)?)?, &path)?;
    }
    let stories = content.stories.len();
    for (key, text) in content.stories {
        doc.row(key, "Story", text, None);
    }
    for layer in design
        .descendants()
        .filter(|n| n.tag_name().name() == "Layer")
    {
        doc.row(
            layer.attribute("Name").unwrap_or("Layer"),
            "Layer",
            layer.attribute("Self").unwrap_or_default(),
            None,
        );
    }
    preview(&mut doc, source)?;
    let pages = doc.report.rows.iter().filter(|r| r.value == "Page").count();
    doc.report.summary = format!(
        "{pages} pages including masters · {stories} stories · {} fonts · frame bounds in points",
        res.fonts.len()
    );
    Ok(doc)
}

pub(super) fn info(source: &mut Package) -> Result<super::LayoutInfo> {
    let bytes = source.read("designmap.xml")?;
    let design = crate::xml(&bytes)?;
    let mut info = super::LayoutInfo {
        layers: Some(
            design
                .descendants()
                .filter(|n| n.tag_name().name() == "Layer")
                .count(),
        ),
        ..Default::default()
    };
    let mut pages = 0;
    let mut links = 0;
    let (mut spreads, mut frames) = (0, 0);
    for path in ordered_spreads(&design, source)
        .into_iter()
        .filter(|p| p.starts_with("Spreads/"))
    {
        let data = source.read(&path)?;
        spreads += 1;
        for node in crate::xml(&data)?.descendants().filter(Node::is_element) {
            match node.tag_name().name() {
                "Page" => {
                    pages += 1;
                    if pages == 1
                        && let Some([top, left, bottom, right]) =
                            node.attribute("GeometricBounds").and_then(numbers)
                    {
                        info.paper_points = Some([right - left, bottom - top]);
                    }
                }
                "TextFrame" | "Rectangle" | "Oval" | "Polygon" | "GraphicFrame" => frames += 1,
                "Link" => links += 1,
                _ => {}
            }
        }
    }
    info.pages = Some(pages);
    info.links = Some(links);
    info.frames = Some(frames);
    info.spreads = Some(spreads);
    // Ancillary tables may be absent or exceed the remaining package budget.
    // Keep the measurements already taken from the document spreads.
    info.fonts = resource_count(source, "Resources/Fonts.xml", |xml| {
        xml.descendants()
            .filter(|n| n.has_tag_name("Font"))
            .filter_map(|n| {
                n.attribute("FontFamily")
                    .or_else(|| {
                        n.parent_element()
                            .filter(|p| p.has_tag_name("FontFamily"))
                            .and_then(|p| p.attribute("Name"))
                    })
                    .or_else(|| n.attribute("FullName"))
                    .or_else(|| n.attribute("Name"))
            })
            .collect::<BTreeSet<_>>()
            .len()
    });
    info.swatches = resource_count(source, "Resources/Graphic.xml", |xml| {
        xml.descendants()
            .filter(|n| {
                matches!(
                    n.tag_name().name(),
                    "Color" | "Gradient" | "Tint" | "MixedInk" | "Swatch"
                )
            })
            .count()
    });
    info.styles = resource_count(source, "Resources/Styles.xml", |xml| {
        xml.descendants()
            .filter(|n| {
                matches!(
                    n.tag_name().name(),
                    "ParagraphStyle"
                        | "CharacterStyle"
                        | "ObjectStyle"
                        | "TableStyle"
                        | "CellStyle"
                )
            })
            .count()
    });
    Ok(info)
}

fn resource_count(
    source: &mut Package,
    name: &str,
    count: impl FnOnce(&Document<'_>) -> usize,
) -> Option<usize> {
    if !source.keys.contains(name) {
        return None;
    }
    let bytes = source.read(name).ok()?;
    Some(count(&crate::xml(&bytes).ok()?))
}
