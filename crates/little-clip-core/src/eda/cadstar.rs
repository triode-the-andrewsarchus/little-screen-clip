//! Shared CADSTAR metric coordinates. Only saved board routing and simple
//! pads are shown early. The complete KiCad import still follows.
use super::{
    check_cancelled,
    drawing::{Drawing, arc_path},
};
use eda_view::kicad::sexp::{SExp, parse};
use std::{collections::BTreeMap, sync::atomic::AtomicBool};

type Point = [f64; 2];

pub(super) fn metric(text: &str) -> Result<SExp, String> {
    let root = parse(text).map_err(|e| e.to_string())?;
    let header = root.get("HEADER").ok_or("Missing CADSTAR header")?;
    let resolution = header.get("RESOLUTION").and_then(|r| r.get("METRIC"));
    if resolution.and_then(|r| r.string_at(0)) != Some("HUNDREDTH")
        || resolution.and_then(|r| r.string_at(1)) != Some("MICRON")
    {
        return Err("Unsupported CADSTAR resolution".into());
    }
    Ok(root)
}

fn mm(node: &SExp, index: usize) -> Option<f64> {
    let mm = node.float_at(index)? / 100_000.;
    (mm.abs() <= 100_000.).then_some(mm)
}

pub(super) fn xy(pt: &SExp) -> Option<Point> {
    Some([mm(pt, 0)?, mm(pt, 1)?])
}

pub(super) fn metrics(text: &str, out: &mut super::Inventory) -> Result<(), String> {
    let root = metric(text)?;
    if let Some(header) = root.get("HEADER") {
        out.title = header.child_str("JOBTITLE").unwrap_or_default().into();
    }
    if let Some(layout) = root.get("LAYOUT") {
        out.components = Some(layout.children_named("COMP").count());
        out.nets = Some(layout.children_named("NET").count());
        out.copper = root
            .get("ASSIGNMENTS")
            .and_then(|n| n.get("LAYERDEFS"))
            .map(|defs| electrical(defs).len());
        if let Some(edges) = layout.get("BOARD").and_then(|n| n.get("OUTLINE")) {
            out.outline(edges.children_named("PT").filter_map(xy));
        }
    } else if let Some(sheet) = root.get("SCHEMATIC") {
        out.components = Some(sheet.children_named("SYMBOL").count());
        out.nets = Some(sheet.children_named("NET").count());
        out.sheets = root
            .get("SHEETS")
            .map(|n| n.children_named("SHEET").count());
    }
    Ok(())
}

pub(super) fn draw(bytes: &[u8], out: &mut Drawing, cancel: &AtomicBool) -> Option<()> {
    let root = metric(std::str::from_utf8(bytes).ok()?).ok()?;
    if !root.has_tag("CADSTARPCB") || root.get("HEADER")?.get("FORMAT")?.string_at(0)? != "LAYOUT" {
        return None;
    }
    let layout = root.get("LAYOUT")?;
    let assignments = root.get("ASSIGNMENTS")?;
    routes(out, layout, assignments, cancel)?;
    if let (Some(library), Some(codes)) = (root.get("LIBRARY"), assignments.get("CODEDEFS")) {
        components(out, layout, library, codes, cancel)?;
    }
    Some(())
}

fn routes(out: &mut Drawing, layout: &SExp, assignments: &SExp, cancel: &AtomicBool) -> Option<()> {
    let outline = layout.get("BOARD")?.get("OUTLINE")?;
    if outline.children.len() < 3 {
        return None;
    }
    trace(out, "Board outline", &outline.children, 0.05, cancel)?;
    let layers = electrical(assignments.get("LAYERDEFS")?);
    for net in layout.children_named("NET") {
        for route in net
            .children_named("CONN")
            .flat_map(|conn| conn.children_named("ROUTE"))
        {
            let layer = layers.get(route.string_at(0)?)?;
            trace(out, layer, &route.children[1..], 0., cancel)?;
        }
    }
    Some(())
}

fn electrical(defs: &SExp) -> BTreeMap<&str, &'static str> {
    let indices = defs
        .children_named("LAYER")
        .filter_map(|layer| Some((layer.string_at(0)?, layer.get("ELEC")?.int_at(0)?)))
        .collect::<Vec<_>>();
    let last = indices.iter().map(|(_, num)| *num).max();
    indices
        .into_iter()
        .map(|(id, num)| {
            let name = match num {
                1 => "Top copper",
                n if Some(n) == last => "Bottom copper",
                _ => "Inner copper",
            };
            (id, name)
        })
        .collect()
}

fn trace(
    out: &mut Drawing,
    layer: &str,
    nodes: &[SExp],
    mut width: f64,
    cancel: &AtomicBool,
) -> Option<()> {
    let (start, rest) = nodes.split_first()?;
    let mut at = xy(start)?;
    if !start.has_tag("PT") {
        return None;
    }
    for (i, node) in rest.iter().enumerate() {
        if i.is_multiple_of(128) {
            check_cancelled(cancel, "Board preview cancelled").ok()?;
        }
        match node.tag()? {
            "ROUTEWIDTH" => width = mm(node, 0)?,
            "PT" => {
                let end = xy(node)?;
                out.line(layer, at, end, width);
                at = end;
            }
            "CWARC" | "ACWARC" => {
                let points = bend(node, at)?;
                let end = *points.last()?;
                for edge in points.windows(2) {
                    out.line(layer, edge[0], edge[1], width);
                }
                at = end;
            }
            _ => return None,
        }
    }
    Some(())
}

fn bend(node: &SExp, at: Point) -> Option<Vec<Point>> {
    let mut points = node.children_named("PT");
    let center = xy(points.next()?)?;
    let end = xy(points.next()?)?;
    // The sweep closest to ±π takes the requested direction while
    // joining both recorded endpoints, even across the angle wrap.
    let turn = if node.has_tag("CWARC") {
        -std::f64::consts::PI
    } else {
        std::f64::consts::PI
    };
    arc_path(center, at, end, turn)
}

fn rotation(node: &SExp) -> f64 {
    node.get("ORIENT").and_then(|a| a.float_at(0)).unwrap_or(0.) / 1000.
}

#[derive(Clone, Copy)]
struct Land {
    size: Point,
    round: bool,
    drill: f64,
    degrees: f64,
}

impl Land {
    fn read(code: &SExp) -> Option<Self> {
        let shape = code.children.get(2)?;
        let width = mm(shape, 0)?;
        let length = match shape.tag()? {
            "ROUND" | "SQUARE" => width,
            // An asymmetric land has an offset from the pin. Leave it to KiCad.
            "RECTANGLE" if shape.int_at(1) == shape.int_at(2) => {
                width + mm(shape, 1)? + mm(shape, 2)?
            }
            _ => return None,
        };
        Some(Self {
            size: [length, width],
            round: shape.has_tag("ROUND"),
            drill: code.get("DRILL").and_then(|d| mm(d, 0)).unwrap_or(0.),
            degrees: rotation(shape),
        })
    }
}

struct Pad {
    offset: Point,
    layer: &'static str,
    land: Land,
}

impl Pad {
    fn read(node: &SExp, origin: Point, codes: &BTreeMap<&str, Land>) -> Option<Self> {
        let [px, py] = xy(node.get("PT")?)?;
        let mut land = *codes.get(node.string_at(2)?)?;
        land.degrees += rotation(node);
        let layer = match node.string_at(3)? {
            "THRU" => "Through pads",
            "TOP" => "Top pads",
            "BOTTOM" => "Bottom pads",
            _ => return None,
        };
        Some(Self {
            offset: [px - origin[0], py - origin[1]],
            layer,
            land,
        })
    }
}

// Resolve each symbol only once and cap the expanded placements as well
// as the input. A tiny archive can instance a large footprint repeatedly.
fn components(
    out: &mut Drawing,
    layout: &SExp,
    library: &SExp,
    codes: &SExp,
    cancel: &AtomicBool,
) -> Option<()> {
    let parts = footprints(library, codes)?;
    let mut left = 8192usize;
    for part in layout.children_named("COMP") {
        check_cancelled(cancel, "Board preview cancelled").ok()?;
        if part.get("MIRROR").is_some() {
            continue;
        }
        let pads = parts.get(part.string_at(3)?)?;
        left = left.checked_sub(pads.len())?;
        let [x, y] = xy(part.get("PT")?)?;
        let angle = rotation(part);
        let (s, c) = angle.to_radians().sin_cos();
        for pad in pads {
            let [dx, dy] = pad.offset;
            let at = [x + c * dx - s * dy, y + s * dx + c * dy];
            let land = pad.land;
            out.land(pad.layer, at, land.size, angle + land.degrees, land.round);
            out.circle("Drills", at, land.drill * 0.5, true);
        }
    }
    Some(())
}

fn footprints<'a>(library: &'a SExp, codes: &SExp) -> Option<BTreeMap<&'a str, Vec<Pad>>> {
    let codes = codes
        .children_named("PADCODE")
        .filter_map(|node| Some((node.string_at(0)?, Land::read(node)?)))
        .collect();
    let mut parts = BTreeMap::new();
    for symbol in library.children_named("SYMDEF") {
        let origin = xy(symbol.get("PT")?)?;
        let pads = symbol
            .children_named("PAD")
            .filter_map(|p| Pad::read(p, origin, &codes))
            .collect::<Vec<_>>();
        parts.insert(symbol.string_at(0)?, pads);
    }

    Some(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOARD: &str = r#"
(CADSTARPCB
 (HEADER (FORMAT LAYOUT 2 21) (RESOLUTION (METRIC HUNDREDTH MICRON)))
 (ASSIGNMENTS (LAYERDEFS (LAYER L1 "Front" (ELEC 1))(LAYER L2 "Back" (ELEC 2)))
  (CODEDEFS (PADCODE PC0 "Pin" (SQUARE 100000) (DRILL 40000))))
 (LIBRARY (SYMDEF L0 "Test" "" (PT 500000 500000)
  (PAD 1 (PT 600000 500000) PC0 THRU)))
 (LAYOUT
  (BOARD B0 LC1 (OUTLINE (PT 0 0)(PT 1000000 0)(PT 1000000 1000000)(PT 0 1000000)(PT 0 0)))
  (COMP C0 "U1" P0 L0 (PT 300000 400000)(ORIENT 270000))
  (NET N0 (CONN A B W1
   (ROUTE L2 (PT 300000 300000) (ROUTEWIDTH 30000)
    (CWARC (PT 300000 400000)(PT 200000 400000)) (PT 200000 500000))))))"#;

    #[test]
    fn layout_resolves_layer_and_transforms_pad_relative_to_symbol_origin() {
        let mut out = Drawing::new(super::super::strip::ROUTING, String::new(), "mm");
        draw(BOARD.as_bytes(), &mut out, &AtomicBool::new(false)).unwrap();
        assert_eq!(out.layers["Through pads"], 1);
        assert_eq!(out.layers["Drills"], 1);
        assert_eq!(out.layers["Board outline"], 4);
        assert!(out.layers["Bottom copper"] > 1);
        let root = metric(BOARD).unwrap();
        let mut pads = Drawing::new(super::super::strip::ROUTING, String::new(), "mm");
        components(
            &mut pads,
            root.get("LAYOUT").unwrap(),
            root.get("LIBRARY").unwrap(),
            root.get("ASSIGNMENTS").unwrap().get("CODEDEFS").unwrap(),
            &AtomicBool::new(false),
        )
        .unwrap();
        let bounds = pads.finish(&[]).unwrap().bounds;
        for (v, e) in bounds.into_iter().zip([2.5, -3.5, 3.5, -2.5]) {
            assert!((v - e).abs() < 1e-6, "{bounds:?}");
        }
    }

    #[test]
    fn routed_arcs_keep_endpoints_and_the_specified_turn() {
        let cw = parse("(CWARC (PT 0 0) (PT 0 -100000))").unwrap();
        let ccw = parse("(ACWARC (PT 0 0) (PT 0 -100000))").unwrap();
        let short = bend(&cw, [1., 0.]).unwrap();
        let long = bend(&ccw, [1., 0.]).unwrap();
        assert_eq!(short.last(), Some(&[0., -1.]));
        assert_eq!(long.last(), short.last());
        assert!(long.len() > short.len() * 2);
        assert!(short[1][1] < 0. && long[1][1] > 0.);
    }

    #[test]
    fn library_only_or_uncertain_geometry_defers_to_the_full_reader() {
        let mut out = Drawing::new(super::super::strip::ROUTING, String::new(), "mm");
        for invalid in [
            BOARD.replace("FORMAT LAYOUT", "FORMAT LIBRARY"),
            BOARD.replace("HUNDREDTH", "TENTH"),
            BOARD.replace("CWARC", "SPLINE"),
            BOARD.replace("ROUTE L2", "ROUTE L9"),
            BOARD.replace("(PT 200000 400000)", "(PT 800000 400000)"),
        ] {
            assert!(draw(invalid.as_bytes(), &mut out, &AtomicBool::new(false)).is_none());
        }
        assert!(draw(BOARD.as_bytes(), &mut out, &AtomicBool::new(true)).is_none());
    }
}
