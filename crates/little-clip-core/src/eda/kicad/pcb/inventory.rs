//! Inventory of placed BOM entries, routing and the drawn board edge.
//! There is no need to retain track or pad geometry or to open a project.
use super::*;
use crate::eda::{Inventory, comparison::Outline};

pub(super) fn measure(root: &SExp, out: &mut Inventory, cancel: &AtomicBool) -> Result<(), String> {
    let mut summary = Board::default();
    let mut bounds = None;
    let mut edges = Some(Outline::default());
    let mut graphics = Vec::new();
    for (index, item) in root.children.iter().enumerate() {
        if index.is_multiple_of(512) {
            check_cancelled(cancel, "KiCad inventory cancelled")?
        }
        match item.tag().unwrap_or_default() {
            "via" => summary.via(item),
            "footprint" | "module" => {
                summary.placement(item);
                let (x, y, r) = item.at().unwrap_or_default();
                for child in &item.children {
                    edge(child, [x, y, r], &mut graphics, &mut edges, &mut bounds);
                }
            }
            "segment" | "arc" => summary.route(item),
            "setup" => setup(item, out),
            "net_class" => minimum(&mut out.clearance_mm, item.child_f64("clearance")),
            _ => edge(item, [0.; 3], &mut graphics, &mut edges, &mut bounds),
        }
    }
    out.size = bounds.map(|[l, t, r, b]| [r - l, b - t]);
    out.area_mm2 = edges.and_then(|edge| edge.area_mm2(cancel));
    summary.publish(out);
    Ok(())
}

fn setup(item: &SExp, out: &mut Inventory) {
    out.finish = item
        .get("stackup")
        .and_then(|s| s.child_str("copper_finish"))
        .unwrap_or_default()
        .into();
    minimum(&mut out.clearance_mm, item.child_f64("trace_clearance"));
    minimum(&mut out.width_rule_mm, item.child_f64("trace_min"));
}
fn minimum(out: &mut Option<f64>, n: Option<f64>) {
    if let Some(value) = n.filter(|n| n.is_finite() && *n >= 0.) {
        *out = Some(out.map_or(value, |old| old.min(value)))
    }
}

#[derive(Default)]
struct Board {
    parts: usize,
    smd: usize,
    through: usize,
    bom: BTreeSet<(String, String, String)>,
    vias: usize,
    blind: usize,
    buried: usize,
    narrowest: Option<f64>,
    length: f64,
    invalid_track: bool,
}

impl Board {
    fn route(&mut self, node: &SExp) {
        if let Some((_, length)) = track(node) {
            self.length += length;
            minimum(&mut self.narrowest, node.child_f64("width"));
        } else {
            self.invalid_track = true
        }
    }
    fn via(&mut self, node: &SExp) {
        self.vias += 1;
        let layers = via_layers(node);
        match layers
            .iter()
            .filter(|&&s| matches!(s, "F.Cu" | "B.Cu"))
            .count()
        {
            1 => self.blind += 1,
            0 => self.buried += 1,
            _ => (),
        }
    }
    fn placement(&mut self, node: &SExp) {
        self.parts += 1;
        let attr = |flag| {
            node.get("attr")
                .is_some_and(|n| n.atoms().any(|a| a.as_str() == Some(flag)))
        };
        let (smd, hole) = if attr("smd") {
            (true, false)
        } else if attr("through_hole") {
            (false, true)
        } else {
            (has_pad(node, "smd"), has_pad(node, "thru_hole"))
        };
        self.smd += usize::from(smd);
        self.through += usize::from(hole);
        if attr("exclude_from_bom") || attr("dnp") || node.child_str("dnp") == Some("yes") {
            return;
        }
        let (_, value) = footprint_ref_and_value(node);
        let package = node.string_at(0).unwrap_or_default();
        let part = node
            .property("MPN")
            .or_else(|| node.property("Manufacturer Part Number"))
            .unwrap_or_default();
        self.bom.insert((package.into(), value, part.into()));
    }
    fn publish(self, out: &mut Inventory) {
        out.vias = Some(self.vias);
        out.blind = Some(self.blind);
        out.buried = Some(self.buried);
        out.components = Some(self.parts);
        out.bom_lines = Some(self.bom.len());
        out.smd = Some(self.smd);
        out.through = Some(self.through);
        if !self.invalid_track && self.length.is_finite() {
            out.trace_mm = Some(self.length);
            out.narrowest_mm = self.narrowest;
        }
    }
}

fn has_pad(item: &SExp, kind: &str) -> bool {
    item.children_named("pad")
        .any(|n| n.string_at(1) == Some(kind))
}

fn edge(
    item: &SExp,
    xf: [f64; 3],
    graphics: &mut Vec<PcbPrim>,
    edges: &mut Option<Outline>,
    bounds: &mut Option<[f64; 4]>,
) {
    let tag = item.tag().unwrap_or_default();
    if !(tag.starts_with("gr_") || tag.starts_with("fp_"))
        || item.child_str("layer") != Some("Edge.Cuts")
    {
        return;
    }
    collect_graphic_node(item, tag, xf, graphics);
    if graphics.is_empty() || item.get("pts").is_some_and(|p| p.get("arc").is_some()) {
        *edges = None;
    }
    for prim in graphics.drain(..) {
        prim.extend_bounds(bounds);
        if let Some(contour) = edges
            && append(contour, prim).is_none()
        {
            *edges = None
        }
    }
}

fn append(edges: &mut Outline, prim: PcbPrim) -> Option<()> {
    match prim {
        PcbPrim::Segment { a, b, .. } => edges.line(a, b),
        PcbPrim::Arc {
            center,
            radius,
            start_rad,
            end_rad,
            ..
        } => edges.arc(center, radius, start_rad, end_rad),
        PcbPrim::Circle { center, radius, .. } => edges.arc(center, radius, 0., 2. * PI),
        PcbPrim::Polygon { points, .. } => points
            .iter()
            .zip(points.iter().cycle().skip(1))
            .try_for_each(|(&a, &b)| edges.line(a, b)),
        _ => None,
    }
}
