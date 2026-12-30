//! Hammer side triples define planes, not corners of the saved solid. Clip
//! each pair's intersection line against all the remaining half-spaces before
//! projecting it into the shared XY plan.
use super::*;
use glam::DVec3;
use std::collections::BTreeSet;

struct Plane {
    normal: DVec3,
    offset: f64,
}
impl Plane {
    fn parse(text: &str) -> Option<Self> {
        let mut numbers = text
            .split(|c: char| c.is_whitespace() || matches!(c, '(' | ')'))
            .filter(|s| !s.is_empty());
        let mut points = [[0.; 3]; 3];
        for coord in points.iter_mut().flatten() {
            *coord = numbers.next()?.parse().ok()?;
            if !(-1e7..=1e7).contains(coord) {
                return None;
            }
        }
        if numbers.next().is_some() {
            return None;
        }
        let [a, b, c] = points.map(DVec3::from_array);
        let n = (a - b).cross(c - b);
        let length = n.length();
        if length < 1e-8 {
            return None;
        }
        let normal = n / length;
        Some(Self {
            normal,
            offset: normal.dot(b),
        })
    }

    fn edge(&self, b: &Plane, sides: &[Plane]) -> Option<[[f32; 2]; 2]> {
        let dir = self.normal.cross(b.normal);
        let norm = dir.length_squared();
        if norm < 1e-12 {
            return None;
        }
        let delta = self.offset * b.normal - b.offset * self.normal;
        let point = delta.cross(dir) / norm;
        let mut min = f64::NEG_INFINITY;
        let mut max = f64::INFINITY;
        for plane in sides {
            let distance = plane.offset - plane.normal.dot(point);
            let slope = plane.normal.dot(dir);
            if slope.abs() < 1e-9 {
                if distance < -1e-5 {
                    return None;
                }
            } else if slope > 0. {
                max = max.min(distance / slope);
            } else {
                min = min.max(distance / slope);
            }
        }
        if !min.is_finite() || !max.is_finite() || min >= max - 1e-6 {
            return None;
        }
        Some([min, max].map(|t| (point + t * dir).truncate().as_vec2().to_array()))
    }
}

struct Drawing {
    plan: Plan,
    work: usize,
    brushes: usize,
    world_brushes: usize,
    visgroups: usize,
    entities: usize,
    materials: BTreeSet<String>,
}

impl Drawing {
    fn solid(&mut self, solid: &Section<'_>, c: &mut Catalog<'_>) {
        self.brushes += 1;
        let mut planes = Vec::new();
        for side in solid.children.iter().filter(|s| s.kind == "side") {
            if let Some(mat) = side.get("material")
                && self.materials.len() < 4096
            {
                self.materials.insert(mat.chars().take(256).collect());
            }
            let Some(plane) = side.get("plane").and_then(Plane::parse) else {
                c.report.limited = true;
                return;
            };
            planes.push(plane);
        }
        let n = planes.len();
        if !(4..=128).contains(&n) || n.pow(3) > self.work || self.plan.edges.len() >= 32768 {
            c.report.limited = true;
            return;
        }
        self.work -= n.pow(3);
        let before = self.plan.edges.len();
        for (i, plane) in planes.iter().enumerate() {
            for other in &planes[..i] {
                if let Some([a, b]) = plane.edge(other, &planes)
                    && self.plan.edge(a, b).is_none()
                {
                    c.report.limited = true;
                }
            }
        }
        if self.plan.edges.len() == before {
            c.report.limited = true;
        }
    }

    fn inspect(
        &mut self,
        section: &Section<'_>,
        world: bool,
        c: &mut Catalog<'_>,
    ) -> Result<(), String> {
        c.check()?;
        match section.kind {
            "visgroup" => self.visgroups += 1,
            "solid" => {
                self.world_brushes += usize::from(world);
                self.solid(section, c);
            }
            "entity" => {
                self.entities += 1;
                section.entity(c);
            }
            "world" => section.entity(c),
            _ => {}
        }
        for item in &section.children {
            self.inspect(item, world || section.kind == "world", c)?;
        }
        Ok(())
    }
}

pub(super) fn read(file: &mut File, c: &mut Catalog<'_>) -> Result<(), String> {
    let input = crate::inspection::bytes(file, 16 << 20)?;
    let text = String::from_utf8_lossy(&input);
    let sections = sections(&text)?;
    if !sections.iter().any(|s| s.kind == "world") {
        return Err("Missing VMF world".into());
    }
    let mut drawing = Drawing {
        plan: Plan::new(0),
        work: 4_000_000,
        brushes: 0,
        world_brushes: 0,
        visgroups: 0,
        entities: 0,
        materials: BTreeSet::new(),
    };
    let version = sections.iter().find(|s| s.kind == "versioninfo");
    let field = |key| {
        version
            .and_then(|s| s.get(key))
            .unwrap_or("unknown")
            .chars()
            .take(64)
            .collect::<String>()
    };
    let hammer = field("editorversion");
    c.report.title = "Hammer · VMF".into();
    c.report.row(
        "Map",
        format!("Hammer {hammer}"),
        format!(
            "Hammer {hammer} · build {}\nMap version {}",
            field("editorbuild"),
            field("mapversion")
        ),
    );
    for s in &sections {
        drawing.inspect(s, false, c)?;
    }
    c.report.summary = format!(
        "Hammer {hammer} · {} entities · {} brushes ({} world) · {} visgroups",
        drawing.entities, drawing.brushes, drawing.world_brushes, drawing.visgroups
    );
    for mat in drawing.materials {
        c.report.row(&mat, "Material", &mat);
    }
    c.plan(0, "VMF", drawing.plan);
    Ok(())
}
