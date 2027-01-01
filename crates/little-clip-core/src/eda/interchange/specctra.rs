use super::{
    Drawing, OUTLINE, Pattern, Placement, Placements, Point, check_cancelled, detail, unit,
};
use eda_view::kicad::sexp::{SExp, parse as sexp};
use std::{collections::BTreeMap, sync::atomic::AtomicBool};

fn document(text: &str) -> Result<SExp, String> {
    // Use the bounded-depth KiCad reader. Specctra declares its quote
    // delimiter as a bare double quote, which isn't a KiCad string.
    if text.len() > 12 << 20
        || text.split_ascii_whitespace().count() + text.matches('(').count() > 650_000
    {
        return Err("Specctra file exceeds token budget".into());
    }
    let normalized = text.replacen("(string_quote \")", "(string_quote)", 1);
    let root = sexp(&normalized).map_err(|e| format!("Invalid Specctra DSN: {e}"))?;
    if !root.has_tag("pcb") {
        return Err("Expected Specctra PCB".into());
    }
    Ok(root)
}

pub(in crate::eda) fn metrics(text: &str, out: &mut crate::eda::Inventory) -> Result<(), String> {
    let root = document(text)?;
    out.units = root
        .child_str("unit")
        .or_else(|| root.child_str("resolution"))
        .unwrap_or_default()
        .into();
    out.components = root.get("placement").map(|p| {
        p.children_named("component")
            .flat_map(|c| c.children_named("place"))
            .count()
    });
    out.nets = root.get("network").map(|n| n.children_named("net").count());
    out.vias = root.get("wiring").map(|w| w.children_named("via").count());
    out.copper = root.get("structure").map(|s| {
        s.children_named("layer")
            .filter(|l| matches!(l.child_str("type"), Some("signal" | "power")))
            .count()
    });
    Ok(())
}

pub(super) fn parse(out: &mut Drawing, text: &str, cancel: &AtomicBool) -> Result<(), String> {
    let root = document(text)?;
    let scale = unit(
        root.child_str("unit")
            .or_else(|| root.child_str("resolution"))
            .ok_or("Missing Specctra units")?,
    )?;
    routing(out, &root, scale, cancel)?;
    let patterns = patterns(root.get("library"), scale, cancel)?;
    let mut placements = Placements::default();
    for component in root
        .get("placement")
        .into_iter()
        .flat_map(|s| s.children_named("component"))
    {
        let Some(name) = component.string_at(0) else {
            continue;
        };
        for place in component.children_named("place") {
            check_cancelled(cancel, "Placement import cancelled")?;
            let Some(origin) = position(place, 1, scale) else {
                continue;
            };
            let reference = place.string_at(0).unwrap_or("?");
            let back = place.string_at(3) == Some("back");
            let part = Placement {
                reference,
                origin,
                angle: place.float_at(4).unwrap_or(0.),
                mirrored: back,
                back,
            };
            placements.place(out, part, patterns.get(name))?;
            detail(out, reference, name);
        }
    }
    let nets = network(out, &root);
    placements.describe(out, nets);
    out.notes.push("Specctra outline, placements and saved routes. Curved wires, plane fills and alternate rotation conventions are omitted.".into());
    Ok(())
}

fn routing(out: &mut Drawing, root: &SExp, scale: f64, cancel: &AtomicBool) -> Result<(), String> {
    let structure = root.get("structure").ok_or("Missing Specctra structure")?;
    for section in &structure.children {
        let layer = match section.tag() {
            Some("boundary") => OUTLINE,
            Some("keepout" | "via_keepout" | "place_keepout") => "Keepouts",
            _ => continue,
        };
        for item in &section.children {
            draw_path(out, item, scale, Some(layer));
        }
    }
    if let Some(wiring) = root.get("wiring") {
        for item in &wiring.children {
            check_cancelled(cancel, "Routing import cancelled")?;
            match item.tag() {
                Some("wire") => {
                    for shape in &item.children {
                        draw_path(out, shape, scale, None);
                    }
                }
                Some("via") => {
                    if let Some(at) = position(item, 1, scale) {
                        out.circle("Vias", at, 0.23, true);
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}

fn network(out: &mut Drawing, root: &SExp) -> usize {
    let mut nets = 0;
    for net in root
        .get("network")
        .into_iter()
        .flat_map(|s| s.children_named("net"))
    {
        nets += 1;
        if let Some(name) = net.string_at(0) {
            detail(out, "Net", name);
        }
    }
    nets
}

fn position(item: &SExp, index: usize, scale: f64) -> Option<Point> {
    Some([
        item.float_at(index)? * scale,
        item.float_at(index + 1)? * scale,
    ])
}

fn edges(item: &SExp, scale: f64, mut draw: impl FnMut(Point, Point)) {
    let mut values = item.atoms().skip(2);
    let mut first = None;
    let mut previous = None;
    while let (Some(x), Some(y)) = (values.next(), values.next()) {
        let (Some(x), Some(y)) = (x.as_f64(), y.as_f64()) else {
            break;
        };
        let point = [x * scale, y * scale];
        if let Some(prev) = previous {
            draw(prev, point);
        }
        first.get_or_insert(point);
        previous = Some(point);
    }
    if item.has_tag("polygon")
        && let (Some(start), Some(end)) = (first, previous)
        && end != start
    {
        draw(end, start);
    }
}

fn draw_path(out: &mut Drawing, item: &SExp, scale: f64, layer: Option<&str>) {
    let layer = layer.or_else(|| item.string_at(0)).unwrap_or("Routes");
    match item.tag() {
        Some("path" | "polygon") => {
            let width = item.float_at(1).unwrap_or(0.) * scale;
            edges(item, scale, |a, b| out.line(layer, a, b, width));
        }
        Some("rect") => {
            if let (Some(a), Some(b)) = (position(item, 1, scale), position(item, 3, scale)) {
                out.rect(layer, a, b);
            }
        }
        Some("circle") => {
            if let Some(d) = item.float_at(1) {
                out.circle(
                    layer,
                    position(item, 2, scale).unwrap_or_default(),
                    d * scale * 0.5,
                    false,
                );
            }
        }
        _ => {}
    }
}

fn patterns<'a>(
    library: Option<&'a SExp>,
    scale: f64,
    cancel: &AtomicBool,
) -> Result<BTreeMap<&'a str, Pattern>, String> {
    let mut patterns = BTreeMap::new();
    let Some(library) = library else {
        return Ok(patterns);
    };
    for image in library.children_named("image") {
        check_cancelled(cancel, "Pattern import cancelled")?;
        let Some(name) = image.string_at(0) else {
            continue;
        };
        let mut pattern = Pattern::default();
        for pin in image.children_named("pin") {
            // Rotation sublists between the padstack and pin id are optional.
            let mut atoms = pin.atoms().skip(2);
            if let (Some(x), Some(y)) = (
                atoms.next().and_then(|v| v.as_f64()),
                atoms.next().and_then(|v| v.as_f64()),
            ) {
                pattern.pins.push(([x * scale, y * scale], 0.23));
            }
        }
        for shape in image.children_named("outline").flat_map(|p| &p.children) {
            if matches!(shape.tag(), Some("polygon" | "path")) {
                edges(shape, scale, |a, b| pattern.edges.push((a, b)));
            }
        }
        patterns.insert(name, pattern);
    }
    Ok(patterns)
}
