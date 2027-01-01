use super::*;
use roxmltree::Node;
use std::collections::{HashMap, HashSet};

fn source(kind: Format, file: &mut File, size: u64, info: &mut Inventory) -> Result<Vec<u8>> {
    if kind == Format::ThreeMf || (kind == Format::Amf && range(file, 0, 2)? == b"PK") {
        let mut archive = zip_content::archive_file(file.try_clone().map_err(err)?, 1 << 30)?;
        let path = if kind == Format::ThreeMf {
            let path = printing::model_path(&mut archive)?;
            let mut details = super::super::Details::default();
            printing::settings(&mut archive, &mut details);
            info.print_settings = details.properties;
            path
        } else {
            printing::amf_path(&archive)?
        };
        return zip_content::entry(&mut archive, &path, MAX_INDEX);
    }
    if size > MAX_INDEX as u64 {
        return Err("Large model declaration".into());
    }
    Ok(read_held_snapshot(file, MAX_INDEX).map_err(err)?.0)
}

pub(super) fn read(kind: Format, file: &mut File, size: u64, info: &mut Inventory) -> Result<()> {
    let bytes = source(kind, file, size, info)?;
    // Sorting needs far fewer nodes than an interactive model load.
    crate::xml_content::validate(&bytes, 100_000, 64)?;
    let doc = roxmltree::Document::parse(std::str::from_utf8(&bytes).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let root = doc.root_element();
    info.version = root.attribute("version").unwrap_or_default().into();
    let count = |tag: &str| root.descendants().filter(|n| n.has_tag_name(tag)).count() as u64;
    match (kind, root.tag_name().name()) {
        (Format::Urdf, "robot") | (Format::Sdf, "sdf") => {
            info.objects = Some(count("link"));
            info.joints = Some(count("joint"));
            info.cameras = Some(count("camera")).filter(|n| *n > 0);
        }
        (Format::ThreeMf, "model") | (Format::Amf, "amf") => {
            print_model(kind, root, info);
        }
        (Format::Scene(Scene::X3d), "X3D") => {
            info.objects = Some(count("Shape"));
            info.materials = Some(count("Material"));
        }
        (Format::Scene(Scene::Collada), "COLLADA") => {
            info.objects = Some(count("geometry"));
            info.materials = Some(count("material"));
            info.textures = Some(count("image"));
            info.clips = Some(count("animation_clip"));
            info.nodes = Some(count("node"));
            if let Some(asset) = root.children().find(|n| n.has_tag_name("asset")) {
                for n in asset.children().filter(|n| n.is_element()) {
                    if n.has_tag_name("unit") {
                        info.units = n.attribute("name").unwrap_or_default().into()
                    } else if n.has_tag_name("up_axis") {
                        info.up = match n.text().map(str::trim) {
                            Some("X_UP") => "X",
                            Some("Y_UP") => "Y",
                            Some("Z_UP") => "Z",
                            _ => "",
                        };
                    }
                }
            }
            info.vertices = positions(root);
            info.faces = polygons(root);
        }
        _ => return Err("Unexpected 3D document root".into()),
    }
    Ok(())
}

fn positions(root: Node<'_, '_>) -> Option<u64> {
    let mut sizes = HashMap::new();
    let mut refs = HashSet::new();
    for node in root.descendants().filter(Node::is_element) {
        match node.tag_name().name() {
            "input" if node.attribute("semantic") == Some("POSITION") => {
                refs.insert(node.attribute("source")?.strip_prefix('#')?);
            }
            "accessor" => {
                let src = node.parent()?.parent()?;
                if let Some(id) = src.attribute("id") {
                    sizes.insert(id, node.attribute("count")?.parse::<u32>().ok()?);
                }
            }
            _ => {}
        }
    }
    if refs.is_empty() {
        return None;
    }
    refs.into_iter()
        .try_fold(0u64, |sum, k| Some(sum + u64::from(*sizes.get(k)?)))
}

fn polygons(root: Node<'_, '_>) -> Option<u64> {
    let mut count = 0u64;
    for node in root.descendants() {
        match node.tag_name().name() {
            "triangles" | "polylist" | "polygons" => {
                count += u64::from(node.attribute("count")?.parse::<u32>().ok()?)
            }
            "tristrips" | "trifans" => return None,
            _ => {}
        }
    }
    (count > 0).then_some(count)
}

fn print_model(kind: Format, root: Node<'_, '_>, info: &mut Inventory) {
    let count = |tag: &str| root.descendants().filter(|n| n.has_tag_name(tag)).count() as u64;
    if let Some(build) = root.children().find(|n| n.has_tag_name("build")) {
        info.build_items = Some(
            build
                .children()
                .filter(|n| {
                    n.has_tag_name("item")
                        && !matches!(n.attribute("printable"), Some("false" | "0"))
                })
                .count() as u64,
        );
    }
    if root
        .descendants()
        .any(|n| n.has_tag_name("component") && n.attributes().any(|a| a.name() == "path"))
    {
        return;
    }
    info.objects = Some(count("object"));
    info.vertices = Some(count("vertex"));
    info.faces = Some(count("triangle"));
    info.triangles = info.faces;
    info.topology = "Triangles";
    info.units = root.attribute("unit").unwrap_or("millimeter").to_owned();
    info.textures = Some(count("texture2d") + count("texture"));
    info.materials = Some(if kind == Format::Amf {
        count("material")
    } else {
        count("base")
    });
}
