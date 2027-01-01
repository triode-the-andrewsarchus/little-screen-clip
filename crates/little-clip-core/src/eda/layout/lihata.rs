//! Lihata board geometry. Ignore project links, fonts and configuration.
use super::{CANCELLED, Drawing, Placement, Point, check_cancelled};
use std::{collections::HashMap, sync::atomic::AtomicBool};

#[derive(Default)]
struct Block<'a> {
    name: &'a str,
    values: Vec<&'a str>,
    children: Vec<Block<'a>>,
}

impl<'a> Block<'a> {
    fn child(&self, name: &str) -> Option<&Self> {
        self.children.iter().find(|child| child.name == name)
    }

    fn field(&self, key: &str) -> Option<&'a str> {
        self.values.iter().find_map(|pair| {
            let (name, value) = pair.split_once('=')?;
            (name.trim() == key).then(|| value.trim())
        })
    }

    fn value(&self, key: &str) -> Option<f64> {
        measure(self.field(key)?)
    }

    fn xy(&self, x: &str, y: &str) -> Option<Point> {
        Some([self.value(x)?, -self.value(y)?])
    }

    fn angle(&self, key: &str) -> f64 {
        self.field(key).and_then(|v| v.parse().ok()).unwrap_or(0.)
    }
}

fn measure(token: &str) -> Option<f64> {
    for (unit, scale) in [
        ("gmil", 0.000254),
        ("mil", 0.0254),
        ("mm", 1.),
        ("in", 25.4),
        ("nm", 1e-6),
        ("um", 1e-3),
        ("cm", 10.),
    ] {
        if let Some(raw) = token.strip_suffix(unit) {
            return Some(raw.trim().parse::<f64>().ok()? * scale);
        }
    }
    // Native, suffixless pcb-rnd coordinates are nanometers.
    Some(token.parse::<f64>().ok()? * 1e-6)
}

fn tree<'a>(text: &'a str, cancel: &AtomicBool) -> Result<Block<'a>, String> {
    let mut current = Block::default();
    let mut parents = Vec::new();
    let mut nodes = 0;
    for (idx, line) in text.lines().enumerate() {
        if idx % 1024 == 0 {
            check_cancelled(cancel, CANCELLED)?;
        }
        if line.trim_start().starts_with('#') {
            continue;
        }
        for chunk in line.split_inclusive([';', '{', '}']) {
            nodes += 1;
            if nodes > 600_000 {
                return Err("Too many Lihata fields".into());
            }
            let token = chunk.trim_end_matches([';', '{', '}']).trim();
            if chunk.ends_with('{') {
                if parents.len() >= 48 {
                    return Err("Lihata nesting limit exceeded".into());
                }
                parents.push(current);
                current = Block {
                    name: token,
                    ..Default::default()
                };
            } else {
                if !token.is_empty() {
                    current.values.push(token);
                }
                if chunk.ends_with('}') {
                    let mut parent = parents.pop().ok_or("Unexpected Lihata closing brace")?;
                    parent.children.push(current);
                    current = parent;
                }
            }
        }
    }
    if !parents.is_empty() {
        return Err("Truncated Lihata board".into());
    }
    current
        .children
        .into_iter()
        .find(|node| node.name.starts_with("ha:pcb-rnd-board-v"))
        .ok_or("Missing board".into())
}

pub(in crate::eda) fn metrics(
    text: &str,
    out: &mut crate::eda::Inventory,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let root = tree(text, cancel)?;
    out.version = root.name.trim_start_matches("ha:pcb-rnd-board-v").into();
    if let Some(size) = root.child("ha:meta").and_then(|n| n.child("ha:size")) {
        out.size = size.xy("x", "y").map(|[x, y]| [x, y.abs()]);
    }
    if let Some(items) = root.child("ha:data").and_then(|n| n.child("li:objects")) {
        out.components = Some(
            items
                .children
                .iter()
                .filter(|i| i.name.starts_with("ha:subc.") || i.name.starts_with("ha:element."))
                .count(),
        );
    }
    out.nets = root
        .child("ha:netlists")
        .and_then(|n| n.child("li:input"))
        .map(|n| n.children.len());
    Ok(())
}

pub(super) fn read(drawing: &mut Drawing, text: &str, cancel: &AtomicBool) -> Result<(), String> {
    let root = tree(text, cancel)?;
    let data = root.child("ha:data").ok_or("Missing board data")?;
    drawing.details.push(("Schema".into(), root.name.into()));
    let mut layout = Layout {
        drawing,
        cancel,
        remaining: 500_000,
        subcircuits: 0,
    };
    layout.data(data, "")?;
    layout
        .drawing
        .details
        .push(("Subcircuits".into(), layout.subcircuits.to_string()));
    layout.drawing.notes.push("Board and subcircuit lines, arcs, labels, polygon edges and first copper pad shapes. Clearance pours, thermal relief and custom fonts are not reconstructed.".into());
    Ok(())
}

struct Layout<'a> {
    drawing: &'a mut Drawing,
    cancel: &'a AtomicBool,
    remaining: usize,
    subcircuits: usize,
}

impl Layout<'_> {
    fn data(&mut self, data: &Block<'_>, refdes: &str) -> Result<(), String> {
        if let Some(layers) = data.child("li:layers") {
            for layer in &layers.children {
                let name = layer.name.trim_start_matches("ha:");
                if name == "subc-aux" {
                    continue;
                }
                self.objects(layer, name, refdes, [0.; 2])?;
            }
        }
        let Some(objects) = data.child("li:objects") else {
            return Ok(());
        };
        let pads = prototypes(data);
        for item in &objects.children {
            check_cancelled(self.cancel, CANCELLED)?;
            match item.name.split('.').next() {
                Some("ha:subc") => {
                    self.subcircuits += 1;
                    let id = item
                        .child("ha:attributes")
                        .and_then(|b| b.field("refdes"))
                        .unwrap_or("");
                    if let Some(nested) = item.child("ha:data") {
                        self.data(nested, id)?;
                    }
                }
                Some("ha:padstack_ref") => self.pad(item, &pads)?,
                Some("ha:element") => self.objects(
                    item,
                    "Components",
                    "",
                    item.xy("x", "y").unwrap_or_default(),
                )?,
                Some("ha:via") => hole(self.drawing, item),
                _ => {}
            }
        }
        Ok(())
    }

    fn objects(
        &mut self,
        parent: &Block<'_>,
        layer: &str,
        refdes: &str,
        offset: Point,
    ) -> Result<(), String> {
        let Some(objects) = parent.child("li:objects") else {
            return Ok(());
        };
        for item in &objects.children {
            check_cancelled(self.cancel, CANCELLED)?;
            self.remaining = self
                .remaining
                .checked_sub(1)
                .ok_or("Board object limit exceeded")?;
            geometry(self.drawing, layer, item, refdes, offset);
        }
        Ok(())
    }

    fn pad(&mut self, item: &Block<'_>, pads: &HashMap<&str, Pad>) -> Result<(), String> {
        let Some(origin) = item.xy("x", "y") else {
            return Ok(());
        };
        let Some(pad) = item.field("proto").and_then(|key| pads.get(key)) else {
            return Ok(());
        };
        let pose = Placement {
            origin,
            angle: item.angle("rot"),
            mirror: item.field("xmirror") == Some("1"),
        };
        if let Some((center, r)) = pad.circle {
            self.drawing.circle("Pads", pose.apply(center), r, true);
        }
        if !pad.poly.is_empty() {
            self.remaining = self
                .remaining
                .checked_sub(pad.poly.len())
                .ok_or("Expanded pad limit exceeded")?;
            let shape: Vec<_> = pad.poly.iter().map(|&p| pose.apply(p)).collect();
            self.drawing.polygon("Pads", &shape);
        }
        self.drawing.circle("Drills", origin, pad.drill / 2., false);
        Ok(())
    }
}

#[derive(Default)]
struct Pad {
    circle: Option<(Point, f64)>,
    poly: Vec<Point>,
    drill: f64,
}

fn prototypes<'a>(data: &Block<'a>) -> HashMap<&'a str, Pad> {
    let mut result = HashMap::new();
    let Some(items) = data.child("li:padstack_prototypes") else {
        return result;
    };
    for item in &items.children {
        let Some((_, id)) = item.name.split_once('.') else {
            continue;
        };
        let mut pad = Pad {
            drill: item.value("hdia").unwrap_or(0.),
            ..Default::default()
        };
        if let Some(shape) = item.child("li:shape").and_then(|s| {
            s.children.iter().find(|child| {
                child.child("ha:layer_mask").and_then(|m| m.field("copper")) == Some("1")
            })
        }) {
            if let Some(c) = shape.child("ha:ps_circ") {
                pad.circle = Some((
                    c.xy("x", "y").unwrap_or_default(),
                    c.value("dia").unwrap_or(0.) / 2.,
                ));
            }
            if let Some(poly) = shape.child("li:ps_poly") {
                pad.poly = poly
                    .values
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .filter_map(|p| Some([measure(p[0])?, -measure(p[1])?]))
                    .collect();
            }
        }
        result.insert(id, pad);
    }
    result
}

fn hole(drawing: &mut Drawing, item: &Block<'_>) {
    if let Some(center) = item.xy("x", "y") {
        drawing.circle(
            "Vias",
            center,
            item.value("thickness").unwrap_or(0.) / 2.,
            true,
        );
        drawing.circle(
            "Drills",
            center,
            item.value("hole").unwrap_or(0.) / 2.,
            false,
        );
    }
}

fn geometry(
    drawing: &mut Drawing,
    layer: &str,
    item: &Block<'_>,
    refdes: &str,
    [x, y]: Point,
) -> Option<()> {
    let width = item.value("thickness").unwrap_or(0.);
    let shift = |[a, b]: Point| [a + x, b + y];
    match item.name.split('.').next()? {
        "ha:line" | "ha:pad" => drawing.line(
            layer,
            shift(item.xy("x1", "y1")?),
            shift(item.xy("x2", "y2")?),
            width,
        ),
        "ha:arc" => {
            let [cx, cy] = shift(item.xy("x", "y")?);
            let rx = item.value("width")?;
            let ry = item.value("height")?;
            let start = item.angle("astart");
            let delta = item.angle("adelta");
            let count = ((delta.abs() / 5.).ceil() as usize).clamp(1, 72);
            let at = |i| {
                let theta = (start + delta * i as f64 / count as f64).to_radians();
                [cx - rx * theta.cos(), cy - ry * theta.sin()]
            };
            for i in 0..count {
                drawing.line(layer, at(i), at(i + 1), width);
            }
        }
        "ha:text" => {
            let label = item.field("string")?;
            let label = if label == "%a.parent.refdes%" {
                refdes
            } else {
                label
            };
            drawing.label(layer, item.xy("x", "y")?, label);
        }
        "ha:polygon" => {
            polygon_edges(drawing, layer, item.child("li:geometry")?);
        }
        _ => {}
    }
    Some(())
}

fn polygon_edges(drawing: &mut Drawing, layer: &str, contours: &Block<'_>) {
    for contour in &contours.children {
        let points: Vec<_> = contour
            .children
            .iter()
            .filter_map(|row| Some([measure(row.values.first()?)?, -measure(row.values.get(1)?)?]))
            .collect();
        for (a, b) in points.iter().zip(points.iter().cycle().skip(1)) {
            drawing.line(layer, *a, *b, 0.);
        }
    }
}
