//! Part 21 inventory independent of shell construction or IFC tessellation.
use super::{Entity, Id, MAX_INPUT, cad, index, refs};
use crate::preview_cache::check_cancelled;
use std::{collections::HashMap, sync::atomic::AtomicBool};

/// Saved file header and totals from a single complete DATA section.
#[derive(Default)]
pub struct Part21 {
    pub header: super::super::Details,
    pub topology: Option<Topology>,
}

/// Counts refer to definitions in the file, before expanding instances.
#[derive(Default)]
pub struct Topology {
    pub entities: usize,
    pub solids: usize,
    pub faces: usize,
    pub edges: usize,
    pub datums: usize,
    pub components: usize,
    pub depth: Option<usize>,
    pub material: String,
    pub units: String,
    pub building: Option<Building>,
}

/// Named IFC entities and the first saved site reference point in degrees.
#[derive(Default)]
pub struct Building {
    pub project: String,
    pub site: Option<[f64; 2]>,
    pub storeys: usize,
    pub spaces: usize,
    pub walls: usize,
    pub doors: usize,
    pub windows: usize,
    pub slabs: usize,
    pub fasteners: usize,
}

/// Read a bounded STEP or IFC stream, optionally compressed. An incomplete or
/// unsupported DATA section still permits inspecting the author and schema.
///
/// # Errors
/// Returns an error for oversized input, an invalid container or cancellation.
pub fn part21(bytes: &[u8], ext: &str, cancel: &AtomicBool) -> Result<Part21, String> {
    check_cancelled(cancel)?;
    if bytes.len() > MAX_INPUT {
        return Err("Part 21 inventory exceeds the byte limit".into());
    }
    let expanded;
    let bytes = match ext {
        "stpz" | "ifczip" => {
            let kinds: &[&str] = if ext == "stpz" {
                &["stp", "step", "p21"]
            } else {
                &["ifc"]
            };
            expanded = cad::unpack(bytes, kinds, MAX_INPUT)?;
            &expanded[..]
        }
        _ => bytes,
    };
    let mut info = Part21::default();
    cad::step_header(bytes, &mut info.header)?;
    info.topology = scan(bytes, matches!(ext, "ifc" | "ifczip"), cancel);
    check_cancelled(cancel)?;
    Ok(info)
}

fn scan(bytes: &[u8], ifc: bool, cancel: &AtomicBool) -> Option<Topology> {
    let mut info = Topology {
        building: ifc.then(Building::default),
        ..Default::default()
    };
    let mut assembly = Vec::new();
    index::visit(bytes, |id, record| {
        if id == 0 || info.entities >= 800_000 || record.len() > 1 << 20 || assembly.len() >= 65536
        {
            return None;
        }
        check_cancelled(cancel).ok()?;
        let item = Entity::new(record)?;
        info.entities += 1;
        match item.kind {
            "NEXT_ASSEMBLY_USAGE_OCCURRENCE" | "ASSEMBLY_COMPONENT_USAGE" => {
                let mut ids = refs(item.args);
                assembly.push((ids.next()?, ids.next()?));
            }
            "DATUM" => info.datums += 1,
            "EDGE_CURVE" | "EDGE" | "IFCEDGECURVE" | "IFCEDGE" => info.edges += 1,
            "FACE" | "ADVANCED_FACE" | "FACE_SURFACE" | "IFCFACE" | "IFCADVANCEDFACE" => {
                info.faces += 1
            }
            "MANIFOLD_SOLID_BREP"
            | "BREP_WITH_VOIDS"
            | "FACETED_BREP"
            | "CSG_SOLID"
            | "IFCFACETEDBREP"
            | "IFCADVANCEDBREP"
            | "IFCEXTRUDEDAREASOLID"
            | "IFCREVOLVEDAREASOLID" => info.solids += 1,
            _ => info.attribute(item),
        }
        Some(())
    })?;
    info.components = assembly.len();
    info.depth = assembly_depth(&assembly);
    (info.entities > 0).then_some(info)
}

impl Topology {
    fn attribute(&mut self, item: Entity<'_>) {
        match item.kind {
            "IFCMATERIAL" | "MATERIAL_DESIGNATION" if self.material.is_empty() => {
                self.material = label(arg(item.args, 0))
            }
            "DESCRIPTIVE_REPRESENTATION_ITEM"
                if self.material.is_empty()
                    && arg(item.args, 0).eq_ignore_ascii_case("'Material'") =>
            {
                self.material = label(arg(item.args, 1))
            }
            "IFCSIUNIT" if arg(item.args, 1) == ".LENGTHUNIT." => {
                self.units = metric(arg(item.args, 2), arg(item.args, 3)).into()
            }
            "" if item.field("LENGTH_UNIT").is_some() => {
                if let Some(args) = item.field("CONVERSION_BASED_UNIT") {
                    self.units = label(arg(args, 0));
                } else if self.units.is_empty()
                    && let Some(args) = item.field("SI_UNIT")
                {
                    self.units = metric(arg(args, 0), arg(args, 1)).into()
                }
            }
            _ => {
                if let Some(building) = &mut self.building {
                    building.observe(item)
                }
            }
        }
    }
}

fn metric(prefix: &str, name: &str) -> &'static str {
    if name != ".METRE." {
        return "";
    }
    match prefix {
        "$" => "m",
        ".MILLI." => "mm",
        ".CENTI." => "cm",
        ".MICRO." => "µm",
        ".NANO." => "nm",
        ".KILO." => "km",
        ".DECI." => "dm",
        _ => "",
    }
}

impl Building {
    fn observe(&mut self, item: Entity<'_>) {
        match item.kind {
            "IFCPROJECT" if self.project.is_empty() => self.project = label(arg(item.args, 2)),
            "IFCSITE" if self.site.is_none() => {
                let lat = angle(arg(item.args, 9), 90.);
                let lon = angle(arg(item.args, 10), 180.);
                self.site = lat.zip(lon).map(|(a, b)| [a, b]);
            }
            "IFCBUILDINGSTOREY" => self.storeys += 1,
            "IFCSPACE" => self.spaces += 1,
            "IFCWALL" | "IFCWALLSTANDARDCASE" | "IFCWALLELEMENTEDCASE" => self.walls += 1,
            "IFCDOOR" | "IFCDOORSTANDARDCASE" => self.doors += 1,
            "IFCWINDOW" | "IFCWINDOWSTANDARDCASE" => self.windows += 1,
            "IFCSLAB" | "IFCSLABSTANDARDCASE" | "IFCSLABELEMENTEDCASE" => self.slabs += 1,
            "IFCFASTENER" | "IFCMECHANICALFASTENER" => self.fasteners += 1,
            _ => (),
        }
    }
}

fn label(s: &str) -> String {
    s.strip_prefix('\'')
        .and_then(|x| x.strip_suffix('\''))
        .unwrap_or("")
        .chars()
        .take(512)
        .collect::<String>()
        .replace("''", "'")
}

// Preserve nested lists and quoted text (including doubled apostrophes).
fn arg(s: &str, n: usize) -> &str {
    let mut quoted = false;
    let mut depth = 0usize;
    s.split(|c| {
        match c {
            '\'' => quoted = !quoted,
            '(' if !quoted => depth += 1,
            ')' if !quoted => depth = depth.saturating_sub(1),
            _ => (),
        }
        c == ',' && !quoted && depth == 0
    })
    .nth(n)
    .unwrap_or("")
    .trim_ascii()
}

fn angle(s: &str, limit: f64) -> Option<f64> {
    let mut values = [0_i32; 4];
    let mut count = 0;
    for part in s.strip_prefix('(')?.strip_suffix(')')?.split(',') {
        *values.get_mut(count)? = part.trim_ascii().parse().ok()?;
        count += 1;
    }
    let [deg, min, sec, sub] = values;
    if count < 3
        || min.unsigned_abs() >= 60
        || sec.unsigned_abs() >= 60
        || sub.unsigned_abs() >= 1_000_000
        || (values.iter().any(|x| *x > 0) && values.iter().any(|x| *x < 0))
    {
        return None;
    }
    let result =
        f64::from(deg) + (f64::from(min) + (f64::from(sec) + f64::from(sub) * 1e-6) / 60.) / 60.;
    (result.abs() <= limit).then_some(result)
}

/// Maximum nesting in edges. Shared subassemblies can have multiple parents.
/// An invalid cycle has no finite depth. Avoid recursion on untrusted graphs.
fn assembly_depth(links: &[(Id, Id)]) -> Option<usize> {
    #[derive(Default)]
    struct Node {
        children: Vec<Id>,
        parents: usize,
        depth: usize,
    }
    let mut nodes = HashMap::<Id, Node>::new();
    for &(a, b) in links {
        nodes.entry(a).or_default().children.push(b);
        nodes.entry(b).or_default().parents += 1;
    }
    let mut roots: Vec<_> = nodes
        .iter()
        .filter_map(|(&id, n)| (n.parents == 0).then_some(id))
        .collect();
    let mut max = 0;
    while let Some(id) = roots.pop() {
        let node = nodes.remove(&id)?;
        max = max.max(node.depth);
        for child in node.children {
            let c = nodes.get_mut(&child)?;
            c.depth = c.depth.max(node.depth + 1);
            c.parents -= 1;
            if c.parents == 0 {
                roots.push(child)
            }
        }
    }
    nodes.is_empty().then_some(max)
}

#[test]
fn shared_instances_and_cycles() {
    assert_eq!(assembly_depth(&[(1, 4), (1, 2), (2, 3), (3, 4)]), Some(3));
    assert_eq!(assembly_depth(&[(1, 2), (2, 3), (3, 2)]), None);
    assert_eq!(angle("(0,-30,0)", 90.), Some(-0.5));
    assert_eq!(angle("(90,0,0,1)", 90.), None);
    assert_eq!(angle("(-15,30,0)", 90.), None);
}
