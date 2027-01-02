//! Bounded additive manufacturing packages. Never extracts paths or opens sidecars.
use super::{
    Details, Vec3,
    import::{Geometry, MAX_FACETS, MAX_VERTICES, Transform, number},
};
use crate::zip_content;
use roxmltree::{Document, Node};
use std::{
    collections::{HashMap, HashSet},
    io::Cursor,
};
type Archive<'a> = zip::ZipArchive<Cursor<&'a [u8]>>;
type Color = [f32; 4];
pub(super) const MAX_XML: usize = 64 << 20;

pub(super) fn xml(bytes: &[u8]) -> Result<Document<'_>, String> {
    crate::xml_content::validate(bytes, 2_000_000, 64)?;
    let text = std::str::from_utf8(bytes).map_err(|_| "Expected UTF-8 model XML")?;
    Document::parse_with_options(
        text,
        roxmltree::ParsingOptions {
            nodes_limit: 1_000_000,
            ..Default::default()
        },
    )
    .map_err(|e| e.to_string())
}

fn children<'a>(node: Node<'a, 'a>, name: &'static str) -> impl Iterator<Item = Node<'a, 'a>> {
    node.children().filter(move |n| n.has_tag_name(name))
}
fn child<'a>(node: Node<'a, 'a>, name: &'static str) -> Result<Node<'a, 'a>, String> {
    children(node, name)
        .next()
        .ok_or_else(|| format!("Missing {name} element"))
}
fn id(node: Node<'_, '_>, key: &str) -> Result<usize, String> {
    node.attribute(key)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| format!("Invalid {key} index"))
}
fn scale(root: Node<'_, '_>) -> Result<f32, String> {
    match root.attribute("unit").unwrap_or("millimeter") {
        "millimeter" => Ok(1.),
        "micron" => Ok(0.001),
        "inch" => Ok(25.4),
        "feet" | "foot" => Ok(304.8),
        "centimeter" => Ok(10.),
        "meter" => Ok(1000.),
        _ => Err("Unknown build units".into()),
    }
}
fn metadata(root: Node<'_, '_>, details: &mut Details) {
    for m in children(root, "metadata") {
        let key = m
            .attribute("name")
            .or_else(|| m.attribute("type"))
            .unwrap_or("Metadata");
        details.add(key, m.text().unwrap_or_default());
    }
}
pub(super) fn model_path<R: std::io::Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
) -> Result<String, String> {
    if archive.index_for_name("_rels/.rels").is_some() {
        let rels = zip_content::entry(archive, "_rels/.rels", 256 << 10)?;
        let doc = xml(&rels)?;
        if let Some(path) = children(doc.root_element(), "Relationship")
            .find(|n| n.attribute("Type").is_some_and(|s| s.ends_with("/3dmodel")))
            .and_then(|n| n.attribute("Target"))
        {
            return Ok(path.trim_start_matches('/').to_owned());
        }
    }
    archive
        .file_names()
        .flatten()
        .find(|s| s.eq_ignore_ascii_case("3D/3dmodel.model"))
        .map(|name| name.into_owned())
        .ok_or("Missing 3MF model relationship".into())
}

pub(super) fn three_mf(bytes: &[u8]) -> Result<Geometry, String> {
    let mut archive = zip_content::archive(bytes)?;
    let main = model_path(&mut archive)?;
    let mut package = Package::default();
    let mut pending = HashSet::from([main.clone()]);
    let mut remaining = MAX_XML;
    let mut mesh = Geometry::default();
    while let Some(path) = pending.iter().next().cloned() {
        pending.remove(&path);
        if package.documents.contains_key(&path) {
            continue;
        }
        if package.documents.len() >= 128 {
            return Err("Too many 3MF model parts".into());
        }
        let xml_bytes = zip_content::entry(&mut archive, &path, remaining)?;
        remaining -= xml_bytes.len();
        let doc = xml(&xml_bytes)?;
        package.read(
            &path,
            doc.root_element(),
            &mut pending,
            &mut mesh.details,
            path == main,
        )?;
    }
    let mut remaining = 65_536;
    for item in &package.build {
        package.place(item, Transform::IDENTITY, &mut mesh, &mut remaining, 0)?;
    }
    mesh.details
        .add("Build items", package.build.len().to_string());
    slicer(&mut archive, &mut mesh.details);
    Ok(mesh)
}

#[derive(Default)]
struct Package {
    documents: HashMap<String, HashMap<usize, Object>>,
    build: Vec<Item>,
    unit: Option<f32>,
    facets: usize,
}

enum Object {
    Mesh(Geometry),
    Components(Vec<Item>),
}
struct Item {
    part: String,
    object: usize,
    transform: Transform,
}
impl Item {
    fn parse(n: Node<'_, '_>, part: &str, pending: &mut HashSet<String>) -> Result<Self, String> {
        let path = n
            .attributes()
            .find(|a| a.name() == "path")
            .map(|a| a.value().trim_start_matches('/'))
            .unwrap_or(part);
        if path.len() > 256 {
            return Err("Oversized part path".into());
        }
        if path != part {
            pending.insert(path.into());
        }
        let transform = match n.attribute("transform") {
            None => Transform::IDENTITY,
            Some(raw) => {
                let fields = raw
                    .split_ascii_whitespace()
                    .take(13)
                    .map(number)
                    .collect::<Result<Vec<_>, _>>()?;
                if fields.len() != 12 {
                    return Err("Invalid 3MF component transform".into());
                }
                Transform(std::array::from_fn(|i| {
                    Vec3::new(fields[i * 3], fields[i * 3 + 1], fields[i * 3 + 2])
                }))
            }
        };
        Ok(Self {
            part: path.into(),
            object: id(n, "objectid")?,
            transform,
        })
    }
}

impl Package {
    fn read(
        &mut self,
        path: &str,
        root: Node<'_, '_>,
        pending: &mut HashSet<String>,
        details: &mut Details,
        main: bool,
    ) -> Result<(), String> {
        if !root.has_tag_name("model") {
            return Err("Invalid 3MF model".into());
        }
        let unit = scale(root)?;
        if self.unit.get_or_insert(unit) != &unit {
            return Err("Mixed 3MF model units".into());
        }
        if main {
            metadata(root, details);
            for item in children(child(root, "build")?, "item") {
                self.build.push(Item::parse(item, path, pending)?);
            }
        }
        let resources = child(root, "resources")?;
        let materials = materials(resources, details)?;
        let mut objects = HashMap::new();
        for object in children(resources, "object") {
            let key = id(object, "id")?;
            let definition = self.object(object, path, pending, &materials)?;
            if objects.insert(key, definition).is_some() {
                return Err("Duplicate 3MF object".into());
            }
        }
        self.documents.insert(path.into(), objects);
        Ok(())
    }
    fn object(
        &mut self,
        object: Node<'_, '_>,
        path: &str,
        pending: &mut HashSet<String>,
        materials: &HashMap<usize, Vec<Option<Color>>>,
    ) -> Result<Object, String> {
        if let Ok(assembly) = child(object, "components") {
            let list = children(assembly, "component")
                .map(|c| Item::parse(c, path, pending))
                .collect::<Result<_, _>>()?;
            Ok(Object::Components(list))
        } else {
            let geometry = object_mesh(object, materials)?;
            self.facets += geometry.triangles.len();
            if self.facets > MAX_FACETS {
                return Err("Too many 3MF facets".into());
            }
            Ok(Object::Mesh(geometry))
        }
    }

    fn place(
        &self,
        item: &Item,
        parent: Transform,
        out: &mut Geometry,
        remaining: &mut usize,
        depth: u8,
    ) -> Result<(), String> {
        if *remaining == 0 || depth >= 32 {
            return Err("3MF component limit or cyclic assembly".into());
        }
        *remaining -= 1;
        let transform = parent.compose(item.transform);
        match self
            .documents
            .get(&item.part)
            .and_then(|doc| doc.get(&item.object))
            .ok_or("Missing 3MF object")?
        {
            Object::Components(children) => {
                for child in children {
                    self.place(child, transform, out, remaining, depth + 1)?;
                }
            }
            Object::Mesh(model) => {
                for face in &model.triangles {
                    let v = [face.v1, face.v2, face.v3]
                        .map(|v| transform.point(v).scale(self.unit.unwrap_or(1.)));
                    out.face(v, face.color)?;
                }
            }
        }
        Ok(())
    }
}

fn materials(
    resources: Node<'_, '_>,
    details: &mut Details,
) -> Result<HashMap<usize, Vec<Option<Color>>>, String> {
    let mut materials = HashMap::new();
    for group in resources
        .children()
        .filter(|n| n.has_tag_name("basematerials") || n.has_tag_name("colorgroup"))
    {
        let mut colors = Vec::new();
        for n in group.children().filter(Node::is_element) {
            if let Some(name) = n.attribute("name") {
                details.add("Material", name);
            }
            colors.push(
                n.attribute("displaycolor")
                    .or_else(|| n.attribute("color"))
                    .and_then(hex),
            );
        }
        materials.insert(id(group, "id")?, colors);
    }
    Ok(materials)
}
fn hex(text: &str) -> Option<Color> {
    let value = text.strip_prefix('#')?;
    if !matches!(value.len(), 6 | 8) || !value.is_ascii() {
        return None;
    }
    let channel = |i| {
        u8::from_str_radix(&value[i..i + 2], 16)
            .ok()
            .map(|v| v as f32 / 255.)
    };
    Some([
        channel(0)?,
        channel(2)?,
        channel(4)?,
        if value.len() == 8 { channel(6)? } else { 1. },
    ])
}
fn vertices(
    mesh: Node<'_, '_>,
    parse: impl Fn(Node<'_, '_>) -> Result<Vec3, String>,
) -> Result<Vec<Vec3>, String> {
    let mut result = Vec::new();
    for vertex in children(child(mesh, "vertices")?, "vertex") {
        if result.len() >= MAX_VERTICES {
            return Err("Too many vertices".into());
        }
        result.push(parse(vertex)?);
    }
    Ok(result)
}

fn corners(
    vertices: &[Vec3],
    index: impl Fn(&'static str) -> Result<usize, String>,
) -> Result<[Vec3; 3], String> {
    let vertex = |key| {
        vertices
            .get(index(key)?)
            .copied()
            .ok_or_else(|| "Model vertex out of range".to_string())
    };
    Ok([vertex("v1")?, vertex("v2")?, vertex("v3")?])
}

fn object_mesh(
    obj: Node<'_, '_>,
    materials: &HashMap<usize, Vec<Option<Color>>>,
) -> Result<Geometry, String> {
    let mesh = child(obj, "mesh")?;
    let vertices = vertices(mesh, |v| {
        let xyz = |key| number(v.attribute(key).ok_or("Missing 3MF coordinate")?);
        Ok(Vec3::new(xyz("x")?, xyz("y")?, xyz("z")?))
    })?;
    let mut geometry = Geometry::default();
    for face in children(child(mesh, "triangles")?, "triangle") {
        let group = id(face, "pid").or_else(|_| id(obj, "pid")).ok();
        let palette = group.and_then(|pid| materials.get(&pid));
        let index = id(face, "p1").or_else(|_| id(obj, "pindex")).unwrap_or(0);
        let color = palette
            .and_then(|colors| colors.get(index))
            .copied()
            .flatten();
        geometry.face(corners(&vertices, |key| id(face, key))?, color)?;
    }
    Ok(geometry)
}

pub(super) fn slicer(archive: &mut Archive<'_>, details: &mut Details) {
    settings(archive, details);
    plate_previews(archive, details);
}

pub(super) fn settings<R: std::io::Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
    details: &mut Details,
) {
    for entry in [
        "Metadata/slice_info.config",
        "Metadata/model_settings.config",
    ] {
        if let Ok(data) = zip_content::entry(archive, entry, 2 << 20)
            && let Ok(doc) = xml(&data)
        {
            plate_settings(&doc, details);
        }
    }
    if let Ok(data) = zip_content::entry(archive, "Metadata/project_settings.config", 2 << 20)
        && let Ok(json) = serde_json::from_slice::<serde_json::Value>(&data)
    {
        for (key, name) in SETTINGS {
            if let Some(value) = json.get(*key).and_then(setting) {
                details.add(name, value);
            }
        }
    }
    if let Ok(data) = zip_content::entry(archive, "Metadata/Slic3r_PE.config", 2 << 20)
        && let Ok(text) = std::str::from_utf8(&data)
    {
        for line in text.lines().take(16_384) {
            let line = line.trim_start_matches([' ', ';']);
            if let Some((key, value)) = line.split_once('=')
                && let Some((_, name)) = SETTINGS.iter().find(|(k, _)| *k == key.trim())
                && (key.trim() != "filament_diameter" || value.len() <= 512)
            {
                details.add(name, value);
            }
        }
    }
}

// Only surface explicitly recognised properties. Slicer profiles can also
// contain start/end machine programs, private paths and network credentials.
const SETTINGS: &[(&str, &str)] = &[
    ("printer_model", "Printer"),
    ("printer_settings_id", "Printer profile"),
    ("print_settings_id", "Print profile"),
    ("filament_type", "Filament"),
    ("filament_colour", "Filament colors"),
    ("filament_settings_id", "Filament profile"),
    ("layer_height", "Layer height (mm)"),
    ("first_layer_height", "First layer height"),
    ("initial_layer_print_height", "Initial layer height (mm)"),
    ("nozzle_diameter", "Nozzle (mm)"),
    ("filament_diameter", "Filament diameter (mm)"),
    ("nozzle_temperature", "Nozzle (°C)"),
    ("temperature", "Nozzle (°C)"),
    ("bed_temperature", "Bed (°C)"),
    ("hot_plate_temp", "Hot plate (°C)"),
    ("cool_plate_temp", "Cool plate (°C)"),
    ("textured_plate_temp", "Textured plate (°C)"),
    ("wall_loops", "Walls"),
    ("perimeters", "Perimeters"),
    ("sparse_infill_density", "Infill"),
    ("fill_density", "Infill"),
    ("sparse_infill_pattern", "Infill pattern"),
    ("fill_pattern", "Infill pattern"),
    ("support_material", "Supports"),
    ("enable_support", "Supports"),
    ("support_type", "Support type"),
    ("top_shell_layers", "Top layers"),
    ("bottom_shell_layers", "Bottom layers"),
    ("ironing_type", "Ironing"),
];
// Never mistake a partial list for a uniform profile. In particular,
// volume estimates need every recorded filament diameter to agree.
fn setting(v: &serde_json::Value) -> Option<String> {
    use serde_json::Value;
    let Value::Array(values) = v else {
        return scalar(v);
    };
    if values.len() > 16 {
        return None;
    }
    let items = values.iter().map(scalar).collect::<Option<Vec<_>>>()?;
    let text = items.join(", ");
    (text.len() <= 512).then_some(text)
}

fn scalar(v: &serde_json::Value) -> Option<String> {
    match v {
        serde_json::Value::String(s) if s.len() <= 160 => Some(s.clone()),
        serde_json::Value::Number(_) | serde_json::Value::Bool(_) => Some(v.to_string()),
        _ => None,
    }
}

#[test]
fn profile_lists_are_complete_or_omitted() {
    use serde_json::json;
    assert_eq!(
        setting(&json!([1.75, "1.75"])).as_deref(),
        Some("1.75, 1.75")
    );
    assert_eq!(setting(&json!([1.75, null])), None);
    assert_eq!(setting(&json!(vec![1.75; 17])), None);
    assert_eq!(setting(&json!(vec!["a".repeat(120); 5])), None);
}

fn plate_settings(doc: &Document<'_>, details: &mut Details) {
    for row in doc.descendants().filter(Node::is_element) {
        if row.has_tag_name("filament") {
            for (key, name) in [
                ("type", "Filament type"),
                ("color", "Filament color"),
                ("used_m", "Length (m)"),
                ("used_g", "Mass (g)"),
                ("tray_info_idx", "Filament profile"),
            ] {
                if let Some(value) = row.attribute(key) {
                    details.add(name, value);
                }
            }
        } else if let (Some(key), Some(value)) = (row.attribute("key"), row.attribute("value")) {
            let name = match key {
                "index" | "plater_id"
                    if row
                        .parent_element()
                        .is_some_and(|n| n.has_tag_name("plate")) =>
                {
                    "Plate"
                }
                "plate_name" => "Plate name",
                "prediction" => "Saved estimate (s)",
                "weight" => "Material (g)",
                "printer_model" | "printer_model_id" => "Printer model",
                "filament_type" => "Filament type",
                "nozzle_diameters" => "Nozzle (mm)",
                "layer_count" => "Layers",
                _ => continue,
            };
            details.add(name, value);
        }
    }
}

fn plate_previews(archive: &mut Archive<'_>, details: &mut Details) {
    let mut plates = archive
        .file_names()
        .flatten()
        .filter(|name| name.starts_with("Metadata/plate_") && name.ends_with(".png"))
        .map(|name| name.into_owned())
        .collect::<Vec<_>>();
    plates.sort();
    if !plates.is_empty() {
        details.add("Plate thumbnails", plates.len().to_string());
    }
    for path in plates.into_iter().take(8) {
        if let Ok(data) = zip_content::entry(archive, &path, 2 << 20)
            && data.starts_with(b"\x89PNG\r\n\x1a\n")
        {
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(2048);
            limits.max_image_height = Some(2048);
            limits.max_alloc = Some(32 << 20);
            if let Some(plate) = crate::ImageThumbnail::generate_with_limits(
                &data,
                Some("image/png"),
                224,
                224,
                limits,
            ) {
                details.plates.push(plate);
            }
        }
    }
}

pub(super) fn amf_path<R: std::io::Read + std::io::Seek>(
    zip: &zip::ZipArchive<R>,
) -> Result<String, String> {
    Ok(zip
        .file_names()
        .flatten()
        .find(|p| p.to_ascii_lowercase().ends_with(".amf"))
        .ok_or("Missing AMF document")?
        .to_string())
}
pub(super) fn amf(bytes: &[u8]) -> Result<Geometry, String> {
    let unpacked;
    let data = if bytes.starts_with(b"PK") {
        let mut zip = zip_content::archive(bytes)?;
        let path = amf_path(&zip)?;
        unpacked = zip_content::entry(&mut zip, &path, MAX_XML)?;
        &unpacked
    } else {
        bytes
    };
    if data.len() > MAX_XML {
        return Err("AMF document too large".into());
    }
    let doc = xml(data)?;
    let root = doc.root_element();
    if !root.has_tag_name("amf") {
        return Err("Expected an AMF document".into());
    }
    if children(root, "constellation").next().is_some() {
        return Err("AMF constellations are unsupported".into());
    }
    let unit = scale(root)?;
    let mut model = Geometry::default();
    metadata(root, &mut model.details);
    let mut palette = HashMap::new();
    for material in children(root, "material") {
        palette.insert(id(material, "id")?, amf_color(material));
    }
    for object in children(root, "object") {
        amf_object(object, &mut model, unit, &palette)?;
    }
    Ok(model)
}
fn value<'a>(node: Node<'a, 'a>, key: &'static str) -> Result<&'a str, String> {
    child(node, key)?
        .text()
        .map(str::trim)
        .ok_or_else(|| format!("Missing AMF {key}"))
}
fn amf_color(n: Node<'_, '_>) -> Option<Color> {
    let node = child(n, "color").ok()?;
    let channel = |key| number(value(node, key).ok()?).ok().map(|v| v.clamp(0., 1.));
    Some([
        channel("r")?,
        channel("g")?,
        channel("b")?,
        channel("a").unwrap_or(1.),
    ])
}
fn amf_object(
    object: Node<'_, '_>,
    model: &mut Geometry,
    unit: f32,
    palette: &HashMap<usize, Option<Color>>,
) -> Result<(), String> {
    metadata(object, &mut model.details);
    let mesh = child(object, "mesh")?;
    let vertices = vertices(mesh, |v| {
        let position = child(v, "coordinates")?;
        let axis = |key| number(value(position, key)?);
        Ok(Vec3::new(axis("x")?, axis("y")?, axis("z")?).scale(unit))
    })?;
    for volume in children(mesh, "volume") {
        let tint = amf_color(volume)
            .or_else(|| {
                id(volume, "materialid")
                    .ok()
                    .and_then(|key| palette.get(&key))
                    .copied()
                    .flatten()
            })
            .or_else(|| amf_color(object));
        for face in children(volume, "triangle") {
            let points = corners(&vertices, |key| {
                value(face, key)?
                    .parse()
                    .map_err(|_| "Invalid AMF index".to_string())
            })?;
            model.face(points, amf_color(face).or(tint))?;
        }
    }
    Ok(())
}
