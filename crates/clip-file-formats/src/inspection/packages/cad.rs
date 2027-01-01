//! Stored FreeCAD document properties. Never run a Python object or expression.
use roxmltree::Node;
use std::fs::File;

#[derive(Default)]
pub struct FreeCadInventory {
    pub version: String,
    pub title: String,
    pub author: String,
    pub date: String,
    pub bodies: usize,
    pub features: usize,
    pub links: usize,
    pub sheets: usize,
    pub threaded: usize,
    pub material: String,
    pub density_g_cm3: Option<f64>,
    pub mass_g: Option<f64>,
    pub roughness_um: Option<f64>,
}

/// Read saved object definitions and properties, without opening shapes or linked files.
///
/// # Errors
/// Returns an error if the bounded package or document is malformed.
pub fn freecad_inventory(file: &File) -> Result<FreeCadInventory, String> {
    let bytes = super::document(file, "fcstd", None)?;
    let xml = crate::xml(&bytes)?;
    let root = xml.root_element();
    if !root.has_tag_name("Document") {
        return Err("Expected a FreeCAD document".into());
    }
    let mut info = FreeCadInventory {
        title: value(root, "Label").into(),
        version: root.attribute("ProgramVersion").unwrap_or_default().into(),
        date: value(root, "CreationDate").into(),
        author: value(root, "CreatedBy").into(),
        ..Default::default()
    };
    let types = super::types(root);
    for &kind in types.values() {
        info.definition(kind);
    }
    let mut volume = None;
    let mut whole = false;
    let mut materials = 0;
    let single = types.values().filter(|kind| solid(kind)).count() == 1;
    for obj in super::objects(root) {
        let kind = types
            .get(obj.attribute("name").unwrap_or_default())
            .copied()
            .unwrap_or("");
        if kind == "PartDesign::Hole" && matches!(value(obj, "Threaded"), "true" | "1") {
            info.threaded += 1;
        }
        if single && solid(kind) {
            volume = single_volume(kind, obj);
        }
        if info.roughness_um.is_none() {
            info.roughness_um = roughness(obj)
        }
        if let Some((name, density)) = material(obj) {
            materials += 1;
            if materials == 1 {
                info.material = name.into();
                whole = whole_object(kind, obj);
                info.density_g_cm3 = quantity(density, DENSITY);
            }
        }
    }
    // A list of parts or materials is not an assignment. Only infer the mass of a
    // single primitive with one applicable material and no assembly operations.
    if whole && materials == 1 {
        info.mass_g = volume
            .zip(info.density_g_cm3)
            .map(|(v, d)| v * d / 1000.)
            .filter(|n| n.is_finite());
    }
    Ok(info)
}

impl FreeCadInventory {
    fn definition(&mut self, kind: &str) {
        match kind {
            "PartDesign::Body" => self.bodies += 1,
            "App::Link" => self.links += 1,
            "TechDraw::DrawPage" | "Drawing::FeaturePage" => self.sheets += 1,
            t if t.starts_with("PartDesign::")
                || t.starts_with("Part::")
                || t.starts_with("Sketcher::") =>
            {
                self.features += 1
            }
            _ => (),
        }
    }
}

fn material<'a>(obj: Node<'a, '_>) -> Option<(&'a str, &'a str)> {
    let map = property(obj, "Material")?;
    let name = map_value(map, "Name");
    let density = map_value(map, "Density");
    (!name.is_empty() || !density.is_empty()).then_some((name, density))
}

fn whole_object(kind: &str, obj: Node<'_, '_>) -> bool {
    kind.starts_with("Part::")
        || (kind.starts_with("App::MaterialObject")
            && property(obj, "References")
                .and_then(|p| p.first_element_child())
                .is_some_and(|list| {
                    list.attribute("count") == Some("0") && list.first_element_child().is_none()
                }))
}

fn property<'a, 'b>(node: Node<'a, 'b>, name: &str) -> Option<Node<'a, 'b>> {
    node.children()
        .find(|n| n.has_tag_name("Properties"))?
        .children()
        .find(|n| n.has_tag_name("Property") && n.attribute("name") == Some(name))
}

fn value<'a>(node: Node<'a, '_>, key: &str) -> &'a str {
    property(node, key)
        .and_then(|p| p.first_element_child())
        .and_then(|n| n.attribute("value"))
        .unwrap_or_default()
}

fn map_value<'a>(node: Node<'a, '_>, key: &str) -> &'a str {
    node.descendants()
        .find(|n| n.has_tag_name("Item") && n.attribute("key") == Some(key))
        .and_then(|n| n.attribute("value"))
        .unwrap_or_default()
}

const DENSITY: &[(&str, f64)] = &[
    ("kg/m3", 0.001),
    ("kg/mm3", 1e6),
    ("g/mm3", 1000.),
    ("g/cm3", 1.),
    ("kg/L", 1.),
];

fn quantity(text: &str, units: &[(&str, f64)]) -> Option<f64> {
    let (number, unit) = text.trim().split_once(char::is_whitespace)?;
    let unit = unit.trim().replace('³', "3").replace('^', "");
    let factor = units.iter().find(|(name, _)| *name == unit)?.1;
    let result = number.parse::<f64>().ok()? * factor;
    (result > 0. && result.is_finite()).then_some(result)
}

fn roughness(obj: Node<'_, '_>) -> Option<f64> {
    let p = property(obj, "Ra").or_else(|| property(obj, "SurfaceRoughnessRa"))?;
    let text = p.first_element_child()?.attribute("value")?;
    if p.attribute("type") == Some("App::PropertyLength") {
        return positive(text).map(|x| x * 1000.);
    }
    quantity(
        text,
        &[
            ("µm", 1.),
            ("μm", 1.),
            ("um", 1.),
            ("mm", 1000.),
            ("nm", 0.001),
        ],
    )
}

fn positive(text: &str) -> Option<f64> {
    text.parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.)
}

fn solid(kind: &str) -> bool {
    kind.starts_with("Part::") || kind.starts_with("PartDesign::") || kind == "App::Link"
}

fn single_volume(kind: &str, obj: Node<'_, '_>) -> Option<f64> {
    let mm = |name| positive(value(obj, name));
    match kind {
        "Part::Box" => Some(mm("Length")? * mm("Width")? * mm("Height")?),
        "Part::Cylinder" if mm("Angle") == Some(360.) => {
            Some(std::f64::consts::PI * mm("Radius")?.powi(2) * mm("Height")?)
        }
        _ => None,
    }
}
