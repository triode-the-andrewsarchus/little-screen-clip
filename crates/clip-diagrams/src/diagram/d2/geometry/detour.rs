//! Keep the engine's spline and terminal directions outside the obstructed span.
use d2_rs_core::{
    EdgeId, Graph, LabelPosition, LayoutResult, NodeId, Point, Rect, Size, route_label,
    shape_geometry::box_intersections,
};
use std::collections::{BTreeMap, BTreeSet};

const SAMPLES: usize = 64;
const CLEARANCE: f64 = 5.0;

pub(super) fn avoid_covered_content(graph: &Graph, layout: &mut LayoutResult) {
    if layout.boxes.len() > 128 || graph.edges().len() > 256 {
        return;
    }
    let bodies = node_obstacles(graph, layout);
    let mut captions: BTreeMap<_, _> = layout
        .routes
        .iter()
        .filter_map(|(&id, route)| caption(graph, layout, id, route).map(|bounds| (id, bounds)))
        .collect();
    for (id, edge) in graph.edges() {
        if !eligible(graph, layout, id, edge) {
            continue;
        }
        let Some(curve) = layout
            .routes
            .get(&id)
            .and_then(|path| path.as_slice().try_into().ok())
        else {
            continue;
        };
        let obstacles: Vec<_> = bodies
            .iter()
            .filter(|(node, _)| *node != edge.source && *node != edge.target)
            .map(|(_, rect)| *rect)
            .chain(
                captions
                    .iter()
                    .filter(|(edge, _)| **edge != id)
                    .map(|(_, rect)| *rect),
            )
            .collect();
        let Some(path) = repair(curve, &obstacles) else {
            continue;
        };
        if let Some(bounds) = caption(graph, layout, id, &path) {
            if bodies.iter().any(|(_, rect)| bounds.overlaps(*rect))
                || captions
                    .iter()
                    .any(|(edge, rect)| *edge != id && bounds.overlaps(*rect))
            {
                continue;
            }
            captions.insert(id, bounds);
        }
        layout.routes.insert(id, path);
    }
}

fn eligible(graph: &Graph, layout: &LayoutResult, id: EdgeId, edge: &d2_rs_core::Edge) -> bool {
    let columns = graph.edge_table_columns(id);
    edge.source != edge.target
        && layout.route_is_curve(graph, id)
        && graph.d2_input_route(id).is_empty()
        && columns.source.is_none()
        && columns.target.is_none()
        && ![edge.source, edge.target].into_iter().any(|node| {
            std::iter::successors(Some(node), |id| graph.node(*id)?.parent)
                .any(|id| graph.is_sequence_diagram(id))
        })
        && graph.edge_style(id).opacity.as_deref() != Some("0")
}

fn node_obstacles(graph: &Graph, layout: &LayoutResult) -> Vec<(NodeId, Rect)> {
    let parents: BTreeSet<_> = graph.nodes().filter_map(|(_, node)| node.parent).collect();
    let mut rects = Vec::new();
    for (&id, &bounds) in &layout.boxes {
        // Frame interiors can carry connectors. Only leaf bodies and visible
        // decorations are treated as obstructions.
        if !parents.contains(&id) {
            rects.push((id, bounds));
        }
        if let Some(label) = graph.node(id).and_then(|node| node.external_label) {
            let position = layout
                .node_labels
                .get(&id)
                .map_or(LabelPosition::Unset, |label| label.position);
            rects.push((
                id,
                Rect {
                    origin: label.at_position(position).top_left(bounds, CLEARANCE),
                    size: label.size,
                },
            ));
        }
    }
    rects
}

fn caption(graph: &Graph, layout: &LayoutResult, id: EdgeId, route: &[Point]) -> Option<Rect> {
    let label = layout
        .edge_labels
        .get(&id)
        .or_else(|| graph.edge_label(id))?;
    let position = match label.position {
        LabelPosition::Unset => LabelPosition::InsideMiddleCenter,
        position => position,
    };
    let stroke = graph
        .edge_style(id)
        .stroke_width
        .and_then(|width| width.parse().ok())
        .unwrap_or(2.0);
    let origin = route_label::top_left(route, position, stroke, label.percentage, label.size)?;
    (!label.text.is_empty() && origin.x.is_finite() && origin.y.is_finite()).then_some(Rect {
        origin,
        size: label.size,
    })
}

fn repair(curve: [Point; 4], obstacles: &[Rect]) -> Option<Vec<Point>> {
    let samples: [Point; SAMPLES + 1] = std::array::from_fn(|i| split(curve, fraction(i)).0[3]);
    // Ignore brushes against a shape border. A visible connector must enter
    // the interior before its route qualifies for repair.
    let blocking: Vec<_> = obstacles
        .iter()
        .filter(|rect| {
            let interior = pad(**rect, -2.0);
            samples.windows(2).any(|w| crosses(w[0], w[1], interior))
        })
        .copied()
        .collect();
    if blocking.is_empty() || blocking.len() > 8 {
        return None;
    }
    let blocked: Vec<_> = blocking.iter().map(|rect| pad(*rect, CLEARANCE)).collect();
    let occupied = |w: &[Point]| blocked.iter().any(|rect| crosses(w[0], w[1], *rect));
    let from = samples.windows(2).position(occupied)?;
    let to = samples.windows(2).rposition(occupied)? + 1;
    // Keep both end segments. An obstruction on the attachment point itself
    // cannot be bypassed without moving its port.
    if from == 0 || to == SAMPLES {
        return None;
    }
    let points = bypass(samples[from], samples[to], &blocking, obstacles)?;
    let (head, _) = split(curve, fraction(from));
    let (_, tail) = split(curve, fraction(to));
    let mut route = head.to_vec();
    for segment in points.windows(2) {
        route.extend([
            lerp(segment[0], segment[1], 1.0 / 3.0),
            lerp(segment[0], segment[1], 2.0 / 3.0),
            segment[1],
        ]);
    }
    route.extend_from_slice(&tail[1..]);
    Some(route)
}

fn bypass(start: Point, end: Point, blocking: &[Rect], obstacles: &[Rect]) -> Option<Vec<Point>> {
    let obstacles: Vec<_> = obstacles.iter().map(|rect| pad(*rect, CLEARANCE)).collect();
    let clear = |a, b| a != b && obstacles.iter().all(|rect| !crosses(a, b, *rect));
    if clear(start, end) {
        return Some(vec![start, end]);
    }
    // Every bypass stays close to a blocking rectangle. Stop after two
    // corners rather than sending a connector through unrelated regions.
    let corners: Vec<_> = blocking
        .iter()
        .flat_map(|rect| {
            let rect = pad(*rect, CLEARANCE * 2.0);
            [rect.origin.x, rect.right()]
                .into_iter()
                .flat_map(move |x| [rect.origin.y, rect.bottom()].map(|y| Point { x, y }))
        })
        .collect();
    let ends: Vec<_> = corners.iter().copied().filter(|&b| clear(b, end)).collect();
    let mut best: Option<(f64, Vec<Point>)> = None;
    for &a in corners.iter().filter(|&&a| clear(start, a)) {
        if clear(a, end) {
            keep_shortest(&mut best, &[start, a, end]);
        }
        for &b in ends.iter().filter(|&&b| clear(a, b)) {
            keep_shortest(&mut best, &[start, a, b, end]);
        }
    }
    best.map(|(_, path)| path)
}

fn keep_shortest(best: &mut Option<(f64, Vec<Point>)>, points: &[Point]) {
    let length: f64 = points
        .windows(2)
        .map(|p| (p[0].x - p[1].x).hypot(p[0].y - p[1].y))
        .sum();
    let score = length + points.len() as f64 * CLEARANCE;
    if best.as_ref().is_none_or(|(cost, _)| score < *cost) {
        *best = Some((score, points.to_vec()));
    }
}

fn pad(rect: Rect, amount: f64) -> Rect {
    Rect {
        origin: Point {
            x: rect.origin.x - amount,
            y: rect.origin.y - amount,
        },
        size: Size {
            width: rect.size.width + 2.0 * amount,
            height: rect.size.height + 2.0 * amount,
        },
    }
}

fn crosses(a: Point, b: Point, rect: Rect) -> bool {
    if rect.size.width <= 0.0
        || rect.size.height <= 0.0
        || a.x.min(b.x) >= rect.right()
        || a.x.max(b.x) <= rect.origin.x
        || a.y.min(b.y) >= rect.bottom()
        || a.y.max(b.y) <= rect.origin.y
    {
        return false;
    }
    let inside = |p: Point| {
        rect.origin.x < p.x && p.x < rect.right() && rect.origin.y < p.y && p.y < rect.bottom()
    };
    inside(a) || inside(b) || !box_intersections(rect, a, b).is_empty()
}

fn fraction(index: usize) -> f64 {
    index as f64 / SAMPLES as f64
}

fn lerp(a: Point, b: Point, t: f64) -> Point {
    Point {
        x: a.x + (b.x - a.x) * t,
        y: a.y + (b.y - a.y) * t,
    }
}

fn split([a, b, c, d]: [Point; 4], t: f64) -> ([Point; 4], [Point; 4]) {
    let ab = lerp(a, b, t);
    let bc = lerp(b, c, t);
    let cd = lerp(c, d, t);
    let left = lerp(ab, bc, t);
    let right = lerp(bc, cd, t);
    let mid = lerp(left, right, t);
    ([a, ab, left, mid], [mid, right, cd, d])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detour_preserves_both_anchors_and_clears_the_box() {
        let curve = [0.0, 80.0, 160.0, 240.0].map(|x| Point { x, y: 0.0 });
        let obstacle = Rect {
            origin: Point { x: 96.0, y: -24.0 },
            size: Size {
                width: 48.0,
                height: 48.0,
            },
        };
        let route = repair(curve, &[obstacle]).unwrap();
        assert_eq!(route.first(), curve.first());
        assert_eq!(route.last(), curve.last());
        assert_eq!(route[1].y, 0.0);
        assert_eq!(route[route.len() - 2].y, 0.0);
        for offset in (0..route.len() - 1).step_by(3) {
            let cubic = route[offset..offset + 4].try_into().unwrap();
            let samples: [Point; SAMPLES + 1] =
                std::array::from_fn(|i| split(cubic, fraction(i)).0[3]);
            assert!(!samples.windows(2).any(|w| crosses(w[0], w[1], obstacle)));
        }
    }

    #[test]
    fn unobstructed_curves_and_overlapping_anchors_keep_the_native_path() {
        let curve = [0.0, 80.0, 160.0, 240.0].map(|x| Point { x, y: 0.0 });
        let near = Rect {
            origin: Point { x: 96.0, y: 0.0 },
            size: Size {
                width: 48.0,
                height: 48.0,
            },
        };
        let at_anchor = Rect {
            origin: Point { x: -12.0, y: -12.0 },
            ..near
        };
        assert!(repair(curve, &[near]).is_none());
        assert!(repair(curve, &[at_anchor]).is_none());
    }
}
