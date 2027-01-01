//! Read the saved layer tree. Only the named composite and thumbnail are ever
//! decoded. In particular, a layer's src attribute cannot initiate a read.
use super::{Layer, Summary};
use roxmltree::{Document, Node, ParsingOptions};

pub(super) fn inspect(xml: &[u8]) -> Result<Summary, String> {
    crate::xml_content::validate(xml, 65_536, 128)?;
    let doc = Document::parse_with_options(
        std::str::from_utf8(xml).map_err(|_| "Invalid OpenRaster XML encoding")?,
        ParsingOptions {
            nodes_limit: 32_768,
            ..ParsingOptions::default()
        },
    )
    .map_err(|e| e.to_string())?;
    let image = doc.root_element();
    if !image.has_tag_name("image") {
        return Err("Missing OpenRaster image".into());
    }
    let dimension = |key| {
        image
            .attribute(key)
            .and_then(|v| v.parse::<u32>().ok())
            .filter(|n| (1..=30_000).contains(n))
            .ok_or("Invalid OpenRaster canvas size")
    };
    let mut stacks = image.children().filter(|n| n.has_tag_name("stack"));
    let root = stacks.next().ok_or("Missing OpenRaster stack")?;
    if stacks.next().is_some() {
        return Err("Multiple OpenRaster root stacks".into());
    }
    let mut layers = Vec::new();
    read_stack(root, 0, &mut layers)?;
    Ok(Summary {
        dimensions: (dimension("w")?, dimension("h")?),
        color_mode: "OpenRaster".into(),
        dpi: image
            .attribute("xres")
            .and_then(|x| x.parse().ok())
            .zip(image.attribute("yres").and_then(|y| y.parse().ok())),
        profile: None,
        depth: None,
        layers,
        paths: 0,
    })
}

fn read_stack(stack: Node<'_, '_>, depth: usize, layers: &mut Vec<Layer>) -> Result<(), String> {
    for node in stack.children().filter(Node::is_element) {
        let group = node.has_tag_name("stack");
        if !group && !node.has_tag_name("layer") {
            continue;
        }
        if layers.len() >= 8192 {
            return Err("Too many OpenRaster layers".into());
        }
        layers.push(layer(node, depth, group));
        if group {
            read_stack(node, depth + 1, layers)?;
        }
    }
    Ok(())
}

fn layer(node: Node<'_, '_>, depth: usize, group: bool) -> Layer {
    let offset = |key| node.attribute(key).unwrap_or("0").parse().ok();
    let opacity = node
        .attribute("opacity")
        .unwrap_or("1")
        .parse::<f32>()
        .ok()
        .filter(|v| (0.0..=1.0).contains(v))
        .map(|v| (v * 255.).round() as u8);
    Layer {
        name: node.attribute("name").unwrap_or_default().into(),
        group,
        depth,
        opacity,
        visible: match node.attribute("visibility").unwrap_or("visible") {
            "hidden" => Some(false),
            "visible" => Some(true),
            _ => None,
        },
        blend_mode: node
            .attribute("composite-op")
            .unwrap_or("svg:src-over")
            .into(),
        offset: if group {
            None
        } else {
            offset("x").zip(offset("y"))
        },
        bounds: None,
        kind: None,
        mask: false,
        vector_mask: false,
    }
}
